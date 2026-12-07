pub mod transformers;

use std::fmt::Debug;

#[cfg(test)]
mod test;

use common_enums::CurrencyUnit;
use common_utils::{
    errors::CustomResult, events, ext_traits::ByteSliceExt, types::StringMajorUnit,
};
use domain_types::{
    connector_flow::{
        Authorize, Capture, GetBatchDetails, IncrementalAuthorization, PSync, Refund,
        RepeatPayment, SettleBatch, SetupMandate, Void, VoidPC, VoidPostRefund,
    },
    connector_types::{
        PaymentFlowData, PaymentVoidData, PaymentsAuthorizeData, PaymentsCancelPostCaptureData,
        PaymentsCaptureData, PaymentsIncrementalAuthorizationData, PaymentsResponseData,
        PaymentsSyncData, RefundFlowData, RefundVoidPostRefundData, RefundsData,
        RefundsResponseData, RepeatPaymentData, SetupMandateRequestData,
    },
    errors,
    payment_method_data::PaymentMethodDataTypes,
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    settlement::settlement_types::{
        GetBatchDetailsRequest, GetBatchDetailsResponse, SettleBatchRequest, SettleBatchResponse,
        SettlementFlowData,
    },
    types::Connectors,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, Mask, Maskable};
use interfaces::{
    api::ConnectorCommon, connector_integration_v2::ConnectorIntegrationV2, connector_types,
    decode::BodyDecoding, verification::SourceVerification,
};
use serde::Serialize;
use transformers as worldpayraft;
use transformers::{
    WorldpayraftAuthorizeRequest, WorldpayraftAuthorizeResponse, WorldpayraftCaptureRequest,
    WorldpayraftCaptureResponse, WorldpayraftIncrementalAuthorizationRequest,
    WorldpayraftIncrementalAuthorizationResponse, WorldpayraftRefundRequest,
    WorldpayraftRefundRequest as WorldpayraftRefundReversalRequest, WorldpayraftRefundResponse,
    WorldpayraftRefundResponse as WorldpayraftRefundReversalResponse,
    WorldpayraftRepeatPaymentRequest, WorldpayraftRepeatPaymentResponse,
    WorldpayraftSetupMandateRequest, WorldpayraftSetupMandateResponse,
    WorldpayraftStoreCloseRequest, WorldpayraftStoreCloseResponse, WorldpayraftStoreTotalsRequest,
    WorldpayraftStoreTotalsResponse, WorldpayraftSyncRequest, WorldpayraftSyncResponse,
    WorldpayraftVoidPCRequest, WorldpayraftVoidPCResponse, WorldpayraftVoidRequest,
    WorldpayraftVoidResponse,
};

use crate::{connectors::macros, types::ResponseRouterData, utils, with_error_response_body};

pub(crate) mod headers {
    pub(crate) const AUTHORIZATION: &str = "Authorization";
    pub(crate) const CONTENT_TYPE: &str = "Content-Type";
}

fn normalize_raft_response_bytes(bytes: bytes::Bytes) -> bytes::Bytes {
    let response = String::from_utf8_lossy(&bytes);
    bytes::Bytes::copy_from_slice(response.as_bytes())
}

// =============================================================================
// CREATE ALL PREREQUISITES
// =============================================================================
macros::create_all_prerequisites!(
    connector_name: Worldpayraft,
    generic_type: T,
    api: [
        (
            flow: IncrementalAuthorization,
            request_body: WorldpayraftIncrementalAuthorizationRequest,
            response_body: WorldpayraftIncrementalAuthorizationResponse,
            router_data: RouterDataV2<IncrementalAuthorization, PaymentFlowData, PaymentsIncrementalAuthorizationData, PaymentsResponseData>,
        ),
        (
            flow: Authorize,
            request_body: WorldpayraftAuthorizeRequest<T>,
            response_body: WorldpayraftAuthorizeResponse,
            router_data: RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ),
        (
            flow: PSync,
            request_body: WorldpayraftSyncRequest,
            response_body: WorldpayraftSyncResponse,
            router_data: RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ),
        (
            flow: Capture,
            request_body: WorldpayraftCaptureRequest,
            response_body: WorldpayraftCaptureResponse,
            router_data: RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ),
        (
            flow: Refund,
            request_body: WorldpayraftRefundRequest,
            response_body: WorldpayraftRefundResponse,
            router_data: RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ),
        (
            flow: VoidPostRefund,
            request_body: WorldpayraftRefundReversalRequest,
            response_body: WorldpayraftRefundReversalResponse,
            router_data: RouterDataV2<VoidPostRefund, RefundFlowData, RefundVoidPostRefundData, RefundsResponseData>,
        ),
        (
            flow: SetupMandate,
            request_body: WorldpayraftSetupMandateRequest<T>,
            response_body: WorldpayraftSetupMandateResponse,
            router_data: RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ),
        (
            flow: RepeatPayment,
            request_body: WorldpayraftRepeatPaymentRequest<T>,
            response_body: WorldpayraftRepeatPaymentResponse,
            router_data: RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ),
        (
            flow: Void,
            request_body: WorldpayraftVoidRequest,
            response_body: WorldpayraftVoidResponse,
            router_data: RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ),
        (
            flow: VoidPC,
            request_body: WorldpayraftVoidPCRequest,
            response_body: WorldpayraftVoidPCResponse,
            router_data: RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>,
        ),
        (
            flow: SettleBatch,
            request_body: WorldpayraftStoreCloseRequest,
            response_body: WorldpayraftStoreCloseResponse,
            router_data: RouterDataV2<SettleBatch, SettlementFlowData, SettleBatchRequest, SettleBatchResponse>,
        ),
        (
            flow: GetBatchDetails,
            request_body: WorldpayraftStoreTotalsRequest,
            response_body: WorldpayraftStoreTotalsResponse,
            router_data: RouterDataV2<GetBatchDetails, SettlementFlowData, GetBatchDetailsRequest, GetBatchDetailsResponse>,
        )
    ],
    amount_converters: [amount_converter: StringMajorUnit],
    member_functions: {
        fn preprocess_response_bytes<F, FCD, Req, Res>(
            &self,
            _req: &RouterDataV2<F, FCD, Req, Res>,
            bytes: bytes::Bytes,
            _status_code: u16,
        ) -> CustomResult<bytes::Bytes, errors::ConnectorError> {
            // RAFT may echo UserDefinedData containing invalid UTF-8 even though
            // the request and the rest of its JSON response are valid. User data
            // is non-authoritative response data; replace malformed sequences so
            // they cannot make an otherwise valid payment response undecodable.
            Ok(normalize_raft_response_bytes(bytes))
        }

        pub fn build_headers<F, FCD, Req, Res>(
            &self,
            req: &RouterDataV2<F, FCD, Req, Res>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            let mut header = vec![(
                headers::CONTENT_TYPE.to_string(),
                "application/json".to_string().into(),
            )];
            let mut auth_header = self.get_auth_header(&req.connector_config)?;
            header.append(&mut auth_header);
            Ok(header)
        }

        pub fn connector_base_url_payments<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, PaymentFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.worldpayraft.base_url
        }

        pub fn connector_base_url_refunds<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, RefundFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.worldpayraft.base_url
        }

        pub fn connector_base_url_settlement<'a, F, Req, Res>(
            &self,
            req: &'a RouterDataV2<F, SettlementFlowData, Req, Res>,
        ) -> &'a str {
            &req.resource_common_data.connectors.worldpayraft.base_url
        }
    }
);

// =============================================================================
// CONNECTOR COMMON IMPLEMENTATION
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> ConnectorCommon
    for Worldpayraft<T>
{
    fn id(&self) -> &'static str {
        "worldpayraft"
    }

    fn get_currency_unit(&self) -> CurrencyUnit {
        CurrencyUnit::Base
    }

    fn common_get_content_type(&self) -> &'static str {
        "application/json"
    }

    fn base_url<'a>(&self, connectors: &'a Connectors) -> &'a str {
        connectors.worldpayraft.base_url.as_ref()
    }

    fn get_auth_header(
        &self,
        auth_type: &ConnectorSpecificConfig,
    ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
        let auth = worldpayraft::WorldpayraftAuthType::try_from(auth_type).change_context(
            errors::IntegrationError::FailedToObtainAuthType {
                context: errors::IntegrationErrorContext {
                    additional_context: Some(
                        "Worldpay RAFT auth requires license and merchant_id from ConnectorSpecificConfig::Worldpayraft".to_string(),
                    ),
                    ..Default::default()
                },
            },
        )?;
        Ok(vec![(
            headers::AUTHORIZATION.to_string(),
            format!("VANTIV license=\"{}\"", auth.license.expose()).into_masked(),
        )])
    }

    fn build_error_response(
        &self,
        res: Response,
        event_builder: Option<&mut events::Event>,
        _connector_config: &ConnectorSpecificConfig,
    ) -> CustomResult<ErrorResponse, errors::ConnectorError> {
        let response: worldpayraft::WorldpayraftErrorResponse = res
            .response
            .parse_struct("WorldpayraftErrorResponse")
            .change_context(utils::response_handling_fail_for_connector(
                res.status_code,
                "worldpayraft",
            ))?;

        let error_response = response
            .error_response_if_failed(res.status_code, None, None)
            .unwrap_or_else(|| ErrorResponse {
                status_code: res.status_code,
                ..ErrorResponse::default()
            });

        with_error_response_body!(event_builder, response);

        Ok(error_response)
    }
}

// =============================================================================
// BODY DECODING IMPLEMENTATION
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> BodyDecoding
    for Worldpayraft<T>
{
}

// ===== CONNECTOR SERVICE TRAIT IMPLEMENTATION =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ConnectorServiceTrait<T> for Worldpayraft<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::SettlementServiceTrait for Worldpayraft<T>
{
}

// ===== BASE (NON-FLOW) TRAIT IMPLEMENTATIONS =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::ValidationTrait for Worldpayraft<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    interfaces::webhooks::IncomingWebhook for Worldpayraft<T>
{
}

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::VerifyRedirectResponse for Worldpayraft<T>
{
}

// ===== SOURCE VERIFICATION IMPLEMENTATION =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize> SourceVerification
    for Worldpayraft<T>
{
}

// ===== PAYOUT TRAIT IMPLEMENTATIONS =====
crate::connectors::macros::macro_connector_payout_implementation!(
    connector: Worldpayraft,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize]
);

// ===== AUTHORIZE TRAIT MARKER =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentAuthorizeV2<T> for Worldpayraft<T>
{
}

// =============================================================================
// AUTHORIZE FLOW IMPLEMENTATION
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Worldpayraft,
    curl_request: Json(WorldpayraftAuthorizeRequest<T>),
    curl_response: WorldpayraftAuthorizeResponse,
    flow_name: Authorize,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsAuthorizeData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let base_url = self.connector_base_url_payments(req);
            let is_debit = worldpayraft::is_debit_card(&req.request.payment_method_data);
            let path = match (is_debit, req.request.is_auto_capture()) {
                (true, true) => "debit/purchase",
                (true, false) => "debit/preauth",
                (false, true) => "credit/purchase",
                (false, false) => "credit/authorization",
            };
            Ok(format!("{base_url}/{path}"))
        }
    }
);

// RAFT recovers the original auth/purchase response by replaying APITransactionID.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentSyncV2 for Worldpayraft<T>
{
    fn validate_psync_reference_id(
        &self,
        _data: &PaymentsSyncData,
        payment_flow_data: &PaymentFlowData,
    ) -> CustomResult<(), errors::IntegrationError> {
        worldpayraft::sync_api_transaction_id(&payment_flow_data.connector_request_reference_id)
            .map(|_| ())
    }
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Worldpayraft,
    curl_request: Json(WorldpayraftSyncRequest),
    curl_response: WorldpayraftSyncResponse,
    flow_name: PSync,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsSyncData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let base_url = self.connector_base_url_payments(req);
            let path = match req.request.is_auto_capture() {
                true => "credit/purchase",
                false => "credit/authorization",
            };
            Ok(format!("{base_url}/{path}"))
        }
    }
);

impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentIncrementalAuthorization for Worldpayraft<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Worldpayraft,
    curl_request: Json(WorldpayraftIncrementalAuthorizationRequest),
    curl_response: WorldpayraftIncrementalAuthorizationResponse,
    flow_name: IncrementalAuthorization,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsIncrementalAuthorizationData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<IncrementalAuthorization, PaymentFlowData, PaymentsIncrementalAuthorizationData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<IncrementalAuthorization, PaymentFlowData, PaymentsIncrementalAuthorizationData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let base_url = self.connector_base_url_payments(req);
            Ok(format!("{base_url}/credit/authorization"))
        }
    }
);

// ===== CAPTURE TRAIT MARKER =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentCapture for Worldpayraft<T>
{
}

// =============================================================================
// CAPTURE FLOW IMPLEMENTATION
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Worldpayraft,
    curl_request: Json(WorldpayraftCaptureRequest),
    curl_response: WorldpayraftCaptureResponse,
    flow_name: Capture,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsCaptureData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Capture, PaymentFlowData, PaymentsCaptureData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let base_url = self.connector_base_url_payments(req);
            let metadata = worldpayraft::WorldpayraftConnectorMetadata::try_from(req.request.connector_feature_data.as_ref())?;
            let transaction_type = metadata.transaction_type()?;
            let path = if transaction_type.is_debit() { "debit/completion" } else { "credit/completion" };
            Ok(format!("{base_url}/{path}"))
        }
    }
);

// ===== REFUND TRAIT MARKER =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundV2 for Worldpayraft<T>
{
}

// =============================================================================
// REFUND FLOW IMPLEMENTATION
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Worldpayraft,
    curl_request: Json(WorldpayraftRefundRequest),
    curl_response: WorldpayraftRefundResponse,
    flow_name: Refund,
    resource_common_data: RefundFlowData,
    flow_request: RefundsData,
    flow_response: RefundsResponseData,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Refund, RefundFlowData, RefundsData, RefundsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let base_url = self.connector_base_url_refunds(req);
            let metadata = worldpayraft::WorldpayraftConnectorMetadata::try_from(req.request.connector_feature_data.as_ref())?;
            let transaction_type = metadata.transaction_type()?;
            let path = if transaction_type.is_debit() { "debit/refund" } else { "credit/refund" };
            Ok(format!("{base_url}/{path}"))
        }
    }
);

// ===== REFUND REVERSAL TRAIT MARKER =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RefundVoidPostRefundV2 for Worldpayraft<T>
{
}

// =============================================================================
// REFUND REVERSAL FLOW IMPLEMENTATION
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Worldpayraft,
    curl_request: Json(WorldpayraftRefundReversalRequest),
    curl_response: WorldpayraftRefundReversalResponse,
    flow_name: VoidPostRefund,
    resource_common_data: RefundFlowData,
    flow_request: RefundVoidPostRefundData,
    flow_response: RefundsResponseData,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<VoidPostRefund, RefundFlowData, RefundVoidPostRefundData, RefundsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<VoidPostRefund, RefundFlowData, RefundVoidPostRefundData, RefundsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            Ok(format!("{}/credit/refund", self.connector_base_url_refunds(req)))
        }
    }
);

// ===== SETUPMANDATE TRAIT MARKER =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::SetupMandateV2<T> for Worldpayraft<T>
{
}

// =============================================================================
// SETUPMANDATE FLOW IMPLEMENTATION
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Worldpayraft,
    curl_request: Json(WorldpayraftSetupMandateRequest<T>),
    curl_response: WorldpayraftSetupMandateResponse,
    flow_name: SetupMandate,
    resource_common_data: PaymentFlowData,
    flow_request: SetupMandateRequestData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<SetupMandate, PaymentFlowData, SetupMandateRequestData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let base_url = self.connector_base_url_payments(req);
            Ok(format!("{base_url}/tokenization/token"))
        }
    }
);

// ===== VOID TRAIT MARKER =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentVoidV2 for Worldpayraft<T>
{
}

// =============================================================================
// VOID FLOW IMPLEMENTATION
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Worldpayraft,
    curl_request: Json(WorldpayraftVoidRequest),
    curl_response: WorldpayraftVoidResponse,
    flow_name: Void,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentVoidData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<Void, PaymentFlowData, PaymentVoidData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let base_url = self.connector_base_url_payments(req);
            Ok(format!("{base_url}/credit/authorization"))
        }
    }
);

// =============================================================================
// POST-CAPTURE REVERSAL
// =============================================================================
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::PaymentVoidPostCaptureV2 for Worldpayraft<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Worldpayraft,
    curl_request: Json(WorldpayraftVoidPCRequest),
    curl_response: WorldpayraftVoidPCResponse,
    flow_name: VoidPC,
    resource_common_data: PaymentFlowData,
    flow_request: PaymentsCancelPostCaptureData,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }

        fn get_url(
            &self,
            req: &RouterDataV2<VoidPC, PaymentFlowData, PaymentsCancelPostCaptureData, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let path = match req.request.capture_method {
                Some(common_enums::CaptureMethod::Manual) => "credit/completion",
                Some(common_enums::CaptureMethod::Automatic | common_enums::CaptureMethod::SequentialAutomatic) => "credit/purchase",
                None => return Err(utils::missing_field_err("capture_method")()),
                Some(capture_method) => return Err(errors::IntegrationError::CaptureMethodNotSupported {
                    context: errors::IntegrationErrorContext {
                        additional_context: Some(format!(
                            "Worldpay RAFT cannot route a post-capture reversal for capture method {capture_method:?}; MANUAL uses credit/completion and AUTOMATIC or SEQUENTIAL_AUTOMATIC uses credit/purchase"
                        )),
                        ..Default::default()
                    },
                }.into()),
            };
            Ok(format!("{}/{path}", self.connector_base_url_payments(req)))
        }
    }
);

// ===== REPEAT PAYMENT TRAIT MARKER =====
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::RepeatPaymentV2<T> for Worldpayraft<T>
{
}

// =============================================================================
// REPEAT PAYMENT FLOW IMPLEMENTATION
// =============================================================================
macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Worldpayraft,
    curl_request: Json(WorldpayraftRepeatPaymentRequest<T>),
    curl_response: WorldpayraftRepeatPaymentResponse,
    flow_name: RepeatPayment,
    resource_common_data: PaymentFlowData,
    flow_request: RepeatPaymentData<T>,
    flow_response: PaymentsResponseData,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<RepeatPayment, PaymentFlowData, RepeatPaymentData<T>, PaymentsResponseData>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let base_url = self.connector_base_url_payments(req);
            let path = if req.request.is_auto_capture() { "credit/purchase" } else { "credit/authorization" };
            Ok(format!("{base_url}/{path}"))
        }
    }
);

// =============================================================================
// SETTLE BATCH FLOW IMPLEMENTATION (Store Close)
// =============================================================================
// Close the connector's open batch (RAFT `/store/close`) and send it for
// settlement. A closed batch is sent for settlement; it is not yet funded.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::SettleBatchV2 for Worldpayraft<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Worldpayraft,
    curl_request: Json(WorldpayraftStoreCloseRequest),
    curl_response: WorldpayraftStoreCloseResponse,
    flow_name: SettleBatch,
    resource_common_data: SettlementFlowData,
    flow_request: SettleBatchRequest,
    flow_response: SettleBatchResponse,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<SettleBatch, SettlementFlowData, SettleBatchRequest, SettleBatchResponse>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<SettleBatch, SettlementFlowData, SettleBatchRequest, SettleBatchResponse>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let base_url = self.connector_base_url_settlement(req);
            Ok(format!("{base_url}/store/close"))
        }
    }
);

// =============================================================================
// GET BATCH DETAILS FLOW IMPLEMENTATION (Store Totals)
// =============================================================================
// Read the totals of the connector's open batch (RAFT `/store/totals`) without
// closing it.
impl<T: PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize>
    connector_types::GetBatchDetailsV2 for Worldpayraft<T>
{
}

macros::macro_connector_implementation!(
    connector_default_implementations: [get_content_type, get_error_response_v2],
    connector: Worldpayraft,
    curl_request: Json(WorldpayraftStoreTotalsRequest),
    curl_response: WorldpayraftStoreTotalsResponse,
    flow_name: GetBatchDetails,
    resource_common_data: SettlementFlowData,
    flow_request: GetBatchDetailsRequest,
    flow_response: GetBatchDetailsResponse,
    http_method: Post,
    preprocess_response: true,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    other_functions: {
        fn get_headers(
            &self,
            req: &RouterDataV2<GetBatchDetails, SettlementFlowData, GetBatchDetailsRequest, GetBatchDetailsResponse>,
        ) -> CustomResult<Vec<(String, Maskable<String>)>, errors::IntegrationError> {
            self.build_headers(req)
        }
        fn get_url(
            &self,
            req: &RouterDataV2<GetBatchDetails, SettlementFlowData, GetBatchDetailsRequest, GetBatchDetailsResponse>,
        ) -> CustomResult<String, errors::IntegrationError> {
            let base_url = self.connector_base_url_settlement(req);
            Ok(format!("{base_url}/store/totals"))
        }
    }
);

// ===== FLOW STATUS IMPLEMENTATIONS =====
// not_implemented: flows that will be implemented later
// not_supported: flows that Worldpay RAFT does not support
crate::connectors::macros::macro_connector_flow_status_impls!(
    connector: Worldpayraft,
    generic_type: T,
    [PaymentMethodDataTypes + Debug + Sync + Send + 'static + Serialize],
    not_implemented: [
        CreateConnectorCustomer,
        GetConnectorCustomer,
        MandateRevoke,
        Authenticate,
        PostAuthenticate,
        PreAuthenticate,
        PaymentMethodToken,
        RSync,
        CreateOrder,
        ClientAuthenticationToken,
        ServerAuthenticationToken,
        ServerSessionAuthenticationToken,
    ],
    not_supported: [
        Accept,
        DefendDispute,
        SubmitEvidence,
    ],
);
