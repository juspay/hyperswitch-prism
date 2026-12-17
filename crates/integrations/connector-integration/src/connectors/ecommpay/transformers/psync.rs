use super::*;

/// `errors[].code` of a status request for a payment the Gate has not registered (yet).
const TRANSACTION_NOT_FOUND_CODE: &str = "3061";

/// The operation that created the payment, selected by type — never by array position.
pub fn creating_operation(response: &EcommpayStatusResponse) -> Option<&EcommpayOperation> {
    let is_creating = |operation: &&EcommpayOperation| {
        matches!(
            operation.operation_type,
            EcommpayOperationType::Sale
                | EcommpayOperationType::Auth
                | EcommpayOperationType::Recurring
                | EcommpayOperationType::AccountVerification
        )
    };
    response
        .operations
        .as_ref()
        .and_then(|operations| operations.iter().find(is_creating))
        .or_else(|| response.operation.as_ref().filter(is_creating))
}

impl<T: PaymentMethodDataTypes + fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        EcommpayRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    > for EcommpayStatusRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        item: EcommpayRouterData<
            RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        // The status is addressed by the general.payment_id Authorize sent, which
        // Authorize returned as the connector transaction id.
        let payment_id = match &router_data.request.connector_transaction_id {
            ResponseId::ConnectorTransactionId(id) => non_empty(Some(id.clone())),
            ResponseId::EncodedData(_) | ResponseId::NoResponseId => None,
        }
        .ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingConnectorTransactionID {
                context: context(
                    Some(
                        "Pass the connector_transaction_id returned by Authorize (the Ecommpay \
                         general.payment_id).",
                    ),
                    STATUS_DOC_URL,
                    "Ecommpay /v2/payment/status addresses the payment by general.payment_id; \
                     no connector transaction id was supplied"
                        .to_string(),
                ),
            })
        })?;
        let auth = EcommpayAuthType::try_from(&router_data.connector_config)?;
        let mut body = Self {
            general: EcommpayGeneral {
                project_id: auth.project_id.clone(),
                payment_id,
                signature: None,
                merchant_callback_url: None,
            },
        };
        body.general.signature = Some(sign_request(&body, &auth.secret_key)?);
        Ok(body)
    }
}

/// `errors[]` of a status response, when it holds at least one item.
fn status_errors(response: &EcommpayStatusResponse) -> Option<&[EcommpayErrorItem]> {
    response
        .errors
        .as_deref()
        .filter(|errors| !errors.is_empty())
}

/// Code 3061: the Gate has not registered the payment. Payment processing is asynchronous, so
/// this is registration lag (or a payment rejected before registration), not a decline.
fn is_transaction_not_found(response: &EcommpayStatusResponse) -> bool {
    response.errors.iter().flatten().any(|item| {
        item.code
            .as_ref()
            .is_some_and(|code| code.to_string() == TRANSACTION_NOT_FOUND_CODE)
    })
}

/// A non-empty URL, or `None` with a warning naming the redirect source (never its value).
fn redirect_endpoint(url: &str, source: &'static str) -> Option<String> {
    let endpoint = non_empty(Some(url.to_string()));
    if endpoint.is_none() {
        tracing::warn!(
            source,
            "Ecommpay: 3DS redirect URL is empty; this redirect source is ignored"
        );
    }
    endpoint
}

/// The customer redirect of a payment awaiting 3-D Secure / a redirect, in the order the Gate
/// documents them: `threeds2.redirect` (3DS 2 challenge), `acs` (3DS 1 / hosted ACS page),
/// then the generic `redirect_data`.
fn status_redirect_form(response: &EcommpayStatusResponse) -> Option<RedirectForm> {
    if let Some(redirect) = response
        .threeds2
        .as_ref()
        .and_then(|threeds2| threeds2.redirect.as_ref())
    {
        if let Some(endpoint) = redirect_endpoint(&redirect.url, "threeds2.redirect") {
            return Some(RedirectForm::Form {
                endpoint,
                method: Method::Post,
                form_fields: redirect
                    .params
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone().expose()))
                    .collect(),
            });
        }
    }
    if let Some(acs) = response.acs.as_ref() {
        if let Some(endpoint) = redirect_endpoint(&acs.acs_url, "acs") {
            let mut form_fields = HashMap::from([
                ("PaReq".to_string(), acs.pa_req.clone().expose()),
                ("MD".to_string(), acs.md.clone().expose()),
            ]);
            if let Some(term_url) = non_empty(acs.term_url.clone()) {
                form_fields.insert("TermUrl".to_string(), term_url);
            }
            return Some(RedirectForm::Form {
                endpoint,
                method: Method::Post,
                form_fields,
            });
        }
    }
    let redirect_data = response.redirect_data.as_ref()?;
    let endpoint = redirect_endpoint(&redirect_data.url, "redirect_data")?;
    let method = match redirect_data.method.as_deref().map(str::trim) {
        Some(method) if method.eq_ignore_ascii_case("GET") => Method::Get,
        Some(method) if method.eq_ignore_ascii_case("POST") => Method::Post,
        None => Method::Post,
        Some(_) => {
            tracing::warn!(
                field = "redirect_data.method",
                "Ecommpay: unrecognised redirect method; the redirect is posted"
            );
            Method::Post
        }
    };
    let form_fields = match redirect_data.body.as_ref() {
        None | Some(Value::Null) => HashMap::new(),
        Some(Value::Object(body)) => body
            .iter()
            .filter_map(|(key, value)| match value {
                Value::String(text) => Some((key.clone(), text.clone())),
                Value::Number(number) => Some((key.clone(), number.to_string())),
                Value::Bool(flag) => Some((key.clone(), flag.to_string())),
                Value::Null | Value::Array(_) | Value::Object(_) => {
                    tracing::warn!(
                        field = "redirect_data.body",
                        key = key.as_str(),
                        "Ecommpay: non-scalar redirect body field cannot be a form field; dropped"
                    );
                    None
                }
            })
            .collect(),
        Some(Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_)) => {
            tracing::warn!(
                field = "redirect_data.body",
                "Ecommpay: redirect body is not an object; no form fields are posted"
            );
            HashMap::new()
        }
    };
    Some(RedirectForm::Form {
        endpoint,
        method,
        form_fields,
    })
}

/// Card details the status response reports: AVS result, the issuer's auth code and the ECI.
fn status_connector_response(response: &EcommpayStatusResponse) -> Option<ConnectorResponseData> {
    let operation = creating_operation(response);
    let auth_code = operation
        .and_then(|operation| operation.provider.as_ref())
        .and_then(|provider| non_empty(provider.auth_code.clone()));
    let eci = operation.and_then(|operation| non_empty(operation.eci.clone()));
    let avs_result = response
        .avs_data
        .as_ref()
        .and_then(|avs| non_empty(avs.avs_result.clone()));
    if auth_code.is_none() && eci.is_none() && avs_result.is_none() {
        return None;
    }
    Some(ConnectorResponseData::with_additional_payment_method_data(
        AdditionalPaymentMethodConnectorResponse::Card {
            authentication_data: eci.map(|eci| serde_json::json!({ "eci": eci })),
            payment_checks: avs_result.map(|avs| serde_json::json!({ "avs_result": avs })),
            card_network: None,
            domestic_network: None,
            auth_code,
            processor_card_network: None,
            card_subtype: None,
            card_segment_type: None,
            funding_source: None,
            card_type: None,
            issuer_name: None,
            issuer_country: None,
        },
    ))
}

impl TryFrom<ResponseRouterData<EcommpayRawStatusResponse, Self>>
    for RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<EcommpayRawStatusResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        // Nothing from an unverified body is used.
        let response = verified_status_response(
            &item.response,
            &item.router_data.connector_config,
            http_code,
        )?;
        let sent_payment_id = match &item.router_data.request.connector_transaction_id {
            ResponseId::ConnectorTransactionId(id) => non_empty(Some(id.clone())),
            ResponseId::EncodedData(_) | ResponseId::NoResponseId => None,
        };
        // An unregistered payment's body has no payment.id: fall back to the id that was asked.
        let payment_id = non_empty(response.payment.id.clone())
            .or(sent_payment_id)
            .ok_or_else(|| {
                error_stack::report!(utils::response_deserialization_fail(
                    http_code,
                    "Ecommpay status response carries no payment.id and none was sent",
                ))
            })?;

        match response.payment.status {
            // A declined payment keeps the creating operation's code, message and
            // provider result.
            EcommpayPaymentStatus::Decline => {
                let error = match (creating_operation(&response), status_errors(&response)) {
                    (Some(operation), _) => error_from_operation(
                        operation,
                        &payment_id,
                        http_code,
                        Some(AttemptStatus::Failure),
                    ),
                    (None, Some(errors)) => error_from_items(
                        errors,
                        &payment_id,
                        http_code,
                        Some(AttemptStatus::Failure),
                    ),
                    (None, None) => {
                        error_from_items(&[], &payment_id, http_code, Some(AttemptStatus::Failure))
                    }
                };
                Ok(Self {
                    response: Err(error),
                    resource_common_data: PaymentFlowData {
                        status: AttemptStatus::Failure,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
            // `error` fails the attempt, except 3061 "Transaction not found", which
            // the status request returns while an asynchronous payment is not yet registered —
            // the attempt status is then left as it was.
            EcommpayPaymentStatus::Error => {
                let not_found = is_transaction_not_found(&response);
                let attempt_status = (!not_found).then_some(AttemptStatus::Failure);
                let error = match (status_errors(&response), creating_operation(&response)) {
                    (Some(errors), _) => {
                        error_from_items(errors, &payment_id, http_code, attempt_status)
                    }
                    (None, Some(operation)) => {
                        error_from_operation(operation, &payment_id, http_code, attempt_status)
                    }
                    (None, None) => error_from_items(&[], &payment_id, http_code, attempt_status),
                };
                let status = if not_found {
                    item.router_data.resource_common_data.status
                } else {
                    AttemptStatus::Failure
                };
                Ok(Self {
                    response: Err(error),
                    resource_common_data: PaymentFlowData {
                        status,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
            EcommpayPaymentStatus::Processing
            | EcommpayPaymentStatus::Awaiting3dsResult
            | EcommpayPaymentStatus::AwaitingRedirectResult
            | EcommpayPaymentStatus::AwaitingCustomerAction
            | EcommpayPaymentStatus::AwaitingMerchantAuth
            | EcommpayPaymentStatus::AwaitingClarification
            | EcommpayPaymentStatus::AwaitingCustomer
            | EcommpayPaymentStatus::AwaitingCapture
            | EcommpayPaymentStatus::Success
            | EcommpayPaymentStatus::Canceled
            | EcommpayPaymentStatus::PartiallyReversed
            | EcommpayPaymentStatus::Reversed
            | EcommpayPaymentStatus::PartiallyRefunded
            | EcommpayPaymentStatus::Refunded
            | EcommpayPaymentStatus::ScheduledRecurringProcessing
            | EcommpayPaymentStatus::Unknown => {
                let status = map_payment_status(response.payment.status);
                let redirection_data = if status == AttemptStatus::AuthenticationPending {
                    let form = status_redirect_form(&response);
                    if form.is_none() {
                        // An iframe-only 3DS state has no redirect UCS can hand back.
                        tracing::warn!(
                            "Ecommpay: payment awaits 3DS/redirect but the status response \
                             carries no threeds2.redirect, acs or redirect_data; no redirect \
                             is returned"
                        );
                    }
                    form.map(Box::new)
                } else {
                    None
                };
                // The platform-stored credential of a verification or of
                // a purchase that registered a COF series.
                let registers_credential = response.payment.payment_type
                    == Some(EcommpayPaymentType::AccountVerification)
                    || response.payment.status == EcommpayPaymentStatus::Success;
                let mandate_reference = response
                    .recurring
                    .as_ref()
                    .filter(|_| registers_credential)
                    .map(|recurring| {
                        Box::new(MandateReference {
                            connector_mandate_id: Some(recurring.id.to_string().into()),
                            payment_method_id: None,
                            connector_mandate_request_reference_id: None,
                            mandate_metadata: None,
                        })
                    });
                let network_txn_id = non_empty(
                    response
                        .payment
                        .scheme_id
                        .clone()
                        .map(ExposeInterface::expose),
                );
                let network_txn_link_id = non_empty(
                    response
                        .payment
                        .transaction_link_id
                        .clone()
                        .map(ExposeInterface::expose),
                );
                let connector_response = status_connector_response(&response)
                    .or(item.router_data.resource_common_data.connector_response);
                Ok(Self {
                    response: Ok(PaymentsResponseData::TransactionResponse {
                        resource_id: ResponseId::ConnectorTransactionId(payment_id.clone()),
                        redirection_data,
                        connector_metadata: None,
                        mandate_reference,
                        network_txn_id,
                        network_txn_link_id,
                        connector_response_reference_id: Some(payment_id),
                        incremental_authorization_allowed: None,
                        splits: None,
                        status_code: http_code,
                        payment_account_reference: None,
                    }),
                    resource_common_data: PaymentFlowData {
                        status,
                        connector_response,
                        ..item.router_data.resource_common_data
                    },
                    ..item.router_data
                })
            }
        }
    }
}
