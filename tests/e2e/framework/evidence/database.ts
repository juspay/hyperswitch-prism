import { test } from "@playwright/test";
import { configuration } from "../runtime/configuration.js";
import {
  readRecordedMandate,
  readRecordedNetworkTransactionReference,
  readRecordedPayment,
} from "./payments.js";
import {
  readRecordedRefund,
  readRecordedRefundReversal,
} from "./refunds.js";

export type UnavailableEvidence = {
  readonly evidenceUnavailable: true;
  readonly reason: string;
};

const connectionErrorCodes = new Set([
  "ECONNREFUSED",
  "ECONNRESET",
  "EHOSTUNREACH",
  "ENETUNREACH",
  "ENOTFOUND",
  "ETIMEDOUT",
  "28P01",
  "3D000",
]);

export async function readDatabaseEvidence<T>(
  reader: () => Promise<T>,
): Promise<T | UnavailableEvidence> {
  if (!configuration.databaseUrl) return unavailable();
  try {
    return await reader();
  } catch (error) {
    if (isConnectionError(error)) return unavailable();
    throw error;
  }
}

export class DatabaseEvidence {
  constructor(private readonly merchantId: string) {}

  async readPayment(paymentId: string) {
    return test.step(
      "Read recorded payment and active attempt from HS database",
      () =>
        readDatabaseEvidence(() =>
          readRecordedPayment(this.merchantId, paymentId),
        ),
    );
  }

  async readMandate(mandateId: string) {
    return test.step("Read recorded mandate from HS database", () =>
      readDatabaseEvidence(() =>
        readRecordedMandate(this.merchantId, mandateId),
      ),
    );
  }

  async readNetworkTransactionReference(paymentId: string) {
    return test.step(
      "Read the recorded network transaction reference from HS database",
      async () => {
        const evidence = await readDatabaseEvidence(() =>
          readRecordedNetworkTransactionReference(this.merchantId, paymentId),
        );
        if (isUnavailableEvidence(evidence)) {
          test.skip(
            true,
            "This scenario requires an HS database network-transaction reference",
          );
          throw new Error("Database-dependent scenario did not stop");
        }
        return evidence;
      },
    );
  }

  async readRefund(refundId: string, paymentId: string) {
    return test.step("Read recorded refund from HS database", () =>
      readDatabaseEvidence(() =>
        readRecordedRefund(this.merchantId, refundId, paymentId),
      ),
    );
  }

  async readRefundReversal(refundId: string, paymentId: string) {
    return test.step(
      "Read recorded refund-reversal metadata from HS database",
      () =>
        readDatabaseEvidence(() =>
          readRecordedRefundReversal(
            this.merchantId,
            refundId,
            paymentId,
          ),
        ),
    );
  }
}

export function isUnavailableEvidence(
  value: unknown,
): value is UnavailableEvidence {
  return (
    typeof value === "object" &&
    value !== null &&
    "evidenceUnavailable" in value &&
    value.evidenceUnavailable === true
  );
}

function unavailable(): UnavailableEvidence {
  return {
    evidenceUnavailable: true,
    reason: "HS database verification is unavailable for this test target",
  };
}

function isConnectionError(error: unknown): boolean {
  if (typeof error !== "object" || error === null) return false;
  const candidate = error as { code?: unknown; errors?: unknown };
  if (
    typeof candidate.code === "string" &&
    connectionErrorCodes.has(candidate.code)
  ) {
    return true;
  }
  return Array.isArray(candidate.errors) && candidate.errors.some(isConnectionError);
}
