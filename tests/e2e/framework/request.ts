import applePayMandatePayment from "../test-data/requests/payments/apple-pay-mandate-payment.json" with { type: "json" };
import applePayPayment from "../test-data/requests/payments/apple-pay-payment.json" with { type: "json" };
import applePayRecurringPayment from "../test-data/requests/payments/apple-pay-recurring-payment.json" with { type: "json" };
import cancel from "../test-data/requests/payments/cancel.json" with { type: "json" };
import capture from "../test-data/requests/payments/capture.json" with { type: "json" };
import cardMandatePayment from "../test-data/requests/payments/card-mandate-payment.json" with { type: "json" };
import cardPayment from "../test-data/requests/payments/card-payment.json" with { type: "json" };
import cardRecurringPayment from "../test-data/requests/payments/card-recurring-payment.json" with { type: "json" };
import googlePayMandatePayment from "../test-data/requests/payments/google-pay-mandate-payment.json" with { type: "json" };
import googlePayPayment from "../test-data/requests/payments/google-pay-payment.json" with { type: "json" };
import googlePayRecurringPayment from "../test-data/requests/payments/google-pay-recurring-payment.json" with { type: "json" };
import refund from "../test-data/requests/refunds/create.json" with { type: "json" };
import type { JsonObject } from "./json.js";

const templates = {
  "payments/apple-pay-mandate-payment.json": applePayMandatePayment,
  "payments/apple-pay-payment.json": applePayPayment,
  "payments/apple-pay-recurring-payment.json": applePayRecurringPayment,
  "payments/cancel.json": cancel,
  "payments/capture.json": capture,
  "payments/card-mandate-payment.json": cardMandatePayment,
  "payments/card-payment.json": cardPayment,
  "payments/card-recurring-payment.json": cardRecurringPayment,
  "payments/google-pay-mandate-payment.json": googlePayMandatePayment,
  "payments/google-pay-payment.json": googlePayPayment,
  "payments/google-pay-recurring-payment.json": googlePayRecurringPayment,
  "refunds/create.json": refund,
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
