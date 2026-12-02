import { test as base, type Page, type TestType } from "@playwright/test";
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
import type { JsonObject } from "./json.js";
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
  webhooks: WebhookReplay;
  refunds: RefundsApi;
  databaseEvidence: DatabaseEvidence;
  report: Pick<Report, "step" | "check">;
  expected: <T extends JsonObject>(checkId: string, base: T) => T;
};

type InternalFixtures = {
  _hs: HyperswitchClient;
  _merchant: TestMerchant;
  _overrides: ScenarioOverrideResolver;
  _audit: UcsAudit;
};

// Setup fixtures have no payment journey. Raw HTTP and API keys remain internal.
const fixtures = base.extend<ScenarioFixtures & InternalFixtures>({
  connector: [
    async () => {
      throw new Error("Configure the connector with test.use({ connector })");
    },
    { option: true },
  ],
  scenario: [
    async () => {
      throw new Error(
        "Configure scenario metadata with test.use({ scenario })",
      );
    },
    { option: true },
  ],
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
  _merchant: async ({ _hs, connector, scenario }, use) => {
    await use(
      await setupMerchant(
        _hs,
        connector,
        scenario.requirements.connectorAccount.paymentMethodsEnabled,
        scenario.requirements.signedPaymentWebhook ?? false,
      ),
    );
  },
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
export const test: TestType<ScenarioFixtures, {}> = fixtures;
