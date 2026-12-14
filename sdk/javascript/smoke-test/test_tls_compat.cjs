const assert = require("node:assert/strict")
const { execFileSync } = require("node:child_process")
const { once } = require("node:events")
const { mkdtempSync, readFileSync, rmSync } = require("node:fs")
const http = require("node:http")
const https = require("node:https")
const net = require("node:net")
const { tmpdir } = require("node:os")
const { join } = require("node:path")
const { after, before, test } = require("node:test")

const {
  NetworkError,
  createDispatcher,
  execute,
} = require("../dist/src/http_client.js")
const { PaymentClient, types } = require("../dist/src/index.js")

const hybrid = "X25519MLKEM768"
const classical = "X25519"
let directory, fixture, wrongNameFixture

// Generate short-lived, loopback-only certificates; no private key ships.
function certificate(name, subjectAltName) {
  const keyPath = join(directory, `${name}.key`)
  const certPath = join(directory, `${name}.pem`)
  execFileSync("openssl", [
    "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
    "-nodes", "-days", "1", "-subj", `/CN=${name}`,
    "-addext", `subjectAltName=${subjectAltName}`,
    "-keyout", keyPath, "-out", certPath,
  ], { stdio: "pipe" })
  return {
    key: readFileSync(keyPath),
    cert: readFileSync(certPath, "utf8"),
  }
}

before(() => {
  directory = mkdtempSync(join(tmpdir(), "prism-tls-compat-"))
  fixture = certificate("local-test", "IP:127.0.0.1")
  wrongNameFixture = certificate("wrong-name.test", "DNS:wrong-name.test")
})

after(() => {
  if (directory) rmSync(directory, { recursive: true, force: true })
})

async function withServer(
  group, tlsFixture, trustCertificate, check, useProxy = false, version = "TLSv1.3"
) {
  const observed = { requests: 0, protocol: undefined }
  const server = https.createServer({
    ...tlsFixture,
    minVersion: version,
    maxVersion: version,
    ecdhCurve: group,
  }, (req, res) => {
    observed.requests++
    observed.protocol = req.socket.getProtocol()
    res.writeHead(200, { "content-type": "text/plain" })
    res.end("loopback fixture")
  })

  server.listen(0, "127.0.0.1")
  await once(server, "listening")
  const port = server.address().port
  let proxy, dispatcher
  const tunnels = new Set()
  const config = {
    ...(trustCertificate ? { caCert: { pem: tlsFixture.cert } } : {}),
    connectTimeoutMs: 2000,
    totalTimeoutMs: 5000,
  }
  try {
    if (useProxy) {
      // Fixed destination: this fixture cannot forward to an arbitrary host.
      proxy = http.createServer()
      proxy.on("connect", (request, client, head) => {
        client.on("error", () => client.destroy())
        if (request.url !== `127.0.0.1:${port}`) {
          client.end("HTTP/1.1 403 Forbidden\r\n\r\n")
          return
        }
        observed.proxyConnects = (observed.proxyConnects ?? 0) + 1
        const upstream = net.connect(port, "127.0.0.1", () => {
          client.write("HTTP/1.1 200 Connection Established\r\n\r\n")
          if (head.length) upstream.write(head)
          upstream.pipe(client)
          client.pipe(upstream)
        })
        tunnels.add(client)
        tunnels.add(upstream)
        upstream.on("error", () => client.destroy())
        client.on("close", () => {
          upstream.destroy()
          tunnels.delete(client)
        })
        upstream.on("close", () => {
          client.destroy()
          tunnels.delete(upstream)
        })
      })
      proxy.listen(0, "127.0.0.1")
      await once(proxy, "listening")
      config.proxy = { httpsUrl: `http://127.0.0.1:${proxy.address().port}` }
    }
    dispatcher = createDispatcher(config)
    const url = `https://127.0.0.1:${port}/`
    await check(
      () => execute({
        url,
        method: "GET",
      }, config, dispatcher),
      observed,
      { url, config }
    )
  } finally {
    await dispatcher?.destroy()
    for (const socket of tunnels) socket.destroy()
    await Promise.all([server, proxy].filter(Boolean).map((listener) =>
      new Promise((resolve, reject) => {
        listener.close((error) => error ? reject(error) : resolve())
      })
    ))
  }
}

for (const group of [hybrid, classical]) {
  test(`Prism connects to a TLS 1.3 server offering only ${group}`, async () => {
    await withServer(group, fixture, true, async (request, observed) => {
      const result = await request()
      assert.equal(result.statusCode, 200)
      assert.equal(Buffer.from(result.body).toString(), "loopback fixture")
      assert.deepEqual(observed, { requests: 1, protocol: "TLSv1.3" })
    })
  })
}

test("hybrid TLS does not bypass certificate trust", async () => {
  await withServer(hybrid, fixture, false, async (request, observed) => {
    await assert.rejects(request, NetworkError)
    assert.equal(observed.requests, 0)
  })
})

test("hybrid TLS does not bypass hostname verification", async () => {
  await withServer(hybrid, wrongNameFixture, true, async (request, observed) => {
    await assert.rejects(request, NetworkError)
    assert.equal(observed.requests, 0)
  })
})

test("hybrid TLS and the custom CA work through a local CONNECT proxy", async () => {
  await withServer(hybrid, fixture, true, async (request, observed) => {
    const result = await request()
    assert.equal(result.statusCode, 200)
    assert.deepEqual(observed, {
      proxyConnects: 1,
      requests: 1,
      protocol: "TLSv1.3",
    })
  }, true)
})

async function getPayment(url, httpConfig, requireHybridTls, override) {
  const defaults = { http: { ...httpConfig, requireHybridTls } }
  const client = new PaymentClient({
    connectorConfig: { stripe: {} },
    options: { environment: types.Environment.SANDBOX },
  }, defaults)

  // Use the public SDK entry point and its real HTTP/TLS path. Stub only the
  // connector-specific transforms so every HTTP request stays on loopback.
  client.uniffi.callReq = () => types.FfiConnectorHttpRequest.encode({
    url, method: "GET",
  }).finish()
  client.uniffi.callRes = (_, bytes) => {
    const response = types.FfiConnectorHttpResponse.decode(bytes)
    assert.equal(response.statusCode, 200)
    assert.equal(Buffer.from(response.body).toString(), "loopback fixture")
    return types.FfiConnectorHttpResponse.encode({
      statusCode: 200,
      body: types.PaymentServiceGetResponse.encode({
        status: types.PaymentStatus.AUTHORIZED,
      }).finish(),
    }).finish()
  }
  if (override) defaults.http.requireHybridTls = false
  try {
    return await client.get({ connectorTransactionId: "local_fixture" }, override)
  } finally {
    for (const dispatcher of client.dispatcherCache.values()) {
      await dispatcher.destroy()
    }
  }
}

for (const useProxy of [false, true]) {
  const path = useProxy ? "through CONNECT" : "directly"
  test(`strict SDK mode negotiates hybrid TLS ${path}`, async () => {
    await withServer(hybrid, fixture, true, async (_, observed, { url, config }) => {
      const res = await getPayment(url, config, true)
      assert.equal(res.status, types.PaymentStatus.AUTHORIZED)
      assert.equal(observed.requests, 1)
      if (useProxy) assert.equal(observed.proxyConnects, 1)
    }, useProxy)
  })

  test(`strict SDK mode rejects a classical-only server ${path}`, async () => {
    await withServer(classical, fixture, true, async (_, observed, { url, config }) => {
      // Try to change the original options object and send a per-call flag.
      await assert.rejects(
        () => getPayment(url, config, true, { http: { requireHybridTls: false } }),
        NetworkError
      )
      assert.equal(observed.requests, 0)
      assert.equal((await getPayment(url, config, false)).status, types.PaymentStatus.AUTHORIZED)
      assert.equal(observed.requests, 1)
    }, useProxy)
  })
}

test("strict SDK mode refuses a plaintext origin without sending a request", async () => {
  let requests = 0
  const server = http.createServer((_, res) => {
    requests++
    res.end("loopback fixture")
  })
  server.listen(0, "127.0.0.1")
  await once(server, "listening")
  try {
    await assert.rejects(
      () => getPayment(`http://127.0.0.1:${server.address().port}/`, {}, true),
      /Hybrid TLS requires an HTTPS origin/
    )
    assert.equal(requests, 0)
  } finally {
    await new Promise((resolve) => server.close(resolve))
  }
})

test("strict transport refuses a dispatcher built without the strict policy", async () => {
  await withServer(classical, fixture, true, async (_, observed, { url, config }) => {
    const ordinary = createDispatcher(config)
    try {
      await assert.rejects(
        () => execute({ url, method: "GET" }, { ...config, requireHybridTls: true }, ordinary),
        /Hybrid TLS requires a strict dispatcher/
      )
      assert.equal(observed.requests, 0)
    } finally {
      await ordinary.destroy()
    }
  })
})

test("strict SDK mode rejects a TLS 1.2-only origin", async () => {
  await withServer(classical, fixture, true, async (_, observed, { url, config }) => {
    await assert.rejects(() => getPayment(url, config, true), NetworkError)
    assert.equal(observed.requests, 0)
    assert.equal((await getPayment(url, config, false)).status, types.PaymentStatus.AUTHORIZED)
    assert.equal(observed.protocol, "TLSv1.2")
  }, false, "TLSv1.2")
})

test("strict SDK mode still rejects an untrusted origin", async () => {
  await withServer(hybrid, fixture, false, async (_, observed, { url, config }) => {
    await assert.rejects(() => getPayment(url, config, true), NetworkError)
    assert.equal(observed.requests, 0)
  })
})

test("strict SDK mode still rejects a trusted certificate for the wrong host", async () => {
  await withServer(hybrid, wrongNameFixture, true, async (_, observed, { url, config }) => {
    await assert.rejects(() => getPayment(url, config, true), NetworkError)
    assert.equal(observed.requests, 0)
  }, true)
})
