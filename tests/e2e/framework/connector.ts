import { fileURLToPath } from "node:url";
import type { JsonObject } from "./json.js";

export type CardData = {
  card_number: string;
  card_exp_month: string;
  card_exp_year: string;
  card_holder_name: string;
  card_cvc: string;
};

export type ThreeDsChallenge = {
  frameSelectors: readonly string[];
  card?: Partial<CardData>;
} & (
  | {
      kind: "submit-form";
      fields: readonly { selector: string; value: string }[];
      submitSelector: string;
    }
  | { kind: "click-approval"; approvalSelector: string }
);

export type RequestOverride = {
  reason: string;
  omit?: readonly (readonly string[])[];
  patch?: JsonObject;
};

export type ExpectationOverride = {
  reason: string;
  patch: JsonObject;
};

export type ScenarioOverrides = {
  requests?: {
    createPayment?: Record<string, RequestOverride>;
    confirmPayment?: Record<string, RequestOverride>;
    capturePayment?: Record<string, RequestOverride>;
    incrementalAuthorization?: Record<string, RequestOverride>;
    cancelPayment?: Record<string, RequestOverride>;
    createRefund?: Record<string, RequestOverride>;
    reverseRefund?: Record<string, RequestOverride>;
  };
  expectations?: Record<string, ExpectationOverride>;
};

export type ConnectorAccountConfiguration = {
  paymentMethodsEnabled: readonly JsonObject[];
};

export type AuditField = {
  path: readonly string[];
  presenceOnly?: true;
};

type SandboxCardFixtures = {
  billingDescriptor?: {
    auditFields: Readonly<Record<string, AuditField>>;
  };
};

/** Base MCA configuration shared by this connector's card journeys. */
export const cardCreditConnectorAccount = {
  paymentMethodsEnabled: [
    {
      payment_method: "card",
      payment_method_types: [
        { payment_method_type: "credit", card_networks: ["Visa"] },
      ],
    },
  ],
} as const satisfies ConnectorAccountConfiguration;

export type ConnectorDefinition<TScenarioId extends string = string> = {
  id: string;
  baseConnectorAccount: ConnectorAccountConfiguration;
  credentialKey?: string;
  credentialEntry?: string;
  card?: Partial<CardData>;
  sandboxCardFixtures?: SandboxCardFixtures;
  threeDsChallenge?: ThreeDsChallenge;
  threeDsFrictionlessCard?: Partial<CardData>;
  webhookReplay?: "stripe-payment-intent";
  /** Default payment amount in minor units for this connector's sandbox (default: 6000). */
  baseAmount?: number;
  /** Default currency code for this connector's sandbox (default: "USD"). */
  currency?: string;
  /** Enable connector-agnostic MIT on the business profile. Required for
   *  connectors that do not return a connector_mandate_id (e.g. TSYS Transit). */
  connectorAgnosticMit?: boolean;
  overrides?: Partial<Record<TScenarioId, ScenarioOverrides>>;
  exclude?: Partial<Record<TScenarioId, { reason: string }>>;
};

const connectorBrand: unique symbol = Symbol("e2e.connector");

/** Constructed only from a connector definition module's own file URL. */
export type Connector<TScenarioId extends string = string> =
  ConnectorDefinition<TScenarioId> & {
    readonly merchantVariant: string;
    readonly [connectorBrand]: true;
  };

type ConnectorData<TScenarioId extends string> = Omit<
  ConnectorDefinition<TScenarioId>,
  "id"
>;

/** Derives the connector and synthetic merchant variant from connectors/<id>/merchant_XX.ts. */
export function connectorFromFile<TScenarioId extends string>(
  moduleUrl: string,
  data: ConnectorData<TScenarioId>,
): Connector<TScenarioId> {
  const file = fileURLToPath(moduleUrl).replaceAll("\\", "/");
  const marker = "/connectors/";
  const markerAt = file.lastIndexOf(marker);
  if (markerAt < 0) {
    throw new Error("Connector definition must be located under connectors");
  }

  const relativeFile = file.slice(markerAt + marker.length);
  const parts = relativeFile.split("/");
  if (parts.length !== 2 || !parts[0]) {
    throw new Error("Connector definition must be connectors/<id>/merchant_XX.ts");
  }
  const suffix = [".ts", ".js"].find((item) => relativeFile.endsWith(item));
  if (!suffix) {
    throw new Error("Connector definition must be a TypeScript or JavaScript module");
  }

  const merchantVariant = parts[1].slice(0, -suffix.length);
  if (!/^merchant_[0-9]{2}$/.test(merchantVariant)) {
    throw new Error("Merchant variant filename must be merchant_XX.ts");
  }

  return {
    id: parts[0],
    merchantVariant,
    ...data,
    [connectorBrand]: true,
  };
}

export function isConnector(value: unknown): value is Connector {
  return typeof value === "object"
    && value !== null
    && connectorBrand in value;
}
