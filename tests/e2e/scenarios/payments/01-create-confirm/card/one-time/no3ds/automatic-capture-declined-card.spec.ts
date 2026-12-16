import { expect } from "@playwright/test";
import { test } from "../../../../../../framework/fixtures.js";
import { request } from "../../../../../../framework/request.js";
import { createAddress, createCard } from "../../../../../../test-data/index.js";
import { scenarioFromFile } from "../../../../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Decline a Non-3DS card without capturing funds",
  description: "Trigger a sandbox refusal at confirmation and check the payment stays uncaptured.",
  verifies: "Verify the configured decline, customer ownership, and UCS authorization evidence when available.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [
        { payment_method: "card", payment_method_types: [{ payment_method_type: "credit" }] },
      ],
    },
  },
});

test.use({ scenario });

test(scenario.title, async ({
  connector, customer, merchant, payments, databaseEvidence, report, expected,
}) => {
  const response = await report.step("Confirm the payment and verify the refusal", async () => {
    const declined = await payments.createPayment("declined-payment", request("payments/card-payment.json", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      confirm: true,
      authentication_type: "no_three_ds",
      capture_method: "automatic",
      payment_method_data: { card: createCard(connector.card) },
      billing: { address: createAddress(), email: customer.email },
    }));
    await report.check("Decline outcome", {
      actual: {
        status: declined.status,
        amount_received: declined.amount_received, customer_id: declined.customer_id,
      },
      expected: {
        status: "failed",
        amount_received: null, customer_id: customer.id,
      },
    }, ({ actual, expected }) => expect(actual).toEqual(expected));
    const decline = expected<{ error_code: string | null }>("decline-error-code", { error_code: null });
    await report.check("Processor refusal code", {
      actual: declined.error_code,
      expected: decline.error_code,
    }, ({ actual, expected }) => {
      if (expected === null) {
        expect(actual).toMatch(/\S/);
      } else {
        expect(actual).toBe(expected);
      }
    });
    return declined;
  });
  await report.checkUcs(
    "UCS sent the authorization to the connector",
    { method: "POST", path: "/payments", flow: "Authorize" },
    { found: true },
    ({ actual, expected }) => expect(actual).toEqual(expected),
  );
  await report.check("Recorded payment outcome", {
    actual: await databaseEvidence.readPayment(response.payment_id),
    expected: {
      gateway: "unified_connector_service", customerRecordExists: true,
    },
  }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
});
