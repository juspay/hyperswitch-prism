use super::*;

// Refund XML structure
#[derive(Debug, Serialize)]
#[serde(rename = "Refund")]
struct RefundXml {
    #[serde(rename = "CustRef")]
    cust_ref: String,
    #[serde(rename = "Receipt")]
    receipt: String,
    #[serde(rename = "Amount")]
    amount: i64,
    #[serde(rename = "Security")]
    security: SecurityXml,
}

// ============================================================================
// REFUND FLOW STRUCTURES
// ============================================================================

// Refund Request Structure
#[derive(Debug, Clone, Serialize)]
pub struct BamboraapacRefundRequest {
    pub cust_ref: String,
    pub receipt: String, // Original transaction receipt/ID to refund
    pub amount: MinorUnit,
    pub username: Secret<String>,
    pub password: Secret<String>,
}

// Refund Response Structure
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct BamboraapacRefundResponse {
    pub body: RefundBodyResponse,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefundBodyResponse {
    #[serde(rename = "SubmitSingleRefundResponse")]
    pub submit_single_refund_response: SubmitSingleRefundResponse,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SubmitSingleRefundResponse {
    pub submit_single_refund_result: String, // HTML-encoded XML string
}

// Inner refund response structure (after decoding HTML entities)
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct RefundResponseInner {
    pub response_code: u8,
    pub timestamp: Option<String>,
    pub receipt: String,
    pub settlement_date: Option<String>,
    pub declined_code: Option<String>,
    pub declined_message: Option<String>,
}

// ============================================================================
// REFUND FLOW TRANSFORMERS
// ============================================================================

// Refund Request Transformation
impl
    TryFrom<
        &RouterDataV2<
            domain_types::connector_flow::Refund,
            RefundFlowData,
            RefundsData,
            RefundsResponseData,
        >,
    > for BamboraapacRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        router_data: &RouterDataV2<
            domain_types::connector_flow::Refund,
            RefundFlowData,
            RefundsData,
            RefundsResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = BamboraapacAuthType::try_from(&router_data.connector_config)?;

        // Get the connector transaction ID to refund
        let receipt = router_data.request.connector_transaction_id.clone();

        Ok(Self {
            cust_ref: router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            receipt,
            amount: router_data.request.refund_money.amount(),
            username: auth.username,
            password: auth.password,
        })
    }
}

// Refund Response Transformation
impl TryFrom<ResponseRouterData<BamboraapacRefundResponse, Self>>
    for RouterDataV2<
        domain_types::connector_flow::Refund,
        RefundFlowData,
        RefundsData,
        RefundsResponseData,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<BamboraapacRefundResponse, Self>,
    ) -> Result<Self, Self::Error> {
        use common_utils::ext_traits::XmlExt;

        let router_data = &item.router_data;

        // Decode the HTML-encoded inner XML
        let inner_xml = item
            .response
            .body
            .submit_single_refund_response
            .submit_single_refund_result
            .replace("&lt;", "<")
            .replace("&gt;", ">");

        // Parse the inner RefundResponse XML
        let response: RefundResponseInner = inner_xml.as_str().parse_xml().change_context(
            crate::utils::response_handling_fail_for_connector(item.http_code, "bamboraapac"),
        )?;

        // Map Bambora response code to standard refund status (0 = Approved)
        let refund_status = if response.response_code == 0 {
            common_enums::RefundStatus::Success
        } else {
            common_enums::RefundStatus::Failure
        };

        // Handle error responses
        if refund_status == common_enums::RefundStatus::Failure {
            return Ok(Self {
                resource_common_data: RefundFlowData {
                    status: refund_status,
                    ..router_data.resource_common_data.clone()
                },
                response: Err(ErrorResponse {
                    code: response
                        .declined_code
                        .clone()
                        .unwrap_or_else(|| "DECLINED".to_string()),
                    message: response
                        .declined_message
                        .clone()
                        .unwrap_or_else(|| "Refund declined".to_string()),
                    reason: response.declined_message.clone(),
                    status_code: item.http_code,
                    attempt_status: None,
                    connector_transaction_id: Some(response.receipt.clone()),
                    network_decline_code: response.declined_code.clone(),
                    network_advice_code: None,
                    network_error_message: response.declined_message.clone(),
                    typed_connector_response: None,
                    raw_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                }),
                ..router_data.clone()
            });
        }

        // Success response
        let refund_response_data = RefundsResponseData {
            connector_refund_id: response.receipt.clone(),
            refund_status,
            status_code: item.http_code,
            acquirer_reference_number: None,
        };

        Ok(Self {
            resource_common_data: RefundFlowData {
                status: refund_status,
                ..router_data.resource_common_data.clone()
            },
            response: Ok(refund_response_data),
            ..router_data.clone()
        })
    }
}

impl GetSoapXml for BamboraapacRefundRequest {
    fn to_soap_xml(&self) -> String {
        // Build the inner Refund XML using quick-xml
        let refund_xml = RefundXml {
            cust_ref: self.cust_ref.clone(),
            receipt: self.receipt.clone(),
            amount: self.amount.get_amount_as_i64(),
            security: SecurityXml {
                username: self.username.peek().to_string(),
                password: self.password.peek().to_string(),
            },
        };

        // Serialize using quick-xml
        let refund_xml_string =
            quick_xml::se::to_string(&refund_xml).unwrap_or_else(|_| String::from("<Refund/>"));

        // Wrap in SOAP envelope
        format!(
            r#"<soapenv:Envelope xmlns:soapenv="http://schemas.xmlsoap.org/soap/envelope/" xmlns:dts="http://www.ippayments.com.au/interface/api/dts">
<soapenv:Header/>
<soapenv:Body>
<dts:SubmitSingleRefund>
<dts:trnXML><![CDATA[{refund_xml_string}]]></dts:trnXML>
</dts:SubmitSingleRefund>
</soapenv:Body>
</soapenv:Envelope>"#
        )
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        super::super::BamboraapacRouterData<
            RouterDataV2<
                domain_types::connector_flow::Refund,
                RefundFlowData,
                RefundsData,
                RefundsResponseData,
            >,
            T,
        >,
    > for BamboraapacRefundRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        data: super::super::BamboraapacRouterData<
            RouterDataV2<
                domain_types::connector_flow::Refund,
                RefundFlowData,
                RefundsData,
                RefundsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        Self::try_from(&data.router_data)
    }
}
