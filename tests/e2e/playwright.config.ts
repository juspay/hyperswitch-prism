import { fileURLToPath } from "node:url";
import { defineConfig } from "@playwright/test";
import { loadConnectors } from "./framework/connector-registry.js";
import { scenarioSpecPath } from "./framework/scenario.js";
import type { ScenarioFixtures } from "./framework/fixtures.js";
import type { ConnectorDefinition } from "./framework/types.js";

const connectors = await loadConnectors();

// Stripe-only specs sit beside the shared operation they cover.
const stripeOnlySpecs = "**/scenarios/{payments,refunds}/**/stripe-*.spec.ts";

// The requested Stripe extension replaces these journeys only for Stripe.
const stripeReplacedSpecs = [
  "payments/capture/partial-capture-authorized-payment",
  "payments/create-confirm/card/one-time/no3ds/automatic-capture-create-confirm",
  "payments/create-confirm/card/one-time/no3ds/automatic-capture-create-then-confirm",
  "payments/create-confirm/card/one-time/no3ds/manual-capture-create-confirm",
  "payments/create-confirm/card/one-time/no3ds/manual-capture-create-then-confirm",
  "payments/create-confirm/card/one-time/three-ds/automatic-capture-create-confirm",
].map((id) => fileURLToPath(new URL(scenarioSpecPath(id), import.meta.url)));


export default defineConfig<ScenarioFixtures, { connector: ConnectorDefinition }>({
  testDir: "./scenarios",
  testMatch: "**/*.spec.ts",
  testIgnore: "**/.runtime/**",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 180_000,
  expect: { timeout: 90_000 },
  reporter: [
    ["list"],
    ["html", { open: "never" }],
    ["junit", { outputFile: "test-results/results.xml" }],
  ],
  projects: connectors.map((connector) => ({
    name: `${connector.id}/${connector.merchantVariant}`,
    use: { connector },
    testIgnore: connector.id === "stripe"
      ? ["**/.runtime/**", ...stripeReplacedSpecs]
      : ["**/.runtime/**", stripeOnlySpecs],
  })),
  // API traces may contain credentials or payment-method data.
  use: { trace: "off", screenshot: "off", video: "off" },
});
