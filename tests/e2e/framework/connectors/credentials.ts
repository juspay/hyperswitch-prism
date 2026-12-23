import { readFileSync } from "node:fs";

export type ConnectorCredentials = {
  connector_account_details: Record<string, unknown>;
  metadata?: Record<string, unknown>;
  additional_merchant_data?: Record<string, unknown>;
  connector_webhook_details?: Record<string, unknown>;
};

export function loadConnectorCredentials(
  key: string,
  entryName?: string,
): ConnectorCredentials {
  const path = process.env.CONNECTOR_AUTH_FILE_PATH;
  if (!path) {
    throw new Error(
      "Set CONNECTOR_AUTH_FILE_PATH to a connector sandbox credentials JSON file",
    );
  }

  let document: unknown;
  try {
    document = JSON.parse(readFileSync(path, "utf8"));
  } catch {
    throw new Error(
      "Cannot read connector credentials; check that the file contains valid JSON",
    );
  }

  const connector = isObject(document) ? document[key] : undefined;
  let entry: unknown = connector;
  if (isObject(connector)) {
    if (entryName !== undefined) {
      entry = connector[entryName];
    } else if (!isObject(connector.connector_account_details)) {
      const entries = Object.values(connector).filter(
        (candidate) =>
          isObject(candidate) && isObject(candidate.connector_account_details),
      );
      if (entries.length > 1) {
        throw new Error(
          `Multiple HS credential entries for ${key}; set credentialEntry in its connector definition`,
        );
      }
      entry = entries[0];
    }
  }
  if (
    !isObject(entry) ||
    !isObject(entry.connector_account_details) ||
    (entry.metadata != null && !isObject(entry.metadata)) ||
    (entry.additional_merchant_data != null &&
      !isObject(entry.additional_merchant_data)) ||
    (entry.connector_webhook_details != null &&
      !isObject(entry.connector_webhook_details))
  ) {
    throw new Error(`Missing sandbox credentials for ${key}`);
  }
  return structuredClone({
    connector_account_details: entry.connector_account_details,
    ...(isObject(entry.metadata) ? { metadata: entry.metadata } : {}),
    ...(isObject(entry.additional_merchant_data)
      ? { additional_merchant_data: entry.additional_merchant_data }
      : {}),
    ...(isObject(entry.connector_webhook_details)
      ? { connector_webhook_details: entry.connector_webhook_details }
      : {}),
  });
}

export type GooglePayTestPayload = {
  card_network: string;
  card_details: string;
  application_primary_account_number: string;
  card_exp_month: string;
  card_exp_year: string;
  cryptogram: string;
  eci_indicator: string;
};

export type ApplePayTestPayload = {
  application_primary_account_number: string;
  application_expiration_month: string;
  application_expiration_year: string;
  application_brand: string;
  online_payment_cryptogram: string;
  eci_indicator: string;
  display_name: string;
  network: string;
  type: string;
  transaction_identifier: string;
};

/**
 * Resolve the credential entry for a connector from the credentials file.
 * Returns `undefined` when the file or entry is missing.
 */
function resolveCredentialEntry(
  key: string,
  entryName?: string,
): Record<string, unknown> | undefined {
  const path = process.env.CONNECTOR_AUTH_FILE_PATH;
  if (!path) return undefined;

  let document: unknown;
  try {
    document = JSON.parse(readFileSync(path, "utf8"));
  } catch {
    return undefined;
  }

  const connector = isObject(document) ? document[key] : undefined;
  let entry: unknown = connector;
  if (isObject(connector) && entryName !== undefined) {
    entry = connector[entryName];
  } else if (isObject(connector) && !isObject(connector.connector_account_details)) {
    const entries = Object.values(connector).filter(
      (candidate) =>
        isObject(candidate) && isObject(candidate.connector_account_details),
    );
    if (entries.length > 1) {
      throw new Error(
        `Multiple HS credential entries for ${key}; set credentialEntry in its connector definition`,
      );
    }
    entry = entries[0];
  }

  return isObject(entry) ? entry : undefined;
}

/**
 * Load a wallet test payload from the connector credentials file.
 * Returns `undefined` when the key is absent or any required field is missing.
 */
function loadWalletTestPayload<T>(
  key: string,
  entryName: string | undefined,
  payloadKey: string,
  requiredFields: readonly string[],
): T | undefined {
  const entry = resolveCredentialEntry(key, entryName);
  if (!entry) return undefined;
  const payload = entry[payloadKey];
  if (!isObject(payload)) return undefined;

  for (const field of requiredFields) {
    if (typeof payload[field] !== "string" || !(payload[field] as string).trim()) {
      return undefined;
    }
  }
  return structuredClone(payload) as unknown as T;
}

/**
 * Load a Google Pay sandbox device-token payload from the connector credentials file.
 * Looks for `google_pay_test_payload` inside the connector's credential entry.
 */
export function loadGooglePayTestPayload(
  key: string,
  entryName?: string,
): GooglePayTestPayload | undefined {
  return loadWalletTestPayload<GooglePayTestPayload>(
    key,
    entryName,
    "google_pay_test_payload",
    [
      "card_network",
      "card_details",
      "application_primary_account_number",
      "card_exp_month",
      "card_exp_year",
      "cryptogram",
      "eci_indicator",
    ],
  );
}

/**
 * Load an Apple Pay sandbox device-token payload from the connector credentials file.
 * Looks for `apple_pay_test_payload` inside the connector's credential entry.
 */
export function loadApplePayTestPayload(
  key: string,
  entryName?: string,
): ApplePayTestPayload | undefined {
  return loadWalletTestPayload<ApplePayTestPayload>(
    key,
    entryName,
    "apple_pay_test_payload",
    [
      "application_primary_account_number",
      "application_expiration_month",
      "application_expiration_year",
      "application_brand",
      "online_payment_cryptogram",
      "eci_indicator",
      "display_name",
      "network",
      "type",
      "transaction_identifier",
    ],
  );
}

function isObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}
