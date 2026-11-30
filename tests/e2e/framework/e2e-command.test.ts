import assert from "node:assert/strict";
import test from "node:test";
import {
  connectorArgument,
  playwrightUiArguments,
  projectsForConnector,
} from "./e2e-command.js";

const connectors = [
  { id: "adyen", merchantVariant: "merchant_01" },
  { id: "adyen", merchantVariant: "merchant_02" },
  { id: "stripe", merchantVariant: "merchant_01" },
];

test("accepts one connector argument", () => {
  assert.equal(connectorArgument(["adyen"]), "adyen");
  assert.throws(() => connectorArgument([]), /npm run e2e/);
  assert.throws(() => connectorArgument(["adyen", "stripe"]), /npm run e2e/);
});

test("selects every synthetic merchant variant for one connector", () => {
  assert.deepEqual(projectsForConnector(connectors, "adyen"), [
    "adyen/merchant_01",
    "adyen/merchant_02",
  ]);
});

test("uses every Playwright project for all and rejects unknown connectors", () => {
  assert.deepEqual(projectsForConnector(connectors, "all"), []);
  assert.throws(
    () => projectsForConnector(connectors, "missing"),
    /Available connectors: adyen, stripe/,
  );
});

test("opens Playwright UI with only the selected connector projects", () => {
  assert.deepEqual(playwrightUiArguments(["adyen/merchant_01"]), [
    "playwright",
    "test",
    "--ui",
    "--project",
    "adyen/merchant_01",
  ]);
  assert.deepEqual(playwrightUiArguments([]), ["playwright", "test", "--ui"]);
});
