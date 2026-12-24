//! Amex GCAG card authorization (1100 / 1110).
use crate::types::ResponseRouterData;
use common_enums::AttemptStatus;
use common_utils::money::MinorUnit;
use domain_types::{
    connector_flow::Authorize,
    connector_types::{PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, ResponseId},
    errors,
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::{ConnectorSpecificConfig, ErrorResponse, FlowStatus},
    router_data_v2::RouterDataV2,
    router_request_types::AuthoriseIntegrityObject,
};
use hyperswitch_masking::{PeekInterface, Secret};
use serde::{Deserialize, Serialize};

// Card-not-present GCAG profile and transaction fields from the supplied ATS curl.
const MESSAGE_TYPE_AUTHORIZE: &str = "1100";
const MESSAGE_TYPE_AUTHORIZE_RESPONSE: &str = "1110";
const ACTION_CODE_APPROVED: &str = "000";
const TRANSACTION_PROCESSING_CODE: &str = "004000";
const FUNCTION_CODE: &str = "100";
const DEFAULT_MESSAGE_REASON_CODE: &str = "1900";
const CARD_DATA_INPUT_CAPABILITY: &str = "6";
const CARDMEMBER_AUTHENTICATION_CAPABILITY: &str = "0";
const CARD_CAPTURE_CAPABILITY: &str = "0";
const OPERATING_ENVIRONMENT: &str = "5";
const CARDMEMBER_PRESENT: &str = "S";
const CARD_PRESENT: &str = "0";
const CARD_DATA_INPUT_MODE: &str = "6";
const CARDMEMBER_AUTHENTICATION_METHOD: &str = "0";
const CARDMEMBER_AUTHENTICATION_ENTITY: &str = "0";
const CARD_DATA_OUTPUT_CAPABILITY: &str = "1";
const TERMINAL_OPERATING_CAPABILITY: &str = "1";
const PIN_CAPTURE_CAPABILITY: &str = "0";

fn card_expiry(year: &str, month: &str) -> Result<Secret<String>, errors::IntegrationError> {
    let year = match year {
        value if value.len() == 4 && value.bytes().all(|c| c.is_ascii_digit()) => &value[2..],
        value if value.len() == 2 && value.bytes().all(|c| c.is_ascii_digit()) => value,
        _ => {
            return Err(errors::IntegrationError::InvalidDataFormat {
                field_name: "card_exp_year",
                context: Default::default(),
            })
        }
    };
    let month_number =
        month
            .parse::<u8>()
            .map_err(|_| errors::IntegrationError::InvalidDataFormat {
                field_name: "card_exp_month",
                context: Default::default(),
            })?;
    if !(1..=12).contains(&month_number) {
        return Err(errors::IntegrationError::InvalidDataFormat {
            field_name: "card_exp_month",
            context: Default::default(),
        });
    }
    Ok(Secret::new(format!("{year}{month_number:02}")))
}

#[derive(Debug, Clone)]
pub struct AmexAuthType {
    pub merchant_id: String,
    pub routing_indicator: String,
}
impl TryFrom<&ConnectorSpecificConfig> for AmexAuthType {
    type Error = error_stack::Report<errors::IntegrationError>;
    fn try_from(config: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match config {
            ConnectorSpecificConfig::Amex {
                merchant_id,
                routing_indicator,
                ..
            } => {
                if merchant_id.is_empty()
                    || merchant_id.len() > 15
                    || !merchant_id.bytes().all(|c| c.is_ascii_digit())
                {
                    return Err(errors::IntegrationError::InvalidDataFormat {
                        field_name: "merchant_id",
                        context: Default::default(),
                    }
                    .into());
                }
                if routing_indicator.len() != 3
                    || !routing_indicator.bytes().all(|c| c.is_ascii_digit())
                {
                    return Err(errors::IntegrationError::InvalidDataFormat {
                        field_name: "routing_indicator",
                        context: Default::default(),
                    }
                    .into());
                }
                Ok(Self {
                    merchant_id: merchant_id.clone(),
                    routing_indicator: routing_indicator.clone(),
                })
            }
            _ => Err(errors::IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

fn merchant_fields(
    default_country: &str,
    default_mcc: &str,
    merchant_details: Option<&domain_types::frm::frm_types::MerchantDetails>,
) -> Result<(String, String), errors::IntegrationError> {
    let merchant_country = merchant_details
        .and_then(|details| details.merchant_country_code)
        .map(|country| format!("{:03}", common_enums::CountryAlpha2::to_numeric(country)))
        .unwrap_or_else(|| default_country.to_string());
    let merchant_category_code = merchant_details
        .and_then(|details| details.merchant_category_code)
        .map(|mcc| format!("{mcc:04}"))
        .unwrap_or_else(|| default_mcc.to_string());
    if merchant_country.len() != 3 || !merchant_country.bytes().all(|c| c.is_ascii_digit()) {
        return Err(errors::IntegrationError::InvalidDataFormat {
            field_name: "merchant_country_code",
            context: Default::default(),
        });
    }
    if merchant_category_code.len() != 4
        || !merchant_category_code.bytes().all(|c| c.is_ascii_digit())
    {
        return Err(errors::IntegrationError::InvalidDataFormat {
            field_name: "merchant_category_code",
            context: Default::default(),
        });
    }
    Ok((merchant_country, merchant_category_code))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PointOfServiceData {
    card_data_inp_cpbl_cd: &'static str,
    #[serde(rename = "CMAuthnCpblCd")]
    cm_authn_cpbl_cd: &'static str,
    card_cptr_cpbl_cd: &'static str,
    opr_envir_cd: &'static str,
    #[serde(rename = "CMPresentCd")]
    cm_present_cd: &'static str,
    card_present_cd: &'static str,
    card_data_inp_mode_cd: &'static str,
    #[serde(rename = "CMAuthnMthdCd")]
    cm_authn_mthd_cd: &'static str,
    #[serde(rename = "CMAuthnEnttyCd")]
    cm_authn_entty_cd: &'static str,
    card_data_op_cpbl_cd: &'static str,
    trmnl_op_cpbl_cd: &'static str,
    #[serde(rename = "PINCptrCpblCd")]
    pin_cptr_cpbl_cd: &'static str,
}
impl Default for PointOfServiceData {
    fn default() -> Self {
        // ATS-approved card-not-present profile from the verified card curl.
        Self {
            card_data_inp_cpbl_cd: CARD_DATA_INPUT_CAPABILITY,
            cm_authn_cpbl_cd: CARDMEMBER_AUTHENTICATION_CAPABILITY,
            card_cptr_cpbl_cd: CARD_CAPTURE_CAPABILITY,
            opr_envir_cd: OPERATING_ENVIRONMENT,
            cm_present_cd: CARDMEMBER_PRESENT,
            card_present_cd: CARD_PRESENT,
            card_data_inp_mode_cd: CARD_DATA_INPUT_MODE,
            cm_authn_mthd_cd: CARDMEMBER_AUTHENTICATION_METHOD,
            cm_authn_entty_cd: CARDMEMBER_AUTHENTICATION_ENTITY,
            card_data_op_cpbl_cd: CARD_DATA_OUTPUT_CAPABILITY,
            trmnl_op_cpbl_cd: TERMINAL_OPERATING_CAPABILITY,
            pin_cptr_cpbl_cd: PIN_CAPTURE_CAPABILITY,
        }
    }
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct CardAcceptorIdentification {
    mer_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct AmexAuthorizeRequest {
    msg_typ_id: &'static str,
    card_nbr: Secret<String>,
    trans_proc_cd: &'static str,
    trans_amt: i64,
    xmit_ts: String,
    mer_sys_trace_aud_nbr: String,
    trans_ts: String,
    card_expr_dt: Secret<String>,
    acq_inst_ctry_cd: String,
    point_of_service_data: PointOfServiceData,
    func_cd: &'static str,
    msg_rsn_cd: String,
    mer_ctgy_cd: String,
    card_acceptor_identification: CardAcceptorIdentification,
    trans_curr_cd: String,
}
impl<T: PaymentMethodDataTypes>
    TryFrom<
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    > for AmexAuthorizeRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;
    fn try_from(
        data: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = AmexAuthType::try_from(&data.connector_config)?;
        let (default_country, default_mcc) = match &data.connector_config {
            ConnectorSpecificConfig::Amex {
                merchant_country_code,
                merchant_category_code,
                ..
            } => (merchant_country_code, merchant_category_code),
            _ => {
                return Err(errors::IntegrationError::FailedToObtainAuthType {
                    context: Default::default(),
                }
                .into())
            }
        };
        let (merchant_country, merchant_category_code) = merchant_fields(
            default_country,
            default_mcc,
            data.request.merchant_details.as_ref(),
        )?;
        let card = match &data.request.payment_method_data {
            PaymentMethodData::Card(card) => card,
            _ => {
                return Err(errors::IntegrationError::NotImplemented(
                    "Amex GCAG Authorize supports card payments only".to_string(),
                    Default::default(),
                )
                .into())
            }
        };
        let card_expr_dt = card_expiry(card.card_exp_year.peek(), card.card_exp_month.peek())?;
        let now = common_utils::date_time::now();
        let trans_ts = format!(
            "{:02}{:02}{:02}{:02}{:02}{:02}",
            now.year() % 100,
            u8::from(now.month()),
            now.day(),
            now.hour(),
            now.minute(),
            now.second()
        );
        let xmit_ts = trans_ts[2..].to_string();
        let reference = &data.resource_common_data.connector_request_reference_id;
        let stan: String = reference
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_uppercase())
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if stan.is_empty() {
            return Err(errors::IntegrationError::MissingRequiredField {
                field_name: "connector_request_reference_id",
                context: Default::default(),
            }
            .into());
        }
        Ok(Self {
            msg_typ_id: MESSAGE_TYPE_AUTHORIZE,
            card_nbr: Secret::new(card.card_number.peek().to_string()),
            trans_proc_cd: TRANSACTION_PROCESSING_CODE,
            trans_amt: data.request.money.amount().get_amount_as_i64(),
            xmit_ts,
            mer_sys_trace_aud_nbr: format!("{stan:0>6}"),
            trans_ts,
            card_expr_dt,
            acq_inst_ctry_cd: merchant_country,
            point_of_service_data: PointOfServiceData::default(),
            func_cd: FUNCTION_CODE,
            // The verified ATS card request sends MsgRsnCd 1900.
            msg_rsn_cd: DEFAULT_MESSAGE_REASON_CODE.to_string(),
            mer_ctgy_cd: merchant_category_code,
            card_acceptor_identification: CardAcceptorIdentification {
                mer_id: auth.merchant_id,
            },
            trans_curr_cd: data.request.currency.iso_4217().to_string(),
        })
    }
}

/// The echoed PAN is deliberately omitted to avoid storing or logging card data.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AmexAuthorizeResponse {
    pub msg_typ_id: String,
    pub trans_act_cd: String,
    #[serde(default)]
    pub trans_id: Option<String>,
    #[serde(default)]
    pub trans_aprv_cd: Option<String>,
    #[serde(default)]
    pub trans_amt: Option<i64>,
    #[serde(default)]
    pub trans_curr_cd: Option<String>,
}
pub(crate) fn action_code_message(code: &str) -> &'static str {
    match code {
        ACTION_CODE_APPROVED => "Approved",
        "100" => "Deny",
        "101" => "Expired card",
        "110" => "Invalid amount",
        "111" => "Invalid account",
        "116" => "Insufficient funds",
        "181" => "Format error",
        "183" => "Invalid currency",
        "200" => "Deny - pick up card",
        "909" => "System malfunction",
        "912" => "Issuer unavailable",
        _ => "Amex authorization declined",
    }
}
impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<AmexAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;
    fn try_from(
        item: ResponseRouterData<AmexAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let approved = response.msg_typ_id == MESSAGE_TYPE_AUTHORIZE_RESPONSE
            && response.trans_act_cd == ACTION_CODE_APPROVED;
        let status = if approved {
            AttemptStatus::Authorized
        } else if response.msg_typ_id == MESSAGE_TYPE_AUTHORIZE_RESPONSE {
            AttemptStatus::AuthorizationFailed
        } else {
            AttemptStatus::Failure
        };
        let payment_response = if approved {
            let id = response
                .trans_id
                .clone()
                .filter(|id| !id.is_empty())
                .ok_or_else(|| errors::ConnectorError::response_handling_failed(item.http_code))?;
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(id.clone()),
                redirection_data: None,
                connector_metadata: response
                    .trans_aprv_cd
                    .as_ref()
                    .map(|code| serde_json::json!({"approval_code": code})),
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(id),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            })
        } else {
            let (code, message) = if response.msg_typ_id == MESSAGE_TYPE_AUTHORIZE_RESPONSE {
                (
                    response.trans_act_cd.clone(),
                    action_code_message(&response.trans_act_cd),
                )
            } else {
                (
                    "UNEXPECTED_MESSAGE_TYPE".to_string(),
                    "Unexpected Amex response message type",
                )
            };
            Err(ErrorResponse {
                code,
                message: message.to_string(),
                reason: Some(message.to_string()),
                status_code: item.http_code,
                attempt_status: Some(FlowStatus::Payment(status)),
                connector_transaction_id: response.trans_id.clone(),
                ..Default::default()
            })
        };
        // The verified 1110 approval echoes both fields. Require them on success
        // so an incomplete response cannot bypass the framework integrity check.
        let integrity_object = if approved {
            let amount = response
                .trans_amt
                .map(MinorUnit::new)
                .ok_or_else(|| errors::ConnectorError::response_handling_failed(item.http_code))?;
            let currency = response
                .trans_curr_cd
                .as_deref()
                .and_then(crate::utils::currency_from_iso_4217_numeric)
                .ok_or_else(|| errors::ConnectorError::response_handling_failed(item.http_code))?;
            Some(AuthoriseIntegrityObject { amount, currency })
        } else {
            // GCAG may omit echoed amount and currency on a declined authorization.
            None
        };
        Ok(Self {
            response: payment_response,
            request: PaymentsAuthorizeData {
                integrity_object,
                ..item.router_data.request.clone()
            },
            resource_common_data: PaymentFlowData {
                status,
                ..item.router_data.resource_common_data.clone()
            },
            ..item.router_data
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyperswitch_masking::ExposeInterface;

    #[test]
    fn card_expiry_validates_gcag_year_month() {
        assert_eq!(card_expiry("2028", "12").unwrap().expose(), "2812");
        assert_eq!(card_expiry("28", "1").unwrap().expose(), "2801");
        assert!(card_expiry("a€", "12").is_err());
        assert!(card_expiry("2028", "13").is_err());
    }

    #[test]
    fn merchant_fields_use_account_defaults_and_payment_details() {
        let defaults = merchant_fields("250", "4111", None).unwrap();
        assert_eq!(defaults, ("250".to_string(), "4111".to_string()));

        let details = domain_types::frm::frm_types::MerchantDetails {
            merchant_country_code: Some(common_enums::CountryAlpha2::US),
            merchant_category_code: Some(5411),
            ..Default::default()
        };
        let resolved = merchant_fields("250", "4111", Some(&details)).unwrap();
        assert_eq!(resolved, ("840".to_string(), "5411".to_string()));
        assert!(merchant_fields("FR", "4111", None).is_err());
        assert!(merchant_fields("250", "not-an-mcc", None).is_err());
    }

    #[test]
    fn amex_account_requires_valid_merchant_number_and_route() {
        let mut config = ConnectorSpecificConfig::Amex {
            merchant_id: "2825721442".to_string(),
            routing_indicator: "050".to_string(),
            merchant_country_code: "250".to_string(),
            merchant_category_code: "4111".to_string(),
            base_url: None,
        };
        assert!(AmexAuthType::try_from(&config).is_ok());
        if let ConnectorSpecificConfig::Amex {
            routing_indicator, ..
        } = &mut config
        {
            *routing_indicator = "50".to_string();
        }
        assert!(AmexAuthType::try_from(&config).is_err());
    }

    #[test]
    fn card_authorize_matches_ats_wire_shape() {
        let request = AmexAuthorizeRequest {
            msg_typ_id: "1100",
            card_nbr: Secret::new("373953192351004".to_string()),
            trans_proc_cd: "004000",
            trans_amt: 38800,
            xmit_ts: "0107133000".to_string(),
            mer_sys_trace_aud_nbr: "ABC123".to_string(),
            trans_ts: "260107133000".to_string(),
            card_expr_dt: Secret::new("2812".to_string()),
            acq_inst_ctry_cd: "250".to_string(),
            point_of_service_data: PointOfServiceData::default(),
            func_cd: "100",
            msg_rsn_cd: "1900".to_string(),
            mer_ctgy_cd: "4111".to_string(),
            card_acceptor_identification: CardAcceptorIdentification {
                mer_id: "2825721442".to_string(),
            },
            trans_curr_cd: "978".to_string(),
        };
        let xml =
            crate::utils::serialize_to_xml_string_with_root("CardTransaction", &request).unwrap();
        assert_eq!(xml, concat!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><CardTransaction>",
            "<MsgTypId>1100</MsgTypId><CardNbr>373953192351004</CardNbr><TransProcCd>004000</TransProcCd>",
            "<TransAmt>38800</TransAmt><XmitTs>0107133000</XmitTs><MerSysTraceAudNbr>ABC123</MerSysTraceAudNbr>",
            "<TransTs>260107133000</TransTs><CardExprDt>2812</CardExprDt><AcqInstCtryCd>250</AcqInstCtryCd>",
            "<PointOfServiceData><CardDataInpCpblCd>6</CardDataInpCpblCd><CMAuthnCpblCd>0</CMAuthnCpblCd>",
            "<CardCptrCpblCd>0</CardCptrCpblCd><OprEnvirCd>5</OprEnvirCd><CMPresentCd>S</CMPresentCd>",
            "<CardPresentCd>0</CardPresentCd><CardDataInpModeCd>6</CardDataInpModeCd>",
            "<CMAuthnMthdCd>0</CMAuthnMthdCd><CMAuthnEnttyCd>0</CMAuthnEnttyCd>",
            "<CardDataOpCpblCd>1</CardDataOpCpblCd><TrmnlOpCpblCd>1</TrmnlOpCpblCd>",
            "<PINCptrCpblCd>0</PINCptrCpblCd></PointOfServiceData><FuncCd>100</FuncCd>",
            "<MsgRsnCd>1900</MsgRsnCd><MerCtgyCd>4111</MerCtgyCd>",
            "<CardAcceptorIdentification><MerId>2825721442</MerId></CardAcceptorIdentification>",
            "<TransCurrCd>978</TransCurrCd></CardTransaction>"));
        let body = format!("AuthorizationRequestParam={xml}");
        assert!(body.starts_with("AuthorizationRequestParam=<?xml"));
        assert!(!body.contains('\n'));
        assert_eq!(request.card_nbr.expose(), "373953192351004");
    }

    #[test]
    fn card_response_parses_approval_and_decline_without_pan() {
        let approved = r#"<?xml version="1.0" encoding="UTF-8"?><CardTransaction><MsgTypId>1110</MsgTypId><CardNbr>373953192351004</CardNbr><TransAmt>38800</TransAmt><TransId>000004703791702</TransId><TransAprvCd>791702</TransAprvCd><TransCurrCd>978</TransCurrCd><TransActCd>000</TransActCd></CardTransaction>"#;
        let response: AmexAuthorizeResponse =
            common_utils::ext_traits::deserialize_xml_to_struct(approved).unwrap();
        assert_eq!(response.msg_typ_id, "1110");
        assert_eq!(response.trans_act_cd, "000");
        assert_eq!(response.trans_id.as_deref(), Some("000004703791702"));
        assert_eq!(response.trans_aprv_cd.as_deref(), Some("791702"));
        assert_eq!(response.trans_amt, Some(38800));
        let declined = approved.replace(
            "<TransActCd>000</TransActCd>",
            "<TransActCd>200</TransActCd>",
        );
        let response: AmexAuthorizeResponse =
            common_utils::ext_traits::deserialize_xml_to_struct(&declined).unwrap();
        assert_eq!(response.trans_act_cd, "200");
        assert_eq!(
            action_code_message(&response.trans_act_cd),
            "Deny - pick up card"
        );
    }
}
