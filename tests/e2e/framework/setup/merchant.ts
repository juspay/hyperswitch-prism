import { randomBytes } from "node:crypto";
import { expect, test } from "@playwright/test";
import { createReference } from "../../test-data/index.js";
import { HyperswitchClient, stringField } from "../api/client.js";
import type { ConnectorDefinition } from "../connector.js";
import { loadConnectorCredentials } from "../connectors/credentials.js";
import { configuration } from "../runtime/configuration.js";

export type TestMerchant = {
  merchantId: string;
  profileId: string;
  apiKey: string;
  publishableKey: string;
  merchantConnectorId: string;
  webhookSigningSecret?: string;
};

export async function setupMerchant(
  hs: HyperswitchClient,
  connector: ConnectorDefinition,
): Promise<TestMerchant> {
  return test.step("Set up connector merchant variant", async () => {
    const credentials =
      await test.step("Load sandbox connector configuration", () =>
        loadConnectorCredentials(
          connector.credentialKey ?? connector.id,
          connector.credentialEntry,
        ));
    const webhookSigningSecret = connector.webhookReplay
      ? await test.step("Prepare disposable webhook signing configuration", () => {
          const configured =
            credentials.connector_webhook_details?.merchant_secret;
          if (typeof configured === "string" && configured.trim())
            return configured;
          const host = new URL(configuration.hyperswitchBaseUrl).hostname;
          if (
            process.env.E2E_EXTERNAL_HS ||
            !["127.0.0.1", "localhost", "[::1]"].includes(host)
          ) {
            return undefined;
          }
          // This key belongs only to the fresh local HS connector account.
          // No corresponding endpoint is configured at the payment processor.
          return `whsec_${randomBytes(32).toString("hex")}`;
        })
      : undefined;
    await test.step("Check HS UCS configuration", () => enableUcs(hs));
    const merchantId = createReference("e2e");
    const { account, publishableKey } =
      await test.step("Create merchant", async () => {
        const response = await hs.call(
          "POST",
          "/accounts",
          { adminApiKey: configuration.adminApiKey },
          {
            merchant_id: merchantId,
            merchant_name: "UCS end-to-end test",
            primary_business_details: [{ country: "US", business: "default" }],
          },
        );
        expect(
          response.merchant_id === merchantId,
          "Created expected merchant",
        ).toBe(true);
        return {
          account: response,
          publishableKey: stringField(response, "publishable_key"),
        };
      });
    const apiKey =
      await test.step("Issue a temporary merchant API key", async () => {
        const response = await hs.call(
          "POST",
          `/api_keys/${merchantId}`,
          { adminApiKey: configuration.adminApiKey },
          {
            name: "UCS E2E",
            description: "Disposable sandbox test key",
            expiration: new Date(Date.now() + 60 * 60 * 1000).toISOString(),
          },
        );
        expect(
          response.merchant_id === merchantId,
          "API key belongs to the test merchant",
        ).toBe(true);
        return stringField(response, "api_key");
      });
    const profileId =
      await test.step("Resolve or create business profile", async () => {
        if (
          typeof account.default_profile === "string" &&
          account.default_profile
        ) {
          return account.default_profile;
        }
        const profile = await hs.call(
          "POST",
          `/account/${merchantId}/business_profile`,
          apiKey,
          { profile_name: "ucs-e2e" },
        );
        return stringField(profile, "profile_id");
      });

    if (connector.connectorAgnosticMit) {
      await test.step("Enable connector-agnostic MIT on the business profile", async () => {
        await hs.call(
          "POST",
          `/account/${merchantId}/business_profile/${profileId}`,
          apiKey,
          { is_connector_agnostic_mit_enabled: true },
        );
      });
    }

    const merchantConnectorId =
      await test.step("Create and verify sandbox connector account", async () => {
        const paymentMethodsEnabled =
          connector.baseConnectorAccount.paymentMethodsEnabled;
        const merchantConnector = await hs.call(
          "POST",
          `/account/${merchantId}/connectors`,
          apiKey,
          {
            connector_name: connector.id,
            connector_label: `${connector.id}_e2e`,
            connector_type: "payment_processor",
            ...credentials,
            ...(webhookSigningSecret
              ? {
                  connector_webhook_details: {
                    ...credentials.connector_webhook_details,
                    merchant_secret: webhookSigningSecret,
                  },
                }
              : {}),
            payment_methods_enabled: paymentMethodsEnabled,
            profile_id: profileId,
            test_mode: true,
            disabled: false,
          },
        );
        expect(merchantConnector.connector_name, "Configured connector").toBe(
          connector.id,
        );
        expect(
          merchantConnector.profile_id === profileId,
          "Connector account uses the test profile",
        ).toBe(true);
        expect(
          merchantConnector.test_mode,
          "Connector account uses sandbox mode",
        ).toBe(true);
        expect(
          merchantConnector.payment_methods_enabled,
          "Required payment methods are enabled",
        ).toMatchObject([...paymentMethodsEnabled]);
        return stringField(merchantConnector, "merchant_connector_id");
      });

    await test.step("Create and activate single-connector route", async () => {
      const routing = await hs.call("POST", "/routing", apiKey, {
        name: "ucs-e2e",
        description: "Route to the connector under test",
        profile_id: profileId,
        algorithm: {
          type: "single",
          data: {
            connector: connector.id,
            merchant_connector_id: merchantConnectorId,
          },
        },
      });
      await hs.call(
        "POST",
        `/routing/${stringField(routing, "id")}/activate`,
        apiKey,
        { profile_id: profileId },
      );
    });

    return {
      merchantId,
      profileId,
      apiKey,
      publishableKey,
      merchantConnectorId,
      webhookSigningSecret,
    };
  });
}

async function enableUcs(hs: HyperswitchClient): Promise<void> {
  const response = await hs.fetch(
    "GET",
    "/configs/ucs_enabled",
    { adminApiKey: configuration.adminApiKey },
  );
  if (response.ok()) {
    const config = await response.json();
    if (config.value !== "true") {
      throw new Error("The selected Hyperswitch target has UCS disabled");
    }
    return;
  }
  if (response.status() !== 404) {
    throw new Error(
      `Cannot read Hyperswitch UCS configuration: HTTP ${response.status()}`,
    );
  }
  if (process.env.E2E_EXTERNAL_HS) {
    throw new Error(
      "The selected Hyperswitch target must already have UCS enabled",
    );
  }
  await hs.call("POST", "/configs/", { adminApiKey: configuration.adminApiKey }, {
    key: "ucs_enabled",
    value: "true",
  });
}
