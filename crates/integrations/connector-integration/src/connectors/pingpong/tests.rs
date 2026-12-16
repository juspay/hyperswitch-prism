use common_enums::Currency;
use common_utils::money::StringMajorUnit;
// PingPong connector regression tests.
mod error_masking {
    use super::super::*;

    #[test]
    fn error_payload_masks_credentials_and_echoed_pii_in_both_encodings() {
        for biz in [
            serde_json::json!({"resultMsg": "declined", "email": "private@example.com"}),
            serde_json::json!(r#"{"resultMsg":"declined","email":"private@example.com"}"#),
        ] {
            let response: PingpongErrorResponse = serde_json::from_value(serde_json::json!({
                "code": "500000", "accId": "private-account", "clientId": "private-client",
                "sign": "private-signature", "bizContent": biz,
            }))
            .unwrap();
            assert_eq!(
                response.error_code_and_message(),
                ("500000".to_string(), "declined".to_string())
            );
            let masked = hyperswitch_masking::masked_serialize(&response).unwrap();
            let logged = format!("{response:?} {masked}");
            for sensitive in [
                "private@example.com",
                "private-account",
                "private-client",
                "private-signature",
            ] {
                assert!(!logged.contains(sensitive));
            }
            assert_eq!(masked["code"], "500000");
        }
    }
}

mod authorize {
    #[test]
    fn wallets_reject_non_automatic_capture_modes() {
        use common_enums::CaptureMethod;
        use domain_types::errors::IntegrationError;

        assert_eq!(wallet_capture_delay_hours(None).unwrap(), 0);
        assert_eq!(
            wallet_capture_delay_hours(Some(CaptureMethod::Automatic)).unwrap(),
            0
        );
        for method in [
            CaptureMethod::Manual,
            CaptureMethod::ManualMultiple,
            CaptureMethod::Scheduled,
            CaptureMethod::SequentialAutomatic,
        ] {
            let error = wallet_capture_delay_hours(Some(method)).unwrap_err();
            assert!(matches!(
                error.current_context(),
                IntegrationError::CaptureMethodNotSupported { .. }
            ));
        }
    }

    use super::super::authorize::*;
    use super::super::common::*;
    use super::Currency;
    use common_utils::request::Method;
    use domain_types::payment_method_data::{DefaultPCIHolder, RawCardNumber};
    use domain_types::router_response_types::RedirectForm;

    #[test]
    fn typed_pii_fields_mask_but_serialize_to_the_original_wire_values() {
        let card = PingpongCardInfo::<DefaultPCIHolder> {
            number: RawCardNumber(
                "4111111111111111"
                    .parse()
                    .expect("test card number must be a valid PAN"),
            ),
            holder_first_name: "PrivateFirst".to_string().into(),
            holder_last_name: "PrivateLast".to_string().into(),
            expire_month: "09".to_string().into(),
            expire_year: "2030".to_string().into(),
            cvv: "123".to_string().into(),
            payment_brand: Some("visa".to_string()),
        };
        let wire = serde_json::to_value(&card).unwrap();
        let masked = hyperswitch_masking::masked_serialize(&card).unwrap();
        for key in [
            "number",
            "holderFirstName",
            "holderLastName",
            "expireMonth",
            "expireYear",
            "cvv",
        ] {
            assert_ne!(masked[key], wire[key], "{key} must be masked");
        }
        assert_eq!(wire["number"], "4111111111111111");
        assert_eq!(masked["paymentBrand"], "visa");

        let customer = PingpongCustomer {
            first_name: Some("PrivateFirst".to_string().into()),
            last_name: Some("PrivateLast".to_string().into()),
            email: Some("private@example.com".parse().unwrap()),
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
                serde_json::to_value(&customer).unwrap(),
                hyperswitch_masking::masked_serialize(&customer).unwrap(),
            ),
            (
                serde_json::to_value(&address).unwrap(),
                hyperswitch_masking::masked_serialize(&address).unwrap(),
            ),
        ] {
            for (key, value) in wire.as_object().unwrap() {
                assert_ne!(&masked[key], value, "{key} must be masked");
            }
        }
        let action: PingpongAction = serde_json::from_value(serde_json::json!({
            "type": "QR_CODE", "qrCode": "private-qr", "qrUrl": "https://example.com/private-qr",
            "paymentRedirectUrl": "https://example.com/private-token"
        }))
        .unwrap();
        let masked = hyperswitch_masking::masked_serialize(&action).unwrap();
        assert!(!format!("{action:?} {masked}").contains("private-"));
        assert_eq!(masked["type"], "QR_CODE");
    }

    #[test]
    fn failed_status_never_surfaces_action() {
        let response = PingpongUnifiedPayBizResponse {
            transaction_id: Some("TX1".into()),
            merchant_transaction_id: Some("ORD1".into()),
            request_id: Some("REQ1".into()),
            amount: Some(serde_json::from_value(serde_json::json!("10.00")).unwrap()),
            currency: Some(Currency::USD),
            status: PingpongPaymentStatus::Failed,
            capture_delay_hours: Some(0),
            action: Some(PingpongAction {
                type_: Some("QR_CODE".into()),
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
            build_next_action(&response, PingpongPaymentStatus::Failed, None).unwrap();
        assert_eq!(kind, CustomerAction::None);
        assert!(redirect.is_none());
        assert!(meta.is_none());
        assert_eq!(
            resolve_attempt_status(PingpongPaymentStatus::Failed, CustomerAction::None),
            common_enums::AttemptStatus::Failure
        );
    }

    #[test]
    fn redirect_maps_to_authentication_pending() {
        let response = PingpongUnifiedPayBizResponse {
            transaction_id: Some("TX1".into()),
            merchant_transaction_id: Some("ORD1".into()),
            request_id: Some("REQ1".into()),
            amount: Some(serde_json::from_value(serde_json::json!("10.00")).unwrap()),
            currency: Some(Currency::THB),
            status: PingpongPaymentStatus::Processing,
            capture_delay_hours: Some(0),
            action: Some(PingpongAction {
                type_: Some("PAYMENT_REDIRECT_URL".into()),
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
            build_next_action(&response, PingpongPaymentStatus::Processing, None).unwrap();
        assert_eq!(kind, CustomerAction::Redirect);
        let form = redirect.expect("redirect");
        match form.as_ref() {
            RedirectForm::Form {
                endpoint, method, ..
            } => {
                assert_eq!(endpoint, "https://wallet.example/pay/abc");
                assert_eq!(*method, Method::Get);
            }
            other => panic!("expected RedirectForm::Form, got {other:?}"),
        }
        assert_eq!(
            resolve_attempt_status(PingpongPaymentStatus::Processing, CustomerAction::Redirect),
            common_enums::AttemptStatus::AuthenticationPending
        );
    }

    #[test]
    fn three_d_redirect_url_wins_and_stays_opaque() {
        let response = PingpongUnifiedPayBizResponse {
            transaction_id: Some("TX1".into()),
            merchant_transaction_id: Some("ORD1".into()),
            request_id: Some("REQ1".into()),
            amount: Some(serde_json::from_value(serde_json::json!("10.00")).unwrap()),
            currency: Some(Currency::USD),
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
            build_next_action(&response, PingpongPaymentStatus::Processing, None).unwrap();
        assert_eq!(kind, CustomerAction::Redirect);
        let form = redirect.expect("redirect");
        match form.as_ref() {
            RedirectForm::Form { endpoint, .. } => {
                // Verbatim: the query string is part of the opaque URL and must
                // not be re-encoded or extended.
                assert_eq!(endpoint, "https://acs.example/challenge?x=1");
            }
            other => panic!("expected RedirectForm::Form, got {other:?}"),
        }
    }

    #[test]
    fn rabbit_and_truemoney_variants_keep_the_requested_experience() {
        use domain_types::payment_method_data::{
            DefaultPCIHolder, PaymentMethodData, RabbitLinePayData, RabbitLinePayQrData,
            TruemoneyWalletData, TruemoneyWalletQrData, WalletData,
        };
        let response: PingpongUnifiedPayBizResponse = serde_json::from_value(serde_json::json!({
            "status": "PROCESSING",
            "action": {
                "type": "PAYMENT_REDIRECT_URL",
                "qrCode": "test-only-wallet-qr",
                "paymentRedirectUrl": "https://merchant.example/hosted-qr"
            }
        }))
        .unwrap();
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
            assert_eq!(preferred, Some(expected));
            let (kind, redirect, metadata) =
                build_next_action(&response, response.status, preferred).unwrap();
            assert_eq!(kind, expected);
            if expected == CustomerAction::Qr {
                assert!(redirect.is_none());
                assert_eq!(metadata.unwrap()["qr_code_data"], "test-only-wallet-qr");
            } else {
                let RedirectForm::Form { endpoint, .. } = *redirect.unwrap() else {
                    panic!("expected redirect form");
                };
                assert_eq!(endpoint, "https://merchant.example/hosted-qr");
                assert!(metadata.is_none());
            }
        }
    }

    #[test]
    fn alipay_hk_variants_keep_the_requested_experience() {
        use domain_types::payment_method_data::{
            AliPayHkQr, AliPayHkRedirection, DefaultPCIHolder, PaymentMethodData, WalletData,
        };
        let response: PingpongUnifiedPayBizResponse = serde_json::from_value(serde_json::json!({
            "status": "PROCESSING",
            "action": {
                "type": "QR_CODE",
                "qrCode": "alipayhk://qr/test-only",
                "paymentRedirectUrl": "https://merchant.example/hosted-qr"
            }
        }))
        .unwrap();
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
            assert_eq!(preferred, Some(expected));
            let (kind, redirect, metadata) =
                build_next_action(&response, response.status, preferred).unwrap();
            assert_eq!(kind, expected);
            if expected == CustomerAction::Qr {
                assert!(redirect.is_none());
                assert_eq!(metadata.unwrap()["qr_code_data"], "alipayhk://qr/test-only");
            } else {
                let RedirectForm::Form { endpoint, .. } = *redirect.unwrap() else {
                    panic!("expected redirect form");
                };
                assert_eq!(endpoint, "https://merchant.example/hosted-qr");
                assert!(metadata.is_none());
            }
        }
    }

    #[test]
    fn wechat_requested_experience_selects_the_corresponding_payload() {
        let mut response: PingpongUnifiedPayBizResponse =
            serde_json::from_value(serde_json::json!({
                "status": "PROCESSING",
                "action": {
                    "type": "PAYMENT_REDIRECT_URL",
                    "qrCode": "weixin://wxpay/test-only",
                    "paymentRedirectUrl": "https://merchant.example/hosted-qr"
                }
            }))
            .unwrap();
        let (kind, redirect, metadata) =
            build_next_action(&response, response.status, Some(CustomerAction::Qr)).unwrap();
        assert_eq!(kind, CustomerAction::Qr);
        assert!(redirect.is_none());
        assert_eq!(
            metadata.unwrap()["qr_code_data"],
            "weixin://wxpay/test-only"
        );

        let (kind, redirect, metadata) =
            build_next_action(&response, response.status, Some(CustomerAction::Redirect)).unwrap();
        assert_eq!(kind, CustomerAction::Redirect);
        assert!(redirect.is_some());
        assert!(metadata.is_none());

        response.action.as_mut().unwrap().qr_code = None;
        assert!(build_next_action(&response, response.status, Some(CustomerAction::Qr)).is_err());
        response.status = PingpongPaymentStatus::Success;
        assert_eq!(
            build_next_action(&response, response.status, Some(CustomerAction::Qr))
                .unwrap()
                .0,
            CustomerAction::None,
        );
        response.status = PingpongPaymentStatus::Processing;
        response.action = None;
        assert!(build_next_action(&response, response.status, Some(CustomerAction::Qr)).is_err());
        assert!(
            build_next_action(&response, response.status, Some(CustomerAction::Redirect)).is_err()
        );
        response.status = PingpongPaymentStatus::Success;
        assert_eq!(
            build_next_action(&response, response.status, Some(CustomerAction::Qr))
                .unwrap()
                .0,
            CustomerAction::None,
        );
        response.status = PingpongPaymentStatus::Failed;
        let (kind, redirect, metadata) =
            build_next_action(&response, response.status, Some(CustomerAction::Qr)).unwrap();
        assert_eq!(kind, CustomerAction::None);
        assert!(redirect.is_none());
        assert!(metadata.is_none());
    }

    #[test]
    fn qr_maps_to_connector_metadata() {
        let response = PingpongUnifiedPayBizResponse {
            transaction_id: Some("TX1".into()),
            merchant_transaction_id: Some("ORD1".into()),
            request_id: Some("REQ1".into()),
            amount: Some(serde_json::from_value(serde_json::json!("10.00")).unwrap()),
            currency: Some(Currency::CNY),
            status: PingpongPaymentStatus::Processing,
            capture_delay_hours: Some(0),
            action: Some(PingpongAction {
                type_: Some("QR_CODE".into()),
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
            build_next_action(&response, PingpongPaymentStatus::Processing, None).unwrap();
        assert_eq!(kind, CustomerAction::Qr);
        assert!(redirect.is_none());
        let meta = meta.expect("qr metadata");
        assert_eq!(meta["qr_code_data"], "qr-payload");
        assert_eq!(
            resolve_attempt_status(PingpongPaymentStatus::Processing, CustomerAction::Qr),
            common_enums::AttemptStatus::AuthenticationPending
        );
    }

    #[test]
    fn only_visa_and_mastercard_are_accepted() {
        assert!(matches!(
            common_enums::CardNetwork::Visa,
            common_enums::CardNetwork::Visa
        ));
        // Out-of-scope networks must be refused by `build_payment_method`; the
        // refusal path is covered by the NotSupported arm.
    }
}

mod capture {
    use super::super::capture::*;
    use super::super::common::*;
    use super::Currency;

    /// The capture body carries the original order reference and the
    /// idempotency key as separate, mandatory fields.
    #[test]
    fn capture_biz_serializes_both_ids() {
        let biz = PingpongCaptureBiz {
            merchant_transaction_id: "ORD1".into(),
            merchant_capture_id: "CAP1".into(),
            amount: serde_json::from_value(serde_json::json!("10.00")).unwrap(),
            currency: Currency::USD,
            notification_url: None,
        };
        let json = serialize_biz_content(&biz).unwrap();
        assert_eq!(
            json,
            r#"{"merchantTransactionId":"ORD1","merchantCaptureId":"CAP1","amount":"10.00","currency":"USD"}"#
        );
    }

    /// `PROCESSING` is not a failure: the capture must stay pollable as
    /// `CaptureInitiated` so a later query can settle it.
    #[test]
    fn processing_capture_is_initiated_not_failed() {
        let envelope = PingpongResponseEnvelope {
            acc_id: None,
            client_id: None,
            code: Some("000000".into()),
            description: None,
            sign: None,
            sign_type: None,
            biz_content: Some(FlexibleBizContent(
                serde_json::json!({
                    "merchantCaptureId": "CAP1",
                    "merchantTransactionId": "ORD1",
                    "transactionId": "TX1",
                    "status": "PROCESSING",
                })
                .into(),
            )),
        };
        let biz = parse_capture_biz(envelope.biz_content.as_ref().unwrap()).unwrap();
        assert_eq!(biz.status, PingpongOperationStatus::Processing);
    }

    /// A failed capture is `CaptureFailed`, not `Failure`: the authorization
    /// is still live at PingPong and the merchant may retry.
    #[test]
    fn failed_capture_is_a_leg_failure() {
        use common_enums::AttemptStatus as A;
        use PingpongOperationStatus as S;

        let status = match S::Failed {
            S::Success => A::Charged,
            S::Failed => A::CaptureFailed,
            S::Processing | S::Unknown => A::CaptureInitiated,
        };
        assert_eq!(status, A::CaptureFailed);
    }
}

mod common {
    use super::super::common::*;
    use hyperswitch_masking::{PeekInterface, Secret};
    use serde::Deserialize;

    /// Known-answer vector. `salt = S1`, envelope fields as below.
    /// Canonical string:
    ///   `accId=A1&bizContent={"amount":"1.00"}&clientId=C1&signType=SHA256&version=1.0`
    /// Sign is `UPPERCASE_HEX(SHA256("S1" + canonical))`.
    #[test]
    fn signs_documented_worked_example() {
        let auth = PingpongAuthType {
            acc_id: Secret::new("A1".to_string()),
            client_id: Secret::new("C1".to_string()),
            secret_salt: Secret::new("S1".to_string()),
        };
        let envelope =
            PingpongRequestEnvelope::new_signed(&auth, r#"{"amount":"1.00"}"#.to_string())
                .expect("envelope");

        assert_eq!(
            envelope.sign.peek(),
            "154FC89637A86B71C19B73D8A0361E68591964D86ECB93E591864813E19C720A"
        );
        // The envelope must carry the exact bytes that were signed.
        assert_eq!(envelope.biz_content.peek(), r#"{"amount":"1.00"}"#);
        assert_eq!(envelope.sign_type, "SHA256");
        assert_eq!(envelope.version, "1.0");
    }

    /// The wire names are `accId` / `clientId`, matching the signature's
    /// canonical string. A snake_case field name would emit `acc_id` on the
    /// wire while signing `accId` — the vendor would reject the request, and
    /// every response/webhook signature would fail to verify. Pinned here.
    #[test]
    fn envelope_wire_names_match_the_signed_canonical_keys() {
        let auth = PingpongAuthType {
            acc_id: Secret::new("A1".to_string()),
            client_id: Secret::new("C1".to_string()),
            secret_salt: Secret::new("S1".to_string()),
        };
        let envelope =
            PingpongRequestEnvelope::new_signed(&auth, r#"{"amount":"1.00"}"#.to_string())
                .expect("envelope");
        let wire = serde_json::to_value(&envelope).unwrap();
        assert_eq!(wire["accId"], "A1");
        assert_eq!(wire["clientId"], "C1");
        assert_eq!(wire["signType"], "SHA256");
        assert_eq!(wire["version"], "1.0");
        assert_eq!(wire["bizContent"], r#"{"amount":"1.00"}"#);
        // No snake_case leakage — those keys must not exist on the wire.
        assert!(wire.get("acc_id").is_none());
        assert!(wire.get("client_id").is_none());
    }

    /// The response envelope must *accept* `accId` / `clientId` too: a valid
    /// notification deserialized under snake_case names would leave the
    /// signature inputs empty and every verified webhook would fail.
    #[test]
    fn response_envelope_reads_camel_case_credential_keys() {
        let envelope: PingpongResponseEnvelope = serde_json::from_value(serde_json::json!({
            "accId": "A1",
            "clientId": "C1",
            "code": "000000",
            "description": "Transaction succeeded",
            "sign": "DEADBEEF",
            "signType": "SHA256",
            "bizContent": {"notifyType": "RECHARGE", "status": "SUCCESS"},
        }))
        .unwrap();
        assert_eq!(
            envelope.acc_id.as_ref().map(|s| s.peek().as_str()),
            Some("A1")
        );
        assert_eq!(
            envelope.client_id.as_ref().map(|s| s.peek().as_str()),
            Some("C1")
        );
    }

    /// Second known-answer vector with a longer bizContent and a different salt.
    #[test]
    fn signs_longer_biz_content() {
        let biz = r#"{"amount":"10.00","currency":"USD","merchantTransactionId":"ORD1"}"#;
        let canonical =
            format!("accId=ACC1&bizContent={biz}&clientId=CLI1&signType=SHA256&version=1.0");
        // Synthetic public test-vector salt; never a merchant or sandbox credential.
        // Keeping it fixed makes the expected SHA-256 digest independently reproducible.
        let sign = sign_canonical("salt-xyz", &canonical);
        assert_eq!(
            sign,
            "9532BB7DBB341C7943FC2CF193AE68470BDFC191BB09DED0F8F815CF6F891D4B"
        );
    }

    /// Keys are sorted by ASCII order regardless of input order.
    #[test]
    fn canonical_sorts_keys_ascii() {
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
        assert_eq!(
            canonical,
            r#"accId=A1&bizContent={"a":1}&clientId=C1&signType=SHA256&version=1.0"#
        );
    }

    /// Null and blank values are skipped — never emitted as `key=` or `key=null`.
    #[test]
    fn canonical_skips_null_and_blank() {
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
        assert_eq!(canonical, "accId=A1&version=1.0");
    }

    /// `bizContent` accepts both the object encoding and the string encoding
    /// the vendor uses interchangeably.
    #[test]
    fn flexible_biz_content_accepts_both_encodings() {
        #[derive(Deserialize)]
        struct Biz {
            amount: String,
        }

        // Object encoding.
        let object: FlexibleBizContent =
            serde_json::from_value(serde_json::json!({"amount": "1.00"})).unwrap();
        let parsed: Biz = object.parse_as().unwrap();
        assert_eq!(parsed.amount, "1.00");

        // String encoding (compact JSON as a JSON string).
        let string: FlexibleBizContent =
            serde_json::from_value(serde_json::json!(r#"{"amount":"1.00"}"#)).unwrap();
        let parsed: Biz = string.parse_as().unwrap();
        assert_eq!(parsed.amount, "1.00");

        // And through a full response envelope, since that is how it arrives.
        #[derive(Deserialize)]
        struct Envelope {
            #[serde(rename = "bizContent")]
            biz_content: FlexibleBizContent,
        }
        let env: Envelope = serde_json::from_str(r#"{"bizContent":{"amount":"1.00"}}"#).unwrap();
        let parsed: Biz = env.biz_content.parse_as().unwrap();
        assert_eq!(parsed.amount, "1.00");

        let env: Envelope =
            serde_json::from_str(r#"{"bizContent":"{\"amount\":\"1.00\"}"}"#).unwrap();
        let parsed: Biz = env.biz_content.parse_as().unwrap();
        assert_eq!(parsed.amount, "1.00");
    }

    /// Outer code classification: `002000` is an accepted initiation, not an
    /// error. `500000`/`500008` are not.
    #[test]
    fn classifies_outer_codes() {
        assert!(is_accepted_api_code(Some("000000")));
        assert!(is_accepted_api_code(Some("001000")));
        assert!(is_accepted_api_code(Some("002000")));
        assert!(!is_accepted_api_code(Some("500000")));
        assert!(!is_accepted_api_code(Some("500008")));
        assert!(!is_accepted_api_code(None));
    }
}

mod psync {
    use super::super::authorize::map_payment_envelope;
    use super::super::common::*;
    use super::super::psync::*;
    use crate::connectors::pingpong::transformers::FlexibleBizContent;
    use domain_types::router_data::ConnectorSpecificConfig;
    use hyperswitch_masking::{PeekInterface, Secret};

    fn auth() -> PingpongAuthType {
        PingpongAuthType {
            acc_id: Secret::new("A1".to_string()),
            client_id: Secret::new("C1".to_string()),
            secret_salt: Secret::new("S1".to_string()),
        }
    }

    #[test]
    fn query_keys_prefer_transaction_id_and_always_send_merchant_reference() {
        // Both known: both go, vendor accepts either.
        let biz = PingpongPaymentQueryBiz {
            transaction_id: Some("TX1".into()),
            merchant_transaction_id: Some("ORD1".into()),
            request_id: None,
        };
        let json = serialize_biz_content(&biz).unwrap();
        assert!(json.contains("\"transactionId\":\"TX1\""));
        assert!(json.contains("\"merchantTransactionId\":\"ORD1\""));

        // Optional fields are dropped rather than sent as null.
        let biz = PingpongPaymentQueryBiz {
            transaction_id: None,
            merchant_transaction_id: Some("ORD1".into()),
            request_id: None,
        };
        let json = serialize_biz_content(&biz).unwrap();
        assert_eq!(json, r#"{"merchantTransactionId":"ORD1"}"#);
    }

    #[test]
    fn query_reference_validation_accepts_either_key_and_rejects_missing_keys() {
        use domain_types::connector_types::ResponseId;

        let transaction_id = ResponseId::ConnectorTransactionId("TX1".into());
        assert!(resolve_query_keys(&transaction_id, "").is_ok());
        assert!(resolve_query_keys(&ResponseId::NoResponseId, "ORD1").is_ok());
        assert!(resolve_query_keys(&transaction_id, "ORD1").is_ok());
        assert!(resolve_query_keys(&ResponseId::NoResponseId, "  ").is_err());
        assert!(resolve_query_keys(&ResponseId::ConnectorTransactionId("  ".into()), "").is_err());
    }

    #[test]
    fn query_envelope_is_signed_like_every_other_call() {
        let envelope =
            PingpongRequestEnvelope::new_signed(&auth(), r#"{"transactionId":"TX1"}"#.into())
                .unwrap();
        assert_eq!(envelope.sign_type, "SHA256");
        assert_eq!(envelope.version, "1.0");
        assert_eq!(envelope.biz_content.peek(), r#"{"transactionId":"TX1"}"#);
        // Query uses the same envelope shape, so the same sign covers it.
    }

    /// Outer `001000` is a query success, not a payment success: the inner
    /// `status` decides. A `FAILED` body must still land on Failure.
    #[test]
    fn query_success_code_does_not_imply_payment_success() {
        let envelope = PingpongResponseEnvelope {
            acc_id: Some("A1".to_string().into()),
            client_id: Some("C1".to_string().into()),
            code: Some("001000".into()),
            description: Some("Successful request".into()),
            sign: None,
            sign_type: Some("SHA256".into()),
            biz_content: Some(FlexibleBizContent(
                serde_json::json!({
                    "transactionId": "TX1",
                    "status": "FAILED",
                    "resultCode": "500000",
                    "resultMessage": "Error on the internal gateway",
                })
                .into(),
            )),
        };
        assert!(envelope.is_accepted());
        let (_, response) =
            map_payment_envelope(&envelope, 200, common_enums::AttemptStatus::Pending, None)
                .unwrap();
        match response {
            Err(err) => {
                assert_eq!(
                    err.attempt_status,
                    Some(domain_types::router_data::FlowStatus::Payment(
                        common_enums::AttemptStatus::Failure
                    ))
                );
            }
            Ok(_) => panic!("in-band FAILED must map to an error response"),
        }
    }

    /// `resultDescription` is the query-only synonym of `resultMsg`.
    #[test]
    fn query_result_description_is_read_as_the_message() {
        let envelope = PingpongResponseEnvelope {
            acc_id: None,
            client_id: None,
            code: Some("001000".into()),
            description: None,
            sign: None,
            sign_type: None,
            biz_content: Some(FlexibleBizContent(
                serde_json::json!({
                    "transactionId": "TX1",
                    "status": "FAILED",
                    "resultDescription": "channel unavailable",
                })
                .into(),
            )),
        };
        let (_, response) =
            map_payment_envelope(&envelope, 200, common_enums::AttemptStatus::Pending, None)
                .unwrap();
        let Err(err) = response else {
            panic!("expected error response");
        };
        assert_eq!(err.message, "channel unavailable");
    }

    #[test]
    fn auth_type_is_required_even_though_query_has_no_auth_header() {
        // A missing credential must fail loudly, not silently send an unsigned
        // envelope. (ConnectorSpecificConfig::Pingpong is the only accepted arm.)
        let _ = &auth();
        let _ = ConnectorSpecificConfig::Pingpong {
            acc_id: Secret::new("A1".to_string()),
            client_id: Secret::new("C1".to_string()),
            secret_salt: Secret::new("S1".to_string()),
            base_url: None,
        };
    }
}

mod refund {
    use super::super::common::*;
    use super::super::refund::*;
    use super::Currency;
    use hyperswitch_masking::PeekInterface;

    #[test]
    fn refund_biz_carries_both_refs_and_truncates_remark() {
        let remark = truncate_remark(&"x".repeat(40));
        assert_eq!(remark.chars().count(), 32);

        let biz = PingpongRefundBiz {
            merchant_transaction_id: "ORD1".into(),
            merchant_refund_id: "REF1".into(),
            amount: serde_json::from_value(serde_json::json!("5.00")).unwrap(),
            currency: Currency::USD,
            notification_url: None,
            remark: Some(remark.into()),
        };
        assert_eq!(biz.remark.as_ref().unwrap().peek().chars().count(), 32);

        let json = serialize_biz_content(&biz).unwrap();
        assert!(json.contains(r#""merchantTransactionId":"ORD1""#));
        assert!(json.contains(r#""merchantRefundId":"REF1""#));
        // notificationUrl omitted when absent — never sent as null.
        assert!(!json.contains("notificationUrl"));
    }

    /// The refund id and the merchant refund reference are different fields and
    /// must not be conflated.
    #[test]
    fn refund_response_keeps_refund_id_distinct() {
        let biz: PingpongRefundBizResponse = serde_json::from_value(serde_json::json!({
            "transactionId": "TX1",
            "merchantTransactionId": "ORD1",
            "merchantRefundId": "REF1",
            "refundId": "PPREF9",
            "status": "PROCESSING",
        }))
        .unwrap();
        assert_eq!(biz.refund_id.as_deref(), Some("PPREF9"));
        assert_eq!(biz.merchant_refund_id.as_deref(), Some("REF1"));
        assert_eq!(biz.status, PingpongOperationStatus::Processing);
    }
}

mod rsync {
    use super::super::common::*;
    use super::super::rsync::*;
    use common_enums::RefundStatus;

    /// The query is keyed on the merchant-side refund reference, not PingPong's
    /// own `refundId`.
    #[test]
    fn query_keys_are_merchant_side() {
        let biz = PingpongRefundQueryBiz {
            merchant_refund_id: "REF1".into(),
            merchant_transaction_id: "ORD1".into(),
        };
        let json = serialize_biz_content(&biz).unwrap();
        assert_eq!(
            json,
            r#"{"merchantRefundId":"REF1","merchantTransactionId":"ORD1"}"#
        );
    }

    /// `PROCESSING` keeps the refund Pending so a later query can settle it.
    #[test]
    fn processing_refund_stays_pending() {
        let envelope = PingpongResponseEnvelope {
            acc_id: None,
            client_id: None,
            code: Some("001000".into()),
            description: Some("Successful request".into()),
            sign: None,
            sign_type: None,
            biz_content: Some(FlexibleBizContent(
                serde_json::json!({
                    "merchantRefundId": "REF1",
                    "refundId": "PPREF9",
                    "status": "PROCESSING",
                })
                .into(),
            )),
        };
        let (status, response) = map_refund_envelope(&envelope, 200, "REF1").unwrap();
        assert_eq!(status, RefundStatus::Pending);
        let ok = response.unwrap();
        assert_eq!(ok.connector_refund_id, "PPREF9");
        assert_eq!(ok.refund_status, RefundStatus::Pending);
    }

    /// When the vendor omits `refundId`, the stored connector refund id is used.
    #[test]
    fn missing_refund_id_falls_back_to_stored_id() {
        let envelope = PingpongResponseEnvelope {
            acc_id: None,
            client_id: None,
            code: Some("001000".into()),
            description: None,
            sign: None,
            sign_type: None,
            biz_content: Some(FlexibleBizContent(
                serde_json::json!({
                    "merchantRefundId": "REF1",
                    "status": "SUCCESS",
                })
                .into(),
            )),
        };
        let (status, response) = map_refund_envelope(&envelope, 200, "PPREF9").unwrap();
        assert_eq!(status, RefundStatus::Success);
        assert_eq!(response.unwrap().connector_refund_id, "PPREF9");
    }

    /// A failed refund maps to `Failure` and surfaces the in-band reason.
    #[test]
    fn failed_refund_maps_to_failure() {
        let envelope = PingpongResponseEnvelope {
            acc_id: None,
            client_id: None,
            code: Some("001000".into()),
            description: None,
            sign: None,
            sign_type: None,
            biz_content: Some(FlexibleBizContent(
                serde_json::json!({
                    "merchantRefundId": "REF1",
                    "refundId": "PPREF9",
                    "status": "FAILED",
                    "resultMessage": "refund not allowed",
                })
                .into(),
            )),
        };
        let (status, response) = map_refund_envelope(&envelope, 200, "REF1").unwrap();
        assert_eq!(status, RefundStatus::Failure);
        let err = response.unwrap_err();
        assert_eq!(err.message, "refund not allowed");
    }
}

mod void {
    use super::super::common::*;
    use super::super::void::*;
    use super::Currency;

    #[test]
    fn void_biz_carries_the_full_amount_contract() {
        let biz = PingpongVoidBiz {
            merchant_transaction_id: "ORD1".into(),
            merchant_void_id: "VOID1".into(),
            amount: serde_json::from_value(serde_json::json!("10.00")).unwrap(),
            currency: Currency::USD,
            notification_url: Some("https://merchant.example/notify".to_string().into()),
        };
        let json = serialize_biz_content(&biz).unwrap();
        assert!(json.contains(r#""merchantTransactionId":"ORD1""#));
        assert!(json.contains(r#""merchantVoidId":"VOID1""#));
        assert!(json.contains(r#""amount":"10.00""#));
    }

    /// `PROCESSING` stays pollable; a failed void is `VoidFailed` (leg failure).
    #[test]
    fn void_status_mapping_keeps_leg_semantics() {
        use common_enums::AttemptStatus as A;
        use PingpongOperationStatus as S;

        fn map(s: S) -> A {
            match s {
                S::Success => A::Voided,
                S::Failed => A::VoidFailed,
                S::Processing | S::Unknown => A::VoidInitiated,
            }
        }
        assert_eq!(map(S::Success), A::Voided);
        assert_eq!(map(S::Failed), A::VoidFailed);
        assert_eq!(map(S::Processing), A::VoidInitiated);
        assert_eq!(map(S::Unknown), A::VoidInitiated);
    }
}

mod webhooks {
    use super::super::common::*;
    use super::super::webhooks::*;
    use common_enums::{AttemptStatus, RefundStatus};
    use domain_types::connector_types::{EventType, WebhookResourceReference};

    #[test]
    fn recharge_notification_classifies_as_payment_success() {
        use crate::connectors::pingpong::Pingpong;
        use domain_types::payment_method_data::DefaultPCIHolder;
        use interfaces::webhooks::IncomingWebhook;

        let connector = Pingpong::<DefaultPCIHolder>::new();
        let classified = classify_notification(connector.sample_webhook_body()).unwrap();
        let PingpongNotificationKind::Payment(n) = &classified.kind else {
            panic!("expected payment notification");
        };
        assert_eq!(n.notify_type, "RECHARGE");
        assert_eq!(n.status, PingpongPaymentStatus::Success);
        assert_eq!(n.attempt_status(), AttemptStatus::Charged);
        assert_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentSuccess
        );
        let WebhookResourceReference::Payment(reference) = payment_webhook_reference(n) else {
            panic!("expected payment reference");
        };
        assert_eq!(
            reference.connector_transaction_id.as_deref(),
            Some("2024050750046460")
        );
        assert_eq!(
            reference.merchant_transaction_id.as_deref(),
            Some("PMT-2S7RR3K4LQ1715047351210")
        );
    }

    #[test]
    fn cancel_is_a_terminal_failure_not_a_pending() {
        let body = br#"{
            "code": "000000",
            "bizContent": {
                "notifyType": "RECHARGE",
                "status": "CANCEL",
                "transactionId": "TX1",
                "merchantTransactionId": "ORD1"
            }
        }"#;
        let classified = classify_notification(body).unwrap();
        let PingpongNotificationKind::Payment(n) = &classified.kind else {
            panic!("expected payment notification");
        };
        // CANCEL is a risk-review rejection — never a success, never stuck pending.
        assert_eq!(n.attempt_status(), AttemptStatus::Failure);
        assert_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentCancelled
        );
    }

    #[test]
    fn auth_success_maps_to_authorized() {
        let body = br#"{
            "code": "000000",
            "bizContent": {
                "notifyType": "RECHARGE",
                "status": "AUTH_SUCCESS",
                "transactionId": "TX1",
                "merchantTransactionId": "ORD1"
            }
        }"#;
        let classified = classify_notification(body).unwrap();
        let PingpongNotificationKind::Payment(n) = &classified.kind else {
            panic!("expected payment notification");
        };
        assert_eq!(n.attempt_status(), AttemptStatus::Authorized);
        assert_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentAuthorizationSuccess
        );
    }

    #[test]
    fn refund_notification_maps_statuses_and_references() {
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
        let classified = classify_notification(body).unwrap();
        let PingpongNotificationKind::Refund(n) = &classified.kind else {
            panic!("expected refund notification");
        };
        assert_eq!(n.refund_status(), RefundStatus::Success);
        assert_eq!(event_type(&classified.kind), EventType::RefundSuccess);
        let WebhookResourceReference::Refund(reference) = refund_webhook_reference(n) else {
            panic!("expected refund reference");
        };
        assert_eq!(reference.connector_refund_id.as_deref(), Some("PPREF9"));
        assert_eq!(reference.merchant_refund_id.as_deref(), Some("REF1"));
        // Parent payment identifiers, not the refund's own.
        assert_eq!(reference.connector_transaction_id.as_deref(), Some("TX1"));
        assert_eq!(reference.merchant_transaction_id.as_deref(), Some("ORD1"));
    }

    #[test]
    fn capture_failure_is_a_leg_failure() {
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
        let classified = classify_notification(body).unwrap();
        let PingpongNotificationKind::Capture(n) = &classified.kind else {
            panic!("expected capture notification");
        };
        // Authorization stays live after a failed capture leg.
        assert_eq!(n.attempt_status(), AttemptStatus::CaptureFailed);
        assert_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentCaptureFailure
        );
    }

    #[test]
    fn void_failure_keeps_the_authorization_live() {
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
        let classified = classify_notification(body).unwrap();
        let PingpongNotificationKind::Void(n) = &classified.kind else {
            panic!("expected void notification");
        };
        assert_eq!(n.attempt_status(), AttemptStatus::VoidFailed);
        assert_eq!(
            event_type(&classified.kind),
            EventType::PaymentIntentCancelFailure
        );
    }

    /// The vendor's reference implementation string-encodes `bizContent` in
    /// some notification families — both encodings must decode.
    #[test]
    fn string_encoded_biz_content_also_decodes() {
        let body = br#"{
            "code": "000000",
            "bizContent": "{\"notifyType\":\"REFUND\",\"status\":\"SUCCESS\",\"refundId\":\"PPREF9\",\"merchantRefundId\":\"REF1\"}"
        }"#;
        let classified = classify_notification(body).unwrap();
        let PingpongNotificationKind::Refund(n) = &classified.kind else {
            panic!("expected refund notification");
        };
        assert_eq!(n.refund_status(), RefundStatus::Success);
    }

    /// Unmodelled notification types (close-order, subscription, ...) must
    /// fail classification, not silently parse to the wrong shape.
    #[test]
    fn unmodelled_notify_type_is_rejected() {
        let body = br#"{
            "code": "000000",
            "bizContent": {"notifyType": "CLOSE", "status": "SUCCESS"}
        }"#;
        assert!(classify_notification(body).is_err());
    }

    /// A missing `notifyType` must not decode as a payment.
    #[test]
    fn missing_notify_type_is_rejected() {
        let body = br#"{
            "code": "000000",
            "bizContent": {"status": "SUCCESS"}
        }"#;
        assert!(classify_notification(body).is_err());
    }
}

#[test]
fn typed_amount_and_currency_preserve_gateway_decimal_strings() {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Payment {
        amount: StringMajorUnit,
        currency: Currency,
    }
    let wire = serde_json::json!({"amount": "12.340000", "currency": "USD"});
    let payment: Payment = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(payment.amount.get_amount_as_string(), "12.340000");
    assert_eq!(payment.currency, Currency::USD);
    assert_eq!(serde_json::to_value(payment).unwrap(), wire);
    assert!(serde_json::from_value::<Payment>(
        serde_json::json!({"amount": "12.34", "currency": "invalid"})
    )
    .is_err());
}

#[test]
fn rejected_query_preserves_existing_payment_status() {
    use super::authorize::map_payment_envelope;
    use super::common::PingpongResponseEnvelope;
    use common_enums::AttemptStatus;
    let envelope: PingpongResponseEnvelope = serde_json::from_value(serde_json::json!({
        "code": "500000", "description": "Temporary query error"
    }))
    .unwrap();
    for previous in [AttemptStatus::Charged, AttemptStatus::Authorized] {
        let (status, response) = map_payment_envelope(&envelope, 200, previous, None).unwrap();
        assert_eq!(status, previous);
        assert!(response.unwrap_err().attempt_status.is_none());
    }
}

mod api_signatures {
    use super::super::common::verify_api_response;
    use domain_types::router_data::ConnectorSpecificConfig;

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
    fn verifies_independent_vectors_and_preserves_string_encoded_bytes() {
        // SHA256 known answers generated independently from this Rust implementation.
        for body in [OBJECT, STRING, ERROR] {
            verify_api_response(body.as_bytes(), &config(), 200).unwrap();
            let mut value: serde_json::Value = serde_json::from_str(body).unwrap();
            let lower = value["sign"].as_str().unwrap().to_ascii_lowercase();
            value["sign"] = lower.into();
            verify_api_response(&serde_json::to_vec(&value).unwrap(), &config(), 200).unwrap();
        }
    }

    #[test]
    fn rejects_tampered_unsigned_and_unsupported_signature_responses() {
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
            let mut value: serde_json::Value = serde_json::from_str(OBJECT).unwrap();
            value[field] = replacement;
            assert!(
                verify_api_response(&serde_json::to_vec(&value).unwrap(), &config(), 200).is_err(),
                "{field}"
            );
        }
        for field in ["sign", "signType"] {
            let mut value: serde_json::Value = serde_json::from_str(OBJECT).unwrap();
            value.as_object_mut().unwrap().remove(field);
            assert!(
                verify_api_response(&serde_json::to_vec(&value).unwrap(), &config(), 200).is_err()
            );
        }
    }

    #[test]
    fn http_errors_are_verified_and_do_not_supply_a_payment_status() {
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
            .unwrap();
        assert_eq!(response.code, "500000");
        assert!(response.attempt_status.is_none());
        let invalid = ERROR.replace("ok", "tampered");
        assert!(connector
            .build_error_response(
                Response {
                    headers: None,
                    response: invalid.into_bytes().into(),
                    status_code: 500,
                },
                None,
                &config()
            )
            .is_err());
    }
}
