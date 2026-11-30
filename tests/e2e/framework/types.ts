export type Json = Record<string, unknown>;

export type JsonValue =
  string | number | boolean | null | JsonValue[] | JsonObject;
export type JsonObject = { [field: string]: JsonValue };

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

export type ConnectorDefinition<TScenarioId extends string = string> = {
  id: string;
  credentialKey?: string;
  credentialEntry?: string;
  card?: Partial<CardData>;
  threeDsChallenge?: ThreeDsChallenge;
  threeDsFrictionlessCard?: Partial<CardData>;
  webhookReplay?: "stripe-payment-intent";
  overrides?: Partial<Record<TScenarioId, ScenarioOverrides>>;
  exclude?: Partial<Record<TScenarioId, { reason: string }>>;
};

export type ScenarioDefinition = {
  title: string;
  description: string;
  verifies: string;
  requirements: {
    frictionlessThreeDs?: true;
    signedPaymentWebhook?: true;
    connectorAccount: {
      paymentMethodsEnabled: readonly JsonObject[];
    };
  };
};

declare const scenarioBrand: unique symbol;

/** Constructed only by the path-to-catalog resolver. */
export type Scenario<TId extends string = string> = ScenarioDefinition & {
  id: TId;
  readonly [scenarioBrand]: true;
};
