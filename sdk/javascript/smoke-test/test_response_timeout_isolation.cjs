const assert = require("node:assert/strict");
const { once } = require("node:events");
const { createServer } = require("node:http");
const { test } = require("node:test");
const { PaymentClient, types } = require("../dist/src/index.js");

const SHORT_MS = 150;
const LONG_MS = 4000;

function createClient(origin) {
  const client = new PaymentClient(
    { connectorConfig: { stripe: {} } },
    { http: { responseTimeoutMs: LONG_MS, totalTimeoutMs: 6000 } },
  );
  // Use the actual SDK transport, replacing only the remote connector transforms.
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
  return client;
}

test("a warm pool keeps each payment lookup's response timeout independent", { timeout: 14_000 }, async (t) => {
  const seen = new Set();
  const server = createServer((req, res) => {
    const route = req.url.slice(1);
    seen.add(route);
    if (route.startsWith("prime/")) {
      res.end(route);
      return;
    }
    if (route.startsWith("body-")) {
      res.writeHead(200);
      res.write("partial:");
    }
    const timer = setTimeout(() => res.end(route), 1800);
    res.on("close", () => clearTimeout(timer));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const origin = "http://127.0.0.1:" + server.address().port;
  const cases = [
    ["short-first", SHORT_MS],
    ["long-first", LONG_MS],
  ].map(([label, warmTimeout]) => ({ label, warmTimeout, client: createClient(origin) }));

  try {
    const results = await Promise.all(cases.map(async ({ label, warmTimeout, client }) => {
      const get = (route, responseTimeoutMs) => client.get(
        { connectorTransactionId: route + "/" + label },
        responseTimeoutMs === undefined ? {} : { http: { responseTimeoutMs } },
      ).then(
        (value) => ({ reference: value.connectorTransactionId }),
        (error) => ({ error: error.errorCode, status: error.statusCode }),
      );
      assert.deepEqual(await get("prime", warmTimeout), { reference: "prime/" + label });
      const [short, long, inherited, shortBody, longBody] = await Promise.all([
        get("short", SHORT_MS),
        get("long", LONG_MS),
        get("inherited"),
        get("body-short", SHORT_MS),
        get("body-long", LONG_MS),
      ]);
      // Body-read errors are already classified separately by the SDK.
      // This case checks that the short body is cut off and the long one is not.
      return { label, short, long, inherited, shortBody, longBody, pools: client.dispatcherCache.size };
    }));

    t.diagnostic(JSON.stringify(results));
    assert.equal(seen.size, 12);
    for (const result of results) {
      assert.ok(
        ["RESPONSE_DECODING_FAILED", "RESPONSE_TIMEOUT_EXCEEDED"].includes(result.shortBody.error),
        "the short body must time out before its final chunk",
      );
    }
    assert.deepEqual(results.map(({ shortBody, ...result }) => result), cases.map(({ label }) => ({
      label,
      short: { error: "RESPONSE_TIMEOUT_EXCEEDED", status: 504 },
      long: { reference: "long/" + label },
      inherited: { reference: "inherited/" + label },
      longBody: { reference: "partial:body-long/" + label },
      pools: 1,
    })));
  } finally {
    await Promise.all(cases.flatMap(({ client }) =>
      [...client.dispatcherCache.values()].map((dispatcher) => dispatcher.destroy()),
    ));
    await new Promise((resolve) => {
      server.close(resolve);
      server.closeAllConnections();
    });
  }
});
