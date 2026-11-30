use common_utils::pii;

use crate::{connectors::cybersource::CybersourceRouterData, utils};
use domain_types::{
    connector_flow::Authorize,
    connector_types::{PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData},
    errors::IntegrationError,
    payment_method_data::{self, PaymentMethodDataTypes},
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface};
use serde::{Deserialize, Serialize};

use super::*;

/// `connector_feature_data` key under which the Authenticate / PostAuthenticate legs
/// hand their result to Authorize.
const THREE_DS_DATA_KEY: &str = "three_ds_data";

/// Reads the result of a Cybersource-run payer authentication from the Authorize
/// request's `connector_feature_data`.
///
/// Returns `None` when the value is absent or is any object without a `three_ds_data`
/// key (the same carrier also holds unrelated merchant settings). A `three_ds_data`
/// that is present but unreadable is refused: authorizing without the authentication
/// values would silently downgrade an authenticated payment.
fn get_three_ds_data_for_authorize(
    connector_feature_data: Option<&pii::SecretSerdeValue>,
) -> Result<Option<CybersourceConsumerAuthValidateResponse>, error_stack::Report<IntegrationError>>
{
    let has_three_ds_data = connector_feature_data
        .is_some_and(|feature_data| feature_data.peek().get(THREE_DS_DATA_KEY).is_some());
    if !has_three_ds_data {
        return Ok(None);
    }
    connector_feature_data
        .map(|feature_data| {
            // The carrier may contain unrelated merchant settings alongside `three_ds_data`;
            // `CybersourceThreeDSMetadata` intentionally allows those unknown top-level keys.
            serde_json::from_value::<CybersourceThreeDSMetadata>(feature_data.peek().clone())
                .map(|metadata| metadata.three_ds_data)
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "connector_feature_data.three_ds_data",
                    context: utils::integration_ctx(
                        "connector_feature_data carries a three_ds_data object that is not a Cybersource payer-authentication result",
                        "Forward the connector_feature_data returned by the Authenticate or PostAuthenticate call unchanged",
                    ),
                })
        })
        .transpose()
}

/// Commerce indicator of an authorization that follows a Cybersource-run payer
/// authentication: the validation response's `indicator` (Hyperswitch), else the
/// frictionless enrollment response's `ecommerceIndicator` (Cybersource "Authorization
/// after authentication" field mapping), else `internet`.
fn get_commerce_indicator_for_three_ds_data(
    three_ds_data: &CybersourceConsumerAuthValidateResponse,
) -> String {
    three_ds_data
        .indicator
        .clone()
        .or_else(|| three_ds_data.ecommerce_indicator.clone())
        .unwrap_or_else(|| CybersourceCommerceIndicator::Internet.to_string())
}

/// Builds `consumerAuthenticationInformation` of the authorization from the
/// authentication leg's `three_ds_data`.
///
/// `paresStatus` is the outcome Cybersource returned for the enrollment or the
/// validation, never a constant. Refused here, before any connector call:
/// an authentication that failed (`N`), was rejected (`R`) or stopped at an
/// unvalidated challenge (`C`), and a `three_ds_data` that states no outcome at all
/// (no `paresStatus`, no authentication value, no enrollment answer).
///
/// Everything else is sent, because Cybersource documents "submit your authorization
/// request" for it: attempted (`A`), unavailable (`U`), and an enrollment check that
/// answered without authenticating - `veresEnrolled` `U` (authentication not available
/// on lookup, enrollment error, time out), `B` (bypassed) or `N` (card not enrolled).
/// Those carry no `paresStatus` and no CAVV; the authorization goes out with the
/// enrollment's own `ecommerceIndicator` and no liability shift is claimed.
/// https://developer.cybersource.com/docs/cybs/en-us/payer-authentication/developer/all/rest/payer-auth/pa-testing-intro/pa-testing-3ds-2x-intro/pa-testing-3ds-2x-auth-not-available-lookup.md
/// https://developer.cybersource.com/docs/cybs/en-us/payer-authentication/developer/all/rest/payer-auth/pa-testing-intro/pa-testing-3ds-2x-intro/pa-testing-3ds-2x-bypassed-auth.md
fn build_consumer_auth_information_from_three_ds_data(
    three_ds_data: CybersourceConsumerAuthValidateResponse,
) -> Result<CybersourceConsumerAuthInformation, error_stack::Report<IntegrationError>> {
    let has_authentication_value =
        three_ds_data.cavv.is_some() || three_ds_data.ucaf_authentication_data.is_some();
    let enrollment_answered_without_authentication = matches!(
        three_ds_data.veres_enrolled,
        Some(CybersourceVeresEnrolled::Unavailable)
            | Some(CybersourceVeresEnrolled::Bypassed)
            | Some(CybersourceVeresEnrolled::NotEnrolled)
    );
    // An unrecognized enrollment value is not evidence that Cybersource told us to proceed.
    // Keep it fail-closed until its semantics are known instead of treating every future value
    // like U / B / N and silently authorizing without authentication or liability shift.
    let refused = match three_ds_data.pares_status {
        // failed, rejected, or a challenge that was never validated
        Some(CybersourceParesStatus::AuthenticationFailed)
        | Some(CybersourceParesStatus::AuthenticationRejected)
        | Some(CybersourceParesStatus::CardChallenged) => true,
        Some(CybersourceParesStatus::AuthenticationSuccessful)
        | Some(CybersourceParesStatus::AuthenticationAttempted)
        | Some(CybersourceParesStatus::AuthenticationNotCompleted) => false,
        // no paresStatus: acceptable with an authentication value, or when the
        // enrollment check itself says no authentication took place
        None => !has_authentication_value && !enrollment_answered_without_authentication,
    };
    if refused {
        return Err(IntegrationError::InvalidDataFormat {
            field_name: "connector_feature_data.three_ds_data.paresStatus",
            context: utils::integration_ctx(
                "the payer authentication forwarded in three_ds_data failed, was rejected, stopped at an unfinished challenge, or states no outcome at all (no paresStatus, no authentication value, no veresEnrolled U / B / N)",
                "Do not authorize after a failed authentication; complete the challenge (PostAuthenticate) or send the payment without three_ds_data",
            ),
        }
        .into());
    }
    Ok(CybersourceConsumerAuthInformation {
        // The outcome Cybersource returned (Y / A / U), never a constant; absent when
        // the enrollment check returned none.
        pares_status: three_ds_data.pares_status,
        ucaf_collection_indicator: three_ds_data.ucaf_collection_indicator,
        cavv: three_ds_data.cavv,
        ucaf_authentication_data: three_ds_data.ucaf_authentication_data,
        xid: three_ds_data.xid,
        directory_server_transaction_id: three_ds_data.directory_server_transaction_id,
        specification_version: three_ds_data.specification_version.clone(),
        pa_specification_version: three_ds_data.specification_version,
        // "Authorization after authentication" field mapping: the enrollment's
        // veresEnrolled is copied; a value this connector does not list is not.
        veres_enrolled: three_ds_data
            .veres_enrolled
            .filter(|veres_enrolled| !matches!(veres_enrolled, CybersourceVeresEnrolled::Unknown))
            .map(|veres_enrolled| veres_enrolled.to_string()),
        eci_raw: None,
        authentication_date: None,
        effective_authentication_type: None,
        challenge_code: None,
        signed_pares_status_reason: None,
        challenge_cancel_code: None,
        network_score: None,
        acs_transaction_id: None,
        cavv_algorithm: None,
    })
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
        payment_method_data::Card<T>,
    )> for CybersourcePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, ccard): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            payment_method_data::Card<T>,
        ),
    ) -> Result<Self, Self::Error> {
        let email = item
            .router_data
            .resource_common_data
            .get_billing_email()
            .or(item.router_data.request.get_email())?;
        let bill_to = build_bill_to(
            item.router_data.resource_common_data.get_optional_billing(),
            email,
        )?;
        let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;

        let card_network = ccard.card_network.clone();

        let card_type =
            resolve_cybersource_card_type(card_network.clone(), ccard.card_number.peek());

        let payment_information = PaymentInformation::Cards(Box::new(CardPaymentInformation {
            card: Card {
                number: ccard.card_number,
                expiration_month: ccard.card_exp_month,
                expiration_year: ccard.card_exp_year,
                security_code: Some(ccard.card_cvc),
                card_type: card_type.clone(),
                type_selection_indicator: Some("1".to_owned()),
            },
        }));

        // The resolved card type, not the optional card_network, selects the
        // network-specific commerceIndicator of an externally authenticated payment
        // (`vbv`, `spa`, ...): a request without card_network would otherwise go out
        // as `internet` next to its cryptogram.
        let mut processing_information =
            ProcessingInformation::try_from((item, None, card_type.clone()))?;
        let client_reference_information = ClientReferenceInformation::from(item);
        let merchant_defined_information = convert_metadata_to_merchant_defined_info(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|metadata| metadata.expose()),
            item.router_data.request.merchant_order_id.clone(),
        );

        // A payer authentication run through Cybersource (Authenticate /
        // PostAuthenticate) hands its result over in connector_feature_data. When it
        // is there, the authorization is built from it; otherwise the external-3DS
        // path below (request.authentication_data) applies unchanged.
        let three_ds_data = get_three_ds_data_for_authorize(
            item.router_data
                .resource_common_data
                .connector_feature_data
                .as_ref(),
        )?;
        let consumer_authentication_information = match three_ds_data {
            Some(three_ds_data) => {
                processing_information.commerce_indicator =
                    Some(get_commerce_indicator_for_three_ds_data(&three_ds_data));
                Some(build_consumer_auth_information_from_three_ds_data(
                    three_ds_data,
                )?)
            }
            // Mirror Hyperswitch's cybersource authorize builder: when external 3DS
            // authentication data is present on a card payment, populate
            // consumerAuthenticationInformation so the UCS request matches HS.
            None => item
                .router_data
                .request
                .authentication_data
                .as_ref()
                .map(|authn_data| {
                    build_consumer_auth_information(
                        authn_data,
                        card_network.as_ref(),
                        card_type.as_deref(),
                    )
                })
                .transpose()?,
        };
        Ok(Self {
            processing_information,
            payment_information,
            order_information,
            client_reference_information,
            consumer_authentication_information,
            merchant_defined_information,
            merchant_information: build_merchant_information(
                item.router_data.request.billing_descriptor.as_ref(),
            ),
            token_information: None,
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CybersourceThreeDSMetadata {
    three_ds_data: CybersourceConsumerAuthValidateResponse,
}
