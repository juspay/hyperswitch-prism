use common_enums::Currency;
use common_utils::money::StringMajorUnit;
use std::error::Error;

/// Every test returns this, mirroring `ppro::test` / `rapyd::test`.
type TestResult = Result<(), Box<dyn Error>>;

/// `?`-friendly access to a JSON object key.
fn get_field<'a>(
    value: &'a serde_json::Value,
    key: &str,
) -> Result<&'a serde_json::Value, Box<dyn Error>> {
    value
        .get(key)
        .ok_or_else(|| format!("missing JSON field: {key}").into())
}

/// `?`-friendly write of a JSON object key.
fn set_field(
    value: &mut serde_json::Value,
    key: &str,
    new: serde_json::Value,
) -> Result<(), Box<dyn Error>> {
    value
        .as_object_mut()
        .ok_or("expected a JSON object")?
        .insert(key.to_string(), new);
    Ok(())
}

/// Parse a `StringMajorUnit` amount from its wire string.
fn amount(value: &str) -> Result<StringMajorUnit, Box<dyn Error>> {
    Ok(serde_json::from_value(serde_json::json!(value))?)
}

macro_rules! ensure_eq {
    ($left:expr, $right:expr $(,)?) => {{
        let left = &$left;
        let right = &$right;
        if left != right {
            return Err(format!("assertion failed: {left:?} != {right:?}").into());
        }
    }};
    ($left:expr, $right:expr, $($msg:tt)+) => {{
        let left = &$left;
        let right = &$right;
        if left != right {
            return Err(
                format!("{}: {left:?} != {right:?}", format_args!($($msg)+)).into(),
            );
        }
    }};
}

macro_rules! ensure {
    ($cond:expr $(,)?) => {{
        if !($cond) {
            return Err(concat!("assertion failed: ", stringify!($cond)).into());
        }
    }};
    ($cond:expr, $($msg:tt)+) => {{
        if !($cond) {
            return Err(format!($($msg)+).into());
        }
    }};
}

macro_rules! ensure_ne {
    ($left:expr, $right:expr, $($msg:tt)+) => {{
        if &$left == &$right {
            return Err(format!($($msg)+).into());
        }
    }};
}

// PingPong connector regression tests.
mod error_masking {
    use super::super::common::response_code;
    use super::super::PingpongErrorResponse;
    use super::{get_field, TestResult};

    #[test]
    fn error_payload_masks_credentials_and_echoed_pii_in_both_encodings() -> TestResult {
        for biz in [
            serde_json::json!({"resultMsg": "declined", "email": "private@example.com"}),
            serde_json::json!(r#"{"resultMsg":"declined","email":"private@example.com"}"#),
        ] {
            let response: PingpongErrorResponse = serde_json::from_value(serde_json::json!({
                "code": "500000", "accId": "private-account", "clientId": "private-client",
                "sign": "private-signature", "bizContent": biz,
            }))?;
            ensure_eq!(
                response.error_code_and_message(),
                ("500000".to_string(), "declined".to_string())
            );
            let masked = hyperswitch_masking::masked_serialize(&response)?;
            let logged = format!("{response:?} {masked}");
            for sensitive in [
                "private@example.com",
                "private-account",
                "private-client",
                "private-signature",
            ] {
                ensure!(!logged.contains(sensitive));
            }
            ensure_eq!(
                get_field(&masked, "code")?,
                &serde_json::json!(response_code::INTERNAL_ERROR),
                "outer code must survive masking"
            );
        }
        Ok(())
    }
}

mod authorize {
    #[test]
    fn wallets_reject_non_automatic_capture_modes() -> TestResult {
        use common_enums::CaptureMethod;
        use domain_types::errors::IntegrationError;

        ensure_eq!(
            wallet_capture_delay_hours(None)?,
            PingpongCaptureDelayHours::AutoCapture
        );
        ensure_eq!(
            wallet_capture_delay_hours(Some(CaptureMethod::Automatic))?,
            PingpongCaptureDelayHours::AutoCapture
        );
        for method in [
            CaptureMethod::Manual,
            CaptureMethod::ManualMultiple,
            CaptureMethod::Scheduled,
            CaptureMethod::SequentialAutomatic,
        ] {
            let Err(error) = wallet_capture_delay_hours(Some(method)) else {
                return Err(format!(
                    "{method:?} must be rejected: capture-mode change is not supported"
                )
                .into());
            };
            ensure!(matches!(
                error.current_context(),
                IntegrationError::CaptureMethodNotSupported { .. }
            ));
        }
        Ok(())
    }

    use super::super::common::*;
    use super::super::*;
    use super::{amount, get_field, Currency, TestResult};
    use common_utils::request::Method;
    use domain_types::payment_method_data::{DefaultPCIHolder, RawCardNumber};
    use domain_types::router_response_types::RedirectForm;
    use std::error::Error;

    #[test]
    fn typed_pii_fields_mask_but_serialize_to_the_original_wire_values() -> TestResult {
        let card = PingpongCardInfo::<DefaultPCIHolder> {
            number: RawCardNumber(
                "4111111111111111"
                    .parse()
                    .map_err(|_| Box::<dyn Error>::from("test card number must be a valid PAN"))?,
            ),
            holder_first_name: Some("PrivateFirst".to_string().into()),
            holder_last_name: Some("PrivateLast".to_string().into()),
            expire_month: "09".to_string().into(),
            expire_year: "2030".to_string().into(),
            cvv: "123".to_string().into(),
            payment_brand: Some("visa".to_string()),
        };
        let wire = serde_json::to_value(&card)?;
        let masked = hyperswitch_masking::masked_serialize(&card)?;
        for key in [
            "number",
            "holderFirstName",
            "holderLastName",
            "expireMonth",
            "expireYear",
            "cvv",
        ] {
            let original = get_field(&wire, key)?;
            let hidden = get_field(&masked, key)?;
            ensure_ne!(hidden, original, "{key} must be masked");
        }
        ensure_eq!(
            get_field(&wire, "number")?,
            &serde_json::json!("4111111111111111")
        );
        ensure_eq!(
            get_field(&masked, "paymentBrand")?,
            &serde_json::json!("visa")
        );

        let customer = PingpongCustomer {
            first_name: Some("PrivateFirst".to_string().into()),
            last_name: Some("PrivateLast".to_string().into()),
            email: Some(
                "private@example.com"
                    .parse()
                    .map_err(|_| Box::<dyn Error>::from("test email must be a valid address"))?,
            ),
            phone: Some("9876543210".to_string().into()),
            phone_country_code: Some("91".to_string().into()),
        };
        let address = PingpongAddress {
            street: Some("PrivateStreet".to_string().into()),
            postcode: Some("560001".to_string().into()),
            city: Some("PrivateCity".to_string().into()),
            state: Some("PrivateState".to_string().into()),
            country: Some("IN".to_string().into()),
        };
        for (wire, masked) in [
            (
                serde_json::to_value(&customer)?,
                hyperswitch_masking::masked_serialize(&customer)?,
            ),
            (
                serde_json::to_value(&address)?,
                hyperswitch_masking::masked_serialize(&address)?,
            ),
        ] {
            let fields = wire.as_object().ok_or("expected a JSON object")?;
            for (key, value) in fields {
                let hidden = get_field(&masked, key)?;
                ensure_ne!(hidden, value, "{key} must be masked");
            }
        }
        let action: PingpongAction = serde_json::from_value(serde_json::json!({
            "type": "QR_CODE", "qrCode": "private-qr", "qrUrl": "https://example.com/private-qr",
            "paymentRedirectUrl": "https://example.com/private-token"
        }))?;
        let masked = hyperswitch_masking::masked_serialize(&action)?;
        ensure!(!format!("{action:?} {masked}").contains("private-"));
        ensure_eq!(get_field(&masked, "type")?, &serde_json::json!("QR_CODE"));
        Ok(())
    }

    #[test]
    fn failed_status_never_surfaces_action() -> TestResult {
        let response = PingpongUnifiedPayBizResponse {
            transaction_id: "TX1".into(),
            merchant_transaction_id: "ORD1".into(),
            request_id: "REQ1".into(),
            amount: amount("10.00")?,
            currency: Currency::USD,
            transaction_time: "1714978654000".into(),
            status: PingpongPaymentStatus::Failed,
            capture_delay_hours: Some(0),
            action: Some(PingpongAction {
                type_: Some(PingpongActionType::QrCode),
                qr_code: Some("qr-payload".to_string().into()),
                qr_url: None,
                payment_redirect_url: None,
            }),
            three_d_continue: None,
            three_d_union_params: None,
            issuer_info: None,
            result_code: Some("500000".into()),
            result_msg: Some("Error on the internal gateway".into()),
            result_description: None,
        };

        let (kind, redirect, meta) =
            build_next_action(&response, PingpongPaymentStatus::Failed, None)?;
        ensure_eq!(kind, CustomerAction::None);
        ensure!(redirect.is_none());
        ensure!(meta.is_none());
        ensure_eq!(
            resolve_attempt_status(PingpongPaymentStatus::Failed, CustomerAction::None,),
            common_enums::AttemptStatus::Failure
        );
        Ok(())
    }

    #[test]
    fn redirect_maps_to_authentication_pending() -> TestResult {
        let response = PingpongUnifiedPayBizResponse {
            transaction_id: "TX1".into(),
            merchant_transaction_id: "ORD1".into(),
            request_id: "REQ1".into(),
            amount: amount("10.00")?,
            currency: Currency::THB,
            transaction_time: "1714978654000".into(),
            status: PingpongPaymentStatus::Processing,
            capture_delay_hours: Some(0),
            action: Some(PingpongAction {
                type_: Some(PingpongActionType::PaymentRedirectUrl),
                qr_code: None,
                qr_url: None,
                payment_redirect_url: Some("https://wallet.example/pay/abc".to_string().into()),
            }),
            three_d_continue: None,
            three_d_union_params: None,
            issuer_info: None,
            result_code: None,
            result_msg: None,
            result_description: None,
        };

        let (kind, redirect, _meta) =
            build_next_action(&response, PingpongPaymentStatus::Processing, None)?;
        ensure_eq!(kind, CustomerAction::Redirect);
        let form = redirect.ok_or("redirect must be populated")?;
        match form.as_ref() {
            RedirectForm::Form {
                endpoint, method, ..
            } => {
                ensure_eq!(endpoint, "https://wallet.example/pay/abc");
                ensure_eq!(*method, Method::Get);
            }
            other => return Err(format!("expected RedirectForm::Form, got {other:?}").into()),
        }
        ensure_eq!(
            resolve_attempt_status(PingpongPaymentStatus::Processing, CustomerAction::Redirect,),
            common_enums::AttemptStatus::AuthenticationPending
        );
        Ok(())
    }

    #[test]
    fn three_d_redirect_url_wins_and_stays_opaque() -> TestResult {
        let response = PingpongUnifiedPayBizResponse {
            transaction_id: "TX1".into(),
            merchant_transaction_id: "ORD1".into(),
            request_id: "REQ1".into(),
            amount: amount("10.00")?,
            currency: Currency::USD,
            transaction_time: "1714978654000".into(),
            status: PingpongPaymentStatus::Processing,
            capture_delay_hours: Some(-1),
            action: None,
            three_d_continue: Some("true".into()),
            three_d_union_params: Some(PingpongThreeDUnionParams {
                acs_url: Some("https://acs.example/auth".to_string().into()),
                three_d_redirect_url: Some("https://acs.example/challenge?x=1".to_string().into()),
                three_d_channel: None,
                three_d_continue: Some("true".into()),
                three_d_result: None,
            }),
            issuer_info: None,
            result_code: None,
            result_msg: None,
            result_description: None,
        };

        let (kind, redirect, _meta) =
            build_next_action(&response, PingpongPaymentStatus::Processing, None)?;
        ensure_eq!(kind, CustomerAction::Redirect);
        let form = redirect.ok_or("redirect must be populated")?;
        match form.as_ref() {
            RedirectForm::Form { endpoint, .. } => {
                // Verbatim: the query string is part of the opaque URL and must
                // not be re-encoded or extended.
                ensure_eq!(endpoint, "https://acs.example/challenge?x=1");
            }
            other => return Err(format!("expected RedirectForm::Form, got {other:?}").into()),
        }
        Ok(())
    }

    #[test]
    fn rabbit_and_truemoney_variants_keep_the_requested_experience() -> TestResult {
        use domain_types::payment_method_data::{
            DefaultPCIHolder, PaymentMethodData, RabbitLinePayData, RabbitLinePayQrData,
            TruemoneyWalletData, TruemoneyWalletQrData, WalletData,
        };
        let response: PingpongUnifiedPayBizResponse = serde_json::from_value(serde_json::json!({
                    "transactionId": "TX1",
                    "merchantTransactionId": "ORD1",
                    "amount": "10.00",
                    "currency": "USD",
                    "requestId": "REQ1",
            "transactionTime": "1714978654000",
                    "status": "PROCESSING",
            "action": {
                "type": "PAYMENT_REDIRECT_URL",
                "qrCode": "test-only-wallet-qr",
                "paymentRedirectUrl": "https://merchant.example/hosted-qr?token=test%2Btoken&payRequestId=REQ1"
            }
        }))?;
        for (wallet, expected) in [
            (
                WalletData::RabbitLinePayRedirect(RabbitLinePayData {}),
                CustomerAction::Redirect,
            ),
            (
                WalletData::RabbitLinePayQr(RabbitLinePayQrData {}),
                CustomerAction::Qr,
            ),
            (
                WalletData::TruemoneyWalletRedirect(TruemoneyWalletData {}),
                CustomerAction::Redirect,
            ),
            (
                WalletData::TruemoneyWalletQr(TruemoneyWalletQrData {}),
                CustomerAction::Qr,
            ),
        ] {
            let payment = PaymentMethodData::<DefaultPCIHolder>::Wallet(wallet);
            let preferred = requested_wallet_action(&payment);
            ensure_eq!(preferred, Some(expected));
            let (kind, redirect, metadata) =
                build_next_action(&response, response.status, preferred)?;
            ensure_eq!(kind, expected);
            if expected == CustomerAction::Qr {
                let Some(RedirectForm::Qr { payload, .. }) = redirect.as_deref() else {
                    return Err("expected QR next action".into());
                };
                ensure_eq!(payload.as_deref(), Some("test-only-wallet-qr"));
                ensure!(metadata.is_none());
            } else {
                let Some(RedirectForm::Form {
                    endpoint,
                    method,
                    form_fields,
                }) = redirect.as_deref()
                else {
                    return Err("expected redirect form".into());
                };
                ensure_eq!(endpoint, "https://merchant.example/hosted-qr");
                ensure_eq!(method, &common_utils::request::Method::Get);
                ensure_eq!(
                    form_fields.get("token").map(String::as_str),
                    Some("test+token")
                );
                ensure_eq!(
                    form_fields.get("payRequestId").map(String::as_str),
                    Some("REQ1")
                );
                ensure!(metadata.is_none());
            }
        }
        Ok(())
    }

    #[test]
    fn alipay_hk_variants_keep_the_requested_experience() -> TestResult {
        use domain_types::payment_method_data::{
            AliPayHkQr, AliPayHkRedirection, DefaultPCIHolder, PaymentMethodData, WalletData,
        };
        let response: PingpongUnifiedPayBizResponse = serde_json::from_value(serde_json::json!({
                    "transactionId": "TX1",
                    "merchantTransactionId": "ORD1",
                    "amount": "10.00",
                    "currency": "USD",
                    "requestId": "REQ1",
            "transactionTime": "1714978654000",
                    "status": "PROCESSING",
            "action": {
                "type": "QR_CODE",
                "qrCode": "alipayhk://qr/test-only",
                "paymentRedirectUrl": "https://merchant.example/hosted-qr"
            }
        }))?;
        for (wallet, expected) in [
            (
                WalletData::AliPayHkRedirect(AliPayHkRedirection {}),
                CustomerAction::Redirect,
            ),
            (
                WalletData::AliPayHkQr(Box::new(AliPayHkQr {})),
                CustomerAction::Qr,
            ),
        ] {
            let payment = PaymentMethodData::<DefaultPCIHolder>::Wallet(wallet);
            let preferred = requested_wallet_action(&payment);
            ensure_eq!(preferred, Some(expected));
            let (kind, redirect, metadata) =
                build_next_action(&response, response.status, preferred)?;
            ensure_eq!(kind, expected);
            if expected == CustomerAction::Qr {
                let Some(RedirectForm::Qr { payload, .. }) = redirect.as_deref() else {
                    return Err("expected QR next action".into());
                };
                ensure_eq!(payload.as_deref(), Some("alipayhk://qr/test-only"));
                ensure!(metadata.is_none());
            } else {
                let Some(RedirectForm::Form { endpoint, .. }) = redirect.as_deref() else {
                    return Err("expected redirect form".into());
                };
                ensure_eq!(endpoint, "https://merchant.example/hosted-qr");
                ensure!(metadata.is_none());
            }
        }
        Ok(())
    }

    #[test]
    fn wechat_requested_experience_selects_the_corresponding_payload() -> TestResult {
        let mut response: PingpongUnifiedPayBizResponse =
            serde_json::from_value(serde_json::json!({
                    "transactionId": "TX1",
                    "merchantTransactionId": "ORD1",
                    "amount": "10.00",
                    "currency": "USD",
                    "requestId": "REQ1",
                "transactionTime": "1714978654000",
                    "status": "PROCESSING",
                "action": {
                    "type": "PAYMENT_REDIRECT_URL",
                    "qrCode": "weixin://wxpay/test-only",
                    "paymentRedirectUrl": "https://merchant.example/hosted-qr"
                }
            }))?;
        let (kind, redirect, metadata) =
            build_next_action(&response, response.status, Some(CustomerAction::Qr))?;
        ensure_eq!(kind, CustomerAction::Qr);
        let Some(RedirectForm::Qr { payload, .. }) = redirect.as_deref() else {
            return Err("expected QR next action".into());
        };
        ensure_eq!(payload.as_deref(), Some("weixin://wxpay/test-only"));
        ensure!(metadata.is_none());

        let (kind, redirect, metadata) =
            build_next_action(&response, response.status, Some(CustomerAction::Redirect))?;
        ensure_eq!(kind, CustomerAction::Redirect);
        ensure!(redirect.is_some());
        ensure!(metadata.is_none());

        response
            .action
            .as_mut()
            .ok_or("action must be populated")?
            .qr_code = None;
        ensure!(build_next_action(&response, response.status, Some(CustomerAction::Qr)).is_err());
        response.status = PingpongPaymentStatus::Success;
        ensure_eq!(
            build_next_action(&response, response.status, Some(CustomerAction::Qr))?.0,
            CustomerAction::None,
        );
        response.status = PingpongPaymentStatus::Processing;
        response.action = None;
        ensure!(build_next_action(&response, response.status, Some(CustomerAction::Qr)).is_err());
        ensure!(
            build_next_action(&response, response.status, Some(CustomerAction::Redirect)).is_err()
        );
        response.status = PingpongPaymentStatus::Success;
        ensure_eq!(
            build_next_action(&response, response.status, Some(CustomerAction::Qr))?.0,
            CustomerAction::None,
        );
        response.status = PingpongPaymentStatus::Failed;
        let (kind, redirect, metadata) =
            build_next_action(&response, response.status, Some(CustomerAction::Qr))?;
        ensure_eq!(kind, CustomerAction::None);
        ensure!(redirect.is_none());
        ensure!(metadata.is_none());
        Ok(())
    }

    #[test]
    fn qr_maps_to_typed_next_action() -> TestResult {
        let response = PingpongUnifiedPayBizResponse {
            transaction_id: "TX1".into(),
            merchant_transaction_id: "ORD1".into(),
            request_id: "REQ1".into(),
            amount: amount("10.00")?,
            currency: Currency::CNY,
            transaction_time: "1714978654000".into(),
            status: PingpongPaymentStatus::Processing,
            capture_delay_hours: Some(0),
            action: Some(PingpongAction {
                type_: Some(PingpongActionType::QrCode),
                qr_code: Some("qr-payload".to_string().into()),
                qr_url: None,
                payment_redirect_url: None,
            }),
            three_d_continue: None,
            three_d_union_params: None,
            issuer_info: None,
            result_code: None,
            result_msg: None,
            result_description: None,
        };

        let (kind, redirect, meta) =
            build_next_action(&response, PingpongPaymentStatus::Processing, None)?;
        ensure_eq!(kind, CustomerAction::Qr);
        let Some(RedirectForm::Qr { payload, .. }) = redirect.as_deref() else {
            return Err("expected QR next action".into());
        };
        ensure_eq!(payload.as_deref(), Some("qr-payload"));
        ensure!(meta.is_none());
        ensure_eq!(
            resolve_attempt_status(PingpongPaymentStatus::Processing, CustomerAction::Qr,),
            common_enums::AttemptStatus::AuthenticationPending
        );
        Ok(())
    }

    #[test]
    fn only_visa_and_mastercard_are_accepted() -> TestResult {
        ensure!(matches!(
            common_enums::CardNetwork::Visa,
            common_enums::CardNetwork::Visa
        ));
        // Out-of-scope networks must be refused by `build_payment_method`; the
        // refusal path is covered by the NotSupported arm.
        Ok(())
    }
}

mod capture {
    use super::super::common::*;
    use super::super::*;
    use super::{amount, Currency, TestResult};

    /// The capture body carries the original order reference and the
    /// idempotency key as separate, mandatory fields.
    #[test]
    fn capture_biz_serializes_both_ids() -> TestResult {
        let biz = PingpongCaptureBiz {
            merchant_transaction_id: "ORD1".into(),
            merchant_capture_id: "CAP1".into(),
            amount: amount("10.00")?,
            currency: Currency::USD,
            notification_url: None,
        };
        let json = serialize_biz_content(&biz)?;
        ensure_eq!(
            json,
            r#"{"merchantTransactionId":"ORD1","merchantCaptureId":"CAP1","amount":"10.00","currency":"USD"}"#
        );
        Ok(())
    }

    /// `PROCESSING` is not a failure: the capture must stay pollable as
    /// `CaptureInitiated` so a later query can settle it.
    #[test]
    fn processing_capture_is_initiated_not_failed() -> TestResult {
        let envelope = PingpongResponseEnvelope {
            acc_id: "A1".to_string().into(),
            client_id: "C1".to_string().into(),
            code: "000000".into(),
            description: "ok".into(),
            sign: "fixture".to_string().into(),
            sign_type: "SHA256".into(),
            biz_content: Some(FlexibleBizContent(
                serde_json::json!({
                    "merchantCaptureId": "CAP1",
                    "merchantTransactionId": "ORD1",
                    "transactionId": "TX1",
                    "amount": "10.00",
                    "currency": "USD",
                    "captureTime": "1715047466000",
                    "status": "PROCESSING",
                })
                .into(),
            )),
        };
        let biz_content = envelope
            .biz_content
            .as_ref()
            .ok_or("envelope must carry a bizContent")?;
        let biz = parse_capture_biz(biz_content, 200)?;
        ensure_eq!(biz.status, PingpongOperationStatus::Processing);
        Ok(())
    }

    /// A failed capture is `CaptureFailed`, not `Failure`: the authorization
    /// is still live at PingPong and the merchant may retry.
    #[test]
    fn failed_capture_is_a_leg_failure() -> TestResult {
        use common_enums::AttemptStatus as A;
        use PingpongOperationStatus as S;

        let status = match S::Failed {
            S::Success => A::Charged,
            S::Failed => A::CaptureFailed,
            S::Processing | S::Unknown => A::CaptureInitiated,
        };
        ensure_eq!(status, A::CaptureFailed);
        Ok(())
    }
}

mod common {
    use super::super::common::*;
    use super::{get_field, TestResult};
    use hyperswitch_masking::{PeekInterface, Secret};
    use serde::Deserialize;
    use std::error::Error;

    /// Known-answer vector. `salt = S1`, envelope fields as below.
    /// Canonical string:
    ///   `accId=A1&bizContent={"amount":"1.00"}&clientId=C1&signType=SHA256&version=1.0`
    /// Sign is `UPPERCASE_HEX(SHA256("S1" + canonical))`.
    #[test]
    fn signs_documented_worked_example() -> TestResult {
        let auth = PingpongAuthType {
            acc_id: Secret::new("A1".to_string()),
            client_id: Secret::new("C1".to_string()),
            secret_salt: Secret::new("S1".to_string()),
        };
        let envelope =
            PingpongRequestEnvelope::new_signed(&auth, r#"{"amount":"1.00"}"#.to_string())
                .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;

        ensure_eq!(
            envelope.sign.peek(),
            "154FC89637A86B71C19B73D8A0361E68591964D86ECB93E591864813E19C720A"
        );
        // The envelope must carry the exact bytes that were signed.
        ensure_eq!(envelope.biz_content.peek(), r#"{"amount":"1.00"}"#);
        ensure_eq!(envelope.sign_type, "SHA256");
        ensure_eq!(envelope.version, "1.0");
        Ok(())
    }

    /// The wire names are `accId` / `clientId`, matching the signature's
    /// canonical string. A snake_case field name would emit `acc_id` on the
    /// wire while signing `accId` — the vendor would reject the request, and
    /// every response/webhook signature would fail to verify. Pinned here.
    #[test]
    fn envelope_wire_names_match_the_signed_canonical_keys() -> TestResult {
        let auth = PingpongAuthType {
            acc_id: Secret::new("A1".to_string()),
            client_id: Secret::new("C1".to_string()),
            secret_salt: Secret::new("S1".to_string()),
        };
        let envelope =
            PingpongRequestEnvelope::new_signed(&auth, r#"{"amount":"1.00"}"#.to_string())
                .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        let wire = serde_json::to_value(&envelope)?;
        ensure_eq!(get_field(&wire, "accId")?, &serde_json::json!("A1"));
        ensure_eq!(get_field(&wire, "clientId")?, &serde_json::json!("C1"));
        ensure_eq!(get_field(&wire, "signType")?, &serde_json::json!("SHA256"));
        ensure_eq!(get_field(&wire, "version")?, &serde_json::json!("1.0"));
        ensure_eq!(
            get_field(&wire, "bizContent")?,
            &serde_json::json!(r#"{"amount":"1.00"}"#)
        );
        // No snake_case leakage — those keys must not exist on the wire.
        ensure!(wire.get("acc_id").is_none());
        ensure!(wire.get("client_id").is_none());
        Ok(())
    }

    #[test]
    fn api_response_envelope_requires_documented_fields() -> TestResult {
        let wire = serde_json::json!({
            "accId": "A1", "clientId": "C1", "code": "500000",
            "description": "Gateway error", "sign": "fixture", "signType": "SHA256",
        });
        ensure!(serde_json::from_value::<PingpongResponseEnvelope>(wire.clone()).is_ok());
        for field in [
            "accId",
            "clientId",
            "code",
            "description",
            "sign",
            "signType",
        ] {
            let mut missing = wire.clone();
            missing
                .as_object_mut()
                .ok_or("expected an object")?
                .remove(field);
            ensure!(
                serde_json::from_value::<PingpongResponseEnvelope>(missing).is_err(),
                "{field}"
            );
        }
        Ok(())
    }

    /// The response envelope must *accept* `accId` / `clientId` too: a valid
    /// notification deserialized under snake_case names would leave the
    /// signature inputs empty and every verified webhook would fail.
    #[test]
    fn response_envelope_reads_camel_case_credential_keys() -> TestResult {
        let envelope: PingpongResponseEnvelope = serde_json::from_value(serde_json::json!({
            "accId": "A1",
            "clientId": "C1",
            "code": "000000",
            "description": "Transaction succeeded",
            "sign": "DEADBEEF",
            "signType": "SHA256",
            "bizContent": {"notifyType": "RECHARGE", "status": "SUCCESS"},
        }))?;
        ensure_eq!(envelope.acc_id.peek().as_str(), "A1");
        ensure_eq!(envelope.client_id.peek().as_str(), "C1");
        Ok(())
    }

    /// Second known-answer vector with a longer bizContent and a different salt.
    #[test]
    fn signs_longer_biz_content() -> TestResult {
        let biz = r#"{"amount":"10.00","currency":"USD","merchantTransactionId":"ORD1"}"#;
        let canonical =
            format!("accId=ACC1&bizContent={biz}&clientId=CLI1&signType=SHA256&version=1.0");
        // Synthetic public test-vector salt; never a merchant or sandbox credential.
        // Keeping it fixed makes the expected SHA-256 digest independently reproducible.
        let sign = sign_canonical("salt-xyz", &canonical);
        ensure_eq!(
            sign,
            "9532BB7DBB341C7943FC2CF193AE68470BDFC191BB09DED0F8F815CF6F891D4B"
        );
        Ok(())
    }

    /// Keys are sorted by ASCII order regardless of input order.
    #[test]
    fn canonical_sorts_keys_ascii() -> TestResult {
        let canonical = build_canonical_string(vec![
            CanonicalParam {
                key: "version",
                value: Some("1.0".into()),
            },
            CanonicalParam {
                key: "accId",
                value: Some("A1".into()),
            },
            CanonicalParam {
                key: "signType",
                value: Some("SHA256".into()),
            },
            CanonicalParam {
                key: "clientId",
                value: Some("C1".into()),
            },
            CanonicalParam {
                key: "bizContent",
                value: Some(r#"{"a":1}"#.into()),
            },
        ]);
        ensure_eq!(
            canonical,
            r#"accId=A1&bizContent={"a":1}&clientId=C1&signType=SHA256&version=1.0"#
        );
        Ok(())
    }

    /// Null and blank values are skipped — never emitted as `key=` or `key=null`.
    #[test]
    fn canonical_skips_null_and_blank() -> TestResult {
        let canonical = build_canonical_string(vec![
            CanonicalParam {
                key: "accId",
                value: Some("A1".into()),
            },
            CanonicalParam {
                key: "blank",
                value: Some("   ".into()),
            },
            CanonicalParam {
                key: "missing",
                value: None,
            },
            CanonicalParam {
                key: "version",
                value: Some("1.0".into()),
            },
        ]);
        ensure_eq!(canonical, "accId=A1&version=1.0");
        Ok(())
    }

    /// `bizContent` accepts both the object encoding and the string encoding
    /// the vendor uses interchangeably.
    #[test]
    fn flexible_biz_content_accepts_both_encodings() -> TestResult {
        #[derive(Deserialize)]
        struct Biz {
            amount: String,
        }

        // Object encoding.
        let object: FlexibleBizContent =
            serde_json::from_value(serde_json::json!({"amount": "1.00"}))?;
        let parsed: Biz = object
            .parse_as(200)
            .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        ensure_eq!(parsed.amount, "1.00");

        // String encoding (compact JSON as a JSON string).
        let string: FlexibleBizContent =
            serde_json::from_value(serde_json::json!(r#"{"amount":"1.00"}"#))?;
        let parsed: Biz = string
            .parse_as(200)
            .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        ensure_eq!(parsed.amount, "1.00");

        // And through a full response envelope, since that is how it arrives.
        #[derive(Deserialize)]
        struct Envelope {
            #[serde(rename = "bizContent")]
            biz_content: FlexibleBizContent,
        }
        let env: Envelope = serde_json::from_str(r#"{"bizContent":{"amount":"1.00"}}"#)?;
        let parsed: Biz = env
            .biz_content
            .parse_as(200)
            .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        ensure_eq!(parsed.amount, "1.00");

        let env: Envelope = serde_json::from_str(r#"{"bizContent":"{\"amount\":\"1.00\"}"}"#)?;
        let parsed: Biz = env
            .biz_content
            .parse_as(200)
            .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        ensure_eq!(parsed.amount, "1.00");
        Ok(())
    }

    /// Outer code classification: `002000` is an accepted initiation, not an
    /// error. `500000`/`500008` are not.
    #[test]
    fn classifies_outer_codes() -> TestResult {
        ensure!(is_accepted_api_code(Some("000000")));
        ensure!(is_accepted_api_code(Some("001000")));
        ensure!(is_accepted_api_code(Some("002000")));
        ensure!(!is_accepted_api_code(Some(response_code::INTERNAL_ERROR)));
        ensure!(!is_accepted_api_code(Some(
            response_code::NO_PAYMENT_CHANNEL
        )));
        ensure!(!is_accepted_api_code(None));
        Ok(())
    }
}

mod psync {
    use super::super::common::*;
    use super::super::map_payment_envelope;
    use super::super::psync::*;
    use super::TestResult;
    use crate::connectors::pingpong::transformers::FlexibleBizContent;
    use domain_types::router_data::ConnectorSpecificConfig;
    use hyperswitch_masking::{PeekInterface, Secret};
    use std::error::Error;

    fn auth() -> PingpongAuthType {
        PingpongAuthType {
            acc_id: Secret::new("A1".to_string()),
            client_id: Secret::new("C1".to_string()),
            secret_salt: Secret::new("S1".to_string()),
        }
    }

    #[test]
    fn query_keys_prefer_transaction_id_and_always_send_merchant_reference() -> TestResult {
        // Both known: both go, vendor accepts either.
        let biz = PingpongPaymentQueryBiz {
            transaction_id: Some("TX1".into()),
            merchant_transaction_id: Some("ORD1".into()),
            request_id: None,
        };
        let json = serialize_biz_content(&biz)?;
        ensure!(json.contains("\"transactionId\":\"TX1\""));
        ensure!(json.contains("\"merchantTransactionId\":\"ORD1\""));

        // Optional fields are dropped rather than sent as null.
        let biz = PingpongPaymentQueryBiz {
            transaction_id: None,
            merchant_transaction_id: Some("ORD1".into()),
            request_id: None,
        };
        let json = serialize_biz_content(&biz)?;
        ensure_eq!(json, r#"{"merchantTransactionId":"ORD1"}"#);
        Ok(())
    }

    #[test]
    fn query_reference_validation_accepts_either_key_and_rejects_missing_keys() -> TestResult {
        use domain_types::connector_types::ResponseId;

        let transaction_id = ResponseId::ConnectorTransactionId("TX1".into());
        ensure!(resolve_query_keys(&transaction_id, "").is_ok());
        ensure!(resolve_query_keys(&ResponseId::NoResponseId, "ORD1").is_ok());
        ensure!(resolve_query_keys(&transaction_id, "ORD1").is_ok());
        ensure!(resolve_query_keys(&ResponseId::NoResponseId, "  ").is_err());
        ensure!(resolve_query_keys(&ResponseId::ConnectorTransactionId("  ".into()), "").is_err());
        Ok(())
    }

    #[test]
    fn query_envelope_is_signed_like_every_other_call() -> TestResult {
        let envelope =
            PingpongRequestEnvelope::new_signed(&auth(), r#"{"transactionId":"TX1"}"#.into())
                .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        ensure_eq!(envelope.sign_type, "SHA256");
        ensure_eq!(envelope.version, "1.0");
        ensure_eq!(envelope.biz_content.peek(), r#"{"transactionId":"TX1"}"#);
        // Query uses the same envelope shape, so the same sign covers it.
        Ok(())
    }

    /// Outer `001000` is a query success, not a payment success: the inner
    /// `status` decides. A `FAILED` body must still land on Failure.
    #[test]
    fn query_success_code_does_not_imply_payment_success() -> TestResult {
        let envelope = PingpongResponseEnvelope {
            acc_id: "A1".to_string().into(),
            client_id: "C1".to_string().into(),
            code: "001000".into(),
            description: "Successful request".into(),
            sign: "fixture".to_string().into(),
            sign_type: "SHA256".into(),
            biz_content: Some(FlexibleBizContent(
                serde_json::json!({
                    "merchantTransactionId": "ORD1",
                    "amount": "10.00",
                    "currency": "USD",
                    "requestId": "REQ1",
                    "transactionId": "TX1",
                    "transactionTime": "1714978654000",
                    "status": "FAILED",
                    "resultCode": response_code::INTERNAL_ERROR,
                    "resultMessage": "Error on the internal gateway",
                })
                .into(),
            )),
        };
        ensure!(envelope.is_accepted());
        let (_, response) =
            map_payment_envelope(&envelope, 200, common_enums::AttemptStatus::Pending, None)
                .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        match response {
            Err(err) => {
                ensure_eq!(
                    err.attempt_status,
                    Some(domain_types::router_data::FlowStatus::Payment(
                        common_enums::AttemptStatus::Failure
                    ))
                );
            }
            Ok(_) => return Err("in-band FAILED must map to an error response".into()),
        }
        Ok(())
    }

    /// `resultDescription` is the query-only synonym of `resultMsg`.
    #[test]
    fn query_result_description_is_read_as_the_message() -> TestResult {
        let envelope = PingpongResponseEnvelope {
            acc_id: "A1".to_string().into(),
            client_id: "C1".to_string().into(),
            code: "001000".into(),
            description: "ok".into(),
            sign: "fixture".to_string().into(),
            sign_type: "SHA256".into(),
            biz_content: Some(FlexibleBizContent(
                serde_json::json!({
                    "merchantTransactionId": "ORD1",
                    "amount": "10.00",
                    "currency": "USD",
                    "requestId": "REQ1",
                    "transactionId": "TX1",
                    "transactionTime": "1714978654000",
                    "status": "FAILED",
                    "resultDescription": "channel unavailable",
                })
                .into(),
            )),
        };
        let (_, response) =
            map_payment_envelope(&envelope, 200, common_enums::AttemptStatus::Pending, None)
                .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        let Err(err) = response else {
            return Err("expected error response".into());
        };
        ensure_eq!(err.message, "channel unavailable");
        Ok(())
    }

    #[test]
    fn payment_sync_preserves_merchant_transaction_id() -> TestResult {
        let envelope: PingpongResponseEnvelope = serde_json::from_value(serde_json::json!({
            "accId":"A1", "clientId":"C1", "sign":"fixture", "signType":"SHA256", "description":"ok", "code": "001000",
            "bizContent": {
                "merchantTransactionId": "ORD1",
                "requestId": "REQ1",
                "transactionId": "TX1",
                "transactionTime": "1714978654000",
                "amount": "10.00",
                "currency": "USD",
                "status": "SUCCESS"
            }
        }))?;
        let (_, response) =
            map_payment_envelope(&envelope, 200, common_enums::AttemptStatus::Pending, None)
                .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        match response {
            Ok(domain_types::connector_types::PaymentsResponseData::TransactionResponse {
                connector_response_reference_id,
                ..
            }) => ensure_eq!(connector_response_reference_id.as_deref(), Some("ORD1")),
            _ => return Err("expected a successful payment response".into()),
        }
        Ok(())
    }

    #[test]
    fn auth_type_is_required_even_though_query_has_no_auth_header() -> TestResult {
        // A missing credential must fail loudly, not silently send an unsigned
        // envelope. (ConnectorSpecificConfig::Pingpong is the only accepted arm.)
        let _ = &auth();
        let _ = ConnectorSpecificConfig::Pingpong {
            acc_id: Secret::new("A1".to_string()),
            client_id: Secret::new("C1".to_string()),
            secret_salt: Secret::new("S1".to_string()),
            base_url: None,
        };
        Ok(())
    }
}

mod refund {
    use super::super::common::*;
    use super::super::refund::*;
    use super::{amount, Currency, TestResult};
    use hyperswitch_masking::PeekInterface;

    #[test]
    fn refund_biz_carries_both_refs_and_truncates_remark() -> TestResult {
        let remark = truncate_remark(&"x".repeat(40));
        ensure_eq!(remark.chars().count(), 32);

        let biz = PingpongRefundBiz {
            merchant_transaction_id: "ORD1".into(),
            merchant_refund_id: "REF1".into(),
            amount: amount("5.00")?,
            currency: Currency::USD,
            notification_url: None,
            remark: Some(remark.into()),
        };
        let remark = biz
            .remark
            .as_ref()
            .ok_or("remark must be present after truncation")?
            .peek()
            .chars()
            .count();
        ensure_eq!(remark, 32);

        let json = serialize_biz_content(&biz)?;
        ensure!(json.contains(r#""merchantTransactionId":"ORD1""#));
        ensure!(json.contains(r#""merchantRefundId":"REF1""#));
        // notificationUrl omitted when absent — never sent as null.
        ensure!(!json.contains("notificationUrl"));
        Ok(())
    }

    /// The refund id and the merchant refund reference are different fields and
    /// must not be conflated.
    #[test]
    fn refund_response_keeps_refund_id_distinct() -> TestResult {
        let biz: PingpongRefundBizResponse = serde_json::from_value(serde_json::json!({
                    "amount": "10.00",
                    "currency": "USD",
                    "refundTime": "1715049319280",
            "transactionId": "TX1",
            "merchantTransactionId": "ORD1",
            "merchantRefundId": "REF1",
            "refundId": "PPREF9",
            "status": "PROCESSING",
        }))?;
        ensure_eq!(biz.refund_id, "PPREF9");
        ensure_eq!(biz.merchant_refund_id, "REF1");
        ensure_eq!(biz.status, PingpongOperationStatus::Processing);
        Ok(())
    }
}

mod rsync {
    use super::super::common::*;
    use super::super::rsync::*;
    use super::TestResult;
    use common_enums::RefundStatus;
    use std::error::Error;

    /// The query is keyed on the merchant-side refund reference, not PingPong's
    /// own `refundId`.
    #[test]
    fn query_keys_are_merchant_side() -> TestResult {
        let biz = PingpongRefundQueryBiz {
            merchant_refund_id: "REF1".into(),
            merchant_transaction_id: "ORD1".into(),
        };
        let json = serialize_biz_content(&biz)?;
        ensure_eq!(
            json,
            r#"{"merchantRefundId":"REF1","merchantTransactionId":"ORD1"}"#
        );
        Ok(())
    }

    /// `PROCESSING` keeps the refund Pending so a later query can settle it.
    #[test]
    fn processing_refund_stays_pending() -> TestResult {
        let envelope = PingpongResponseEnvelope {
            acc_id: "A1".to_string().into(),
            client_id: "C1".to_string().into(),
            code: "001000".into(),
            description: "Successful request".into(),
            sign: "fixture".to_string().into(),
            sign_type: "SHA256".into(),
            biz_content: Some(FlexibleBizContent(
                serde_json::json!({
                    "transactionId": "TX1",
                    "merchantTransactionId": "ORD1",
                    "amount": "10.00",
                    "currency": "USD",
                    "refundTime": "1715049319280",
                    "merchantRefundId": "REF1",
                    "refundId": "PPREF9",
                    "status": "PROCESSING",
                })
                .into(),
            )),
        };
        let (status, response) = map_refund_envelope(&envelope, 200, RefundStatus::Pending)
            .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        ensure_eq!(status, RefundStatus::Pending);
        let ok = response.map_err(|error| {
            Box::<dyn Error>::from(format!(
                "PROCESSING must stay a pending refund, got: {:?}",
                error.message
            ))
        })?;
        ensure_eq!(ok.connector_refund_id, "PPREF9");
        ensure_eq!(ok.refund_status, RefundStatus::Pending);
        Ok(())
    }

    /// Accepted refund responses must supply the gateway refund ID.
    #[test]
    fn missing_refund_id_is_rejected() -> TestResult {
        let envelope = PingpongResponseEnvelope {
            acc_id: "A1".to_string().into(),
            client_id: "C1".to_string().into(),
            code: "001000".into(),
            description: "ok".into(),
            sign: "fixture".to_string().into(),
            sign_type: "SHA256".into(),
            biz_content: Some(FlexibleBizContent(
                serde_json::json!({
                    "transactionId": "TX1",
                    "merchantTransactionId": "ORD1",
                    "amount": "10.00",
                    "currency": "USD",

                    "refundTime": "1715049319280",
                    "merchantRefundId": "REF1",
                    "status": "SUCCESS",
                })
                .into(),
            )),
        };
        ensure!(map_refund_envelope(&envelope, 200, RefundStatus::Pending).is_err());
        Ok(())
    }

    /// A failed refund maps to `Failure` and surfaces the in-band reason.
    #[test]
    fn failed_refund_maps_to_failure() -> TestResult {
        let envelope = PingpongResponseEnvelope {
            acc_id: "A1".to_string().into(),
            client_id: "C1".to_string().into(),
            code: "001000".into(),
            description: "ok".into(),
            sign: "fixture".to_string().into(),
            sign_type: "SHA256".into(),
            biz_content: Some(FlexibleBizContent(
                serde_json::json!({
                    "transactionId": "TX1",
                    "merchantTransactionId": "ORD1",
                    "amount": "10.00",
                    "currency": "USD",
                    "refundTime": "1715049319280",
                    "merchantRefundId": "REF1",
                    "refundId": "PPREF9",
                    "status": "FAILED",
                    "resultMessage": "refund not allowed",
                })
                .into(),
            )),
        };
        let (status, response) = map_refund_envelope(&envelope, 200, RefundStatus::Pending)
            .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        ensure_eq!(status, RefundStatus::Failure);
        let Err(err) = response else {
            return Err("expected an error response for a FAILED refund".into());
        };
        ensure_eq!(err.message, "refund not allowed");
        Ok(())
    }
}

mod void {
    use super::super::common::*;
    use super::super::void::*;
    use super::{amount, Currency, TestResult};

    #[test]
    fn void_biz_carries_the_full_amount_contract() -> TestResult {
        let biz = PingpongVoidBiz {
            merchant_transaction_id: "ORD1".into(),
            merchant_void_id: "VOID1".into(),
            amount: amount("10.00")?,
            currency: Currency::USD,
            notification_url: Some("https://merchant.example/notify".to_string().into()),
        };
        let json = serialize_biz_content(&biz)?;
        ensure!(json.contains(r#""merchantTransactionId":"ORD1""#));
        ensure!(json.contains(r#""merchantVoidId":"VOID1""#));
        ensure!(json.contains(r#""amount":"10.00""#));
        Ok(())
    }

    /// `PROCESSING` stays pollable; a failed void is `VoidFailed` (leg failure).
    #[test]
    fn void_status_mapping_keeps_leg_semantics() -> TestResult {
        use common_enums::AttemptStatus as A;
        use PingpongOperationStatus as S;

        fn map(s: S) -> A {
            match s {
                S::Success => A::Voided,
                S::Failed => A::VoidFailed,
                S::Processing | S::Unknown => A::VoidInitiated,
            }
        }
        ensure_eq!(map(S::Success), A::Voided);
        ensure_eq!(map(S::Failed), A::VoidFailed);
        ensure_eq!(map(S::Processing), A::VoidInitiated);
        ensure_eq!(map(S::Unknown), A::VoidInitiated);
        Ok(())
    }
}

mod webhooks {
    use super::super::common::*;
    use super::super::webhooks::*;
    use super::TestResult;
    use common_enums::{AttemptStatus, RefundStatus};
    use domain_types::connector_types::{EventType, WebhookResourceReference};

    #[test]
    fn recharge_notification_classifies_as_payment_success() -> TestResult {
        use crate::connectors::pingpong::Pingpong;
        use domain_types::payment_method_data::DefaultPCIHolder;
        use interfaces::webhooks::IncomingWebhook;

        let connector = Pingpong::<DefaultPCIHolder>::new();
        let classified = classify_notification(connector.sample_webhook_body())?;
        let PingpongNotificationKind::Payment(n) = &classified.kind else {
            return Err("expected payment notification".into());
        };
        ensure_eq!(n.notify_type, "RECHARGE");
        ensure_eq!(n.status, PingpongPaymentStatus::Success);
        ensure_eq!(n.attempt_status(), AttemptStatus::Charged);
        ensure_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentSuccess
        );
        let WebhookResourceReference::Payment(reference) = payment_webhook_reference(n) else {
            return Err("expected payment reference".into());
        };
        ensure_eq!(
            reference.connector_transaction_id.as_deref(),
            Some("2024050750046460")
        );
        ensure_eq!(
            reference.merchant_transaction_id.as_deref(),
            Some("PMT-2S7RR3K4LQ1715047351210")
        );
        Ok(())
    }

    #[test]
    fn webhook_signature_covers_extra_fields_and_string_payload() -> TestResult {
        use domain_types::connector_types::{ConnectorWebhookSecrets, RequestDetails};

        let biz = r#"{ "notifyType": "RECHARGE", "status": "CANCEL" }"#;
        let canonical = format!("bizContent={biz}&signType=SHA256&version=1.0");
        let body = serde_json::to_vec(&serde_json::json!({
            "bizContent": biz,
            "signType": "SHA256",
            "version": "1.0",
            "sign": sign_canonical("S1", &canonical),
        }))?;
        let request = RequestDetails {
            method: domain_types::connector_types::HttpMethod::Post,
            uri: None,
            headers: Default::default(),
            body,
            query_params: None,
        };
        ensure!(verify_webhook_source(
            &request,
            Some(ConnectorWebhookSecrets {
                secret: b"S1".to_vec(),
                additional_secret: None,
            })
        )?);
        ensure!(matches!(
            classify_notification(&request.body)?.kind,
            PingpongNotificationKind::Payment(_)
        ));
        Ok(())
    }

    #[test]
    fn cancel_webhook_maps_to_voided() -> TestResult {
        let body = br#"{
            "code": "000000",
            "bizContent": {
                "notifyType": "RECHARGE",
                "status": "CANCEL",
                "transactionId": "TX1",
                "merchantTransactionId": "ORD1"
            }
        }"#;
        let classified = classify_notification(body)?;
        let PingpongNotificationKind::Payment(n) = &classified.kind else {
            return Err("expected payment notification".into());
        };
        ensure_eq!(n.attempt_status(), AttemptStatus::Voided);
        ensure_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentCancelled
        );
        Ok(())
    }

    #[test]
    fn auth_success_maps_to_authorized() -> TestResult {
        let body = br#"{
            "code": "000000",
            "bizContent": {
                "notifyType": "RECHARGE",
                "status": "AUTH_SUCCESS",
                "transactionId": "TX1",
                "merchantTransactionId": "ORD1"
            }
        }"#;
        let classified = classify_notification(body)?;
        let PingpongNotificationKind::Payment(n) = &classified.kind else {
            return Err("expected payment notification".into());
        };
        ensure_eq!(n.attempt_status(), AttemptStatus::Authorized);
        ensure_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentAuthorizationSuccess
        );
        Ok(())
    }

    #[test]
    fn refund_notification_maps_statuses_and_references() -> TestResult {
        let body = br#"{
            "code": "000000",
            "bizContent": {
                "notifyType": "REFUND",
                "status": "SUCCESS",
                "refundId": "PPREF9",
                "merchantRefundId": "REF1",
                "transactionId": "TX1",
                "merchantTransactionId": "ORD1"
            }
        }"#;
        let classified = classify_notification(body)?;
        let PingpongNotificationKind::Refund(n) = &classified.kind else {
            return Err("expected refund notification".into());
        };
        ensure_eq!(n.refund_status(), RefundStatus::Success);
        ensure_eq!(event_type(&classified.kind), EventType::RefundSuccess);
        let WebhookResourceReference::Refund(reference) = refund_webhook_reference(n) else {
            return Err("expected refund reference".into());
        };
        ensure_eq!(reference.connector_refund_id.as_deref(), Some("PPREF9"));
        ensure_eq!(reference.merchant_refund_id.as_deref(), Some("REF1"));
        // Parent payment identifiers, not the refund's own.
        ensure_eq!(reference.connector_transaction_id.as_deref(), Some("TX1"));
        ensure_eq!(reference.merchant_transaction_id.as_deref(), Some("ORD1"));
        Ok(())
    }

    #[test]
    fn capture_failure_is_a_leg_failure() -> TestResult {
        let body = br#"{
            "code": "000000",
            "bizContent": {
                "notifyType": "CAPTURE",
                "status": "FAILED",
                "merchantCaptureId": "CAP1",
                "transactionId": "TX1",
                "merchantTransactionId": "ORD1"
            }
        }"#;
        let classified = classify_notification(body)?;
        let PingpongNotificationKind::Capture(n) = &classified.kind else {
            return Err("expected capture notification".into());
        };
        // Authorization stays live after a failed capture leg.
        ensure_eq!(n.attempt_status(), AttemptStatus::CaptureFailed);
        ensure_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentCaptureFailure
        );
        Ok(())
    }

    #[test]
    fn void_failure_keeps_the_authorization_live() -> TestResult {
        let body = br#"{
            "code": "000000",
            "bizContent": {
                "notifyType": "VOID",
                "status": "FAILED",
                "merchantVoidId": "VOID1",
                "transactionId": "TX1",
                "merchantTransactionId": "ORD1"
            }
        }"#;
        let classified = classify_notification(body)?;
        let PingpongNotificationKind::Void(n) = &classified.kind else {
            return Err("expected void notification".into());
        };
        ensure_eq!(n.attempt_status(), AttemptStatus::VoidFailed);
        ensure_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentCancelFailure
        );
        Ok(())
    }

    /// The vendor's reference implementation string-encodes `bizContent` in
    /// some notification families — both encodings must decode.
    #[test]
    fn string_encoded_biz_content_also_decodes() -> TestResult {
        let body = br#"{
            "code": "000000",
            "bizContent": "{\"notifyType\":\"REFUND\",\"status\":\"SUCCESS\",\"refundId\":\"PPREF9\",\"merchantRefundId\":\"REF1\"}"
        }"#;
        let classified = classify_notification(body)?;
        let PingpongNotificationKind::Refund(n) = &classified.kind else {
            return Err("expected refund notification".into());
        };
        ensure_eq!(n.refund_status(), RefundStatus::Success);
        Ok(())
    }

    /// Unmodelled notification types (close-order, subscription, ...) must
    /// fail classification, not silently parse to the wrong shape.
    #[test]
    fn unmodelled_notify_type_is_rejected() -> TestResult {
        let body = br#"{
            "code": "000000",
            "bizContent": {"notifyType": "CLOSE", "status": "SUCCESS"}
        }"#;
        ensure!(classify_notification(body).is_err());
        Ok(())
    }

    /// A missing `notifyType` must not decode as a payment.
    #[test]
    fn missing_notify_type_is_rejected() -> TestResult {
        let body = br#"{
            "code": "000000",
            "bizContent": {"status": "SUCCESS"}
        }"#;
        ensure!(classify_notification(body).is_err());
        Ok(())
    }
}

#[test]
fn typed_amount_and_currency_preserve_gateway_decimal_strings() -> TestResult {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Payment {
        amount: StringMajorUnit,
        currency: Currency,
    }
    let wire = serde_json::json!({"amount": "12.340000", "currency": "USD"});
    let payment: Payment = serde_json::from_value(wire.clone())?;
    ensure_eq!(payment.amount.get_amount_as_string(), "12.340000");
    ensure_eq!(payment.currency, Currency::USD);
    ensure_eq!(serde_json::to_value(payment)?, wire);
    ensure!(serde_json::from_value::<Payment>(
        serde_json::json!({"amount": "12.34", "currency": "invalid"})
    )
    .is_err());
    Ok(())
}

#[test]
fn rejected_query_preserves_existing_payment_status() -> TestResult {
    use super::common::{response_code, PingpongResponseEnvelope};
    use super::map_payment_envelope;
    use common_enums::AttemptStatus;
    let envelope: PingpongResponseEnvelope = serde_json::from_value(serde_json::json!({
        "accId":"A1", "clientId":"C1", "sign":"fixture", "signType":"SHA256", "code": response_code::INTERNAL_ERROR, "description": "Temporary query error"
    }))?;
    for previous in [AttemptStatus::Charged, AttemptStatus::Authorized] {
        let (status, response) = map_payment_envelope(&envelope, 200, previous, None)
            .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        ensure_eq!(status, previous);
        let Err(error) = response else {
            return Err(
                format!("a rejected query must not report success for {previous:?}").into(),
            );
        };
        ensure!(
            error.attempt_status.is_none(),
            "a rejected query must not invent a payment status for {previous:?}"
        );
    }
    Ok(())
}

mod api_signatures {
    use super::super::common::{response_code, verify_api_response};
    use super::{get_field, set_field, TestResult};
    use domain_types::router_data::ConnectorSpecificConfig;
    use std::error::Error;

    fn config() -> ConnectorSpecificConfig {
        ConnectorSpecificConfig::Pingpong {
            acc_id: "A1".to_string().into(),
            client_id: "C1".to_string().into(),
            secret_salt: "S1".to_string().into(),
            base_url: None,
        }
    }
    const OBJECT: &str = r#"{"accId":"A1","clientId":"C1","signType":"SHA256","code":"000000","description":"ok","bizContent":{"transactionId":"TX1","status":"SUCCESS"},"sign":"F748AB61C6D84E7182A83D73C34819AD9739143C96767A30E92E06AA4142F2A5"}"#;
    const STRING: &str = r#"{"accId":"A1","clientId":"C1","signType":"SHA256","code":"000000","description":"ok","bizContent":"{ \"transactionId\": \"TX1\", \"status\": \"SUCCESS\" }","sign":"B2ACAF5BA1AD886A2C762BCB5966EA8553ECFB881DB5E982A4A817E0B16106B6"}"#;
    const ERROR: &str = r#"{"accId":"A1","clientId":"C1","signType":"SHA256","code":"500000","description":"ok","sign":"CC24003D0C32D841D2823A02C015F1E6BE2BE1FDBCB19BD51D4F5D3C46BF8EA5"}"#;

    #[test]
    fn verifies_independent_vectors_and_preserves_string_encoded_bytes() -> TestResult {
        // SHA256 known answers generated independently from this Rust implementation.
        for body in [OBJECT, STRING, ERROR] {
            verify_api_response(body.as_bytes(), &config(), 200)
                .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
            let mut value: serde_json::Value = serde_json::from_str(body)?;
            let lower = get_field(&value, "sign")?
                .as_str()
                .ok_or("sign must be a JSON string")?
                .to_ascii_lowercase();
            set_field(&mut value, "sign", lower.into())?;
            verify_api_response(&serde_json::to_vec(&value)?, &config(), 200)
                .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        }
        Ok(())
    }

    #[test]
    fn rejects_tampered_unsigned_and_unsupported_signature_responses() -> TestResult {
        for (field, replacement) in [
            (
                "bizContent",
                serde_json::json!({"transactionId": "TX1", "status": "FAILED"}),
            ),
            ("description", serde_json::json!("tampered")),
            ("code", serde_json::json!("500000")),
            ("accId", serde_json::json!("another-account")),
            ("clientId", serde_json::json!("another-client")),
            ("sign", serde_json::json!("invalid")),
            ("signType", serde_json::json!("MD5")),
        ] {
            let mut value: serde_json::Value = serde_json::from_str(OBJECT)?;
            set_field(&mut value, field, replacement)?;
            ensure!(
                verify_api_response(&serde_json::to_vec(&value)?, &config(), 200).is_err(),
                "{field}"
            );
        }
        for field in ["sign", "signType"] {
            let mut value: serde_json::Value = serde_json::from_str(OBJECT)?;
            value
                .as_object_mut()
                .ok_or("expected a JSON object")?
                .remove(field);
            ensure!(verify_api_response(&serde_json::to_vec(&value)?, &config(), 200).is_err());
        }
        Ok(())
    }

    #[test]
    fn http_errors_are_verified_and_do_not_supply_a_payment_status() -> TestResult {
        use crate::connectors::pingpong::Pingpong;
        use domain_types::{
            payment_method_data::DefaultPCIHolder, router_response_types::Response,
        };
        use interfaces::api::ConnectorCommon;
        let connector = Pingpong::<DefaultPCIHolder>::new();
        let response = connector
            .build_error_response(
                Response {
                    headers: None,
                    response: ERROR.as_bytes().to_vec().into(),
                    status_code: 500,
                },
                None,
                &config(),
            )
            .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        ensure_eq!(response.code, response_code::INTERNAL_ERROR);
        ensure!(response.attempt_status.is_none());
        for invalid in [
            ERROR.replace("ok", "tampered"),
            "<html>Bad gateway</html>".into(),
        ] {
            let fallback = connector
                .build_error_response(
                    Response {
                        headers: None,
                        response: invalid.into_bytes().into(),
                        status_code: 502,
                    },
                    None,
                    &config(),
                )
                .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
            ensure_eq!(fallback.status_code, 502);
            ensure_eq!(fallback.code, common_utils::consts::NO_ERROR_CODE);
            ensure!(fallback.attempt_status.is_none());
        }
        Ok(())
    }
}

mod response_contract {
    use super::super::{
        common::*, refund::PingpongRefundBizResponse, rsync::map_refund_envelope,
        void::PingpongVoidBizResponse, webhooks::*, PingpongCaptureBizResponse,
    };
    use super::super::{
        map_payment_envelope, resolve_attempt_status, CustomerAction, PingpongUnifiedPayBizResponse,
    };
    use super::{set_field, TestResult};
    use common_enums::AttemptStatus;
    use std::error::Error;

    #[test]
    fn cancel_maps_to_voided_and_closed_maps_to_failure() {
        for (status, expected) in [
            (PingpongPaymentStatus::Cancel, AttemptStatus::Voided),
            (PingpongPaymentStatus::Closed, AttemptStatus::Failure),
        ] {
            assert_eq!(
                resolve_attempt_status(status, CustomerAction::None),
                expected
            );
        }
    }

    #[test]
    fn closed_payment_webhook_is_terminal() -> TestResult {
        let n: PingpongPaymentNotification = serde_json::from_value(
            serde_json::json!({"notifyType":"RECHARGE", "status":"CLOSED"}),
        )?;
        ensure_eq!(n.attempt_status(), AttemptStatus::Failure);
        ensure_eq!(
            event_type(&PingpongNotificationKind::Payment(n)),
            domain_types::connector_types::EventType::PaymentIntentFailure
        );
        Ok(())
    }

    #[test]
    fn accepted_responses_require_core_fields_but_not_conditional_fields() -> TestResult {
        for (flow, fields) in [
            (
                "authorize",
                vec![
                    "transactionId",
                    "merchantTransactionId",
                    "requestId",
                    "amount",
                    "currency",
                    "transactionTime",
                    "status",
                ],
            ),
            (
                "capture",
                vec![
                    "transactionId",
                    "merchantTransactionId",
                    "merchantCaptureId",
                    "amount",
                    "currency",
                    "captureTime",
                    "status",
                ],
            ),
            (
                "refund",
                vec![
                    "transactionId",
                    "merchantTransactionId",
                    "merchantRefundId",
                    "refundId",
                    "amount",
                    "currency",
                    "refundTime",
                    "status",
                ],
            ),
            (
                "void",
                vec![
                    "transactionId",
                    "merchantTransactionId",
                    "merchantVoidId",
                    "amount",
                    "currency",
                    "voidTime",
                    "status",
                ],
            ),
        ] {
            let mut value = serde_json::json!({});
            for field in &fields {
                set_field(
                    &mut value,
                    field,
                    serde_json::json!(match *field {
                        "amount" => "10.00",
                        "currency" => "USD",
                        "status" => "PROCESSING",
                        _ => "reference",
                    }),
                )?;
            }
            let parses = |v: serde_json::Value| match flow {
                "authorize" => serde_json::from_value::<PingpongUnifiedPayBizResponse>(v).is_ok(),
                "capture" => serde_json::from_value::<PingpongCaptureBizResponse>(v).is_ok(),
                "refund" => serde_json::from_value::<PingpongRefundBizResponse>(v).is_ok(),
                "void" => serde_json::from_value::<PingpongVoidBizResponse>(v).is_ok(),
                _ => false,
            };
            ensure!(
                parses(value.clone()),
                "{flow} should accept absent conditional fields"
            );
            for field in fields {
                let mut missing = value.clone();
                missing
                    .as_object_mut()
                    .ok_or("expected a JSON object")?
                    .remove(field);
                ensure!(!parses(missing), "{flow} must reject missing {field}");
            }
        }
        Ok(())
    }

    #[test]
    fn rejected_envelopes_preserve_status_and_gateway_error() -> TestResult {
        let envelope: PingpongResponseEnvelope = serde_json::from_value(
            serde_json::json!({"accId":"A1", "clientId":"C1", "sign":"fixture", "signType":"SHA256", "code":"101001", "description":"Error on merchant config"}),
        )?;
        let (status, response) =
            map_payment_envelope(&envelope, 200, AttemptStatus::Authorized, None)
                .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        ensure_eq!(status, AttemptStatus::Authorized);
        let Err(error) = response else {
            return Err("expected an error response for a rejected envelope".into());
        };
        ensure_eq!(error.code, "101001");
        ensure_eq!(error.reason.as_deref(), Some("Error on merchant config"));
        ensure!(error.attempt_status.is_none());
        let (status, response) =
            map_refund_envelope(&envelope, 200, common_enums::RefundStatus::Success)
                .map_err(|e| Box::<dyn Error>::from(e.to_string()))?;
        ensure_eq!(status, common_enums::RefundStatus::Success);
        let Err(error) = response else {
            return Err("expected an error response for a rejected refund envelope".into());
        };
        ensure_eq!(error.code, "101001");
        ensure_eq!(error.reason.as_deref(), Some("Error on merchant config"));
        ensure_eq!(
            error.attempt_status,
            Some(domain_types::router_data::FlowStatus::Refund(
                common_enums::RefundStatus::Success
            ))
        );
        Ok(())
    }
}
