import { test as base, type Page, type TestType } from "@playwright/test";
import { createCustomer } from "../test-data/index.js";
import { HyperswitchClient } from "./api/client.js";
import { CustomersApi } from "./api/customers.js";
import { PaymentMethodsApi } from "./api/payment-methods.js";
import { PaymentsApi } from "./api/payments.js";
import { RefundsApi } from "./api/refunds.js";
import { IncomingWebhooksApi } from "./api/webhooks.js";
import type { ConnectorDefinition } from "./connector.js";
import { ScenarioOverrideResolver } from "./connectors/overrides.js";
import { DatabaseEvidence } from "./evidence/database.js";
import { Report } from "./reporting/report.js";
import { UcsAudit } from "./evidence/ucs-audit.js";
import type { JsonObject, JsonValue } from "./json.js";
import { configuration } from "./runtime/configuration.js";
import type { Scenario } from "./scenario.js";
import { setupMerchant, type TestMerchant } from "./setup/merchant.js";
import { WebhookReplay } from "./webhooks/replay.js";

export type ScenarioFixtures = {
  page: Page;
  connector: ConnectorDefinition;
  scenario: Scenario;
  merchant: Pick<
    TestMerchant,
    "merchantId" | "profileId" | "merchantConnectorId"
  >;
  payments: PaymentsApi;
  paymentMethods: PaymentMethodsApi;
  customers: CustomersApi;
  customer: CardCustomer;
  webhooks: WebhookReplay;
  refunds: RefundsApi;
  databaseEvidence: DatabaseEvidence;
  report: Pick<Report, "step" | "check">;
  expected: <T extends JsonObject>(checkId: string, base: T) => T;
};

export type ScenarioWorkerFixtures = {
  connector: ConnectorDefinition;
};

type InternalFixtures = {
  _hs: HyperswitchClient;
  _merchant: TestMerchant;
  _overrides: ScenarioOverrideResolver;
  _audit: UcsAudit;
};

type ConnectorEnvironment = {
  merchant: (hs: HyperswitchClient) => Promise<TestMerchant>;
  customer: (customers: CustomersApi) => Promise<CardCustomer>;
};

type CardCustomer = Readonly<ReturnType<typeof createCustomer>>;

type InternalWorkerFixtures = {
  _connectorEnvironment: ConnectorEnvironment;
};

type ScenarioTestFixtures = Omit<ScenarioFixtures, "connector">;

// Setup fixtures have no payment journey. Raw HTTP and API keys remain internal.
const fixtures = base.extend<
  ScenarioTestFixtures & InternalFixtures,
  ScenarioWorkerFixtures & InternalWorkerFixtures
>({
  connector: [
    async () => {
      throw new Error("Configure the connector with test.use({ connector })");
    },
    { option: true, scope: "worker" },
  ],
  scenario: [
    async () => {
      throw new Error(
        "Configure scenario metadata with test.use({ scenario })",
      );
    },
    { option: true },
  ],
  page: async ({ page }, use) => {
    const hs = new URL(configuration.hyperswitchBaseUrl);
    const loopbackHosts = ["localhost", "127.0.0.1"];
    if (hs.protocol === "http:" && loopbackHosts.includes(hs.hostname) && hs.port !== "8080") {
      // The local HS image can advertise port 8080 even when Compose publishes another port.
      await page.route(
        (url) => url.protocol === "http:" && loopbackHosts.includes(url.hostname) &&
          url.port === "8080" && url.pathname.startsWith("/payments/"),
        (route) => {
          const url = new URL(route.request().url());
          url.host = hs.host;
          return route.continue({ url: url.href });
        },
      );
    }
    await use(page);
  },
  _overrides: [
    async ({ connector, scenario }, use, info) => {
      const exclusion = connector.exclude?.[scenario.id];
      if (exclusion && !exclusion.reason.trim()) {
        throw new Error("Scenario exclusions require a reason");
      }
      base.skip(!!exclusion, exclusion?.reason);
      base.skip(
        !!scenario.requirements.frictionlessThreeDs &&
          !connector.threeDsFrictionlessCard,
        "This sandbox has no validated frictionless 3DS test card and authentication evidence",
      );
      base.skip(
        !!scenario.requirements.signedPaymentWebhook &&
          !connector.webhookReplay,
        "This connector has no certified signing and event profile for payment webhook replay",
      );
      info.annotations.push({
        type: "Target mode",
        description: process.env.E2E_TARGET_MODE ?? "Target mode not reported",
      });
      info.annotations.push({
        type: "HS revision",
        description: process.env.E2E_HS_REVISION ?? "HS revision not reported",
      });
      info.annotations.push({
        type: "UCS revision",
        description:
          process.env.E2E_UCS_REVISION ?? "UCS revision not reported",
      });
      info.annotations.push({
        type: "What this test does",
        description: scenario.description,
      });
      info.annotations.push({
        type: "Pass criteria",
        description: scenario.verifies,
      });
      const overrides = connector.overrides?.[scenario.id] ?? {};
      if (
        Object.keys(overrides.requests ?? {}).length ||
        Object.keys(overrides.expectations ?? {}).length
      ) {
        info.annotations.push({
          type: "Connector-specific behavior",
          description: [
            ...Object.keys(overrides.requests ?? {}).map(
              (name) => `request:${name}`,
            ),
            ...Object.keys(overrides.expectations ?? {}).map(
              (name) => `expectation:${name}`,
            ),
          ].join(", "),
        });
      }
      const resolver = new ScenarioOverrideResolver(overrides);
      await use(resolver);
      resolver.assertAllConsumed();
    },
    { auto: true },
  ],
  _audit: async ({}, use, info) => {
    const audit = new UcsAudit(info);
    try {
      await use(audit);
    } finally {
      await audit.attachPending();
    }
  },
  _hs: async ({ _audit }, use) => {
    const hs = await HyperswitchClient.create((call) => _audit.record(call));
    try {
      await use(hs);
    } finally {
      await hs.dispose();
    }
  },
  _connectorEnvironment: [
    async ({ connector }, use) => {
      let merchant: Promise<TestMerchant> | undefined;
      let customer: Promise<CardCustomer> | undefined;
      await use({
        merchant: (hs) => {
          merchant ??= setupMerchant(hs, connector);
          return merchant;
        },
        customer: (customers) => {
          customer ??= createCardCustomer(customers);
          return customer;
        },
      });
    },
    { scope: "worker" },
  ],
  _merchant: [
    async (
      { _hs, _connectorEnvironment, _overrides, connector, scenario },
      use,
    ) => {
      // The dependency ensures exclusions are resolved before provisioning.
      void _overrides;
      const merchant = await base.step(
        "Prepare connector merchant variant",
        () => _connectorEnvironment.merchant(_hs),
      );
      assertConnectorAccountSupportsScenario(connector, scenario);
      base.skip(
        !!scenario.requirements.signedPaymentWebhook &&
          !merchant.webhookSigningSecret,
        "Signed webhook replay on this HS target requires a sandbox webhook signing key",
      );
      await use(merchant);
    },
    { auto: true },
  ],
  merchant: async ({ _merchant }, use) => {
    await use({
      merchantId: _merchant.merchantId,
      profileId: _merchant.profileId,
      merchantConnectorId: _merchant.merchantConnectorId,
    });
  },
  report: async ({ _audit }, use, info) => {
    await use(new Report(_audit, info));
  },
  payments: async ({ _hs, _merchant, _overrides }, use) => {
    await use(new PaymentsApi(_hs, _merchant, _overrides));
  },
  paymentMethods: async ({ _hs, _merchant }, use) => {
    await use(new PaymentMethodsApi(_hs, _merchant));
  },
  customers: async ({ _hs, _merchant }, use) => {
    await use(new CustomersApi(_hs, _merchant));
  },
  customer: async ({ _connectorEnvironment, customers }, use) => {
    await use(await base.step("Prepare shared card customer", () =>
      _connectorEnvironment.customer(customers),
    ));
  },
  webhooks: async ({ _hs, _merchant, connector }, use) => {
    await use(
      new WebhookReplay(
        new IncomingWebhooksApi(_hs, _merchant),
        _merchant.webhookSigningSecret,
        connector.webhookReplay,
      ),
    );
  },
  refunds: async ({ _hs, _merchant, _overrides }, use) => {
    await use(new RefundsApi(_hs, _merchant, _overrides));
  },
  databaseEvidence: async ({ _merchant }, use) => {
    await use(new DatabaseEvidence(_merchant.merchantId));
  },
  expected: async ({ _overrides }, use) => {
    await use((checkId, base) => _overrides.expected(checkId, base));
  },
});

// Publish only the supported scenario API. This assignment is checked by TypeScript.
export const test: TestType<ScenarioFixtures, ScenarioWorkerFixtures> = fixtures;

async function createCardCustomer(customers: CustomersApi): Promise<CardCustomer> {
  const { id, ...contact } = createCustomer();
  const customer = await customers.createCustomer({ customer_id: id, ...contact });
  return { id: customer.customer_id, ...contact };
}

function assertConnectorAccountSupportsScenario(
  connector: ConnectorDefinition,
  scenario: Scenario,
): void {
  const configured = connector.baseConnectorAccount.paymentMethodsEnabled;
  const missing = scenario.requirements.connectorAccount.paymentMethodsEnabled.filter(
    (required) =>
      !configured.some((available) => isJsonSubset(required, available)),
  );
  if (missing.length) {
    throw new Error(
      `Connector ${connector.id} base account does not enable every payment method required by ${scenario.id}`,
    );
  }
}

function isJsonSubset(required: JsonValue, configured: JsonValue): boolean {
  if (Array.isArray(required)) {
    return (
      Array.isArray(configured) &&
      required.every((requiredItem) =>
        configured.some((configuredItem) =>
          isJsonSubset(requiredItem, configuredItem),
        ),
      )
    );
  }
  if (required !== null && typeof required === "object") {
    if (
      configured === null ||
      typeof configured !== "object" ||
      Array.isArray(configured)
    ) {
      return false;
    }
    return Object.entries(required).every(([field, value]) =>
      field in configured
        ? isJsonSubset(value, configured[field])
        : false,
    );
  }
  return required === configured;
}
