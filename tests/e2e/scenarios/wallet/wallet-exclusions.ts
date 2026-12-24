import type { ScenarioId } from "../catalog.js";

const applePayExclusions: Partial<Record<ScenarioId, { reason: string }>> = {
  "wallet/apple-pay/pre-decrypted-automatic-capture-create-confirm": {
    reason: "Apple Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/apple-pay/pre-decrypted-automatic-capture-with-billing": {
    reason: "Apple Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/apple-pay/pre-decrypted-automatic-capture-without-billing": {
    reason: "Apple Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/apple-pay/pre-decrypted-refund-after-capture": {
    reason: "Apple Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/apple-pay/pre-decrypted-cit-setup-then-mit-recurring": {
    reason: "Apple Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/apple-pay/pre-decrypted-manual-capture-then-capture": {
    reason: "Apple Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/apple-pay/pre-decrypted-partial-capture": {
    reason: "Apple Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/apple-pay/pre-decrypted-void-before-capture": {
    reason: "Apple Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/apple-pay/pre-decrypted-partial-refund": {
    reason: "Apple Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/apple-pay/pre-decrypted-create-then-confirm": {
    reason: "Apple Pay sandbox device-token payload not validated for this connector.",
  },
};

const googlePayExclusions: Partial<Record<ScenarioId, { reason: string }>> = {
  "wallet/google-pay/pre-decrypted-automatic-capture-create-confirm": {
    reason: "Google Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/google-pay/pre-decrypted-automatic-capture-with-billing": {
    reason: "Google Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/google-pay/pre-decrypted-automatic-capture-without-billing": {
    reason: "Google Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/google-pay/pre-decrypted-refund-after-capture": {
    reason: "Google Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/google-pay/pre-decrypted-cit-setup-then-mit-recurring": {
    reason: "Google Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/google-pay/pre-decrypted-manual-capture-then-capture": {
    reason: "Google Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/google-pay/pre-decrypted-partial-capture": {
    reason: "Google Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/google-pay/pre-decrypted-void-before-capture": {
    reason: "Google Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/google-pay/pre-decrypted-partial-refund": {
    reason: "Google Pay sandbox device-token payload not validated for this connector.",
  },
  "wallet/google-pay/pre-decrypted-create-then-confirm": {
    reason: "Google Pay sandbox device-token payload not validated for this connector.",
  },
};

export const walletExclusions = { ...applePayExclusions, ...googlePayExclusions };
