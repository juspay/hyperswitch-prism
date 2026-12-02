import assert from "node:assert/strict";
import test from "node:test";
import {
  parseE2eCommand,
  playwrightArguments,
  projectsForConnector,
  ucsUrlForHsContainer,
} from "../../runtime/command.js";

const connectors = [
  { id: "adyen", merchantVariant: "merchant_01" },
  { id: "adyen", merchantVariant: "merchant_02" },
  { id: "stripe", merchantVariant: "merchant_01" },
];

test("uses the managed stack and UI by default", () => {
  assert.deepEqual(parseE2eCommand([]), {
    connectorId: "all",
    headless: false,
    hsBaseUrl: undefined,
    ucsBaseUrl: undefined,
    hsTag: undefined,
    ucsTag: undefined,
  });
  assert.deepEqual(parseE2eCommand(["adyen"]), {
    connectorId: "adyen",
    headless: false,
    hsBaseUrl: undefined,
    ucsBaseUrl: undefined,
    hsTag: undefined,
    ucsTag: undefined,
  });
});

test("accepts remote HS, local UCS, tags, and headless mode", () => {
  assert.deepEqual(
    parseE2eCommand([
      "adyen",
      "--hs",
      "https://sandbox.example",
      "--headless",
    ]),
    {
      connectorId: "adyen",
      headless: true,
      hsBaseUrl: "https://sandbox.example",
      ucsBaseUrl: undefined,
      hsTag: undefined,
      ucsTag: undefined,
    },
  );
  assert.deepEqual(
    parseE2eCommand([
      "adyen",
      "--ucs",
      "http://localhost:8000",
      "--hs-tag",
      "2026.11.30.0",
    ]),
    {
      connectorId: "adyen",
      headless: false,
      hsBaseUrl: undefined,
      ucsBaseUrl: "http://localhost:8000",
      hsTag: "2026.11.30.0",
      ucsTag: undefined,
    },
  );
});

test("rejects ambiguous and malformed command options", () => {
  assert.throws(() => parseE2eCommand(["adyen", "stripe"]), /Usage:/);
  assert.throws(
    () =>
      parseE2eCommand([
        "adyen",
        "--hs",
        "http://hs",
        "--ucs",
        "http://ucs",
      ]),
    /owns its UCS routing/,
  );
  assert.throws(
    () => parseE2eCommand(["adyen", "--hs", "http://hs", "--hs-tag", "tag"]),
    /no local stack/,
  );
  assert.throws(
    () => parseE2eCommand(["adyen", "--ucs", "http://ucs", "--ucs-tag", "tag"]),
    /either --ucs or --ucs-tag/,
  );
  assert.throws(
    () => parseE2eCommand(["adyen", "--hs", "grpc://hs"]),
    /HTTP URL/,
  );
  assert.throws(
    () => parseE2eCommand(["adyen", "--hs-tag", "bad/tag"]),
    /invalid/,
  );
});

test("selects every synthetic merchant variant for one connector", () => {
  assert.deepEqual(projectsForConnector(connectors, "adyen"), [
    "adyen/merchant_01",
    "adyen/merchant_02",
  ]);
});

test("uses every Playwright project for all and rejects unknown connectors", () => {
  assert.deepEqual(projectsForConnector(connectors, "all"), [
    "adyen/merchant_01",
    "adyen/merchant_02",
    "stripe/merchant_01",
  ]);
  assert.throws(
    () => projectsForConnector(connectors, "missing"),
    /Available connectors: adyen, stripe/,
  );
});

test("builds UI and headless Playwright arguments", () => {
  assert.deepEqual(playwrightArguments(["adyen/merchant_01"], false), [
    "playwright",
    "test",
    "--ui",
    "--project",
    "adyen/merchant_01",
  ]);
  assert.deepEqual(
    playwrightArguments(
      ["adyen/merchant_01", "authorizedotnet/merchant_01"],
      true,
    ),
    [
      "playwright",
      "test",
      "--project",
      "adyen/merchant_01",
      "authorizedotnet/merchant_01",
    ],
  );
});

test("translates a host-local UCS address only for containerized HS", () => {
  assert.equal(
    ucsUrlForHsContainer("http://localhost:8000"),
    "http://host.docker.internal:8000/",
  );
  assert.equal(
    ucsUrlForHsContainer("https://ucs.example:8443"),
    "https://ucs.example:8443/",
  );
});
