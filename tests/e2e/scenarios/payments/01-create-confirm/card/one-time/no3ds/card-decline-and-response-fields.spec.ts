import { expect } from "@playwright/test";
import { ucsAuditAvailable } from "../../../../../../framework/evidence/ucs-audit.js";
import { test } from "../../../../../../framework/fixtures.js";
import { createAddress, createCard, testReturnUrl } from "../../../../../../test-data/index.js";
import { scenarioFromFile } from "../../../../../catalog.js";

const scenario = scenarioFromFile(import.meta.url, {
  title: "Card decline and response fields",
  description: "Use configured sandbox cards to verify declines, billing descriptors, and Payment Account References.",
  verifies: "Check UCS routing, the decline outcome, and preservation of card response fields.",
  requirements: {
    connectorAccount: {
      paymentMethodsEnabled: [{
        payment_method: "card",
        payment_method_types: [{ payment_method_type: "credit" }],
      }],
    },
  },
});

test.use({ scenario });

test.describe(() => {
  test.skip(
    ({ connector }) => !connector.sandboxCardChecks?.decline,
    "The sandbox has no configured decline card and expected error code",
  );
  test("Decline a Non-3DS card without capturing funds", async ({
    connector, customer, merchant, payments, databaseEvidence, report,
  }, info) => {
    const decline = connector.sandboxCardChecks?.decline;
    if (!decline) throw new Error("Configure a sandbox decline card");
    const response = await report.step("Confirm with the sandbox decline card", async () => {
      const declined = await payments.createPayment("declined-payment", {
        profile_id: merchant.profileId,
        customer_id: customer.id,
        amount: 6000,
        currency: "USD",
        confirm: true,
        authentication_type: "no_three_ds",
        capture_method: "automatic",
        payment_method: "card",
        payment_method_type: "credit",
        payment_method_data: { card: createCard({ ...connector.card, ...decline.card }) },
        billing: { address: createAddress(), email: customer.email },
        return_url: testReturnUrl,
      });
      await report.check("Decline outcome", {
        actual: {
          status: declined.status, error_code: declined.error_code,
          amount_received: declined.amount_received, customer_id: declined.customer_id,
        },
        expected: {
          status: "failed", error_code: decline.errorCode,
          amount_received: null, customer_id: customer.id,
        },
      }, ({ actual, expected }) => expect(actual).toEqual(expected));
      return declined;
    });
    if (ucsAuditAvailable()) {
      expect(info.attachments.map(({ name }) => name)).toContain(
        "POST /payments / Authorize / ConnectorCall",
      );
    }
    await report.check("Recorded payment outcome", {
      actual: await databaseEvidence.readPayment(response.payment_id),
      expected: {
        gateway: "unified_connector_service", customerRecordExists: true,
      },
    }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
  });
});

test.describe(() => {
  test.skip(
    ({ connector }) => !connector.sandboxCardChecks?.billingDescriptor,
    "The sandbox has no validated billing descriptor field mapping",
  );
  test("Capture a card payment with a billing descriptor", async ({
    connector, customer, merchant, payments, databaseEvidence, report,
  }, info) => {
    const auditFields = connector.sandboxCardChecks?.billingDescriptor;
    if (!auditFields) throw new Error("Configure the connector's descriptor field mapping");
    const billingDescriptor = {
      statement_descriptor: "QA-BillingDesc",
      statement_descriptor_suffix: "SUFFIX1",
    };
    const created = await report.step("Create the payment with a billing descriptor", () =>
      payments.createPayment("descriptor-payment", {
        profile_id: merchant.profileId,
        customer_id: customer.id,
        amount: 6540,
        currency: "USD",
        confirm: false,
        authentication_type: "no_three_ds",
        capture_method: "automatic",
        billing_descriptor: billingDescriptor,
      }),
    );
    expect(created.status).toBe("requires_payment_method");
    await report.step("Confirm the card payment", async () => {
      const response = await payments.confirmPayment("descriptor-confirm", created.payment_id, {
        payment_method: "card",
        payment_method_type: "credit",
        payment_method_data: { card: createCard(connector.card) },
        billing: { address: createAddress(), email: customer.email },
        setup_future_usage: "on_session",
        return_url: testReturnUrl,
      });
      expect(response).toMatchObject({
        status: "succeeded", amount_received: 6540, customer_id: customer.id,
      });
    });
    if (ucsAuditAvailable()) {
      const authorize = info.attachments.find(({ name }) =>
        name === `POST /payments/${created.payment_id}/confirm / Authorize / ConnectorCall`,
      );
      if (!authorize?.body) throw new Error("Missing Authorize audit event");
      const event: unknown = JSON.parse(authorize.body.toString("utf8"));
      if (typeof event !== "object" || event === null || !("request_data" in event)) {
        throw new Error("Authorize audit event has no request data");
      }
      const requestData = event.request_data;
      if (typeof requestData !== "object" || requestData === null) {
        throw new Error("Authorize audit request has no billing descriptor");
      }
      const fields = new Map(Object.entries(requestData));
      await report.check("Descriptor sent to the connector by UCS", {
        actual: {
          statement_descriptor: fields.get(auditFields.auditNameField),
          statement_descriptor_suffix: fields.get(auditFields.auditSuffixField),
        },
        expected: billingDescriptor,
      }, ({ actual, expected }) => expect(actual).toEqual(expected));
    }
    await report.step("Retrieve the captured payment and descriptor", async () => {
      const response = await payments.retrievePayment(created.payment_id, { force_sync: false });
      await report.check("Retrieved descriptor and captured amount", {
        actual: {
          status: response.status, amount_received: response.amount_received,
          billing_descriptor: response.billing_descriptor,
        },
        expected: {
          status: "succeeded", amount_received: 6540, billing_descriptor: billingDescriptor,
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
});

for (const brand of ["Visa", "Amex"] as const) {
  test.describe(() => {
    test.skip(
      ({ connector }) => !connector.sandboxCardChecks?.paymentAccountReferenceCards?.[brand],
      "The sandbox has no configured card with a Payment Account Reference",
    );
    test(`Preserve the ${brand} Payment Account Reference`, async ({
      connector, customer, merchant, payments, databaseEvidence, report,
    }) => {
      const card = connector.sandboxCardChecks?.paymentAccountReferenceCards?.[brand];
      if (!card) throw new Error(`Configure a sandbox ${brand} card with a Payment Account Reference`);
      const payment = await report.step("Confirm the card payment and check PAR", async () => {
        const response = await payments.createPayment("par-payment", {
          profile_id: merchant.profileId,
          customer_id: customer.id,
          amount: 6000,
          currency: "USD",
          confirm: true,
          authentication_type: "no_three_ds",
          capture_method: "automatic",
          payment_method: "card",
          payment_method_type: "credit",
          payment_method_data: { card: createCard({ ...connector.card, ...card }) },
          billing: { address: createAddress(), email: customer.email },
          setup_future_usage: "on_session",
        });
        await report.check("Captured payment and PAR presence", {
          actual: {
            status: response.status,
            customer_id: response.customer_id,
            hasPAR: typeof response.payment_account_reference === "string" &&
              response.payment_account_reference.trim().length > 0,
          },
          expected: { status: "succeeded", customer_id: customer.id, hasPAR: true },
        }, ({ actual, expected }) => expect(actual).toEqual(expected));
        return response;
      });
      await report.step("Retrieve the payment and check PAR continuity", async () => {
        const response = await payments.retrievePayment(payment.payment_id, { force_sync: false });
        await report.check("Retrieved PAR matches the confirmation", {
          actual: {
            samePAR: response.payment_account_reference === payment.payment_account_reference,
            customer_id: response.customer_id,
          },
          expected: { samePAR: true, customer_id: customer.id },
        }, ({ actual, expected }) => expect(actual).toEqual(expected));
      });
      await report.check("Recorded payment outcome", {
        actual: await databaseEvidence.readPayment(payment.payment_id),
        expected: {
          gateway: "unified_connector_service", attemptStatus: "charged",
        },
      }, ({ actual, expected }) => expect(actual).toMatchObject(expected));
    });
  });

}
