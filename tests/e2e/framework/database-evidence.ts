import { configuration } from "./configuration.js";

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

export async function optionalDatabaseEvidence<T>(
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
