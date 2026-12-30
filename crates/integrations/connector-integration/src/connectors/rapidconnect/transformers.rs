use std::{fmt::Debug, ops::RangeInclusive, str::FromStr};

use common_enums::{
    AttemptStatus, CaptureMethod, CardNetwork, ClientPlatform, Currency, MitCategory,
    PaymentChannel, PostCaptureVoidStatus, RefundStatus,
};
use common_utils::{
    consts::{NO_ERROR_CODE, NO_ERROR_MESSAGE},
    date_time::{self, DateFormat},
    pii::SecretSerdeValue,
    types::Money,
};
use domain_types::{
    connector_flow::{Authorize, Capture, Refund, RepeatPayment, SetupMandate, Void, VoidPC},
    connector_types::{
        is_customer_initiated_mandate, MandateReferenceId, NetworkMandateIdRef, PaymentFlowData,
        PaymentVoidData, PaymentsAuthorizeData, PaymentsCancelPostCaptureData, PaymentsCaptureData,
        PaymentsResponseData, RefundFlowData, RefundsData, RefundsResponseData, RepeatPaymentData,
        ResponseId, SetupMandateRequestData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    payment_method_data::{
        AdditionalCardInfo, AdditionalPaymentData, ApplePayPaymentData, CardPaymentChecks,
        CardWithNoCvc, DecryptedWalletTokenDetailsForNetworkTransactionId, DefaultPCIHolder,
        GpayTokenizationData, PaymentMethodData, PaymentMethodDataTypes, TokenSource,
        WalletAdditionalData, WalletData,
    },
    router_data::{
        AdditionalPaymentMethodConnectorResponse, ConnectorResponseData, ConnectorSpecificConfig,
        ErrorResponse, FlowStatus, RapidconnectPaymentChannel,
    },
    router_data_v2::RouterDataV2,
    router_request_types::{
        AuthoriseIntegrityObject, CaptureIntegrityObject, RefundIntegrityObject,
        RepeatPaymentIntegrityObject, SetupMandateIntegrityObject,
    },
    utils::CardIssuer,
};
use error_stack::{Report, ResultExt};
use hyperswitch_masking::{PeekInterface, Secret};
use quick_xml::se::{Serializer as XmlSerializer, TextFormat};
use serde::{Deserialize, Serialize};
use strum::IntoEnumIterator;

use super::{
    requests::{
        self, AdditionalAmountGroup, AdditionalAmountType, AmexAuthIndicator, AmexGroup,
        BillPaymentGroup, BillPaymentIndicator, BrandGroup, CardCaptureCapability, CardGroup,
        CardOnFileSchedule, CardType, CitMitFramework, CommonGroup, CreditRequest,
        CustomerInfoGroup, CvvIndicator, DatawireClientId, DatawirePayload, DatawireRequest,
        DatawireTransaction, DigitalWalletIndicator, DigitalWalletProgram, DiscoverAuthIndicator,
        DiscoverAuthenticationType, DiscoverGroup, EcommerceGroup, EcommerceIndicator,
        GmfCreditRequest, GmfReversalRequest, MarketSpecificData, MastercardAuthIndicator,
        MastercardFinalAuth, MastercardGroup, MerchantOverrideGroup, OriginalAuthorizationGroup,
        PaymentType, PosConditionCode, PosEntryMode, RapidconnectRequest, RefundType,
        ReversalIndicator, ReversalRequest, SecureTransactionGroup, StoredCredential,
        TerminalCategory, TerminalEntryCapability, TerminalLocation, TokenGroup,
        TransactionInitiation, TransactionType, UcafCollection, VisaAci, VisaAuthIndicator,
        VisaGroup, WireValue,
    },
    responses::{
        CreditResponse, CvvResult, DatawireResponse, DatawireReturnCode, DatawireStatusCode,
        GmfMessage, ResponseCode, ResponseGroup, VisaCardholderIdMethod, VisaFundingSource,
        VisaProductPlatform,
    },
    RapidconnectAmountConvertor, RapidconnectRouterData,
};
use crate::{types::ResponseRouterData, utils};

mod capture;
mod common;
mod refund;
mod repeat_payment;
mod setup_mandate;
mod void;

pub use capture::*;
pub use common::*;
pub use refund::*;
pub use repeat_payment::*;
pub use setup_mandate::*;
pub use void::*;

pub type RapidconnectAuthorizeRequest = RapidconnectRequest<GmfCreditRequest>;
pub type RapidconnectAuthorizeResponse = DatawireResponse;

/// Logged for a non-2xx answer; the body itself is not read.
#[derive(Debug, Serialize)]
pub struct RapidconnectHttpError {
    pub http_status: u16,
}

// =============================================================================
// AUTHORIZE REQUEST
// =============================================================================

/// UMF 11.1.1: the first payment of a Recurring series must carry the billing address.
fn recurring_setup_address(
    stored_credential: Option<StoredCredentialUse>,
    card_type: CardType,
    customer_info: Option<CustomerInfoGroup>,
) -> Result<Option<CustomerInfoGroup>, Report<IntegrationError>> {
    let recurring_setup = matches!(
        stored_credential,
        Some(StoredCredentialUse::CustomerInitiatedSetup(_))
    ) && matches!(
        stored_credential.and_then(|usage| usage.bill_payment(card_type)),
        Some(BillPaymentIndicator::Recurring)
    );
    match (recurring_setup, customer_info) {
        (true, None) => Err(error_stack::report!(IntegrationError::MissingRequiredField {
            field_name: "billing_address.line1 and billing_address.zip",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "rapidconnect needs the billing street and postal code on the first payment of a recurring series"
                        .to_string(),
                ),
                ..Default::default()
            },
        })),
        (_, customer_info) => Ok(customer_info),
    }
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        RapidconnectRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for RapidconnectAuthorizeRequest
{
    type Error = Report<IntegrationError>;

    fn try_from(
        item: RapidconnectRouterData<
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
        let request = &router_data.request;
        let auth = RapidconnectAuthType::try_from(&router_data.connector_config)?;
        reject_card_three_ds(
            &request.payment_method_data,
            router_data.resource_common_data.is_three_ds() || request.authentication_data.is_some(),
        )?;
        let stored_credential = StoredCredentialUse::customer_initiated(
            request.is_stored_credential,
            request.is_customer_initiated_mandate_payment(),
            request.mit_category.clone(),
        );
        let source = PaymentSource::try_from(&request.payment_method_data)?
            .with_channel(WalletChannel::from(request.client_platform))
            .for_stored_credential(stored_credential)?;
        let terminal = EcommerceTerminal::try_from(ChannelRequest {
            auth: &auth,
            payment_channel: request.payment_channel.as_ref(),
        })?;
        let reference = ReferenceNumber::from_str(
            router_data
                .resource_common_data
                .connector_request_reference_id
                .as_str(),
        )?;
        let stan = Stan::random().0;
        let timestamps = TransactionTimestamps::now()?;
        let authorization_kind = AuthorizationKind::try_from(request.capture_method)?;
        let profile = PaymentProfile {
            source: &source,
            stored_credential,
        };
        let amount = wire_amount(&request.money)?;

        let gmf = GmfCreditRequest {
            xmlns: requests::GMF_NAMESPACE,
            credit_request: CreditRequest {
                common: CommonGroup {
                    payment_type: PaymentType::Credit,
                    reversal_indicator: None, // Sent only on a Void/Full Reversal.
                    transaction_type: authorization_kind.into(),
                    local_date_time: timestamps.local,
                    transmission_date_time: timestamps.transmission,
                    stan: stan.clone(),
                    reference_number: reference.0.clone(),
                    order_number: reference.0.clone(),
                    tpp_id: auth.tpp_id.clone(),
                    terminal_id: auth.terminal_id.clone(),
                    merchant_id: terminal.merchant_id.clone(),
                    merchant_category_code: auth.merchant_record.category_code()?,
                    pos_entry_mode: profile.pos_entry_mode(),
                    pos_condition_code: PosConditionCode::Ecommerce,
                    terminal_category: profile.terminal_category(),
                    // E-commerce has no terminal, so UMF allows only these values for TermEntryCapablt, TermLocInd and CardCaptCap.
                    terminal_entry_capability: TerminalEntryCapability::TerminalNotUsed,
                    amount,
                    currency: request.money.currency(),
                    terminal_location: TerminalLocation::OffPremises,
                    card_capture_capability: CardCaptureCapability::NoCaptureCapability,
                    group_id: auth.group_id.clone(),
                    digital_wallet_indicator: profile.digital_wallet_indicator(),
                    digital_wallet_program: source.digital_wallet_program(),
                    transaction_initiation: profile.transaction_initiation(),
                    refund_type: None,
                    transaction_link_id: None,
                },
                bill_payment: profile.bill_payment_group(),
                merchant_override: auth.merchant_record.group()?,
                card: source.card_group(),
                additional_amounts: Vec::new(),
                token: source.token_group()?,
                ecommerce: EcommerceGroup {
                    transaction_indicator: Some(WireValue::Sent(source.ecommerce_indicator())),
                    customer_service_phone_number: auth
                        .merchant_record
                        .customer_service_phone_number()?,
                    website_url: Some(website_url(terminal.website_url, source.card_type())?),
                },
                secure_transaction: source.secure_transaction_group()?,
                brand: Option::<BrandGroup>::from(&BrandGroupInput {
                    card_type: source.card_type(),
                    authorization_kind,
                    stored_credential,
                    network_transaction_id: None,
                    original: None,
                }),
                customer_info: recurring_setup_address(
                    stored_credential,
                    source.card_type(),
                    customer_info_group(&router_data.resource_common_data)?,
                )?,
                original_authorization: None,
            },
        };

        Ok(Self {
            xml: datawire_envelope(&auth, &terminal, &stan, &gmf)?,
            gmf,
        })
    }
}

// =============================================================================
// AUTHORIZE RESPONSE
// =============================================================================

/// Inputs to build an approved Authorize result.
struct ApprovedAuthorize<'a, T: PaymentMethodDataTypes> {
    credit: &'a CreditResponse,
    response_code: &'a ResponseCode,
    status: AttemptStatus,
    authorization_kind: AuthorizationKind,
    ecomm_txn_ind: EcommerceIndicator,
    wallet_channel: Option<WalletChannel>,
    router_data:
        RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    http_code: u16,
}

impl<T: PaymentMethodDataTypes> ApprovedAuthorize<'_, T> {
    fn metadata(&self) -> Result<RapidconnectAuthMetadata, Report<ConnectorError>> {
        self.credit.authorization_metadata(
            self.response_code,
            SentAuthorizationValues {
                ecomm_txn_ind: Some(self.ecomm_txn_ind),
                ucaf_collection: None,
                wallet_channel: self.wallet_channel,
            },
            self.http_code,
        )
    }

    fn into_router_data(
        self,
    ) -> Result<
        RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        Report<ConnectorError>,
    > {
        let approved = approved_money(self.credit, self.http_code)?;
        let serialization_failed =
            utils::response_handling_fail_for_connector(self.http_code, CONNECTOR_NAME);
        let metadata =
            serde_json::to_value(self.metadata()?).change_context(serialization_failed.clone())?;
        let mut router_data = self.router_data;
        let connector_response = self
            .credit
            .connector_response(&router_data.request.payment_method_data)
            .change_context(serialization_failed)?;
        let (captured_money, capturable_money) = match self.authorization_kind {
            AuthorizationKind::Sale => (Some(approved.clone()), None),
            AuthorizationKind::Authorization => (None, Some(approved.clone())),
            AuthorizationKind::Verification => (None, None),
        };
        let common = &mut router_data.resource_common_data;
        common.status = self.status;
        common.captured_money = captured_money;
        common.capturable_money = capturable_money;
        common.connector_response = Some(connector_response);
        router_data.request.integrity_object = Some(AuthoriseIntegrityObject {
            amount: approved.amount(),
            currency: approved.currency(),
        });
        router_data.response = Ok(PaymentsResponseData::TransactionResponse {
            resource_id: ResponseId::ConnectorTransactionId(
                router_data
                    .resource_common_data
                    .connector_request_reference_id
                    .clone(),
            ),
            redirection_data: None,
            connector_metadata: Some(metadata),
            mandate_reference: None,
            network_txn_id: self.credit.network_transaction_id(),
            network_txn_link_id: self.credit.network_transaction_link_id(),
            connector_response_reference_id: None,
            incremental_authorization_allowed: None,
            splits: None,
            status_code: self.http_code,
            payment_account_reference: None,
        });
        Ok(router_data)
    }
}

impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<RapidconnectAuthorizeResponse, Self>>
    for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
{
    type Error = Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<RapidconnectAuthorizeResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let http_code = item.http_code;
        let router_data = &item.router_data;
        let reference_id = router_data
            .resource_common_data
            .connector_request_reference_id
            .clone();
        let request_failed = |error: Report<IntegrationError>| {
            error.change_context(utils::response_handling_fail_for_connector(
                http_code,
                CONNECTOR_NAME,
            ))
        };
        let authorization_kind = AuthorizationKind::try_from(router_data.request.capture_method)
            .map_err(request_failed)?;

        // A declined or unanswered Authorize: Failure, or Pending when the outcome is unknown.
        let failed_router_data = |mut router_data: Self, failed: FailedOutcome| {
            let status = failed.kind.status(AttemptStatus::Failure);
            router_data.resource_common_data.status = status;
            router_data.response =
                Err(failed.into_error_response(http_code, &reference_id, status));
            router_data
        };

        match approved_message(&item.response, http_code, ExpectedMessage::Credit, |code| {
            approved_status(code, authorization_kind)
        })? {
            Err(failed) => Ok(failed_router_data(item.router_data, failed)),
            Ok(Approved {
                message: credit,
                response_code,
                status,
            }) => {
                let request = &router_data.request;
                let source = PaymentSource::try_from(&request.payment_method_data)
                    .map_err(request_failed)?
                    .with_channel(WalletChannel::from(request.client_platform))
                    .for_stored_credential(StoredCredentialUse::customer_initiated(
                        request.is_stored_credential,
                        request.is_customer_initiated_mandate_payment(),
                        request.mit_category.clone(),
                    ))
                    .map_err(request_failed)?;
                ApprovedAuthorize {
                    credit,
                    response_code,
                    status,
                    authorization_kind,
                    ecomm_txn_ind: source.ecommerce_indicator(),
                    wallet_channel: source.wallet_channel(),
                    router_data: item.router_data,
                    http_code,
                }
                .into_router_data()
            }
        }
    }
}
