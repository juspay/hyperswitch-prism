import assert from "node:assert/strict";
import test from "node:test";
import { selectAuditRequestFields } from "../../evidence/ucs-audit.js";

test("reads Checkout's nested and Stripe's flat descriptor fields from audit data", () => {
  assert.deepEqual(
    selectAuditRequestFields(
      { billing_descriptor: { name: "*** alloc::string::String ***", city: "*** alloc::string::String ***" } },
      {
        name: { path: ["billing_descriptor", "name"], presenceOnly: true },
        city: { path: ["billing_descriptor", "city"], presenceOnly: true },
        missing: { path: ["billing_descriptor", "suffix"], presenceOnly: true },
        inherited: { path: ["billing_descriptor", "toString"] },
      },
    ),
    { name: true, city: true, missing: false, inherited: undefined },
  );
  assert.deepEqual(
    selectAuditRequestFields(
      { statement_descriptor: "QA-BillingDesc", statement_descriptor_suffix: "SUFFIX1" },
      {
        statement_descriptor: { path: ["statement_descriptor"] },
        statement_descriptor_suffix: { path: ["statement_descriptor_suffix"] },
      },
    ),
    { statement_descriptor: "QA-BillingDesc", statement_descriptor_suffix: "SUFFIX1" },
  );
});
