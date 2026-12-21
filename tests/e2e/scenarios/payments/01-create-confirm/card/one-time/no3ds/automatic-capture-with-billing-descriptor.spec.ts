import { expect } from "@playwright/test";
import { test } from "../../../../../../framework/fixtures.js";
import { request } from "../../../../../../framework/request.js";
import { createAddress, createCard, testReturnUrl } from "../../../../../../test-data/index.js";
import { scenarioFromFile } from "../../../../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Capture a card payment with a billing descriptor",
  description: "Create an intent with a billing descriptor and supply the card when confirming it.",
  verifies: "Verify automatic capture, the retrieved descriptor, and the processor request fields when UCS evidence is available.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [
        { payment_method: "card", payment_method_types: [{ payment_method_type: "credit" }] },
      ],
    },
  },
});

test.use({ scenario });

test("Capture a card payment with a billing descriptor", async ({
  connector, customer, merchant, payments, databaseEvidence, report, expected,
}) => {
  const auditFields = connector.sandboxCardFixtures?.billingDescriptor?.auditFields;
  if (!auditFields) throw new Error("Configure the connector's descriptor field mapping");
  const billingDescriptor = {
    statement_descriptor: "QA-BillingDesc",
    statement_descriptor_suffix: "SUFFIX1",
  };
  const descriptorFields = expected("billing-descriptor-fields", {
    fields: Object.entries(billingDescriptor),
  }).fields;
  const expectedDescriptor = Object.fromEntries(descriptorFields);
  const created = await report.step("Create the payment with a billing descriptor", () =>
    payments.createPayment("descriptor-payment", request("payments/card-payment.json", {
      profile_id: merchant.profileId,
      customer_id: customer.id,
      amount: 6540,
      confirm: false,
      authentication_type: "no_three_ds",
      capture_method: "automatic",
      payment_method: null,
      payment_method_type: null,
      statement_descriptor_name: null,
      statement_descriptor_suffix: null,
      billing_descriptor: billingDescriptor,
    })),
  );
  expect(created.status).toBe("requires_payment_method");
  await report.step("Confirm the card payment", async () => {
    const response = await payments.confirmPayment("descriptor-confirm", created.payment_id, {
      payment_method: "card",
      payment_method_type: "credit",
      payment_method_data: { card: createCard(connector.card) },
      billing: { address: createAddress(), email: customer.email },
      return_url: testReturnUrl,
    });
    expect(response).toMatchObject({
      status: "succeeded", amount_received: 6540, customer_id: customer.id,
    });
  });
  await report.checkUcs(
    "Descriptor sent to the connector by UCS",
    {
      method: "POST",
      path: `/payments/${created.payment_id}/confirm`,
      flow: "Authorize",
      requestFields: auditFields,
    },
    {
      found: true,
      requestFields: Object.fromEntries(Object.entries(auditFields).map(([field, mapping]) => [
        field, mapping.presenceOnly ? true : expectedDescriptor[field],
      ])),
    },
    ({ actual, expected }) => expect(actual).toEqual(expected),
  );
  await report.step("Retrieve the captured payment and descriptor", async () => {
    const response = await payments.retrievePayment(created.payment_id, { force_sync: false });
    await report.check("Retrieved descriptor and captured amount", {
      actual: {
        status: response.status, amount_received: response.amount_received,
        billing_descriptor: response.billing_descriptor,
      },
      expected: {
        status: "succeeded", amount_received: 6540, billing_descriptor: expectedDescriptor,
      },
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
  });
  await report.check("Recorded payment outcome", {
    actual: await databaseEvidence.readPayment(created.payment_id),
    expected: {
      gateway: "unified_connector_service", attemptStatus: "charged",
    },
  }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
});
