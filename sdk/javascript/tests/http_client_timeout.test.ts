import { strict as assert } from "node:assert";
import { once } from "node:events";
import { createServer, RequestListener } from "node:http";
import { AddressInfo } from "node:net";
import { test } from "node:test";
import { createDispatcher, execute, NetworkError, NetworkErrorCode } from "../src/http_client";

async function withServer(
  handler: RequestListener,
  run: (url: string) => Promise<void>
): Promise<void> {
  const server = createServer(handler);
  server.listen(0, "127.0.0.1");
  await once(server, "listening");

  try {
    const { port } = server.address() as AddressInfo;
    await run(`http://127.0.0.1:${port}`);
  } finally {
    const closed = once(server, "close");
    server.close();
    server.closeAllConnections();
    await closed;
  }
}

function assertNetworkError(code: number, statusCode: number) {
  return (error: unknown): boolean => {
    assert.ok(error instanceof NetworkError);
    assert.equal(error.code, code);
    assert.equal(error.statusCode, statusCode);
    return true;
  };
}

const stallBody: RequestListener = (_req, res) => {
  res.writeHead(200, { "content-type": "text/plain" });
  res.write("partial");
  // Leave the body open until the client aborts.
};

test("total timeout while waiting for response headers", async () => {
  await withServer((_req, _res) => {}, async (url) => {
    await assert.rejects(
      execute({ url, method: "GET" }, { totalTimeoutMs: 500 }),
      assertNetworkError(NetworkErrorCode.TOTAL_TIMEOUT_EXCEEDED, 504)
    );
  });
});

test("total timeout after headers have arrived, while reading the body", async () => {
  await withServer(stallBody, async (url) => {
    await assert.rejects(
      execute({ url, method: "GET" }, { totalTimeoutMs: 1000 }),
      assertNetworkError(NetworkErrorCode.TOTAL_TIMEOUT_EXCEEDED, 504)
    );
  });
});

test("dispatcher response timeout while waiting for headers", async () => {
  await withServer((_req, _res) => {}, async (url) => {
    const options = { totalTimeoutMs: 10000, responseTimeoutMs: 500 };
    const dispatcher = createDispatcher(options);
    try {
      await assert.rejects(
        execute({ url, method: "GET" }, options, dispatcher),
        assertNetworkError(NetworkErrorCode.RESPONSE_TIMEOUT_EXCEEDED, 504)
      );
    } finally {
      await dispatcher.destroy();
    }
  });
});

test("dispatcher response timeout while reading the body", async () => {
  await withServer(stallBody, async (url) => {
    const options = { totalTimeoutMs: 10000, responseTimeoutMs: 500 };
    const dispatcher = createDispatcher(options);
    try {
      await assert.rejects(
        execute({ url, method: "GET" }, options, dispatcher),
        assertNetworkError(NetworkErrorCode.RESPONSE_TIMEOUT_EXCEEDED, 504)
      );
    } finally {
      await dispatcher.destroy();
    }
  });
});

test("a malformed encoded response remains a decoding failure", async () => {
  await withServer((_req, res) => {
    res.writeHead(200, { "content-encoding": "gzip" });
    res.end("this is not gzip");
  }, async (url) => {
    await assert.rejects(
      execute({ url, method: "GET" }),
      assertNetworkError(NetworkErrorCode.RESPONSE_DECODING_FAILED, 200)
    );
  });
});

test("a complete binary response preserves its status, headers and body", async () => {
  const body = Uint8Array.of(0, 127, 128, 255);
  await withServer((_req, res) => {
    res.writeHead(201, { "content-type": "application/octet-stream" });
    res.end(body);
  }, async (url) => {
    const response = await execute({ url, method: "GET" });
    assert.equal(response.statusCode, 201);
    assert.equal(response.headers["content-type"], "application/octet-stream");
    assert.deepEqual(response.body, body);
    assert.ok(response.latencyMs >= 0);
  });
});
