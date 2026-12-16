use super::*;

pub const SIGNATURE_VERSION: &str = "HMAC_SHA256_V1";
pub const DS_VERSION: &str = "0.0";
pub const XMLNS_WEB_URL: &str = "http://webservices.apl02.redsys.es";
pub const REDSYS_SOAP_ACTION: &str = "consultaOperaciones";
pub const REDSYS_ORDER_ID_METADATA_KEY: &str = "order_id";
pub const REDSYS_ORDER_ID_MAX_LENGTH: usize = 12;

pub(super) type Error = Report<IntegrationError>;
pub(super) type ResponseError = Report<ConnectorError>;

fn get_redsys_order_id_from_metadata(
    metadata: Option<&Secret<serde_json::Value>>,
) -> Option<String> {
    metadata
        .and_then(|meta| meta.peek().as_object())
        .and_then(|obj| obj.get(REDSYS_ORDER_ID_METADATA_KEY))
        .and_then(|value| value.as_str())
        .map(|s| s.to_string())
        .filter(|s| s.len() <= REDSYS_ORDER_ID_MAX_LENGTH)
}

pub(super) fn get_ds_merchant_order(
    connector_request_reference_id: String,
    metadata: Option<&Secret<serde_json::Value>>,
) -> Result<String, Error> {
    if connector_request_reference_id.len() <= REDSYS_ORDER_ID_MAX_LENGTH {
        return Ok(connector_request_reference_id);
    }

    Ok(get_redsys_order_id_from_metadata(metadata).ok_or_else(|| {
        IntegrationError::MaxFieldLengthViolated {
            connector: "Redsys".to_string(),
            field_name: "ds_merchant_order".to_string(),
            max_length: REDSYS_ORDER_ID_MAX_LENGTH,
            received_length: connector_request_reference_id.len(),
            context: Default::default(),
        }
    })?)
}

// Common Structs
/// Authentication credentials for Redsys connector
pub struct RedsysAuthType {
    pub(in crate::connectors::redsys) merchant_id: Secret<String>,
    pub(in crate::connectors::redsys) terminal_id: Secret<String>,
    pub(in crate::connectors::redsys) sha256_pwd: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for RedsysAuthType {
    type Error = Error;
    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        if let ConnectorSpecificConfig::Redsys {
            merchant_id,
            terminal_id,
            sha256_pwd,
            ..
        } = auth_type
        {
            Ok(Self {
                merchant_id: merchant_id.to_owned(),
                terminal_id: terminal_id.to_owned(),
                sha256_pwd: sha256_pwd.to_owned(),
            })
        } else {
            Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into())
        }
    }
}

fn des_encrypt(message: &str, key: &str) -> Result<Vec<u8>, Report<IntegrationError>> {
    let iv_array = [0u8; crypto::TripleDesEde3CBC::TRIPLE_DES_IV_LENGTH];
    let iv = iv_array.to_vec();
    let key_bytes = BASE64_ENGINE
        .decode(key)
        .change_context(IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        })
        .attach_printable("Base64 decoding failed")?;
    let triple_des =
        crypto::TripleDesEde3CBC::new(Some(common_enums::CryptoPadding::ZeroPadding), iv)
            .change_context(IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })
            .attach_printable("Triple DES encryption failed")?;
    let encrypted = triple_des
        .encode_message(&key_bytes, message.as_bytes())
        .change_context(IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        })
        .attach_printable("Triple DES encryption failed")?;
    let expected_len = encrypted.len() - crypto::TripleDesEde3CBC::TRIPLE_DES_IV_LENGTH;
    let encrypted_trimmed = encrypted
        .get(..expected_len)
        .ok_or(IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        })
        .attach_printable("Failed to trim encrypted data to the expected length")?;
    Ok(encrypted_trimmed.to_vec())
}

/// Generates HMAC-SHA256 signature for Redsys API requests
pub(super) fn get_signature(
    order_id: &str,
    params: &str,
    key: &str,
) -> Result<String, Report<IntegrationError>> {
    let secret_ko = des_encrypt(order_id, key)?;
    let result =
        crypto::HmacSha256::sign_message(&crypto::HmacSha256, &secret_ko, params.as_bytes())
            .map_err(|_| IntegrationError::RequestEncodingFailed {
                context: Default::default(),
            })?;
    let encoded = BASE64_ENGINE.encode(result);
    Ok(encoded)
}

pub(super) fn get_redsys_attempt_status(
    ds_response: responses::DsResponse,
    capture_method: Option<enums::CaptureMethod>,
    is_three_ds: bool,
    http_status: u16,
) -> Result<common_enums::AttemptStatus, ResponseError> {
    // Redsys consistently provides a 4-digit response code, where numbers ranging from 0000 to 0099 indicate successful transactions

    if ds_response.0.starts_with("00") && ds_response.0.as_str() != "0002" {
        match capture_method {
            Some(enums::CaptureMethod::Automatic) | None => {
                Ok(common_enums::AttemptStatus::Charged)
            }
            Some(enums::CaptureMethod::Manual) => Ok(common_enums::AttemptStatus::Authorized),
            _ => Err(Report::new(
                ConnectorError::response_handling_failed_with_context(
                    http_status,
                    Some("capture method not supported".to_string()),
                ),
            )),
        }
    } else {
        match ds_response.0.as_str() {
            "0900" => Ok(common_enums::AttemptStatus::Charged),
            "0400" | "0481" | "0940" | "9915" => Ok(common_enums::AttemptStatus::Voided),
            "0950" => Ok(common_enums::AttemptStatus::VoidFailed),
            "0195" => {
                // 0195 = Soft decline (issuer requests authentication)
                // If 3DS was requested → pending (issuer wants auth, flow continues)
                // If no 3DS was requested → failed (issuer rejected because they want 3DS)
                if is_three_ds {
                    Ok(common_enums::AttemptStatus::AuthenticationPending)
                } else {
                    Ok(common_enums::AttemptStatus::AuthenticationFailed)
                }
            }
            "0112" | "8210" | "8220" | "9998" | "9999" => {
                Ok(common_enums::AttemptStatus::AuthenticationPending)
            }
            "0129" | "0184" | "9256" | "9257" => {
                Ok(common_enums::AttemptStatus::AuthenticationFailed)
            }
            "0107" | "0300" => Ok(common_enums::AttemptStatus::Pending),
            "0101" | "0102" | "0104" | "0106" | "0110" | "0114" | "0115" | "0116" | "0117"
            | "0118" | "0121" | "0123" | "0125" | "0126" | "0130" | "0162" | "0163" | "0171"
            | "0172" | "0173" | "0174" | "0180" | "0181" | "0182" | "0187" | "0190" | "0191"
            | "0193" | "0201" | "0202" | "0204" | "0206" | "0290" | "0881" | "0904" | "0909"
            | "0912" | "0913" | "0941" | "0944" | "0945" | "0965" | "9912" | "9064" | "9078"
            | "9093" | "9094" | "9104" | "9218" | "9253" | "9261" | "9997" | "0002" => {
                Ok(common_enums::AttemptStatus::Failure)
            }
            error => Err(Report::from(utils::response_handling_fail_for_connector(
                http_status,
                "redsys",
            ))
            .attach_printable(format!("Received Unknown Status:{error}"))),
        }
    }
}

pub(super) fn refund_status_from_ds_response(
    ds_response: responses::DsResponse,
    http_status: u16,
) -> Result<common_enums::RefundStatus, ResponseError> {
    match ds_response.0.as_str() {
        "0900" => Ok(common_enums::RefundStatus::Success),
        "9999" => Ok(common_enums::RefundStatus::Pending),
        "0950" | "0172" | "174" => Ok(common_enums::RefundStatus::Failure),
        unknown_status => Err(Report::from(utils::response_handling_fail_for_connector(
            http_status,
            "redsys",
        ))
        .attach_printable(format!("Received unknown refund status:{unknown_status}"))),
    }
}

pub(super) fn to_connector_response_data<T>(
    connector_response: &str,
    http_status: u16,
) -> Result<T, ResponseError>
where
    T: serde::de::DeserializeOwned,
{
    let decoded_bytes = utils::safe_base64_decode(connector_response.to_string())
        .change_context(
            utils::response_deserialization_fail(http_status, "redsys: response body did not match the expected format; confirm API version and connector documentation."),
        )
        .attach_printable("Failed to decode Base64")?;

    let response_data: T = serde_json::from_slice(&decoded_bytes).change_context(
        utils::response_deserialization_fail(http_status, "redsys: response body did not match the expected format; confirm API version and connector documentation."),
    )?;

    Ok(response_data)
}

fn build_threeds_form(
    ds_emv3ds: &responses::RedsysEmv3DSResponseData,
    http_status: u16,
) -> Result<router_response_types::RedirectForm, ResponseError> {
    let creq = ds_emv3ds.creq.clone().ok_or(
        utils::response_deserialization_fail(http_status, "redsys: response body did not match the expected format; confirm API version and connector documentation."),
    )?;

    let endpoint = ds_emv3ds.acs_u_r_l.clone().ok_or(
        utils::response_deserialization_fail(http_status, "redsys: response body did not match the expected format; confirm API version and connector documentation."),
    )?;

    let mut form_fields = std::collections::HashMap::new();
    form_fields.insert("creq".to_string(), creq);

    Ok(router_response_types::RedirectForm::Form {
        endpoint,
        method: common_utils::request::Method::Post,
        form_fields,
    })
}

pub(super) fn get_payments_response(
    redsys_payments_response: responses::RedsysPaymentsResponse,
    capture_method: Option<enums::CaptureMethod>,
    authentication_data: Option<domain_types::router_request_types::AuthenticationData>,
    is_three_ds: bool,
    http_code: u16,
    use_transaction_response: bool,
) -> Result<
    (
        Result<PaymentsResponseData, domain_types::router_data::ErrorResponse>,
        common_enums::AttemptStatus,
        String,
    ),
    ResponseError,
> {
    let authentication_data = Some(domain_types::router_request_types::AuthenticationData {
        threeds_server_transaction_id: authentication_data
            .clone()
            .as_ref()
            .and_then(|auth_data| auth_data.threeds_server_transaction_id.clone()),
        message_version: authentication_data
            .clone()
            .as_ref()
            .and_then(|auth_data| auth_data.message_version.clone()),
        trans_status: None,
        eci: None,
        cavv: None,
        ucaf_collection_indicator: None,
        ds_trans_id: None,
        acs_transaction_id: None,
        transaction_id: None,
        exemption_indicator: None,
        network_params: None,
        created_at: None,
        challenge_code: None,
        challenge_cancel: None,
        challenge_code_reason: None,
        message_extension: None,
        authentication_type: None,
        acs_signed_content: None,
        acs_reference_number: None,
        directory_server_id: None,
        scheme_id: None,
        authentication_stage: None,
    });

    let ds_order = redsys_payments_response.ds_order.clone();

    if let Some(ds_response) = redsys_payments_response.ds_response {
        let status =
            get_redsys_attempt_status(ds_response.clone(), capture_method, is_three_ds, http_code)?;

        let response = if domain_types::utils::is_payment_failure(status) {
            let error_message = redsys_payments_response
                .ds_response_description
                .clone()
                .unwrap_or_else(|| ds_response.0.clone());

            Err(domain_types::router_data::ErrorResponse {
                code: ds_response.0.clone(),
                message: error_message.clone(),
                reason: Some(error_message),
                status_code: http_code,
                attempt_status: None,
                connector_transaction_id: Some(redsys_payments_response.ds_order.clone()),
                network_advice_code: None,
                network_decline_code: None,
                network_error_message: None,
                typed_connector_response: None,
                raw_connector_response: None,
                raw_connector_request: None,
                typed_connector_request: None,
            })
        } else if use_transaction_response {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    redsys_payments_response.ds_order.clone(),
                ),
                redirection_data: None,
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(redsys_payments_response.ds_order.clone()),
                incremental_authorization_allowed: None,
                status_code: http_code,
                splits: None,
                payment_account_reference: None,
            })
        } else {
            Ok(PaymentsResponseData::AuthenticateResponse {
                resource_id: Some(ResponseId::ConnectorTransactionId(
                    redsys_payments_response.ds_order.clone(),
                )),
                redirection_data: None,
                authentication_data,
                connector_feature_data: None,
                connector_response_reference_id: Some(redsys_payments_response.ds_order.clone()),
                status_code: http_code,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
            })
        };

        Ok((response, status, ds_order))
    } else {
        let redirection_form = redsys_payments_response
            .ds_emv3ds
            .map(|ds_emv3ds| build_threeds_form(&ds_emv3ds, http_code))
            .transpose()?;

        let response = if use_transaction_response {
            Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(
                    redsys_payments_response.ds_order.clone(),
                ),
                redirection_data: redirection_form.map(Box::new),
                mandate_reference: None,
                connector_metadata: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(redsys_payments_response.ds_order.clone()),
                incremental_authorization_allowed: None,
                status_code: http_code,
                splits: None,
                payment_account_reference: None,
            })
        } else {
            Ok(PaymentsResponseData::AuthenticateResponse {
                resource_id: Some(ResponseId::ConnectorTransactionId(
                    redsys_payments_response.ds_order.clone(),
                )),
                redirection_data: redirection_form.map(Box::new),
                authentication_data,
                connector_feature_data: None,
                connector_response_reference_id: Some(redsys_payments_response.ds_order.clone()),
                status_code: http_code,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
            })
        };

        Ok((
            response,
            common_enums::AttemptStatus::AuthenticationPending,
            ds_order,
        ))
    }
}

// PSync

pub(super) fn find_latest_response(
    responses: Vec<responses::RedsysSyncResponseData>,
) -> Option<responses::RedsysSyncResponseData> {
    responses
        .into_iter()
        .filter(|response_data| response_data.ds_date.is_some() && response_data.ds_hour.is_some())
        .max_by(|current_response_data, next_response_data| {
            match current_response_data
                .ds_date
                .cmp(&next_response_data.ds_date)
            {
                std::cmp::Ordering::Equal => match current_response_data
                    .ds_hour
                    .cmp(&next_response_data.ds_hour)
                {
                    std::cmp::Ordering::Equal => {
                        // Higher transaction type number wins i.e., later operations (like refunds) override earlier ones
                        current_response_data
                            .ds_transactiontype
                            .cmp(&next_response_data.ds_transactiontype)
                    }
                    other => other,
                },
                other => other,
            }
        })
}

pub fn construct_sync_request(
    order_id: String,
    transaction_type: Option<String>,
    auth: RedsysAuthType,
) -> Result<Vec<u8>, Error> {
    let sync_message = if transaction_type.is_some() {
        requests::Message {
            content: requests::MessageContent::Transaction(requests::RedsysTransactionRequest {
                ds_merchant_code: auth.merchant_id,
                ds_terminal: auth.terminal_id,
                ds_order: order_id.clone(),
                ds_transaction_type: transaction_type.ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "transaction_type",
                        context: Default::default(),
                    },
                )?,
            }),
        }
    } else {
        requests::Message {
            content: requests::MessageContent::Monitor(requests::RedsysMonitorRequest {
                ds_merchant_code: auth.merchant_id,
                ds_terminal: auth.terminal_id,
                ds_order: order_id.clone(),
            }),
        }
    };

    let version = requests::RedsysVersionData {
        ds_version: DS_VERSION.to_owned(),
        message: sync_message,
    };

    let version_data = quick_xml::se::to_string(&version).change_context(
        IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        },
    )?;

    let signature = get_signature(&order_id, &version_data, auth.sha256_pwd.peek())?;

    let messages = requests::Messages {
        version,
        signature,
        signature_version: SIGNATURE_VERSION.to_owned(),
    };

    let cdata = quick_xml::se::to_string(&messages).change_context(
        IntegrationError::RequestEncodingFailed {
            context: Default::default(),
        },
    )?;

    let body = format!(
        r#"<soapenv:Envelope xmlns:soapenv="http://schemas.xmlsoap.org/soap/envelope/" xmlns:web="{}"><soapenv:Header/><soapenv:Body><web:consultaOperaciones><cadenaXML><![CDATA[{}]]></cadenaXML></web:consultaOperaciones></soapenv:Body></soapenv:Envelope>"#,
        XMLNS_WEB_URL, cdata
    );

    Ok(body.as_bytes().to_vec())
}
