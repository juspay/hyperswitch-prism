import { readFile } from "node:fs/promises";
import { test as base } from "../../../framework/fixtures.js";
import {
  loadGooglePayTestPayload,
  type GooglePayTestPayload,
} from "../../../framework/connectors/credentials.js";
import type { Json } from "../../../framework/json.js";

export type { GooglePayTestPayload };

export const test = base.extend<{ googlePayPayload: GooglePayTestPayload }>({
  googlePayPayload: async ({ connector }, use) => {
    // 1. Try loading from creds.json (google_pay_test_payload key)
    const fromCreds = loadGooglePayTestPayload(
      connector.credentialKey ?? connector.id,
      connector.credentialEntry,
    );
    if (fromCreds) {
      await use(fromCreds);
      return;
    }

    // 2. Fall back to the separate payload file
    const path = process.env.E2E_GOOGLE_PAY_PAYLOAD_FILE;
    if (!path) {
      throw new Error(
        "Add google_pay_test_payload to the connector's credentials entry in creds.json, " +
        "or set E2E_GOOGLE_PAY_PAYLOAD_FILE to a Google Pay sandbox payload file",
      );
    }

    let payload: unknown;
    try {
      payload = JSON.parse(await readFile(path, "utf8"));
    } catch {
      throw new Error("Could not read E2E_GOOGLE_PAY_PAYLOAD_FILE as JSON");
    }
    if (!isObject(payload)) {
      throw new Error("The Google Pay sandbox payload must be a JSON object");
    }

    await use({
      card_network: requiredString(payload, "card_network"),
      card_details: requiredString(payload, "card_details"),
      application_primary_account_number: requiredString(
        payload,
        "application_primary_account_number",
      ),
      card_exp_month: requiredString(payload, "card_exp_month"),
      card_exp_year: requiredString(payload, "card_exp_year"),
      cryptogram: requiredString(payload, "cryptogram"),
      eci_indicator: requiredString(payload, "eci_indicator"),
    });
  },
});

export function googlePayData(payload: GooglePayTestPayload) {
  const { card_network, card_details, ...tokenizationData } = payload;
  return {
    wallet: {
      google_pay: {
        type: "CARD",
        description: "Google Pay sandbox device token",
        info: { card_network, card_details },
        tokenization_data: tokenizationData,
      },
    },
  };
}

function isObject(value: unknown): value is Json {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function requiredString(payload: Json, field: keyof GooglePayTestPayload): string {
  const value = payload[field];
  if (typeof value !== "string" || !value.trim()) {
    throw new Error(`The Google Pay sandbox payload requires a nonempty ${field}`);
  }
  return value;
}
