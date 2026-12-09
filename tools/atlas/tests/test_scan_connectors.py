import sys
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO / "tools/atlas"))

from scan_connectors import (TEST_FILE, code_refs, parse_flows, parse_pre_steps, parse_webhooks,  # noqa: E402
                             scan_connectors, signal_refs)
from util import balanced  # noqa: E402

# Verbatim excerpts of crates/integrations/connector-integration/src/connectors/<file> (line ranges as noted;
# several ranges = methods trimmed out, plus the closing brace).

# stripe.rs:734-805
STRIPE_AUTH_FIXTURE = r"""macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Stripe,
    curl_request: FormUrlEncoded(PaymentIntentRequest),
    curl_response: PaymentsAuthorizeResponse,
    flow_name: Authorize,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsAuthorizeData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, IntegrationError> {
            let mut header = vec![(
                headers::CONTENT_TYPE.to_string(),
                self.common_get_content_type()
                    .to_string()
                    .into(),
            )];

            let mut api_key = self.get_auth_header(&req.connector_config)?;
            header.append(&mut api_key);

            let stripe_split_payment_metadata = stripe::StripeSplitPaymentRequest::try_from(req)?;

            // if the request has split payment object, then append the transfer account id in headers in charge_type is Direct
            if let Some(domain_types::connector_types::SplitPaymentsDetails::StripeSplitPayment(
                stripe_split_payment,
            )) = &req.request.split_payments
            {
                if stripe_split_payment.charge_type
                    ==common_enums::PaymentChargeType::Stripe(common_enums::StripeChargeType::Direct)
                {
                    let mut customer_account_header = vec![(
                        headers::STRIPE_COMPATIBLE_CONNECT_ACCOUNT.to_string(),
                        stripe_split_payment
                            .transfer_account_id
                            .clone()
                            .into_masked(),
                    )];
                    header.append(&mut customer_account_header);
                }
            }
            // if request doesn't have transfer_account_id, but stripe_split_payment_metadata has it, append it
            else if let Some(transfer_account_id) =
                stripe_split_payment_metadata.transfer_account_id.clone()
            {
                let mut customer_account_header = vec![(
                    headers::STRIPE_COMPATIBLE_CONNECT_ACCOUNT.to_string(),
                    transfer_account_id.into_masked(),
                )];
                header.append(&mut customer_account_header);
            }
            Ok(header)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, IntegrationError> {
            Ok(format!(
                "{}{}",
                self.connector_base_url_payments(req),
                "v1/payment_intents"
            ))
        }
    }
);
"""

# stripe.rs:1466-1494
STRIPE_STATUS_FIXTURE = r"""// 3DS leg count is 0: Stripe authenticates inside `POST /v1/payment_intents` (Authorize returns
// `requires_action` + a redirect) and the outcome is read with `GET /v1/payment_intents/{id}`
// (PSync). PreAuthenticate/Authenticate/PostAuthenticate stay unwired: a leg would re-confirm.
macros::macro_connector_flow_status_impls!(
    connector: Stripe,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_implemented: [
        GetConnectorCustomer,
        ServerSessionAuthenticationToken,
        PreAuthenticate,
        Authenticate,
        PostAuthenticate,
    ],
    not_supported: [
        VoidPostRefund,
        VoidPC,
        MandateRevoke,
        CreateOrder,
        ServerAuthenticationToken,
        // Stripe's dispute API is exactly four endpoints
        // (https://docs.stripe.com/api/disputes) and none of them defends a dispute: the
        // only response mechanisms are `POST /v1/disputes/{id}` (evidence, wired as
        // SubmitEvidence) and `POST /v1/disputes/{id}/close` (wired as Accept). A reason
        // code is a read-only output on the dispute object, never an input, so
        // `DisputeDefendData.defense_reason_code` has nowhere to go. Not a coverage gap.
        DefendDispute,
    ],
);
"""

# razorpay.rs:241-248, 289-305
MANUAL_FIXTURE = r"""impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    ConnectorIntegrationV2<
        Authorize,
        PaymentFlowData,
        PaymentsAuthorizeData<T>,
        PaymentsResponseData,
    > for Razorpay<T>
{

    fn get_url(
        &self,
        req: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> CustomResult<String, IntegrationError> {
        let base_url = &req.resource_common_data.connectors.razorpay.base_url;

        // For UPI payments, use the specific UPI endpoint
        match &req.request.payment_method_data {
            PaymentMethodData::Upi(_) => Ok(format!("{base_url}v1/payments/create/upi")),
            _ => Ok(format!("{base_url}v1/payments/create/json")),
        }
    }
}
"""

# paypal.rs:125-131
PAYPAL_VALIDATION_FIXTURE = r"""impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for Paypal<T>
{
    fn should_do_access_token(&self, _payment_method: Option<common_enums::PaymentMethod>) -> bool {
        true
    }
}
"""

# adyen.rs:792-794, 842-876, 882-900, 989-1044
WEBHOOK_FIXTURE = r"""impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Adyen<T>
{

    fn verify_webhook_source(
        &self,
        request: RequestDetails,
        connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
    ) -> Result<bool, error_stack::Report<WebhookError>> {
        // Adyen uses HMAC-SHA256
        let algorithm = crypto::HmacSha256;

        let connector_webhook_secrets = connector_webhook_secret
            .ok_or_else(|| report!(WebhookError::WebhookVerificationSecretNotFound))
            .attach_printable("Missing webhook secret for Adyen verification")?;

        let signature =
            self.get_webhook_source_verification_signature(&request, &connector_webhook_secrets)?;

        let message =
            self.get_webhook_source_verification_message(&request, &connector_webhook_secrets)?;

        // Adyen webhook secret is hex-encoded, need to decode it
        let raw_key = hex::decode(&connector_webhook_secrets.secret)
            .change_context(WebhookError::WebhookSourceVerificationFailed)
            .attach_printable("Failed to decode hex webhook secret for Adyen")?;

        // Adyen sends the HMAC-SHA256 signature as Base64. Decode it and use the
        // shared constant-time verifier rather than comparing encoded strings.
        let received_signature = consts::BASE64_ENGINE
            .decode(signature)
            .change_context(WebhookError::WebhookSourceVerificationFailed)
            .attach_printable("Failed to decode Adyen webhook signature")?;

        algorithm
            .verify_signature(&raw_key, &received_signature, &message)
            .change_context(WebhookError::WebhookSourceVerificationFailed)
    }

    fn get_event_type(
        &self,
        request: RequestDetails,
    ) -> Result<domain_types::connector_types::EventType, error_stack::Report<WebhookError>> {
        if request.body.is_empty() {
            return Ok(domain_types::connector_types::EventType::EndpointVerification);
        }
        let notif: AdyenNotificationRequestItemWH =
            transformers::get_webhook_object_from_body(request.body).map_err(|err| {
                report!(WebhookError::WebhookBodyDecodingFailed)
                    .attach_printable(format!("error while decoding webhook body {err}"))
            })?;
        transformers::get_adyen_webhook_event_type(
            notif.event_code,
            notif.success,
            notif.additional_data.dispute_status,
        )
        .map_err(|e| report!(e))
    }

    fn process_payment_webhook(
        &self,
        request: RequestDetails,
        _connector_webhook_secret: Option<ConnectorWebhookSecrets>,
        _connector_account_details: Option<ConnectorSpecificConfig>,
        _event_context: Option<EventContext>,
    ) -> Result<WebhookDetailsResponse, error_stack::Report<WebhookError>> {
        let request_body_copy = request.body.clone();
        let notif: AdyenNotificationRequestItemWH =
            transformers::get_webhook_object_from_body(request.body).map_err(|err| {
                report!(WebhookError::WebhookBodyDecodingFailed)
                    .attach_printable(format!("error while decoding webhook body {err}"))
            })?;

        let status = transformers::get_adyen_payment_webhook_event(
            notif.event_code.clone(),
            notif.success.clone(),
        )?;
        let references = transformers::get_adyen_payment_webhook_references(&notif);

        let (error_code, error_message, error_reason) = if utils::is_payment_failure(status) {
            (
                notif.reason.clone(),
                notif.reason.clone(),
                notif.reason.clone(),
            )
        } else {
            (None, None, None)
        };

        let mandate_reference = transformers::get_adyen_mandate_reference_from_webhook(&notif);
        let network_txn_id = transformers::get_adyen_network_txn_id_from_webhook(&notif);
        let payment_method_update =
            transformers::get_adyen_payment_method_update_from_webhook(&notif);

        Ok(WebhookDetailsResponse {
            raw_connector_status: None,
            amount: None,
            connector_returned_payment_method_details: None,
            resource_id: Some(ResponseId::ConnectorTransactionId(references.resource_id)),
            status,
            connector_response_reference_id: Some(references.connector_response_reference_id),
            connector_request_reference_id: Some(references.connector_request_reference_id),
            error_code,
            mandate_reference,
            error_message,
            raw_connector_response: Some(String::from_utf8_lossy(&request_body_copy).to_string()),
            status_code: 200,
            response_headers: None,
            captured_money: None,
            error_reason,
            network_txn_id,
            payment_method_update,
            sender_payment_instrument_id: None,
        })
    }
}
"""

# Built: a manual impl without get_url (an old-style empty stub) is not an implementation.
EMPTY_IMPL_FIXTURE = r"""impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    ConnectorIntegrationV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData> for Razorpay<T>
{
}
"""

# Built: brackets hidden in a lifetime, char literals, an escaped string, a raw string with an odd quote count
# (payu.rs:241) and both comment kinds; the `)` after x closes the call. A raw string lexed as a plain one would
# run on to the quote in g("…") and swallow that `)`.
RUST_CALL = r"""f(a: &'static str, '{', '"', '\'', "(\")", r#"name="{field}" value=""#, /* ( */ // )
  x) + g("tail")"""

REFUSAL_FIXTURE = """\
        // Novalnet has no field for authentication_data, so it is refused.
        // external 3DS data is refused for every payment-method arm.
        if item.router_data.request.authentication_data.is_some() {
            return Err(IntegrationError::NotSupported {
                message: "external 3DS authentication data".to_string(),
                connector: "Novalnet",
                context: IntegrationErrorContext {
                    suggested_action: Some("Omit authentication_data; Novalnet authenticates".to_string()),
                },
            }
            .into());
        }
"""
READ_FIXTURE = """\
        let cavv = item.router_data.request.authentication_data.as_ref().map(|a| a.cavv.clone());
        let eci = None;
"""

C = None  # scan_connectors(REPO), set once in setUpClass


def line_at(src):
    return (REPO / src["file"]).read_text(encoding="utf-8").splitlines()[src["line"] - 1]


class ScanConnectorsTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        global C
        C = scan_connectors(REPO)

    def test_balanced_skips_literals_and_comments(self):
        self.assertEqual(balanced(RUST_CALL, 1), RUST_CALL.index("x)") + 1)

    def test_parse_impl_block(self):
        f = parse_flows(STRIPE_AUTH_FIXTURE)["Authorize"]
        self.assertEqual((f["status"], f["http_method"], f["kind"], f["request_type"]),
                         ("implemented", "POST", "FormUrlEncoded", "PaymentIntentRequest"))

    def test_parse_flow_status_with_comment_reasons(self):
        f = parse_flows(STRIPE_STATUS_FIXTURE)
        self.assertEqual(f["PreAuthenticate"]["status"], "stub")
        self.assertEqual((f["VoidPC"]["status"], f["VoidPC"]["reason"]), ("unsupported", ""))
        self.assertIn("Not a coverage gap", f["DefendDispute"]["reason"])
        self.assertNotIn("CreateOrder", f["DefendDispute"]["reason"])

    def test_status_comments_never_split_or_leak(self):
        f = parse_flows(STRIPE_STATUS_FIXTURE)
        self.assertEqual(len(f), 11)  # no word of a comment becomes a flow
        self.assertTrue(f["DefendDispute"]["reason"].startswith("Stripe's dispute API is exactly four endpoints (https:"))
        self.assertTrue(f["DefendDispute"]["reason"].endswith("has nowhere to go. Not a coverage gap."))

    def test_manual_impl_detected(self):
        self.assertEqual(parse_flows(MANUAL_FIXTURE)["Authorize"]["kind"], "manual")
        self.assertNotIn("Void", parse_flows(EMPTY_IMPL_FIXTURE))

    def test_should_hooks(self):
        self.assertEqual(parse_pre_steps(PAYPAL_VALIDATION_FIXTURE), {"should_do_access_token": "always"})

    def test_webhooks(self):
        self.assertEqual(set(parse_webhooks(WEBHOOK_FIXTURE)),
                         {"get_event_type", "process_payment_webhook", "verify_webhook_source"})

    def test_real_repo(self):
        C = scan_connectors(REPO)
        self.assertGreaterEqual(len(C), 119)
        self.assertEqual(C["stripe"]["flows"]["Authorize"]["kind"], "FormUrlEncoded")
        self.assertEqual(C["adyen"]["flows"]["Authorize"]["kind"], "Json")
        self.assertEqual(C["paypal"]["pre_steps"].get("should_do_access_token"), "always")
        for m in ["PreAuthenticate", "Authenticate", "PostAuthenticate"]:
            self.assertEqual(C["netcetera"]["flows"][m]["status"], "implemented")
        self.assertTrue(signal_refs(REPO, C["paypal"], ["is_stored_credential"])["is_stored_credential"]["read"])

    def test_real_repo_sources(self):
        s = C["stripe"]
        self.assertEqual((s["id"], s["struct"]), ("stripe", "Stripe"))
        self.assertEqual(s["file"], "crates/integrations/connector-integration/src/connectors/stripe.rs")
        self.assertEqual(s["dir_files"], [s["file"], s["file"][:-3] + "/transformers.rs"])
        self.assertIn("macro_connector_implementation!(", line_at(s["flows"]["Authorize"]["src"]))
        self.assertEqual(line_at(s["flows"]["DefendDispute"]["src"]).strip(), "DefendDispute,")
        self.assertIn("fn get_auth_header", line_at(s["auth_src"]))
        self.assertIn("impl<", line_at(C["razorpay"]["flows"]["Authorize"]["src"]))
        self.assertEqual(C["razorpay"]["flows"]["Authorize"]["kind"], "manual")
        self.assertEqual(C["payhere"]["flows"]["Authorize"]["kind"], "local")
        self.assertNotIn("macros", C)
        self.assertEqual(C["airwallex"]["pre_steps"]["should_do_order_create"], "always")  # `true // comment`
        self.assertNotIn("should_do_access_token", C["etisalat"]["pre_steps"])  # comments, then `false`

    def test_connector_kind_by_root(self):  # R15
        self.assertEqual((C["netcetera"]["kind"], C["plaid"]["kind"], C["stripe"]["kind"]),
                         ("authenticator", "authenticator", "payment"))

    def test_references_ignore_test_files(self):  # R16
        reads = {c["id"] for c in C.values() if signal_refs(REPO, c, ["is_stored_credential"])["is_stored_credential"]["read"]}
        self.assertEqual(reads, {"elavon", "jpmorgan", "paypal", "tsys_transit", "worldpayraft"})
        self.assertIn(C["adyen"]["file"][:-3] + "/test.rs", C["adyen"]["dir_files"])  # dir_files stays complete
        skipped = ["c/test.rs", "c/tests.rs", "c/foo_test.rs", "c/recovery_tests.rs", "c/tests/x.rs", "c/test/x.rs"]
        kept = ["c/contest.rs", "c/testing.rs", "c/test_utils.rs", "c/transformers.rs"]
        self.assertEqual([f for f in skipped + kept if TEST_FILE.search(f)], skipped)

    def test_comments_and_strings_are_not_references(self):  # C2: merchante, citigate
        with tempfile.TemporaryDirectory() as d:
            repo = Path(d)
            (repo / "c").mkdir()
            (repo / "c/a.rs").write_text(
                "// the request carries `amount_to_capture` but never the amount\n"
                'let e = "network mandates (NetworkMandateId) are not supported";\n'
                "let x = req.minor_amount_to_capture;\n")
            got = signal_refs(repo, {"dir_files": ["c/a.rs"]}, ["amount_to_capture", "NetworkMandateId",
                                                                  "minor_amount_to_capture"])
        self.assertEqual(got, {"amount_to_capture": {"read": [], "refused": []},
                               "NetworkMandateId": {"read": [], "refused": []},
                               "minor_amount_to_capture": {"read": [{"file": "c/a.rs", "line": 3}], "refused": []}})

    def test_real_comment_only_mentions(self):  # C2 on the review's examples
        nm = signal_refs(REPO, C["merchante"], ["NetworkMandateId", "NetworkTokenWithNTI"])
        self.assertEqual(nm["NetworkMandateId"]["read"], [])
        self.assertEqual(nm["NetworkTokenWithNTI"]["read"], [])
        self.assertEqual(signal_refs(REPO, C["citigate"], ["amount_to_capture"])["amount_to_capture"]["read"], [])

    def test_refusal(self):  # R43: shaped like novalnet/transformers.rs:373-391
        self.assertEqual(code_refs(REFUSAL_FIXTURE, "authentication_data"), [(3, True)])  # the string mention is masked
        self.assertEqual(code_refs(READ_FIXTURE, "authentication_data"), [(1, False)])
        self.assertEqual(code_refs("x.authentication_data.is_some();\n\n\n\n\nErr(IntegrationError::NotSupported)",
                                   "authentication_data"), [(1, False)])  # 5 lines on is out of the window
        self.assertEqual(code_refs("if let Some(a) = &req.authentication_data {\n  Err(ConnectorError::NotImplemented(x))",
                                   "authentication_data"), [(1, True)])

    def test_not_refusals(self):  # R44: only an existence check followed by an exact ::NotSupported / ::NotImplemented
        arm = """\
        MandateReferenceId::ConnectorMandateId(connector_mandate) => connector_mandate,
        _ => {
            return Err(IntegrationError::NotImplemented("other mandates".to_owned()).into());
        }
"""
        helper = """\
        if req.authentication_data.is_some() {
            return Err(nuvei_repeat_payment_not_supported("x"));
        }
"""
        compare = """\
        if x.off_session == Some(true) {
            return Err(IntegrationError::NotSupported { message: String::new() }.into());
        }
"""
        self.assertEqual(code_refs(arm, "ConnectorMandateId"), [(1, False)])
        self.assertEqual(code_refs(helper, "authentication_data"), [(1, False)])
        self.assertEqual(code_refs(compare, "off_session"), [(1, False)])

    def test_arm_and_helper_refusals(self):  # R45
        single = """\
            MandateReferenceId::NetworkMandateId(_) => {
                return Err(IntegrationError::NotSupported {
"""
        combined = """\
            MandateReferenceId::ConnectorMandateId(m) => m.id(),
            MandateReferenceId::NetworkMandateId(_)
            | MandateReferenceId::NetworkTokenWithNTI(_) => {
                return Err(IntegrationError::NotImplemented(
"""
        binding = """\
            MandateReferenceId::ConnectorMandateId(mandate_data) => {
                mandate_data.get_connector_mandate_id().ok_or_else(|| {
                    Report::new(IntegrationError::NotSupported {
"""
        helper = """\
        if common.auth_type == AuthenticationType::ThreeDs || request.authentication_data.is_some()
        {
            return Err(not_supported("Three DS payments"));
        }
"""
        longer = """\
        if request.authentication_data.is_some() {
            return Err(is_x_not_supported("Three DS payments"));
        }
"""
        self.assertEqual(code_refs(single, "NetworkMandateId"), [(1, True)])
        self.assertEqual(code_refs(combined, "NetworkMandateId"), [(2, True)])
        self.assertEqual(code_refs(combined, "NetworkTokenWithNTI"), [(3, True)])
        self.assertEqual(code_refs(combined, "ConnectorMandateId"), [(1, False)])  # body stops at the next arm
        self.assertEqual(code_refs(binding, "ConnectorMandateId"), [(1, False)])  # a binding arm does work: a read
        self.assertEqual(code_refs(helper, "authentication_data"), [(1, True)])
        self.assertEqual(code_refs(longer, "authentication_data"), [(1, False)])
        self.assertEqual(code_refs("let m = MandateReferenceId::NetworkMandateId(x);\nErr(IntegrationError::NotSupported)",
                                   "NetworkMandateId"), [(1, False)])  # an expression, not an arm

    def test_signal_refs_split_reads_and_refusals(self):
        with tempfile.TemporaryDirectory() as d:
            repo = Path(d)
            (repo / "c").mkdir()
            (repo / "c/a.rs").write_text(REFUSAL_FIXTURE)
            (repo / "c/b.rs").write_text(READ_FIXTURE)
            (repo / "c/tests.rs").write_text(READ_FIXTURE)
            only = signal_refs(repo, {"dir_files": ["c/a.rs", "c/tests.rs"]}, ["authentication_data", "auth_type"])
            self.assertEqual(only, {"authentication_data": {"read": [], "refused": [{"file": "c/a.rs", "line": 3}]},
                                    "auth_type": {"read": [], "refused": []}})
            mixed = signal_refs(repo, {"dir_files": ["c/a.rs", "c/b.rs"]}, ["authentication_data"])
            self.assertEqual(mixed["authentication_data"]["read"], [{"file": "c/b.rs", "line": 1}])

    def test_real_refusal(self):  # R43
        self.assertEqual(signal_refs(REPO, C["novalnet"], ["authentication_data"])["authentication_data"],
                         {"read": [], "refused": [{"file": C["novalnet"]["file"][:-3] + "/transformers.rs", "line": 373}]})
        paypal = signal_refs(REPO, C["paypal"], ["is_stored_credential"])["is_stored_credential"]
        self.assertTrue(paypal["read"])
        self.assertEqual(paypal["refused"], [])

    def test_repeated_marker_raises(self):  # R17: Rust allows one impl per flow, so a repeat is a parse bug
        with self.assertRaisesRegex(ValueError, r"x/stripe\.rs.*'Authorize'"):
            parse_flows(STRIPE_AUTH_FIXTURE + MANUAL_FIXTURE, "x/stripe.rs")

    def test_pre_steps_and_webhooks_src(self):  # R18
        self.assertIn("fn should_do_access_token", line_at(C["paypal"]["pre_steps_src"]["should_do_access_token"]))
        for c in C.values():
            self.assertEqual(set(c["pre_steps_src"]), set(c["pre_steps"]), c["id"])
            self.assertEqual(set(c["webhooks_src"]), set(c["webhooks"]), c["id"])
            for name, s in c["webhooks_src"].items():
                self.assertIn(f"fn {name}", line_at(s), c["id"])


if __name__ == "__main__":
    unittest.main()
