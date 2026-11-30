use common_utils::types::StringMajorUnit;

use crate::{connectors::cybersource::CybersourceRouterData, types::ResponseRouterData, utils};
use domain_types::{
    connector_flow::Authorize,
    connector_types::{
        BillingDescriptor, L2L3Data, PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_address::Address,
    payment_method_data::{PaymentMethodData, PaymentMethodDataTypes},
    router_data::AdditionalPaymentMethodConnectorResponse,
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{PeekInterface, Secret};
use serde::Serialize;

use super::*;

mod bank_debit;
mod card;
mod network_token;
mod payment_method_token;
mod wallet;

pub use self::card::*;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourcePaymentsRequest<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
> {
    processing_information: ProcessingInformation,
    payment_information: PaymentInformation<T>,
    order_information: OrderInformationWithBill,
    client_reference_information: ClientReferenceInformation,
    #[serde(skip_serializing_if = "Option::is_none")]
    consumer_authentication_information: Option<CybersourceConsumerAuthInformation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    merchant_defined_information: Option<Vec<utils::MerchantDefinedInformation>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    merchant_information: Option<MerchantInformation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    token_information: Option<CybersourceTokenInformationRequest>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantInformation {
    merchant_descriptor: MerchantDescriptor,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantDescriptor {
    name: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CybersourceTokenInformationRequest {
    transient_token_jwt: Secret<String>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    From<
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for ClientReferenceInformation
{
    fn from(
        item: &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Self {
        Self {
            code: Some(
                item.router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        Option<PaymentSolution>,
        Option<String>,
    )> for ProcessingInformation
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, solution, network): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            Option<PaymentSolution>,
            Option<String>,
        ),
    ) -> Result<Self, Self::Error> {
        let commerce_indicator = get_commerce_indicator_for_wallet_payment(
            solution.as_ref(),
            &item.router_data.request.payment_method_data,
            item.router_data.resource_common_data.auth_type,
            network.as_deref(),
        );

        let auth = CybersourceAuthType::try_from(&item.router_data.connector_config)?;
        let connector_merchant_config = CybersourceConnectorMetadataObject {
            disable_avs: auth.disable_avs,
            disable_cvn: auth.disable_cvn,
        };

        let (action_list, action_token_types, authorization_options) = if item
            .router_data
            .request
            .setup_future_usage
            == Some(common_enums::FutureUsage::OffSession)
            && (item.router_data.request.customer_acceptance.is_some()
                || item
                    .router_data
                    .request
                    .setup_mandate_details
                    .clone()
                    .is_some_and(|mandate_details| mandate_details.customer_acceptance.is_some()))
        {
            let skip_psp_tokenization = matches!(
                item.router_data.request.tokenization,
                Some(common_enums::Tokenization::SkipPsp)
            );
            match skip_psp_tokenization {
                true => {
                    // COMPLETELY SKIP TOKENIZATION - don't send any tokenization fields
                    (
                        None,
                        None,
                        Some(CybersourceAuthorizationOptions {
                            initiator: Some(CybersourcePaymentInitiator {
                                initiator_type: Some(CybersourcePaymentInitiatorTypes::Customer),
                                credential_stored_on_file: Some(false),
                                stored_credential_used: None,
                            }),
                            ignore_avs_result: connector_merchant_config.disable_avs,
                            ignore_cv_result: connector_merchant_config.disable_cvn,
                            merchant_initiated_transaction: None,
                        }),
                    )
                }
                false => (
                    Some(vec![CybersourceActionsList::TokenCreate]),
                    Some(vec![
                        CybersourceActionsTokenType::PaymentInstrument,
                        CybersourceActionsTokenType::Customer,
                    ]),
                    Some(CybersourceAuthorizationOptions {
                        initiator: Some(CybersourcePaymentInitiator {
                            initiator_type: Some(CybersourcePaymentInitiatorTypes::Customer),
                            credential_stored_on_file: Some(true),
                            stored_credential_used: None,
                        }),
                        ignore_avs_result: connector_merchant_config.disable_avs,
                        ignore_cv_result: connector_merchant_config.disable_cvn,
                        merchant_initiated_transaction: None,
                    }),
                ),
            }
        } else {
            (
                None,
                None,
                Some(CybersourceAuthorizationOptions {
                    initiator: None,
                    merchant_initiated_transaction: None,
                    ignore_avs_result: connector_merchant_config.disable_avs,
                    ignore_cv_result: connector_merchant_config.disable_cvn,
                }),
            )
        };
        // this logic is for external authenticated card
        let commerce_indicator_for_external_authentication = item
            .router_data
            .request
            .authentication_data
            .as_ref()
            .and_then(|authn_data| {
                authn_data.eci.clone().map(|eci| {
                    get_commerce_indicator_for_authentication_result(
                        network,
                        eci,
                        authn_data.trans_status.as_ref(),
                    )
                })
            });

        Ok(Self {
            capture: Some(matches!(
                item.router_data.request.capture_method,
                Some(common_enums::CaptureMethod::Automatic) | None
            )),
            payment_solution: solution.map(String::from),
            action_list,
            action_token_types,
            authorization_options,
            capture_options: None,
            commerce_indicator: commerce_indicator_for_external_authentication
                .or(commerce_indicator),
            bank_transfer_options: None,
            // Level III is declared exactly when line items are sent.
            purchase_level: has_l2_l3_line_items(
                item.router_data.resource_common_data.l2_l3_data.as_deref(),
            )
            .then_some(CybersourcePurchaseLevel::Three),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        Option<BillTo>,
    )> for OrderInformationWithBill
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        (item, bill_to): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            Option<BillTo>,
        ),
    ) -> Result<Self, Self::Error> {
        let total_amount = item
            .connector
            .amount_converter
            .convert(&item.router_data.request.money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: Default::default(),
            })?;
        let level_data = build_l2_l3_order_data(item)?;
        Ok(Self {
            amount_details: Amount {
                total_amount,
                currency: item.router_data.request.currency,
                tax_amount: level_data.tax_amount,
                discount_amount: level_data.discount_amount,
                duty_amount: level_data.duty_amount,
                freight_amount: level_data.freight_amount,
            },
            bill_to,
            ship_to: build_ship_to(
                item.router_data
                    .resource_common_data
                    .get_optional_shipping(),
            ),
            line_items: level_data.line_items,
            invoice_details: level_data.invoice_details,
        })
    }
}

/// Level II / III order data of an Authorize request, already in wire units.
struct L2L3OrderData {
    line_items: Option<Vec<LineItem>>,
    invoice_details: Option<InvoiceDetails>,
    tax_amount: Option<StringMajorUnit>,
    discount_amount: Option<StringMajorUnit>,
    duty_amount: Option<StringMajorUnit>,
    freight_amount: Option<StringMajorUnit>,
}

/// True when the request carries at least one Level II / III line item.
fn has_l2_l3_line_items(l2_l3_data: Option<&L2L3Data>) -> bool {
    l2_l3_data
        .and_then(|data| data.order_info.as_ref())
        .and_then(|order_info| order_info.order_details.as_ref())
        .is_some_and(|order_details| !order_details.is_empty())
}

/// Maps `l2_l3_data` onto `orderInformation.lineItems[]`, `invoiceDetails` and the
/// tax / discount / duty / freight members of `amountDetails`. Every member stays
/// `None` when the request carries no Level II / III data, and every amount goes
/// through the connector's amount converter. Sent on sale and authorization-only
/// requests alike: the capture request has no carrier for this data.
fn build_l2_l3_order_data<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &CybersourceRouterData<
        RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        T,
    >,
) -> Result<L2L3OrderData, error_stack::Report<IntegrationError>> {
    let convert = |money: &common_utils::types::Money, field: &str| {
        item.connector
            .amount_converter
            .convert(money)
            .change_context(IntegrationError::AmountConversionFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "Failed to convert l2_l3_data {field} to the major-unit amount Cybersource expects."
                    )),
                    ..Default::default()
                },
            })
    };
    let l2_l3_data = item.router_data.resource_common_data.l2_l3_data.as_deref();

    let line_items = l2_l3_data
        .and_then(L2L3Data::get_order_details)
        .filter(|order_details| !order_details.is_empty())
        .map(|order_details| {
            order_details
                .into_iter()
                .map(|detail| {
                    let unit_money = detail.get_unit_money(&item.router_data.request.money);
                    let tax_money = detail.get_total_tax_money(&item.router_data.request.money);
                    Ok(LineItem {
                        product_name: detail.product_name,
                        // Cybersource's productCode is a product category (it
                        // defaults to `default`), so it is fed from `category`.
                        product_code: detail.category,
                        product_sku: detail.sku,
                        quantity: detail.quantity,
                        unit_price: convert(&unit_money, "order_details.amount")?,
                        tax_amount: tax_money
                            .as_ref()
                            .map(|tax| convert(tax, "order_details.total_tax_amount"))
                            .transpose()?,
                        unit_of_measure: detail.unit_of_measure,
                        commodity_code: detail.commodity_code,
                    })
                })
                .collect::<Result<Vec<_>, error_stack::Report<IntegrationError>>>()
        })
        .transpose()?;

    let order_tax_amount = l2_l3_data
        .and_then(|data| data.tax_info.as_ref())
        .and_then(|tax| tax.get_order_tax_money(&item.router_data.request.money));
    let purchase_order_number = l2_l3_data.and_then(L2L3Data::get_merchant_order_reference_id);
    // `taxable` is required by Cybersource when tax is charged on the order.
    let taxable = order_tax_amount
        .as_ref()
        .map(|tax| tax.amount().get_amount_as_i64() > 0);
    let invoice_details =
        (purchase_order_number.is_some() || taxable.is_some()).then_some(InvoiceDetails {
            purchase_order_number,
            taxable,
        });

    Ok(L2L3OrderData {
        line_items,
        invoice_details,
        tax_amount: order_tax_amount
            .as_ref()
            .map(|tax| convert(tax, "tax_info.order_tax_amount"))
            .transpose()?,
        discount_amount: l2_l3_data
            .and_then(|data| data.order_info.as_ref())
            .and_then(|order| order.get_discount_money(&item.router_data.request.money))
            .as_ref()
            .map(|discount| convert(discount, "order_info.discount_amount"))
            .transpose()?,
        duty_amount: l2_l3_data
            .and_then(|data| data.order_info.as_ref())
            .and_then(|order| order.get_duty_money(&item.router_data.request.money))
            .as_ref()
            .map(|duty| convert(duty, "order_info.duty_amount"))
            .transpose()?,
        freight_amount: l2_l3_data
            .and_then(|data| data.order_info.as_ref())
            .and_then(|order| order.get_shipping_money(&item.router_data.request.money))
            .as_ref()
            .map(|freight| convert(freight, "order_info.shipping_cost"))
            .transpose()?,
    })
}

/// Builds `orderInformation.shipTo` from the shipping address, with the same
/// new-line handling as `billTo`. `None` when the request carries no shipping
/// address detail at all.
fn build_ship_to(shipping: Option<&Address>) -> Option<ShipTo> {
    let shipping = shipping?;
    let address = shipping.address.as_ref();
    // A known state resolves to its code. Anything else is passed through only
    // while it fits Cybersource's administrativeArea limit: shipping is optional
    // data and must not fail the payment the way the mandatory billing state does.
    let administrative_area = address.and_then(|addr| match addr.to_state_code_as_optional() {
        Ok(state) => state,
        Err(_) => addr
            .get_optional_state()
            .remove_new_line()
            .filter(|state| state.peek().len() <= CYBERSOURCE_STATE_MAX_LENGTH),
    });
    let ship_to = ShipTo {
        first_name: address.and_then(|addr| addr.first_name.remove_new_line()),
        last_name: address.and_then(|addr| addr.last_name.remove_new_line()),
        address1: address.and_then(|addr| addr.line1.remove_new_line()),
        address2: address.and_then(|addr| addr.line2.remove_new_line()),
        locality: address.and_then(|addr| addr.city.remove_new_line()),
        administrative_area,
        postal_code: address.and_then(|addr| addr.zip.remove_new_line()),
        country: address.and_then(|addr| addr.country),
        // Cybersource exposes one `phoneNumber` field, so include the country calling code when
        // the caller supplies it. The helper falls back to the local number when it is absent.
        phone_number: shipping
            .phone
            .as_ref()
            .and_then(|phone| phone.get_e123_phone_number())
            .remove_new_line(),
    };
    let has_value = ship_to.country.is_some()
        || [
            &ship_to.first_name,
            &ship_to.last_name,
            &ship_to.address1,
            &ship_to.address2,
            &ship_to.locality,
            &ship_to.administrative_area,
            &ship_to.postal_code,
            &ship_to.phone_number,
        ]
        .iter()
        .any(|field| field.is_some());
    has_value.then_some(ship_to)
}

/// Builds `merchantInformation.merchantDescriptor` (dynamic descriptor) from the
/// request's billing descriptor: its `name`, else its `statement_descriptor`.
fn build_merchant_information(
    billing_descriptor: Option<&BillingDescriptor>,
) -> Option<MerchantInformation> {
    billing_descriptor
        .and_then(|descriptor| {
            descriptor
                .name
                .clone()
                .or_else(|| descriptor.statement_descriptor.clone().map(Secret::new))
        })
        .map(|name| MerchantInformation {
            merchant_descriptor: MerchantDescriptor { name },
        })
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for CybersourcePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        match item.router_data.request.payment_method_data.clone() {
            PaymentMethodData::Card(ccard) => Self::try_from((&item, ccard)),
            PaymentMethodData::Wallet(wallet_data) => Self::try_from((&item, wallet_data)),
            PaymentMethodData::NetworkToken(token_data) => Self::try_from((&item, token_data)),
            PaymentMethodData::PaymentMethodToken(token_data) => {
                Self::try_from((&item, token_data))
            }
            PaymentMethodData::BankDebit(bank_debit_data) => {
                Self::try_from((&item, bank_debit_data))
            }
            PaymentMethodData::MandatePayment
            | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
            | PaymentMethodData::CardRedirect(_)
            | PaymentMethodData::PayLater(_)
            | PaymentMethodData::BankRedirect(_)
            | PaymentMethodData::BankTransfer(_)
            | PaymentMethodData::Crypto(_)
            | PaymentMethodData::Reward
            | PaymentMethodData::RealTimePayment(_)
            | PaymentMethodData::CardWithNoCvc(_)
            | PaymentMethodData::MobilePayment(_)
            | PaymentMethodData::Upi(_)
            | PaymentMethodData::Voucher(_)
            | PaymentMethodData::GiftCard(_)
            | PaymentMethodData::OpenBanking(_)
            | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_) => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: domain_types::utils::get_unimplemented_payment_method_error_message(
                        "Cybersource",
                    ),
                    connector: "Cybersource",
                    context: Default::default(),
                }))
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<CybersourcePaymentsResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        item: ResponseRouterData<CybersourcePaymentsResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let status = map_cybersource_attempt_status(
            item.response
                .status
                .clone()
                .unwrap_or(CybersourcePaymentStatus::StatusNotReceived),
            item.router_data.request.is_auto_capture(),
        );
        let response =
            get_payment_response((&item.response, status, item.http_code)).map_err(|err| *err);
        let connector_response = item
            .response
            .processor_information
            .as_ref()
            .map(AdditionalPaymentMethodConnectorResponse::from)
            .map(domain_types::router_data::ConnectorResponseData::with_additional_payment_method_data);
        Ok(Self {
            resource_common_data: PaymentFlowData {
                status,
                connector_response,
                ..item.router_data.resource_common_data
            },
            response,
            ..item.router_data
        })
    }
}
