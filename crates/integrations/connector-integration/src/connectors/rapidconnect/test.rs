#[cfg(test)]
#[allow(clippy::expect_used)]
#[allow(clippy::panic)]
mod tests {
    use common_enums::{
        AttemptStatus, CardNetwork, ClientPlatform, Currency, MitCategory, RefundStatus,
    };
    use common_utils::ext_traits::XmlExt;
    use common_utils::types::Money;
    use domain_types::payment_method_data::{
        AdditionalCardInfo, Card, CardDetailsForNetworkTransactionId, DefaultPCIHolder,
        PaymentMethodData, RawCardNumber,
    };
    use hyperswitch_masking::PeekInterface;

    use crate::connectors::rapidconnect::{
        requests::{BillPaymentIndicator, CardType, CustomerInfoGroup},
        responses::{
            without_rejected_request_echo, CvvResult, DatawireResponse, GmfMessage, GmfPayload,
            GmfResponse, RejectResponse, ResponseCode, VisaFundingSource,
        },
        transformers::{
            approved_refund_status, approved_status, currency_from_numeric, failure_kind,
            reject_card_three_ds, saved_card_network, wallet_network, wire_amount,
            with_name_verification, AuthorizationKind, CardholderName, FailureKind,
            FollowUpPaymentMethod, MerchantInitiatedPlan, PaymentSource, ReferenceNumber, Stan,
            WalletChannel, WalletNetwork, BILLING_LINE1, BILLING_ZIP, WEBSITE_URL_VISA_DISCOVER,
        },
    };

    #[test]
    fn stan_is_six_digits() {
        let stan = Stan::random().0;
        assert_eq!(stan.len(), 6);
        assert!(stan.chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn reference_id_must_be_numeric_and_at_most_twelve_digits() {
        assert!(ReferenceNumber::try_from("123456789012").is_ok());
        assert!(ReferenceNumber::try_from("1234567890123").is_err());
        assert!(ReferenceNumber::try_from("pay_123").is_err());
    }

    #[test]
    fn values_are_rejected_not_truncated() {
        assert!(BILLING_LINE1.check(&"a".repeat(31)).is_err());
        assert!(BILLING_ZIP.check("11747-1234").is_err());
        assert!(BILLING_ZIP.check("K1A 0B1").is_ok());
        assert!(WEBSITE_URL_VISA_DISCOVER.check("www.example.com").is_err());
    }

    #[test]
    fn amounts_keep_one_major_digit() {
        let amount = |minor, currency| {
            // Money::from_minor_unit is disallowed in connector code; deserialize instead.
            let money: Money = serde_json::from_value(
                serde_json::json!({ "amount": minor, "currency": currency }),
            )
            .expect("money");
            wire_amount(&money).expect("amount")
        };
        assert_eq!(amount(0, Currency::USD), "000");
        assert_eq!(amount(5, Currency::USD), "005");
        assert_eq!(amount(12034, Currency::USD), "12034");
        assert_eq!(amount(0, Currency::JPY), "0");
        assert_eq!(amount(120342, Currency::OMR), "120342");
    }

    #[test]
    fn mit_category_maps_to_a_plan() {
        let plan = |category| MerchantInitiatedPlan::try_from(category).ok();
        assert_eq!(plan(None), Some(MerchantInitiatedPlan::Unscheduled));
        assert_eq!(
            plan(Some(MitCategory::Subscription)),
            Some(MerchantInitiatedPlan::Subscription)
        );
        assert_eq!(plan(Some(MitCategory::Resubmission)), None);
    }

    /// One bill payment standard for every network; only Visa has an Unscheduled value.
    #[test]
    fn every_network_gets_the_same_bill_payment_indicator() {
        let networks = [
            CardType::Visa,
            CardType::MasterCard,
            CardType::Amex,
            CardType::Discover,
        ];
        for card_type in networks {
            assert_eq!(
                MerchantInitiatedPlan::Recurring.bill_payment(card_type),
                Some(BillPaymentIndicator::Recurring)
            );
            assert_eq!(
                MerchantInitiatedPlan::Subscription.bill_payment(card_type),
                Some(BillPaymentIndicator::Recurring)
            );
            assert_eq!(
                MerchantInitiatedPlan::Installment.bill_payment(card_type),
                Some(BillPaymentIndicator::Installment)
            );
        }
        assert_eq!(
            MerchantInitiatedPlan::Unscheduled.bill_payment(CardType::Visa),
            Some(BillPaymentIndicator::Single)
        );
        assert_eq!(
            MerchantInitiatedPlan::Unscheduled.bill_payment(CardType::MasterCard),
            None
        );
    }

    #[test]
    fn only_discover_in_app_wallets_send_in_app_values() {
        let wire = |network: WalletNetwork, channel: WalletChannel| {
            (
                serde_json::to_value(network.pos_entry_mode(channel)).expect("entry mode"),
                serde_json::to_value(network.terminal_category(channel))
                    .expect("terminal category"),
            )
        };
        let in_app = (serde_json::json!("820"), serde_json::json!("09"));
        let web = (serde_json::json!("010"), serde_json::json!("00"));
        assert_eq!(wire(WalletNetwork::Discover, WalletChannel::InApp), in_app);
        assert_eq!(wire(WalletNetwork::Discover, WalletChannel::Web), web);
        assert_eq!(wire(WalletNetwork::Jcb, WalletChannel::InApp), web);
    }

    #[test]
    fn three_ds_card_payments_are_refused() {
        let card = PaymentMethodData::Card(Card::<DefaultPCIHolder>::default());
        assert!(reject_card_three_ds(&card, true).is_err());
        assert!(reject_card_three_ds(&card, false).is_ok());
        assert!(
            reject_card_three_ds(&PaymentMethodData::<DefaultPCIHolder>::MandatePayment, true)
                .is_ok()
        );
    }

    #[test]
    fn missing_or_web_platform_is_web() {
        assert_eq!(WalletChannel::from(None), WalletChannel::Web);
        assert_eq!(
            WalletChannel::from(Some(ClientPlatform::Web)),
            WalletChannel::Web
        );
        assert_eq!(
            WalletChannel::from(Some(ClientPlatform::Ios)),
            WalletChannel::InApp
        );
        assert_eq!(
            WalletChannel::from(Some(ClientPlatform::Android)),
            WalletChannel::InApp
        );
    }

    #[test]
    fn numeric_currency_maps_back() {
        assert_eq!(currency_from_numeric("840"), Some(Currency::USD));
        assert_eq!(currency_from_numeric("999999"), None);
    }

    const TEST_PAN: &str = "4005571701111111";

    fn envelope(gmf: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><Response Version="3" xmlns="http://securetransport.dw/rcservice/xml"><RespClientID><DID>00012345678901234567</DID><ClientRef>0192716VRJU012</ClientRef></RespClientID><Status StatusCode="OK"></Status><TransactionResponse><ReturnCode>000</ReturnCode><Payload Encoding="cdata"><![CDATA[<?xml version="1.0" encoding="UTF-8"?><GMF xmlns="com/fiserv/Merchant/gmfV15.04">{gmf}</GMF>]]></Payload></TransactionResponse></Response>"#
        )
    }

    #[test]
    fn approval_reads_default_fields_and_never_the_card_number() {
        let xml = envelope(&format!(
            "<CreditResponse><CommonGrp><PymtType>Credit</PymtType><TxnType>Authorization</TxnType><LocalDateTime>20261208192716</LocalDateTime><TrnmsnDateTime>20261208192716</TrnmsnDateTime><STAN>192716</STAN><RefNum>2612192716</RefNum><TxnAmt>34036</TxnAmt><TxnCrncy>840</TxnCrncy></CommonGrp><CardGrp><AcctNum>{TEST_PAN}</AcctNum><AVSResultCode>Y</AVSResultCode><CCVResultCode>Match</CCVResultCode></CardGrp><VisaGrp><ACI>N</ACI><CardLevelResult>C </CardLevelResult><TransID>016342375530020TD  </TransID><AcctFundingSrc>Credit</AcctFundingSrc></VisaGrp><RespGrp><RespCode>000</RespCode><AuthID>OK756C</AuthID><AddtlRespData>APPROVAL</AddtlRespData><AthNtwkNm>VISA</AthNtwkNm></RespGrp></CreditResponse>"
        ));
        let response: DatawireResponse = xml.as_str().parse_xml().expect("approval parses");
        let logged = format!("{response:?}");
        assert!(!logged.contains(TEST_PAN));

        let message = response
            .transaction
            .and_then(|transaction| transaction.payload);
        let Some(GmfPayload(GmfResponse {
            message: GmfMessage::Credit(credit),
        })) = message
        else {
            panic!("expected a CreditResponse");
        };
        let visa = credit.visa.expect("VisaGrp");
        assert_eq!(visa.transaction_id.as_deref(), Some("016342375530020TD  "));
        assert_eq!(visa.funding_source, Some(VisaFundingSource::Credit));
        let card = credit.card.expect("CardGrp");
        assert_eq!(card.cvv_result, Some(CvvResult::Match));
        let response_group = credit.response.expect("RespGrp");
        assert_eq!(response_group.response_code, Some(ResponseCode::Approved));
    }

    #[test]
    fn original_transmission_time_is_the_one_sent_not_fiservs() {
        let xml = envelope(
            "<CreditResponse><CommonGrp><PymtType>Credit</PymtType><TxnType>Completion</TxnType><LocalDateTime>20261208192716</LocalDateTime><TrnmsnDateTime>20261208192719</TrnmsnDateTime><STAN>192716</STAN><RefNum>2612192716</RefNum></CommonGrp><RespGrp><RespCode>000</RespCode></RespGrp></CreditResponse>",
        );
        let response: DatawireResponse = xml.as_str().parse_xml().expect("approval parses");
        let Some(GmfPayload(GmfResponse {
            message: GmfMessage::Credit(credit),
        })) = response
            .transaction
            .and_then(|transaction| transaction.payload)
        else {
            panic!("expected a CreditResponse");
        };
        let original = credit
            .completion_message(&ResponseCode::Approved, 200)
            .expect("approved Completion");
        assert_eq!(original.local_date_time, "20261208192716");
        assert_eq!(original.transmission_date_time, "20261208192716");
    }

    #[test]
    fn reject_echo_of_the_request_is_cut_before_parsing() {
        // Shape captured from a staging RejectResponse; Fiserv masks AcctNum but echoes expiry and CVV.
        let echo = r#"<![CDATA[<GMF xmlns="com/fiserv/Merchant/gmfV15.04"><CreditRequest><CommonGrp><PymtType>Credit</PymtType><TxnType>Sale</TxnType><STAN>292047</STAN><RefNum>412352216035</RefNum></CommonGrp><CardGrp><AcctNum>****************</AcctNum><CardExpiryDate>20491231</CardExpiryDate><CardType>Visa</CardType><CCVInd>Prvded</CCVInd><CCVData>987</CCVData></CardGrp><EcommGrp><EcommTxnInd>03</EcommTxnInd></EcommGrp><BogusGrp>x</BogusGrp></CreditRequest></GMF>]]&gt;"#;
        let xml = envelope(&format!(
            "<RejectResponse><CommonGrp><PymtType>Credit</PymtType><TxnType>Sale</TxnType><RefNum>412352216035</RefNum></CommonGrp><RespGrp><RespCode>001</RespCode><ErrorData>EC000 - XML Validation Error: /GMF/CreditRequest | CreditRequest | com/fiserv/Merchant/gmfV15.04 | no declaration found for element &apos;BogusGrp&apos;</ErrorData></RespGrp>{echo}</RejectResponse>"
        ));
        let response: DatawireResponse = xml.as_str().parse_xml().expect("reject parses");
        let logged = format!("{response:?}");
        assert!(!logged.contains("20491231"));
        assert!(!logged.contains("987"));

        let message = response
            .transaction
            .and_then(|transaction| transaction.payload);
        let Some(GmfPayload(GmfResponse {
            message: GmfMessage::Reject(reject),
        })) = message
        else {
            panic!("expected a RejectResponse");
        };
        let response_group = reject.response.expect("RespGrp");
        assert_eq!(
            response_group.response_code,
            Some(ResponseCode::Unrecognized("001".to_string()))
        );
        assert_eq!(
            response_group.error_data.as_deref(),
            Some("EC000 - XML Validation Error: /GMF/CreditRequest | CreditRequest | com/fiserv/Merchant/gmfV15.04 | no declaration found for element 'BogusGrp'")
        );
    }

    #[test]
    fn only_a_reject_response_is_cut() {
        let credit = "<GMF><CreditResponse><RespGrp><AddtlRespData><![CDATA[x]]></AddtlRespData></RespGrp></CreditResponse></GMF>";
        assert_eq!(without_rejected_request_echo(credit), credit);
        assert_eq!(
            without_rejected_request_echo("<GMF><RejectResponse><RespGrp/><![CDATA[echo"),
            "<GMF><RejectResponse><RespGrp/></RejectResponse></GMF>"
        );
    }

    #[test]
    fn reject_without_response_group_still_parses() {
        let xml = envelope(
            "<RejectResponse><CommonGrp><PymtType>Credit</PymtType></CommonGrp></RejectResponse>",
        );
        let response: DatawireResponse = xml.as_str().parse_xml().expect("reject parses");
        let message = response
            .transaction
            .and_then(|transaction| transaction.payload);
        assert!(matches!(
            message,
            Some(GmfPayload(GmfResponse {
                message: GmfMessage::Reject(RejectResponse { response: None })
            }))
        ));
    }

    fn saved_card(fields: serde_json::Value) -> AdditionalCardInfo {
        serde_json::from_value(fields).expect("saved card info")
    }

    #[test]
    fn saved_expiry_is_yyyymm() {
        let expiry = |month: &str, year: &str| {
            saved_card(serde_json::json!({
                "card_exp_month": month,
                "card_exp_year": year,
            }))
            .get_expiry_date_as_yyyymm()
        };
        let as_text = |expiry: Option<hyperswitch_masking::Secret<String>>| {
            expiry.map(|expiry| expiry.peek().clone())
        };
        assert_eq!(
            as_text(expiry("3", "27").expect("valid")).as_deref(),
            Some("202703")
        );
        assert_eq!(
            as_text(expiry("12", "2049").expect("valid")).as_deref(),
            Some("204912")
        );
        assert!(expiry("13", "2049").is_err());
        assert!(expiry("01", "202").is_err());
        assert!(saved_card(serde_json::json!({}))
            .get_expiry_date_as_yyyymm()
            .expect("absent")
            .is_none());
    }

    #[test]
    fn wallet_network_names_parse_for_apple_pay_and_google_pay() {
        let parse = |name| wallet_network(name).ok();
        // Apple Pay spellings.
        assert!(matches!(parse("Visa"), Some(WalletNetwork::Visa)));
        assert!(matches!(
            parse("MasterCard"),
            Some(WalletNetwork::Mastercard)
        ));
        assert!(matches!(parse("AmEx"), Some(WalletNetwork::Amex)));
        assert!(matches!(parse("Discover"), Some(WalletNetwork::Discover)));
        assert!(matches!(parse("JCB"), Some(WalletNetwork::Jcb)));
        // Google Pay spellings.
        assert!(matches!(
            parse("MASTERCARD"),
            Some(WalletNetwork::Mastercard)
        ));
        assert!(matches!(parse("AMEX"), Some(WalletNetwork::Amex)));
        // Parsed but not a Rapid Connect wallet network, and unknown names.
        assert!(parse("INTERAC").is_none());
        assert!(parse("chinaUnionPay").is_none());
    }

    #[test]
    fn follow_up_reads_the_ntid_card_of_a_merchant_initiated_payment() {
        let ntid_card: PaymentMethodData<DefaultPCIHolder> =
            PaymentMethodData::CardDetailsForNetworkTransactionId(
                CardDetailsForNetworkTransactionId {
                    card_number: RawCardNumber(
                        "4111111111111111".parse().expect("test card number"),
                    ),
                    card_exp_month: "12".to_string().into(),
                    card_exp_year: "2030".to_string().into(),
                    card_issuer: None,
                    card_network: Some(CardNetwork::Visa),
                    card_type: None,
                    card_issuing_country: None,
                    bank_code: None,
                    nick_name: None,
                    card_holder_name: None,
                },
            );
        let source = PaymentSource::try_from(FollowUpPaymentMethod {
            payment_method: Some(&ntid_card),
            saved: None,
        })
        .expect("a follow-up accepts the NTID card");
        let PaymentSource::Card(card) = source else {
            panic!("an NTID card is charged as a card");
        };
        assert!(matches!(card.card_type, CardType::Visa));
        assert_eq!(
            card.account_number
                .as_ref()
                .map(|number| number.peek().as_str()),
            Some("4111111111111111")
        );
        assert_eq!(
            card.expiry_date
                .as_ref()
                .map(|expiry| expiry.peek().as_str()),
            Some("203012")
        );
    }

    #[test]
    fn no_reason_to_decline_approves_only_a_verification_or_a_refund() {
        let code = ResponseCode::from("785".to_string());
        assert_eq!(
            approved_status(&code, AuthorizationKind::Verification),
            Some(AttemptStatus::Charged)
        );
        assert_eq!(approved_status(&code, AuthorizationKind::Sale), None);
        assert_eq!(
            approved_status(&code, AuthorizationKind::Authorization),
            None
        );
        assert_eq!(approved_refund_status(&code), Some(RefundStatus::Success));
    }

    #[test]
    fn request_in_progress_and_timeouts_are_unknown_and_duplicates_fail() {
        let kind = |code: &str| failure_kind(&ResponseCode::from(code.to_string()));
        assert!(matches!(kind("923"), FailureKind::Unknown));
        assert!(matches!(kind("911"), FailureKind::Unknown));
        for duplicate in ["913", "776", "774", "772"] {
            assert!(
                matches!(kind(duplicate), FailureKind::Failed),
                "{duplicate}"
            );
        }
        for code in ["923", "913", "772"] {
            assert_eq!(
                approved_refund_status(&ResponseCode::from(code.to_string())),
                None
            );
        }
    }

    #[test]
    fn saved_card_network_is_required_and_parsed() {
        let network = |name: &str| {
            saved_card_network(Some(&saved_card(
                serde_json::json!({ "card_network": name }),
            )))
        };
        assert_eq!(
            network("AmericanExpress").expect("known"),
            CardNetwork::AmericanExpress
        );
        assert_eq!(network("Visa").expect("known"), CardNetwork::Visa);
        assert!(network("NotANetwork").is_err());
        assert!(saved_card_network(Some(&saved_card(serde_json::json!({})))).is_err());
        assert!(saved_card_network(None).is_err());
    }

    #[test]
    fn reversal_response_parses_without_the_card_number() {
        let xml = envelope(&format!(
            "<ReversalResponse><CommonGrp><PymtType>Credit</PymtType><TxnType>Authorization</TxnType><STAN>683184</STAN><RefNum>107919896778</RefNum><TxnAmt>11314</TxnAmt><TxnCrncy>840</TxnCrncy></CommonGrp><CardGrp><AcctNum>{TEST_PAN}</AcctNum></CardGrp><RespGrp><RespCode>000</RespCode><AuthID>OK479C</AuthID><AddtlRespData>APPROVAL</AddtlRespData></RespGrp><OrigAuthGrp><OrigAuthID>OK479C</OrigAuthID></OrigAuthGrp></ReversalResponse>"
        ));
        let response: DatawireResponse = xml.as_str().parse_xml().expect("reversal parses");
        assert!(!format!("{response:?}").contains(TEST_PAN));
        let message = response
            .transaction
            .and_then(|transaction| transaction.payload);
        let Some(GmfPayload(GmfResponse {
            message: GmfMessage::Reversal(reversal),
        })) = message
        else {
            panic!("expected a ReversalResponse");
        };
        let response_group = reversal.response.expect("RespGrp");
        assert_eq!(response_group.response_code, Some(ResponseCode::Approved));
    }

    fn split_name(full_name: &str) -> Option<(String, Option<String>, String)> {
        CardholderName::split(full_name)
            .expect("valid name")
            .map(|name| {
                (
                    name.first.peek().clone(),
                    name.middle.map(|middle| middle.peek().clone()),
                    name.last.peek().clone(),
                )
            })
    }

    #[test]
    fn cardholder_name_splits_first_middle_last() {
        let three = Some((
            "fname".to_string(),
            Some("mname".to_string()),
            "lname".to_string(),
        ));
        assert_eq!(split_name("fname mname lname"), three);
        assert_eq!(split_name("  fname   mname  lname "), three);
        assert_eq!(
            split_name("fname m1 m2 lname"),
            Some((
                "fname".to_string(),
                Some("m1 m2".to_string()),
                "lname".to_string()
            ))
        );
        assert_eq!(
            split_name("fname lname"),
            Some(("fname".to_string(), None, "lname".to_string()))
        );
        assert_eq!(split_name("fname"), None);
        assert_eq!(split_name(""), None);
    }

    #[test]
    fn cardholder_name_rejects_a_part_over_35_characters() {
        assert!(CardholderName::split(&format!("fname {} lname", "m".repeat(36))).is_err());
    }

    fn avs() -> Option<CustomerInfoGroup> {
        Some(CustomerInfoGroup {
            billing_address: "1307 Walt Whitman Road".to_string().into(),
            billing_postal_code: "11747".to_string().into(),
            first_name: None,
            last_name: None,
            middle_name: None,
        })
    }

    #[test]
    fn name_verification_goes_in_xsd_order_for_visa_and_mastercard() {
        for card_type in [CardType::Visa, CardType::MasterCard] {
            let name = CardholderName::split("fname mname lname").expect("valid name");
            let info = with_name_verification(avs(), card_type, name).expect("AVS group");
            let xml = quick_xml::se::to_string_with_root("CustInfoGrp", &info).expect("xml");
            assert!(xml.contains(
                "<AVSBillingPostalCode>11747</AVSBillingPostalCode><CHFirstNm>fname</CHFirstNm><CHLastNm>lname</CHLastNm><CHMidNm>mname</CHMidNm>"
            ));
        }
    }

    #[test]
    fn name_verification_needs_avs_and_a_visa_or_mastercard() {
        let name = || CardholderName::split("fname mname lname").expect("valid name");
        assert!(with_name_verification(None, CardType::Visa, name()).is_none());
        let amex = with_name_verification(avs(), CardType::Amex, name()).expect("AVS group");
        assert!(
            amex.first_name.is_none() && amex.middle_name.is_none() && amex.last_name.is_none()
        );
    }
}
