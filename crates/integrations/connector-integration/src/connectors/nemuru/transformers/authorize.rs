use crate::{connectors::nemuru::NemuruRouterData, types::ResponseRouterData};
use common_enums::{AttemptStatus, Currency, ProductType};
use common_utils::{pii::SecretSerdeValue, Method};
use domain_types::{
    connector_flow::Authorize,
    connector_types::{PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, ResponseId},
    errors,
    payment_method_data::{CardRedirectData, PaymentMethodData, PaymentMethodDataTypes},
    router_data_v2::RouterDataV2,
    router_request_types::AuthoriseIntegrityObject,
    router_response_types::RedirectForm,
};
use error_stack::ResultExt;
use hyperswitch_masking::ExposeInterface;
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Debug, Serialize)]
pub struct NemuruAuthorizeRequest {
    merchant: NemuruMerchant,
    cart: NemuruCart,
    #[serde(skip_serializing_if = "Option::is_none")]
    customer: Option<SecretSerdeValue>,
    ui: NemuruUi,
}

#[derive(Debug, Serialize)]
struct NemuruMerchant {
    order_reference_1: String,
    checkout_mode: NemuruCheckoutMode,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum NemuruCheckoutMode {
    AutoCapture,
}

#[derive(Debug, Serialize)]
struct NemuruCart {
    items: Vec<NemuruCartItem>,
    total_price_with_tax: i64,
    currency: Currency,
}

#[derive(Debug, Serialize)]
struct NemuruCartItem {
    article: NemuruArticle,
    units: u16,
    total_price_with_tax: i64,
}

#[derive(Debug, Serialize)]
struct NemuruArticle {
    #[serde(rename = "type")]
    article_type: NemuruArticleType,
    unit_price_with_tax: i64,
    category: NemuruArticleCategory,
    name: String,
    reference: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum NemuruArticleType {
    Product,
    Travel,
    Accommodation,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum NemuruArticleCategory {
    Physical,
    Discount,
    ShippingFee,
    SalesTax,
    Digital,
    GiftCard,
    StoreCreditSurcharge,
}

#[derive(Debug, Serialize)]
struct NemuruUi {
    mode: NemuruUiMode,
    hpp: NemuruHpp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum NemuruUiMode {
    Hpp,
}

#[derive(Debug, Serialize)]
struct NemuruHpp {
    merchant_urls: NemuruMerchantUrls,
}

#[derive(Debug, Serialize)]
struct NemuruMerchantUrls {
    success_url: String,
    cancel_url: String,
}

fn invalid_data(
    field_name: &'static str,
    additional_context: impl Into<String>,
) -> error_stack::Report<errors::IntegrationError> {
    error_stack::report!(errors::IntegrationError::InvalidDataFormat {
        field_name,
        context: errors::IntegrationErrorContext {
            additional_context: Some(additional_context.into()),
            ..Default::default()
        },
    })
}

const PAYMENT_INTENT_FEATURE_KEY: &str = "payment_intent";
const PAYMENT_INTENT_CUSTOMER_FIELDS: [&str; 10] = [
    "first_name",
    "last_name",
    "email",
    "phone_number",
    "document_number",
    "document_details",
    "familiar_situation_details",
    "main_residence_details",
    "professional_details",
    "income",
];

fn payment_intent_customer(
    connector_feature_data: Option<&SecretSerdeValue>,
) -> Result<Option<SecretSerdeValue>, error_stack::Report<errors::IntegrationError>> {
    let Some(feature_data) = connector_feature_data else {
        return Ok(None);
    };
    let exposed = feature_data.clone().expose();
    let Some(payment_intent) = exposed.get(PAYMENT_INTENT_FEATURE_KEY) else {
        return Ok(None);
    };
    let customer = payment_intent
        .as_object()
        .and_then(|intent| intent.get("customer"))
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| {
            invalid_data(
                "connector_feature_data.payment_intent.customer",
                "Nemuru Payment Intent requires customer to be a JSON object",
            )
        })?;

    let missing_fields = PAYMENT_INTENT_CUSTOMER_FIELDS
        .iter()
        .filter(|field| !customer.contains_key(**field))
        .copied()
        .collect::<Vec<_>>();
    if !missing_fields.is_empty() {
        return Err(invalid_data(
            "connector_feature_data.payment_intent.customer",
            format!(
                "Nemuru Payment Intent customer is missing required fields: {}",
                missing_fields.join(", ")
            ),
        ));
    }

    Ok(Some(SecretSerdeValue::new(serde_json::Value::Object(
        customer.clone(),
    ))))
}

pub(crate) fn is_payment_intent_request(
    connector_feature_data: Option<&SecretSerdeValue>,
) -> Result<bool, error_stack::Report<errors::IntegrationError>> {
    payment_intent_customer(connector_feature_data).map(|customer| customer.is_some())
}

fn map_article_type(
    product_type: &ProductType,
) -> Result<NemuruArticleType, error_stack::Report<errors::IntegrationError>> {
    match product_type {
        ProductType::Physical | ProductType::Digital => Ok(NemuruArticleType::Product),
        ProductType::Travel => Ok(NemuruArticleType::Travel),
        ProductType::Accommodation => Ok(NemuruArticleType::Accommodation),
        ProductType::Ride | ProductType::Event => Err(invalid_data(
            "order_details[].product_type",
            "Nemuru has no documented direct mapping for Prism product types ride or event; use physical, digital, travel, or accommodation",
        )),
    }
}

fn map_article_category(
    category: &str,
) -> Result<NemuruArticleCategory, error_stack::Report<errors::IntegrationError>> {
    match category {
        "physical" => Ok(NemuruArticleCategory::Physical),
        "discount" => Ok(NemuruArticleCategory::Discount),
        "shipping_fee" => Ok(NemuruArticleCategory::ShippingFee),
        "sales_tax" => Ok(NemuruArticleCategory::SalesTax),
        "digital" => Ok(NemuruArticleCategory::Digital),
        "gift_card" => Ok(NemuruArticleCategory::GiftCard),
        "store_credit_surcharge" => Ok(NemuruArticleCategory::StoreCreditSurcharge),
        _ => Err(invalid_data(
            "order_details[].category",
            "Nemuru accepts only physical, discount, shipping_fee, sales_tax, digital, gift_card, or store_credit_surcharge",
        )),
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        NemuruRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for NemuruAuthorizeRequest
{
    type Error = error_stack::Report<errors::IntegrationError>;

    fn try_from(
        item: NemuruRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let router_data = &item.router_data;
        let customer =
            payment_intent_customer(router_data.request.connector_feature_data.as_ref())?;

        match &router_data.request.payment_method_data {
            PaymentMethodData::CardRedirect(CardRedirectData::CardRedirect {}) => {}
            _ => {
                return Err(error_stack::report!(
                    errors::IntegrationError::NotImplemented(
                        "Nemuru Authorize supports only the generic CardRedirect marker for its hosted payment page"
                            .to_string(),
                        errors::IntegrationErrorContext {
                            suggested_action: Some(
                                "Send PaymentMethodData::CardRedirect(CardRedirectData::CardRedirect {}) so Nemuru collects card details on its HPP"
                                    .to_string(),
                            ),
                            additional_context: Some(
                                "Nemuru HPP requests must never contain PAN, expiry, or CVC data"
                                    .to_string(),
                            ),
                            ..Default::default()
                        },
                    )
                ));
            }
        }

        if router_data.request.currency != Currency::EUR {
            return Err(error_stack::report!(
                errors::IntegrationError::CurrencyNotSupported {
                    message: "Nemuru checkout sessions currently document EUR as the only supported currency"
                        .to_string(),
                    connector: "nemuru",
                    context: Default::default(),
                }
            ));
        }

        let cart_total = router_data.request.money.amount().get_amount_as_i64();
        if cart_total <= 0 {
            return Err(invalid_data(
                "amount",
                "Nemuru cart.total_price_with_tax must be greater than zero",
            ));
        }

        let return_url = router_data
            .request
            .router_return_url
            .clone()
            .ok_or_else(|| {
                error_stack::report!(errors::IntegrationError::MissingRequiredField {
                    field_name: "return_url",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Nemuru HPP requires both success_url and cancel_url; Prism's single return_url is used for both"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                })
            })?;
        Url::parse(&return_url).change_context(errors::IntegrationError::InvalidDataFormat {
            field_name: "return_url",
            context: errors::IntegrationErrorContext {
                additional_context: Some(
                    "Nemuru success_url and cancel_url require an absolute URI".to_string(),
                ),
                ..Default::default()
            },
        })?;

        let order_details = router_data
            .resource_common_data
            .order_details
            .as_ref()
            .filter(|details| !details.is_empty())
            .ok_or_else(|| {
                error_stack::report!(errors::IntegrationError::MissingRequiredField {
                    field_name: "order_details",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Nemuru cart.items must contain at least one order basket item"
                                .to_string(),
                        ),
                        ..Default::default()
                    },
                })
            })?;

        let mut line_total_sum = 0_i64;
        let mut cart_items = Vec::with_capacity(order_details.len());
        for detail in order_details {
            if detail.product_name.trim().is_empty() {
                return Err(invalid_data(
                    "order_details[].product_name",
                    "Nemuru article.name must not be empty",
                ));
            }
            if detail.quantity == 0 {
                return Err(invalid_data(
                    "order_details[].quantity",
                    "Nemuru cart.items[].units must be at least one",
                ));
            }

            let unit_price = detail.amount.get_amount_as_i64();
            if unit_price <= 0 {
                return Err(invalid_data(
                    "order_details[].amount",
                    "Nemuru article.unit_price_with_tax must be greater than zero",
                ));
            }

            let line_total = match detail.total_amount {
                Some(total) => total.get_amount_as_i64(),
                None => unit_price
                    .checked_mul(i64::from(detail.quantity))
                    .ok_or_else(|| {
                        invalid_data(
                            "order_details[].total_amount",
                            "unit amount multiplied by quantity exceeds the supported integer range",
                        )
                    })?,
            };
            if line_total <= 0 {
                return Err(invalid_data(
                    "order_details[].total_amount",
                    "Nemuru item.total_price_with_tax must be greater than zero",
                ));
            }

            line_total_sum = line_total_sum.checked_add(line_total).ok_or_else(|| {
                invalid_data(
                    "order_details",
                    "sum of Nemuru line totals exceeds the supported integer range",
                )
            })?;

            let product_id = detail.product_id.clone().ok_or_else(|| {
                error_stack::report!(errors::IntegrationError::MissingRequiredField {
                    field_name: "order_details[].product_id",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Nemuru requires article.reference for every cart item".to_string(),
                        ),
                        ..Default::default()
                    },
                })
            })?;
            if product_id.trim().is_empty() {
                return Err(invalid_data(
                    "order_details[].product_id",
                    "Nemuru article.reference must not be empty",
                ));
            }
            let product_type = detail.product_type.as_ref().ok_or_else(|| {
                error_stack::report!(errors::IntegrationError::MissingRequiredField {
                    field_name: "order_details[].product_type",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Nemuru requires article.type for every cart item".to_string(),
                        ),
                        ..Default::default()
                    },
                })
            })?;
            let category = detail.category.as_deref().ok_or_else(|| {
                error_stack::report!(errors::IntegrationError::MissingRequiredField {
                    field_name: "order_details[].category",
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(
                            "Nemuru requires article.category for every cart item".to_string(),
                        ),
                        ..Default::default()
                    },
                })
            })?;

            cart_items.push(NemuruCartItem {
                article: NemuruArticle {
                    article_type: map_article_type(product_type)?,
                    unit_price_with_tax: unit_price,
                    category: map_article_category(category)?,
                    name: detail.product_name.clone(),
                    reference: product_id,
                },
                units: detail.quantity,
                total_price_with_tax: line_total,
            });
        }

        if line_total_sum != cart_total {
            return Err(invalid_data(
                "order_details",
                format!(
                    "Nemuru requires the sum of item.total_price_with_tax ({line_total_sum}) to equal cart.total_price_with_tax ({cart_total})"
                ),
            ));
        }

        Ok(Self {
            merchant: NemuruMerchant {
                order_reference_1: router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
                checkout_mode: NemuruCheckoutMode::AutoCapture,
            },
            cart: NemuruCart {
                items: cart_items,
                total_price_with_tax: cart_total,
                currency: router_data.request.currency,
            },
            customer,
            ui: NemuruUi {
                mode: NemuruUiMode::Hpp,
                hpp: NemuruHpp {
                    merchant_urls: NemuruMerchantUrls {
                        success_url: return_url.clone(),
                        cancel_url: return_url,
                    },
                },
            },
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct NemuruAuthorizeResponse {
    checkout_session_id: String,
    redirect_url: String,
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<NemuruAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = error_stack::Report<errors::ConnectorError>;

    fn try_from(
        item: ResponseRouterData<NemuruAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let checkout_session_id = item.response.checkout_session_id;
        if checkout_session_id.trim().is_empty() {
            return Err(error_stack::report!(
                errors::ConnectorError::ResponseHandlingFailed {
                    context: errors::ResponseTransformationErrorContext {
                        http_status_code: Some(item.http_code),
                        additional_context: Some(
                            "Nemuru returned an empty checkout_session_id for HPP checkout creation"
                                .to_string(),
                        ),
                    },
                }
            ));
        }

        let redirect_url = Url::parse(&item.response.redirect_url).change_context(
            errors::ConnectorError::ResponseHandlingFailed {
                context: errors::ResponseTransformationErrorContext {
                    http_status_code: Some(item.http_code),
                    additional_context: Some(
                        "Nemuru returned a missing or invalid HPP redirect_url".to_string(),
                    ),
                },
            },
        )?;
        let redirection_data = RedirectForm::from((redirect_url, Method::Get));

        // POST /checkout/ does not echo amount or currency. Preserve the original
        // request invariants so the framework can still execute its integrity contract.
        let request = PaymentsAuthorizeData {
            integrity_object: Some(AuthoriseIntegrityObject {
                amount: item.router_data.request.money.amount(),
                currency: item.router_data.request.currency,
            }),
            ..item.router_data.request.clone()
        };

        Ok(Self {
            request,
            resource_common_data: PaymentFlowData {
                status: AttemptStatus::AuthenticationPending,
                connector_order_id: Some(checkout_session_id.clone()),
                ..item.router_data.resource_common_data.clone()
            },
            response: Ok(PaymentsResponseData::TransactionResponse {
                resource_id: ResponseId::ConnectorTransactionId(checkout_session_id.clone()),
                redirection_data: Some(Box::new(redirection_data)),
                connector_metadata: None,
                mandate_reference: None,
                network_txn_id: None,
                network_txn_link_id: None,
                connector_response_reference_id: Some(checkout_session_id),
                incremental_authorization_allowed: None,
                splits: None,
                status_code: item.http_code,
                payment_account_reference: None,
            }),
            ..item.router_data
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn payment_intent_feature_data() -> SecretSerdeValue {
        SecretSerdeValue::new(json!({
            "payment_intent": {
                "customer": {
                    "first_name": "Alba",
                    "last_name": "Martinez",
                    "email": "alba@example.com",
                    "phone_number": "+34600000000",
                    "document_number": "00000000T",
                    "document_details": {},
                    "familiar_situation_details": {},
                    "main_residence_details": {},
                    "professional_details": {},
                    "income": {}
                }
            }
        }))
    }

    #[test]
    fn checkout_request_does_not_require_payment_intent_data() {
        let unrelated = SecretSerdeValue::new(json!({"existing_key": "existing_value"}));

        assert!(!is_payment_intent_request(None).expect("missing metadata is a checkout request"));
        assert!(!is_payment_intent_request(Some(&unrelated))
            .expect("unrelated metadata is a checkout request"));
    }

    #[test]
    fn complete_customer_selects_payment_intent() {
        let feature_data = payment_intent_feature_data();

        assert!(is_payment_intent_request(Some(&feature_data))
            .expect("complete customer selects payment intent"));
        let customer = payment_intent_customer(Some(&feature_data))
            .expect("customer is valid")
            .expect("customer is present")
            .expose();
        assert_eq!(customer["first_name"], json!("Alba"));
        assert!(customer.get("payment_intent").is_none());
    }

    #[test]
    fn payment_intent_customer_serializes_as_request_object() {
        #[derive(Serialize)]
        struct RequestFragment {
            customer: SecretSerdeValue,
        }

        let feature_data = payment_intent_feature_data();
        let customer = payment_intent_customer(Some(&feature_data))
            .expect("customer is valid")
            .expect("customer is present");
        let serialized = serde_json::to_value(RequestFragment { customer })
            .expect("customer request serializes");

        assert_eq!(serialized["customer"]["first_name"], json!("Alba"));
    }

    #[test]
    fn incomplete_customer_is_rejected() {
        let feature_data = SecretSerdeValue::new(json!({
            "payment_intent": {
                "customer": {
                    "first_name": "Alba"
                }
            }
        }));

        assert!(is_payment_intent_request(Some(&feature_data)).is_err());
    }
}
