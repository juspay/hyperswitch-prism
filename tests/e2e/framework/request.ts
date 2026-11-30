import cancel from "../test-data/requests/cancel.json" with { type: "json" };
import capture from "../test-data/requests/capture.json" with { type: "json" };
import cardMandatePayment from "../test-data/requests/card-mandate-payment.json" with { type: "json" };
import cardPayment from "../test-data/requests/card-payment.json" with { type: "json" };
import cardRecurringPayment from "../test-data/requests/card-recurring-payment.json" with { type: "json" };
import refund from "../test-data/requests/refund.json" with { type: "json" };
import walletPayment from "../test-data/requests/wallet-payment.json" with { type: "json" };
import type { JsonObject } from "./types.js";

const templates = {
  "cancel.json": cancel,
  "capture.json": capture,
  "card-mandate-payment.json": cardMandatePayment,
  "card-payment.json": cardPayment,
  "card-recurring-payment.json": cardRecurringPayment,
  "refund.json": refund,
  "wallet-payment.json": walletPayment,
} as const;

export type RequestTemplate = keyof typeof templates;

/** Return an isolated request by recursively applying explicit scenario values. */
export function request(
  template: RequestTemplate,
  values: JsonObject = {},
): JsonObject {
  const resolved = merge(templates[template], values);
  rejectPlaceholders(resolved, template);
  return resolved;
}

function merge(base: JsonObject, patch: JsonObject): JsonObject {
  const result = structuredClone(base);
  for (const [field, value] of Object.entries(patch)) {
    const existing = result[field];
    result[field] =
      isObject(existing) && isObject(value)
        ? merge(existing, value)
        : structuredClone(value);
  }
  return result;
}

function rejectPlaceholders(value: unknown, label: string): void {
  if (typeof value === "string" && /{{[^{}]+}}/.test(value)) {
    throw new Error(`${label} contains an unresolved placeholder`);
  }
  if (Array.isArray(value)) {
    value.forEach((item) => rejectPlaceholders(item, label));
  } else if (isObject(value)) {
    Object.values(value).forEach((item) => rejectPlaceholders(item, label));
  }
}

function isObject(value: unknown): value is JsonObject {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}
