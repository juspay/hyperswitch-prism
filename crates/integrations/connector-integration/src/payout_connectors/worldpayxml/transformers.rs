use domain_types::payment_method_data::PaymentMethodDataTypes;
use domain_types::{
    connector_flow::{PayoutGet, PayoutTransfer, PayoutVoid},
    errors::{
        ConnectorError, IntegrationError, IntegrationErrorContext,
        ResponseTransformationErrorContext,
    },
    payouts::payouts_types::{
        PayoutFlowData, PayoutGetRequest, PayoutGetResponse, PayoutTransferRequest,
        PayoutTransferResponse, PayoutVoidRequest, PayoutVoidResponse,
    },
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
};
use error_stack::Report;
use hyperswitch_masking::Secret;

use crate::{
    connectors::worldpayxml::{requests, responses, WorldpayxmlAmountConvertor},
    types::ResponseRouterData,
};

pub(super) const API_VERSION: &str = "1.4";
pub(super) const DEFAULT_PAYMENT_DESCRIPTION: &str = "Payment";

#[derive(Debug, Clone)]
pub struct WorldpayxmlAuthType {
    pub api_username: Secret<String>,
    pub api_password: Secret<String>,
    pub merchant_code: Secret<String>,
}

impl TryFrom<&ConnectorSpecificConfig> for WorldpayxmlAuthType {
    type Error = Report<IntegrationError>;

    fn try_from(auth_type: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match auth_type {
            ConnectorSpecificConfig::Worldpayxml {
                api_username,
                api_password,
                merchant_code,
                ..
            } => Ok(Self {
                api_username: api_username.to_owned(),
                api_password: api_password.to_owned(),
                merchant_code: merchant_code.to_owned(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: Default::default(),
            }
            .into()),
        }
    }
}

impl TryFrom<&responses::WorldpayxmlLastEvent> for common_enums::PayoutStatus {
    type Error = ConnectorError;

    fn try_from(last_event: &responses::WorldpayxmlLastEvent) -> Result<Self, Self::Error> {
        use responses::WorldpayxmlLastEvent;
        match last_event {
            WorldpayxmlLastEvent::Authorised
            | WorldpayxmlLastEvent::Captured
            | WorldpayxmlLastEvent::PushApproved
            | WorldpayxmlLastEvent::SettledByMerchant => Ok(Self::Success),
            WorldpayxmlLastEvent::PushRequested | WorldpayxmlLastEvent::PushPending => {
                Ok(Self::Pending)
            }
            WorldpayxmlLastEvent::Cancelled => Ok(Self::Cancelled),
            WorldpayxmlLastEvent::SentForRefund | WorldpayxmlLastEvent::Refunded => {
                Ok(Self::Reversed)
            }
            WorldpayxmlLastEvent::Refused
            | WorldpayxmlLastEvent::RefundFailed
            | WorldpayxmlLastEvent::PushRefused
            | WorldpayxmlLastEvent::Expired
            | WorldpayxmlLastEvent::Error => Ok(Self::Failure),
            _ => Err(ConnectorError::UnexpectedResponseError {
                context: ResponseTransformationErrorContext {
                    http_status_code: None,
                    additional_context: Some(
                        "worldpayxml: lastEvent is not part of a payout lifecycle.".to_string(),
                    ),
                },
            }),
        }
    }
}

fn worldpayxml_amount_exponent(
    currency: common_enums::Currency,
) -> Result<String, Report<IntegrationError>> {
    currency
        .number_of_digits_after_decimal_point()
        .map(|digits| digits.to_string())
        .map_err(|err| {
            IntegrationError::InvalidDataFormat {
                field_name: "currency",
                context: IntegrationErrorContext {
                    suggested_action: Some(
                        "Use an ISO 4217 currency Worldpay accepts (e.g. GBP, USD, EUR)."
                            .to_string(),
                    ),
                    doc_url: None,
                    additional_context: Some(format!(
                        "Currency {currency:?} has no known minor-unit exponent: {err}"
                    )),
                },
            }
            .into()
        })
}

// ----- PayoutTransfer (PoFulfill) request -----
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Send + Sync + 'static + serde::Serialize>
    TryFrom<
        &RouterDataV2<
            PayoutTransfer,
            PayoutFlowData,
            PayoutTransferRequest<T>,
            PayoutTransferResponse,
        >,
    > for requests::WorldpayxmlPayoutTransferRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        router_data: &RouterDataV2<
            PayoutTransfer,
            PayoutFlowData,
            PayoutTransferRequest<T>,
            PayoutTransferResponse,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = WorldpayxmlAuthType::try_from(&router_data.connector_config)?;
        let request = &router_data.request;

        let card = request
            .payout_method_data
            .as_ref()
            .ok_or_else(|| IntegrationError::MissingRequiredField {
                field_name: "payout_method_data",
                context: Default::default(),
            })?
            .get_card()?;

        let formatted_year = crate::utils::pad_expiry_year_to_four_digits(&card.expiry_year);

        let card_holder_name = crate::utils::build_card_holder_name(
            &card.card_holder_name,
            router_data.request.get_billing_first_name().ok(),
            router_data.request.get_billing_last_name().ok(),
        );

        let billing_address = match (
            router_data.request.get_optional_billing_line1(),
            router_data.request.get_optional_billing_city(),
            router_data.request.get_optional_billing_zip(),
            router_data.request.get_optional_billing_country(),
        ) {
            (Some(line1), Some(city), Some(zip), Some(country)) => {
                Some(requests::WorldpayxmlAddress {
                    first_name: router_data.request.get_billing_first_name().ok(),
                    last_name: router_data.request.get_billing_last_name().ok(),
                    address1: line1,
                    address2: None,
                    address3: None,
                    postal_code: zip,
                    city,
                    state: router_data.request.get_optional_billing_state(),
                    country_code: country,
                    telephone_number: None,
                })
            }
            _ => None,
        };

        let payment_method = requests::WorldpayxmlPayoutPaymentMethod::FastAccessSsl(
            requests::WorldpayxmlFastAccess {
                recipient: requests::WorldpayxmlPayoutRecipient {
                    payment_instrument: requests::WorldpayxmlPayoutPaymentInstrument {
                        card_details: requests::WorldpayxmlPayoutCardDetails {
                            card_number: Secret::new(T::peek_inner(&card.card_number).to_owned()),
                            expiry_date: requests::WorldpayxmlExpiryDate {
                                date: requests::WorldpayxmlDate {
                                    month: card.expiry_month.clone(),
                                    year: formatted_year,
                                },
                            },
                            card_holder_name,
                        },
                    },
                    address: billing_address,
                },
                purpose_of_payment: None,
            },
        );

        let converted_amount = WorldpayxmlAmountConvertor::convert(&{
            #[expect(
                clippy::disallowed_methods,
                reason = "Temporary payout currency contract: worldpayxml-transfer; see PR #2642"
            )]
            let legacy_money = common_utils::types::Money::from_minor_unit(
                request.money.amount(),
                request.destination_currency,
            );
            legacy_money
        })?;

        Ok(Self {
            version: API_VERSION.to_string(),
            merchant_code: auth.merchant_code,
            submit: requests::WorldpayxmlPayoutSubmit {
                order: requests::WorldpayxmlPayoutOrder {
                    order_code: crate::utils::get_payout_reference_id(
                        request.merchant_payout_id.as_deref(),
                        &router_data
                            .resource_common_data
                            .connector_request_reference_id,
                    )
                    .to_owned(),
                    description: router_data
                        .resource_common_data
                        .description
                        .clone()
                        .unwrap_or_else(|| DEFAULT_PAYMENT_DESCRIPTION.to_string()),
                    amount: requests::WorldpayxmlAmount {
                        value: converted_amount,
                        currency_code: request.destination_currency,
                        exponent: worldpayxml_amount_exponent(request.destination_currency)?,
                    },
                    payment_details: requests::WorldpayxmlPayoutPaymentDetails { payment_method },
                },
            },
        })
    }
}

// ----- PayoutTransfer response -----
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Send + Sync + 'static + serde::Serialize>
    TryFrom<ResponseRouterData<responses::WorldpayxmlPayoutTransferResponse, Self>>
    for RouterDataV2<
        PayoutTransfer,
        PayoutFlowData,
        PayoutTransferRequest<T>,
        PayoutTransferResponse,
    >
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::WorldpayxmlPayoutTransferResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        if let Some(error) = &response.reply.error {
            return Ok(Self {
                response: Err(crate::utils::build_error_response(
                    error.code.clone(),
                    error.message.clone(),
                    item.http_code,
                    None,
                )),
                ..router_data.clone()
            });
        }

        let order_status = response.reply.order_status.as_ref().ok_or(
            crate::utils::response_deserialization_fail(
                item.http_code,
                "worldpayxml: payout response missing orderStatus.",
            ),
        )?;

        if let Some(error) = &order_status.error {
            return Ok(Self {
                response: Err(crate::utils::build_error_response(
                    error.code.clone(),
                    error.message.clone(),
                    item.http_code,
                    Some(order_status.order_code.clone()),
                )),
                ..router_data.clone()
            });
        }

        let payment =
            order_status
                .payment
                .as_ref()
                .ok_or(crate::utils::response_deserialization_fail(
                    item.http_code,
                    "worldpayxml: payout response missing payment.",
                ))?;

        Ok(Self {
            response: Ok(PayoutTransferResponse {
                merchant_payout_id: router_data.request.merchant_payout_id.clone(),
                payout_status: common_enums::PayoutStatus::try_from(&payment.last_event)?,
                connector_payout_id: Some(order_status.order_code.clone()),
                status_code: item.http_code,
            }),
            ..router_data.clone()
        })
    }
}

// ----- PayoutGet (PoSync) request -----
impl TryFrom<&RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>>
    for requests::WorldpayxmlPayoutGetRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        router_data: &RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>,
    ) -> Result<Self, Self::Error> {
        let auth = WorldpayxmlAuthType::try_from(&router_data.connector_config)?;

        // Order inquiries can use the original order code when no payout ID is stored.
        let order_code = router_data
            .request
            .connector_payout_id
            .clone()
            .unwrap_or_else(|| {
                crate::utils::get_payout_reference_id(
                    router_data.request.merchant_payout_id.as_deref(),
                    &router_data
                        .resource_common_data
                        .connector_request_reference_id,
                )
                .to_owned()
            });

        Ok(Self {
            version: API_VERSION.to_string(),
            merchant_code: auth.merchant_code,
            inquiry: requests::WorldpayxmlInquiry {
                order_inquiry: requests::WorldpayxmlOrderInquiry { order_code },
            },
        })
    }
}

// ----- PayoutGet response -----
impl TryFrom<ResponseRouterData<responses::WorldpayxmlPayoutGetResponse, Self>>
    for RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::WorldpayxmlPayoutGetResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        if let Some(error) = &response.reply.error {
            return Ok(Self {
                response: Err(crate::utils::build_error_response(
                    error.code.clone(),
                    error.message.clone(),
                    item.http_code,
                    None,
                )),
                ..router_data.clone()
            });
        }

        let order_status = response.reply.order_status.as_ref().ok_or(
            crate::utils::response_deserialization_fail(
                item.http_code,
                "worldpayxml: payout sync response missing orderStatus.",
            ),
        )?;

        if let Some(error) = &order_status.error {
            return Ok(Self {
                response: Err(crate::utils::build_error_response(
                    error.code.clone(),
                    error.message.clone(),
                    item.http_code,
                    Some(order_status.order_code.clone()),
                )),
                ..router_data.clone()
            });
        }

        let payment =
            order_status
                .payment
                .as_ref()
                .ok_or(crate::utils::response_deserialization_fail(
                    item.http_code,
                    "worldpayxml: payout sync response missing payment.",
                ))?;

        Ok(Self {
            response: Ok(PayoutGetResponse {
                merchant_payout_id: router_data.request.merchant_payout_id.clone(),
                payout_status: common_enums::PayoutStatus::try_from(&payment.last_event)?,
                connector_payout_id: Some(order_status.order_code.clone()),
                status_code: item.http_code,
            }),
            ..router_data.clone()
        })
    }
}

// ----- PayoutVoid (PoCancel) request -----
impl TryFrom<&RouterDataV2<PayoutVoid, PayoutFlowData, PayoutVoidRequest, PayoutVoidResponse>>
    for requests::WorldpayxmlPayoutVoidRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        router_data: &RouterDataV2<
            PayoutVoid,
            PayoutFlowData,
            PayoutVoidRequest,
            PayoutVoidResponse,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = WorldpayxmlAuthType::try_from(&router_data.connector_config)?;

        let order_code = router_data.request.connector_payout_id.clone().ok_or(
            IntegrationError::MissingRequiredField {
                field_name: "connector_payout_id",
                context: Default::default(),
            },
        )?;

        Ok(Self {
            version: API_VERSION.to_string(),
            merchant_code: auth.merchant_code,
            modify: requests::WorldpayxmlPayoutVoidModify {
                order_modification: requests::WorldpayxmlPayoutCancelOrderModification {
                    order_code,
                    cancel_refund: requests::WorldpayxmlCancelRefund {},
                },
            },
        })
    }
}

// ----- PayoutVoid response -----
impl TryFrom<ResponseRouterData<responses::WorldpayxmlPayoutVoidResponse, Self>>
    for RouterDataV2<PayoutVoid, PayoutFlowData, PayoutVoidRequest, PayoutVoidResponse>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<responses::WorldpayxmlPayoutVoidResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let response = &item.response;
        let router_data = &item.router_data;

        if let Some(error) = &response.reply.error {
            return Ok(Self {
                response: Err(crate::utils::build_error_response(
                    error.code.clone(),
                    error.message.clone(),
                    item.http_code,
                    None,
                )),
                ..router_data.clone()
            });
        }

        let ok = response
            .reply
            .ok
            .as_ref()
            .ok_or(crate::utils::response_deserialization_fail(
                item.http_code,
                "worldpayxml: payout cancel response missing ok element.",
            ))?;

        Ok(Self {
            response: Ok(PayoutVoidResponse {
                merchant_payout_id: router_data.request.merchant_payout_id.clone(),
                payout_status: common_enums::PayoutStatus::Pending,
                connector_payout_id: Some(ok.cancel_received.order_code.clone()),
                status_code: item.http_code,
            }),
            ..router_data.clone()
        })
    }
}
