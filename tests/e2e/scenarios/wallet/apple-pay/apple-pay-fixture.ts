import { readFile } from "node:fs/promises";
import { test as base } from "../../../framework/fixtures.js";
import {
  loadApplePayTestPayload,
  type ApplePayTestPayload,
} from "../../../framework/connectors/credentials.js";
import type { Json } from "../../../framework/json.js";

export type { ApplePayTestPayload };

export const test = base.extend<{ applePayPayload: ApplePayTestPayload }>({
  applePayPayload: async ({ connector }, use) => {
    // 1. Try loading from creds.json (apple_pay_test_payload key)
    const fromCreds = loadApplePayTestPayload(
      connector.credentialKey ?? connector.id,
      connector.credentialEntry,
    );
    if (fromCreds) {
      await use(fromCreds);
      return;
    }

    // 2. Fall back to the separate payload file
    const path = process.env.E2E_APPLE_PAY_PAYLOAD_FILE;
    if (!path) {
      throw new Error(
        "Add apple_pay_test_payload to the connector's credentials entry in creds.json, " +
        "or set E2E_APPLE_PAY_PAYLOAD_FILE to an Apple Pay sandbox payload file",
      );
    }

    let payload: unknown;
    try {
      payload = JSON.parse(await readFile(path, "utf8"));
    } catch {
      throw new Error("Could not read E2E_APPLE_PAY_PAYLOAD_FILE as JSON");
    }
    if (!isObject(payload)) {
      throw new Error("The Apple Pay sandbox payload must be a JSON object");
    }

    await use({
      application_primary_account_number: requiredString(
        payload,
        "application_primary_account_number",
      ),
      application_expiration_month: requiredString(
        payload,
        "application_expiration_month",
      ),
      application_expiration_year: requiredString(
        payload,
        "application_expiration_year",
      ),
      application_brand: requiredString(payload, "application_brand"),
      online_payment_cryptogram: requiredString(
        payload,
        "online_payment_cryptogram",
      ),
      eci_indicator: requiredString(payload, "eci_indicator"),
      display_name: requiredString(payload, "display_name"),
      network: requiredString(payload, "network"),
      type: requiredString(payload, "type"),
      transaction_identifier: requiredString(payload, "transaction_identifier"),
    });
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

function isObject(value: unknown): value is Json {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function requiredString(payload: Json, field: keyof ApplePayTestPayload): string {
  const value = payload[field];
  if (typeof value !== "string" || !value.trim()) {
    throw new Error(`The Apple Pay sandbox payload requires a nonempty ${field}`);
  }
  return value;
}
