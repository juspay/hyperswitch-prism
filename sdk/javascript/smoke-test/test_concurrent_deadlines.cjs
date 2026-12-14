const assert = require("node:assert/strict");
const { once } = require("node:events");
const { createServer } = require("node:http");
const { test } = require("node:test");
const { isMainThread, parentPort, workerData, Worker } = require("node:worker_threads");

const timeoutMs = 800;

async function runWorker({ id, origin }) {
  const { PaymentClient, types } = require("../dist/src/index.js");
  const client = new PaymentClient({ connectorConfig: { stripe: {} } });
  // Stub connector transforms, not the HTTP client or connection pool.
  client.uniffi.callReq = (_flow, bytes) => {
    const request = types.PaymentServiceGetRequest.decode(bytes);
    return types.FfiConnectorHttpRequest.encode({
      method: "GET",
      url: origin + "/" + request.connectorTransactionId,
    }).finish();
  };
  client.uniffi.callRes = (_flow, bytes) => {
    const response = types.FfiConnectorHttpResponse.decode(bytes);
    return types.FfiConnectorHttpResponse.encode({
      body: types.PaymentServiceGetResponse.encode({
        connectorTransactionId: Buffer.from(response.body).toString(),
      }).finish(),
    }).finish();
  };
  const get = (kind, totalTimeoutMs = timeoutMs) => client.get(
    { connectorTransactionId: kind + "/" + id }, { http: { totalTimeoutMs } },
  );
  const record = (p) => p.then(
    (value) => ({ reference: value.connectorTransactionId }),
    (error) => ({ error: error.errorCode, status: error.statusCode }),
  );
  try {
    const [headers, body, broken, fast] = await Promise.all([
      record(get("headers")), record(get("body")), record(get("broken", 3000)), record(get("fast", 3000)),
    ]);
    const after = await record(get("after", 3000));
    return { headers, body, broken, fast, after };
  } finally {
    await Promise.all([...client.dispatcherCache.values()].map((pool) => pool.destroy()));
  }
}

if (!isMainThread) {
  runWorker(workerData).then((result) => parentPort.postMessage(result)).catch((err) => {
    setImmediate(() => { throw err; });
  });
} else {
  test("parallel payment lookups keep their timeout phase and outcomes isolated", { timeout: 15000 }, async (t) => {
    const received = new Set();
    const bodyWritten = new Set();
    const server = createServer((req, res) => {
      const route = req.url.slice(1);
      received.add(route);
      if (route.startsWith("headers/")) return; // Never start a response.
      if (route.startsWith("body/") || route.startsWith("broken/")) {
        res.writeHead(200, { "content-length": "25" });
        res.write("partial", () => bodyWritten.add(route));
        if (route.startsWith("broken/")) setTimeout(() => res.destroy(), 150);
        return;
      }
      res.end(route);
    });
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    const origin = "http://127.0.0.1:" + server.address().port;
    const workers = Array.from({ length: 4 }, (_, id) =>
      new Worker(__filename, { workerData: { id, origin } }));
    try {
      const results = await Promise.all(workers.map(async (worker) => (await once(worker, "message"))[0]));
      assert.equal(received.size, 20);
      const timedOut = { error: "TOTAL_TIMEOUT_EXCEEDED", status: 504 };
      for (const [id, result] of results.entries()) {
        assert(bodyWritten.has("body/" + id));
        assert.deepEqual(result.headers, timedOut);
        assert.deepEqual(result.broken, { error: "RESPONSE_DECODING_FAILED", status: 200 });
        assert.deepEqual(result.fast, { reference: "fast/" + id });
        assert.deepEqual(result.after, { reference: "after/" + id });
      }
      t.diagnostic(JSON.stringify(results));
      assert.deepEqual(results.map((result) => result.body), workers.map(() => timedOut));
    } finally {
      await Promise.all(workers.map((worker) => worker.terminate()));
      await new Promise((resolve) => {
        server.close(resolve);
        server.closeAllConnections();
      });
    }
  });
}
