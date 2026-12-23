import { test as base } from "../../../framework/fixtures.js";
import {
  loadApplePayTestPayload,
  type ApplePayTestPayload,
} from "../../../framework/connectors/credentials.js";

export type { ApplePayTestPayload };

export const test = base.extend<{ applePayPayload: ApplePayTestPayload }>({
  applePayPayload: async ({ connector }, use) => {
    const payload = loadApplePayTestPayload(
      connector.credentialKey ?? connector.id,
      connector.credentialEntry,
    );
    if (!payload) {
      throw new Error(
        "Add apple_pay_test_payload to the connector's credentials entry in creds.json",
      );
    }
    await use(payload);
  },
});

export function applePayData(payload: ApplePayTestPayload) {
  return {
    wallet: {
      apple_pay: {
        payment_data: {
          application_primary_account_number:
            payload.application_primary_account_number,
          application_expiration_month: payload.application_expiration_month,
          application_expiration_year: payload.application_expiration_year,
          application_brand: payload.application_brand,
          payment_data: {
            online_payment_cryptogram: payload.online_payment_cryptogram,
            eci_indicator: payload.eci_indicator,
          },
        },
        payment_method: {
          display_name: payload.display_name,
          network: payload.network,
          type: payload.type,
        },
        transaction_identifier: payload.transaction_identifier,
      },
    },
  };
}
