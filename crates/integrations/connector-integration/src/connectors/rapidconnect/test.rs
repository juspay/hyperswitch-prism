#[cfg(test)]
#[allow(clippy::expect_used)]
#[allow(clippy::panic)]
mod tests {
    use common_enums::Currency;
    use common_utils::ext_traits::XmlExt;

    use crate::connectors::rapidconnect::{
        responses::{
            CvvResult, DatawireResponse, GmfMessage, GmfPayload, GmfResponse, RejectResponse,
            ResponseCode, VisaFundingSource,
        },
        transformers::{
            currency_from_numeric, ReferenceNumber, StanFlow, BILLING_LINE1, BILLING_ZIP,
            WEBSITE_URL_VISA_DISCOVER,
        },
    };

    #[test]
    fn stan_uses_flow_digit_and_last_five_id_digits() {
        let reference = ReferenceNumber("2612192716".to_string());
        assert_eq!(reference.stan(StanFlow::AuthorizeOrSale), "192716");
        let short = ReferenceNumber("42".to_string());
        assert_eq!(short.stan(StanFlow::AuthorizeOrSale), "100042");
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
    fn reject_echo_of_the_request_is_cut_before_parsing() {
        let echo = format!(
            r#"<![CDATA[<?xml version="1.0" encoding="UTF-8"?><GMF xmlns="com/fiserv/Merchant/gmfV15.04"><CreditRequest><CardGrp><AcctNum>{TEST_PAN}</AcctNum><CardExpiryDate>204912</CardExpiryDate><CCVData>123</CCVData></CardGrp></CreditRequest></GMF>]]&gt;"#
        );
        let xml = envelope(&format!(
            "<RejectResponse><CommonGrp><PymtType>Credit</PymtType></CommonGrp><RespGrp><RespCode>001</RespCode><ErrorData>EC000 - XML Validation Error</ErrorData></RespGrp>{echo}</RejectResponse>"
        ));
        let response: DatawireResponse = xml.as_str().parse_xml().expect("reject parses");
        let logged = format!("{response:?}");
        assert!(!logged.contains(TEST_PAN));
        assert!(!logged.contains("204912"));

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
            Some("EC000 - XML Validation Error")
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
}
