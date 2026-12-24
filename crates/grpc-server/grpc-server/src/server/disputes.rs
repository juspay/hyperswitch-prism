use crate::utils::{self, get_config_from_request};
use crate::{
    implement_connector_operation,
    request::RequestData,
    utils::{grpc_logging_wrapper, MetadataPayload},
};
use connector_integration::types::{ConnectorData, ConnectorDataProvider};
use domain_types::{
    connector_flow::{Accept, DefendDispute, Dsync, FlowName, SubmitEvidence},
    connector_types::{
        AcceptDisputeData, DisputeDefendData, DisputeFlowData, DisputeResponseData,
        DisputeSyncData, DisputeSyncResponseData, SubmitEvidenceData,
    },
    payment_method_data::DefaultPCIHolder,
    router_data::ErrorResponse,
    router_data_v2::RouterDataV2,
    types::{
        generate_accept_dispute_response, generate_defend_dispute_response,
        generate_dispute_sync_response, generate_submit_evidence_response,
    },
    utils::ForeignTryFrom,
};
use grpc_api_types::payments::{
    dispute_service_server::DisputeService, DisputeResponse, DisputeServiceAcceptRequest,
    DisputeServiceAcceptResponse, DisputeServiceDefendRequest, DisputeServiceDefendResponse,
    DisputeServiceGetRequest, DisputeServiceSubmitEvidenceRequest,
    DisputeServiceSubmitEvidenceResponse,
};
use interfaces::connector_integration_v2::BoxedConnectorIntegrationV2;
use tracing::info;
use ucs_env::error::{ReportExtGrpcError, ResultExtGrpc, ResultExtGrpcError};

// Helper trait for dispute operations
trait DisputeOperationsInternal {
    async fn internal_defend(
        &self,
        request: RequestData<DisputeServiceDefendRequest>,
    ) -> Result<
        tonic::Response<DisputeServiceDefendResponse>,
        error_stack::Report<ucs_env::error::GrpcError>,
    >;

    async fn internal_dispute_sync(
        &self,
        request: RequestData<DisputeServiceGetRequest>,
    ) -> Result<tonic::Response<DisputeResponse>, error_stack::Report<ucs_env::error::GrpcError>>;
}

#[derive(Clone)]
pub struct Disputes;

impl DisputeOperationsInternal for Disputes {
    implement_connector_operation!(
        fn_name: internal_defend,
        log_prefix: "DEFEND_DISPUTE",
        request_type: DisputeServiceDefendRequest,
        response_type: DisputeServiceDefendResponse,
        flow_marker: DefendDispute,
        resource_common_data_type: DisputeFlowData,
        request_data_type: DisputeDefendData,
        response_data_type: DisputeResponseData,
        request_data_constructor: DisputeDefendData::foreign_try_from,
        common_flow_data_constructor: DisputeFlowData::foreign_try_from,
        generate_response_fn: generate_defend_dispute_response,
        connector_data_types: [ConnectorData<DefaultPCIHolder>],
        all_keys_required: None
    );

    implement_connector_operation!(
        fn_name: internal_dispute_sync,
        log_prefix: "DISPUTE_SYNC",
        request_type: DisputeServiceGetRequest,
        response_type: DisputeResponse,
        flow_marker: Dsync,
        resource_common_data_type: DisputeFlowData,
        request_data_type: DisputeSyncData,
        response_data_type: DisputeSyncResponseData,
        request_data_constructor: DisputeSyncData::foreign_try_from,
        common_flow_data_constructor: DisputeFlowData::foreign_try_from,
        generate_response_fn: generate_dispute_sync_response,
        connector_data_types: [ConnectorData<DefaultPCIHolder>],
        all_keys_required: None
    );
}

#[tonic::async_trait]
impl DisputeService for Disputes {
    #[tracing::instrument(
        name = "dispute_submit_evidence",
        fields(
            name = common_utils::consts::NAME,
            service_name = tracing::field::Empty,
            service_method = FlowName::SubmitEvidence.to_string(),
            request_body = tracing::field::Empty,
            response_body = tracing::field::Empty,
            error_message = tracing::field::Empty,
            merchant_id = tracing::field::Empty,
            gateway = tracing::field::Empty,
            request_id = tracing::field::Empty,
            status_code = tracing::field::Empty,
            message_ = "Golden Log Line (incoming)",
            response_time = tracing::field::Empty,
            tenant_id = tracing::field::Empty,
            flow = FlowName::SubmitEvidence.to_string(),
            flow_specific_fields.status = tracing::field::Empty,
        )
        skip(self, request)
    )]
    async fn submit_evidence(
        &self,
        request: tonic::Request<DisputeServiceSubmitEvidenceRequest>,
    ) -> Result<tonic::Response<DisputeServiceSubmitEvidenceResponse>, tonic::Status> {
        info!("DISPUTE_FLOW: initiated");
        let config = get_config_from_request(&request).into_grpc_status()?;
        let service_name = request
            .extensions()
            .get::<String>()
            .cloned()
            .unwrap_or_else(|| "DisputeService".to_string());
        Box::pin(grpc_logging_wrapper(
            request,
            &service_name,
            config.clone(),
            common_utils::events::FlowName::SubmitEvidence,
            |request_data| {
                let service_name = service_name.clone();
                async move {
                    let payload = request_data.payload;
                    let MetadataPayload {
                        connector,
                        request_id,
                        lineage_ids,
                        connector_config,
                        reference_id,
                        resource_id,
                        shadow_mode,
                        proxy_name,
                        tenant_id,
                        merchant_id,
                        org_id,
                        connector_latency,
                        environment,
                        ..
                    } = request_data.extracted_metadata;
                    let connector_data: ConnectorData<DefaultPCIHolder> =
                        ConnectorData::from_connector_variant(&connector).ok_or_else(|| {
                            ucs_env::error::GrpcError::from(
                                domain_types::errors::IntegrationError::InvalidDataFormat {
                                    field_name: "connector",
                                    context: domain_types::errors::IntegrationErrorContext {
                                        suggested_action: Some("Check connector rollout/configuration and call only flows implemented for this connector".to_string()),
                                        ..Default::default()
                                    },
                                },
                            )
                        })?;

                    let connector_integration: BoxedConnectorIntegrationV2<
                        '_,
                        SubmitEvidence,
                        DisputeFlowData,
                        SubmitEvidenceData,
                        DisputeResponseData,
                    > = connector_data.connector.get_connector_integration_v2();

                    let dispute_data = SubmitEvidenceData::foreign_try_from(payload.clone())
                        .map_err(|e| e.to_grpc_error())?;

                    let connectors = utils::apply_url_overrides(
                        &config,
                        &connector,
                        &connector_config,
                        environment.as_deref(),
                    )
                    .await
                    .to_grpc_error()?;

                    let dispute_flow_data =
                        DisputeFlowData::foreign_try_from((payload.clone(), connectors))
                            .map_err(|e| e.to_grpc_error())?;

                    let router_data: RouterDataV2<
                        SubmitEvidence,
                        DisputeFlowData,
                        SubmitEvidenceData,
                        DisputeResponseData,
                    > = RouterDataV2 {
                        flow: std::marker::PhantomData,
                        resource_common_data: dispute_flow_data,
                        connector_config,
                        request: dispute_data,
                        response: Err(ErrorResponse::default()),
                    };
                    let event_params = external_services::service::EventProcessingParams {
                        connector_name: &connector.get_connector_name(),
                        service_name: &service_name,
                        service_type: utils::service_type_str(&config.server.type_),
                        flow_name: common_utils::events::FlowName::SubmitEvidence,
                        event_config: &config.events,
                        runtime_metadata: &config.runtime_metadata,
                        request_id: &request_id,
                        lineage_ids: &lineage_ids,
                        reference_id: &reference_id,
                        resource_id: &resource_id,
                        shadow_mode,
                        proxy_name: proxy_name.as_deref(),
                        tenant_id: &tenant_id,
                        merchant_id: merchant_id.as_str(),
                        org_id: org_id.as_str(),
                        return_raw_connector_data: config.common.return_raw_connector_data,
                        return_typed_connector_data: config.common.return_typed_connector_data,
                        masking_keys: &config.masking_keys,
                        connector_latency,
                        log_fields_enabled: config.log_fields.enabled,
                        log_fields: &config.log_fields.outgoing,
                    };

                    let response = Box::pin(
                        external_services::service::execute_connector_processing_step(
                            &config.proxy,
                            connector_integration,
                            router_data,
                            None,
                            event_params,
                            None,
                            common_enums::CallConnectorAction::Trigger,
                            None,
                            None,
                        ),
                    )
                    .await
                    .to_grpc_error()?;

                    let dispute_response = generate_submit_evidence_response(response)
                        .map_err(|e| e.to_grpc_error())?;

                    Ok(tonic::Response::new(dispute_response))
                }
            },
        ))
        .await
    }

    #[tracing::instrument(
        name = "dispute_sync",
        fields(
            name = common_utils::consts::NAME,
            service_name = tracing::field::Empty,
            service_method = FlowName::Dsync.to_string(),
            request_body = tracing::field::Empty,
            response_body = tracing::field::Empty,
            error_message = tracing::field::Empty,
            merchant_id = tracing::field::Empty,
            gateway = tracing::field::Empty,
            request_id = tracing::field::Empty,
            status_code = tracing::field::Empty,
            message_ = "Golden Log Line (incoming)",
            response_time = tracing::field::Empty,
            tenant_id = tracing::field::Empty,
            flow = FlowName::Dsync.to_string(),
            flow_specific_fields.status = tracing::field::Empty,
        )
        skip(self, request)
    )]
    async fn get(
        &self,
        request: tonic::Request<DisputeServiceGetRequest>,
    ) -> Result<tonic::Response<DisputeResponse>, tonic::Status> {
        let config = get_config_from_request(&request).into_grpc_status()?;
        let service_name = request
            .extensions()
            .get::<String>()
            .cloned()
            .unwrap_or_else(|| "DisputeService".to_string());
        grpc_logging_wrapper(
            request,
            &service_name,
            config.clone(),
            common_utils::events::FlowName::Dsync,
            |request_data| async move { self.internal_dispute_sync(request_data).await },
        )
        .await
    }

    #[tracing::instrument(
        name = "dispute_defend",
        fields(
            name = common_utils::consts::NAME,
            service_name = tracing::field::Empty,
            service_method = FlowName::DefendDispute.to_string(),
            request_body = tracing::field::Empty,
            response_body = tracing::field::Empty,
            error_message = tracing::field::Empty,
            merchant_id = tracing::field::Empty,
            gateway = tracing::field::Empty,
            request_id = tracing::field::Empty,
            status_code = tracing::field::Empty,
            message_ = "Golden Log Line (incoming)",
            response_time = tracing::field::Empty,
            tenant_id = tracing::field::Empty,
            flow = FlowName::DefendDispute.to_string(),
            flow_specific_fields.status = tracing::field::Empty,
        )
        skip(self, request)
    )]
    async fn defend(
        &self,
        request: tonic::Request<DisputeServiceDefendRequest>,
    ) -> Result<tonic::Response<DisputeServiceDefendResponse>, tonic::Status> {
        let service_name = request
            .extensions()
            .get::<String>()
            .cloned()
            .unwrap_or_else(|| "DisputeService".to_string());
        let config = get_config_from_request(&request).into_grpc_status()?;
        grpc_logging_wrapper(
            request,
            &service_name,
            config.clone(),
            common_utils::events::FlowName::DefendDispute,
            |request_data| async move { self.internal_defend(request_data).await },
        )
        .await
    }

    #[tracing::instrument(
        name = "dispute_accept",
        fields(
            name = common_utils::consts::NAME,
            service_name = tracing::field::Empty,
            service_method = FlowName::AcceptDispute.to_string(),
            request_body = tracing::field::Empty,
            response_body = tracing::field::Empty,
            error_message = tracing::field::Empty,
            merchant_id = tracing::field::Empty,
            gateway = tracing::field::Empty,
            request_id = tracing::field::Empty,
            status_code = tracing::field::Empty,
            message_ = "Golden Log Line (incoming)",
            response_time = tracing::field::Empty,
            tenant_id = tracing::field::Empty,
            flow = FlowName::AcceptDispute.to_string(),
            flow_specific_fields.status = tracing::field::Empty,
        )
        skip(self, request)
    )]
    async fn accept(
        &self,
        request: tonic::Request<DisputeServiceAcceptRequest>,
    ) -> Result<tonic::Response<DisputeServiceAcceptResponse>, tonic::Status> {
        info!("DISPUTE_FLOW: initiated");
        let config = get_config_from_request(&request).into_grpc_status()?;
        let service_name = request
            .extensions()
            .get::<String>()
            .cloned()
            .unwrap_or_else(|| "DisputeService".to_string());
        Box::pin(grpc_logging_wrapper(
            request,
            &service_name,
            config.clone(),
            common_utils::events::FlowName::AcceptDispute,
            |request_data| {
                let service_name = service_name.clone();
                async move {
                    let payload = request_data.payload;
                    let MetadataPayload {
                        connector,
                        request_id,
                        lineage_ids,
                        connector_config,
                        reference_id,
                        resource_id,
                        shadow_mode,
                        proxy_name,
                        tenant_id,
                        merchant_id,
                        org_id,
                        connector_latency,
                        environment,
                        ..
                    } = request_data.extracted_metadata;
                    let connector_data: ConnectorData<DefaultPCIHolder> =
                        ConnectorData::from_connector_variant(&connector).ok_or_else(|| {
                            ucs_env::error::GrpcError::from(
                                domain_types::errors::IntegrationError::InvalidDataFormat {
                                    field_name: "connector",
                                    context: domain_types::errors::IntegrationErrorContext {
                                        suggested_action: Some("Check connector rollout/configuration and call only flows implemented for this connector".to_string()),
                                        ..Default::default()
                                    },
                                },
                            )
                        })?;

                    let connector_integration: BoxedConnectorIntegrationV2<
                        '_,
                        Accept,
                        DisputeFlowData,
                        AcceptDisputeData,
                        DisputeResponseData,
                    > = connector_data.connector.get_connector_integration_v2();

                    let dispute_data = AcceptDisputeData::foreign_try_from(payload.clone())
                        .map_err(|e| e.to_grpc_error())?;

                    let connectors = utils::apply_url_overrides(
                        &config,
                        &connector,
                        &connector_config,
                        environment.as_deref(),
                    )
                    .await
                    .to_grpc_error()?;

                    let dispute_flow_data =
                        DisputeFlowData::foreign_try_from((payload.clone(), connectors))
                            .map_err(|e| e.to_grpc_error())?;

                    let router_data: RouterDataV2<
                        Accept,
                        DisputeFlowData,
                        AcceptDisputeData,
                        DisputeResponseData,
                    > = RouterDataV2 {
                        flow: std::marker::PhantomData,
                        resource_common_data: dispute_flow_data,
                        connector_config,
                        request: dispute_data,
                        response: Err(ErrorResponse::default()),
                    };

                    let event_params = external_services::service::EventProcessingParams {
                        connector_name: &connector.get_connector_name(),
                        service_name: &service_name,
                        service_type: utils::service_type_str(&config.server.type_),
                        flow_name: common_utils::events::FlowName::AcceptDispute,
                        event_config: &config.events,
                        runtime_metadata: &config.runtime_metadata,
                        request_id: &request_id,
                        lineage_ids: &lineage_ids,
                        reference_id: &reference_id,
                        resource_id: &resource_id,
                        shadow_mode,
                        proxy_name: proxy_name.as_deref(),
                        tenant_id: &tenant_id,
                        merchant_id: merchant_id.as_str(),
                        org_id: org_id.as_str(),
                        return_raw_connector_data: config.common.return_raw_connector_data,
                        return_typed_connector_data: config.common.return_typed_connector_data,
                        masking_keys: &config.masking_keys,
                        connector_latency,
                        log_fields_enabled: config.log_fields.enabled,
                        log_fields: &config.log_fields.outgoing,
                    };

                    let response = Box::pin(
                        external_services::service::execute_connector_processing_step(
                            &config.proxy,
                            connector_integration,
                            router_data,
                            None,
                            event_params,
                            None,
                            common_enums::CallConnectorAction::Trigger,
                            None,
                            None,
                        ),
                    )
                    .await
                    .to_grpc_error()?;

                    let dispute_response = generate_accept_dispute_response(response)
                        .map_err(|e| e.to_grpc_error())?;

                    Ok(tonic::Response::new(dispute_response))
                }
            },
        ))
        .await
    }
}
