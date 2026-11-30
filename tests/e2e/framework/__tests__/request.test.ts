import assert from "node:assert/strict";
import test from "node:test";
import { request } from "../request.js";

test("returns an isolated template with explicit recursive values", () => {
  const first = request("card-payment.json", {
    capture_method: "manual",
    confirm: true,
    billing: { address: { line1: "1 Test Street" } },
  });
  const second = request("card-payment.json", {
    capture_method: "automatic",
    confirm: true,
  });

  assert.deepEqual(first.billing, {
    address: { line1: "1 Test Street" },
  });
  assert.equal(first.capture_method, "manual");
  assert.equal(second.capture_method, "automatic");
  assert.equal(second.billing, undefined);
});

test("replaces arrays and rejects Cypress-style placeholders", () => {
  const resolved = request("card-payment.json", {
    order_details: [{ product_id: "synthetic-product" }],
  });
  assert.deepEqual(resolved.order_details, [
    { product_id: "synthetic-product" },
  ]);

  assert.throws(
    () => request("card-payment.json", { customer_id: "{{customer_id}}" }),
    /unresolved placeholder/,
  );
});
