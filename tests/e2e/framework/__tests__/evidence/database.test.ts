import assert from "node:assert/strict";
import test from "node:test";
import { isUnavailableEvidence } from "../../evidence/database.js";

test("recognizes only explicit unavailable-evidence values", () => {
  assert.equal(
    isUnavailableEvidence({
      evidenceUnavailable: true,
      reason: "Synthetic unavailable evidence",
    }),
    true,
  );
  assert.equal(isUnavailableEvidence({ evidenceUnavailable: false }), false);
  assert.equal(isUnavailableEvidence(null), false);
});
