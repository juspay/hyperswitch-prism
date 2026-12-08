#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[allow(clippy::expect_used)]
#[allow(clippy::panic)]
#[allow(clippy::indexing_slicing)]
#[allow(clippy::print_stdout)]
mod tests {
    pub mod authorize {
        use std::{borrow::Cow, marker::PhantomData};

        use common_utils::{pii::Email, request::RequestContent};
        use domain_types::{
            self,
            connector_flow::Authorize,
            connector_types::{
                ConnectorEnum, PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData,
            },
            payment_method_data::{DefaultPCIHolder, PaymentMethodData, WalletData},
            router_data::{ConnectorSpecificConfig, ErrorResponse},
            router_data_v2::RouterDataV2,
            types::{AuthorizationRequest, ConnectorParams, Connectors},
            utils::ForeignTryFrom,
        };
        use hyperswitch_masking::Secret;
        use interfaces::{
            connector_integration_v2::BoxedConnectorIntegrationV2, connector_types::BoxedConnector,
        };
        use serde_json::json;

        use crate::{connectors::Calida, types::ConnectorData};

        fn authorization_data() -> PaymentsAuthorizeData<DefaultPCIHolder> {
            PaymentsAuthorizeData::foreign_try_from((
                AuthorizationRequest::from(
                    grpc_api_types::payments::PaymentServiceAuthorizeRequest {
                        amount: Some(grpc_api_types::payments::Money {
                            minor_amount: 1000,
                            currency: grpc_api_types::payments::Currency::Usd.into(),
                        }),
                        payment_method: Some(grpc_api_types::payments::PaymentMethod {
                            payment_method: Some(
                                grpc_api_types::payments::payment_method::PaymentMethod::BluecodeRedirect(
                                    Default::default(),
                                ),
                            ),
                        }),
                        ..Default::default()
                    },
                ),
                PaymentMethodData::Wallet(WalletData::BluecodeRedirect {}),
            ))
            .expect("valid authorization fixture")
        }

        #[test]
        fn test_build_request_valid() {
            let api_key = "test_calida_api_key".to_string();
            let req: RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<DefaultPCIHolder>,
                PaymentsResponseData,
            > = RouterDataV2 {
                flow: PhantomData::<Authorize>,
                resource_common_data: PaymentFlowData {
                    raw_connector_status: None,
                    vault_headers: None,
                    merchant_id: common_utils::id_type::MerchantId::default(),
                    customer_id: None,
                    connector_customer: Some("conn_cust_987654".to_string()),
                    payment_id: "pay_abcdef123456".to_string(),
                    attempt_id: "attempt_123456abcdef".to_string(),
                    status: common_enums::AttemptStatus::Pending,
                    payment_method: common_enums::PaymentMethod::Wallet,
                    payment_method_type: None,
                    description: Some("Payment for order #12345".to_string()),
                    return_url: Some("https://www.google.com".to_string()),
                    order_details: None,
                    address: domain_types::payment_address::PaymentAddress::new(
                        None,
                        Some(domain_types::payment_address::Address {
                            address: Some(domain_types::payment_address::AddressDetails {
                                first_name: Some(Secret::new("John".to_string())),
                                last_name: Some(Secret::new("Doe".to_string())),
                                line1: Some(Secret::new("123 Main St".to_string())),
                                city: Some(Secret::new("Anytown".to_string())),
                                zip: Some(Secret::new("12345".to_string())),
                                country: Some(common_enums::CountryAlpha2::US),
                                ..Default::default()
                            }),
                            phone: None,
                            email: None,
                        }),
                        None,
                        None,
                    ),
                    auth_type: common_enums::AuthenticationType::NoThreeDs,
                    connector_feature_data: None,
                    captured_money: None,
                    authorized_money: None,
                    access_token: None,
                    session_token: None,
                    reference_id: None,
                    connector_order_id: None,
                    preprocessing_id: None,
                    connector_api_version: None,
                    connector_request_reference_id: "conn_ref_123456789".to_string(),
                    test_mode: None,
                    connector_http_status_code: None,
                    connectors: Connectors {
                        calida: ConnectorParams {
                            base_url: "https://api.calida.com/".to_string(),
                            dispute_base_url: None,
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                    .into(),
                    external_latency: None,
                    connector_response_headers: None,
                    raw_connector_response: None,
                    typed_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                    capturable_money: None,
                    money: None,
                    connector_response: None,
                    recurring_mandate_payment_data: None,
                    l2_l3_data: None,
                    merchant_request_id: None,
                    sender_payment_instrument_id: None,
                    connector_returned_payment_method_details: None,
                    settlement_status: None,
                },
                connector_config: ConnectorSpecificConfig::Calida {
                    api_key: Secret::new(api_key),
                    base_url: None,
                    shop_name: Some(Secret::new("test_shop".to_string())),
                },
                request: PaymentsAuthorizeData {
                    purpose_of_payment: None,
                    risk_assessment_data: None,
                    split_settlement: None,
                    customer_document_details: None,
                    customer_date_of_birth: None,
                    authentication_data: None,
                    connector_testing_data: None,
                    currency_conversion_data: None,
                    access_token: None,
                    payment_method_data: PaymentMethodData::Wallet(WalletData::BluecodeRedirect {}),
                    money: authorization_data().money,
                    order_tax_amount: None,
                    surcharge_money: None,
                    email: Some(
                        Email::try_from("test@example.com".to_string())
                            .expect("Failed to parse email"),
                    ),
                    customer_name: None,
                    currency: common_enums::Currency::USD,
                    confirm: true,
                    capture_method: None,
                    integrity_object: None,
                    router_return_url: Some("https://www.google.com".to_string()),
                    webhook_url: Some("https://webhook.site/".to_string()),
                    complete_authorize_url: None,
                    mandate_id: None,
                    setup_future_usage: None,
                    off_session: None,
                    is_stored_credential: None,
                    browser_info: None,
                    order_category: None,
                    session_token: None,
                    enrolled_for_3ds: Some(false),
                    related_transaction_id: None,
                    payment_experience: None,
                    payment_method_type: None,
                    customer_id: Some(
                        common_utils::id_type::CustomerId::try_from(Cow::from(
                            "cus_123456789".to_string(),
                        ))
                        .unwrap(),
                    ),
                    request_incremental_authorization: Some(false),
                    metadata: None,
                    merchant_order_id: None,
                    shipping_cost: None,
                    merchant_account_id: None,
                    merchant_config_currency: None,
                    all_keys_required: None,
                    customer_acceptance: None,
                    split_payments: None,
                    request_extended_authorization: None,
                    setup_mandate_details: None,
                    enable_overcapture: None,
                    integrity_specifications: None,
                    connector_feature_data: None,
                    billing_descriptor: None,
                    enable_partial_authorization: None,
                    locale: None,
                    continue_redirection_url: None,
                    redirect_response: None,
                    threeds_method_comp_ind: None,
                    tokenization: None,
                    is_account_funding_transaction: None,
                    recipient_details: None,
                    sender_details: None,
                    business_country: None,
                    merchant_details: None,
                    enable_avs_check: None,
                    enable_account_name_verification: None,
                    payment_expiry: None,
                    connector_location_id: None,
                    additional_connector_details: None,
                    customer: None,
                    mit_category: None,
                    payment_channel: None,
                    domain_data: None,
                    partner_merchant_identifier_details: None,
                },
                response: Err(ErrorResponse::default()),
            };

            let connector: BoxedConnector<DefaultPCIHolder> = Box::new(Calida::new());
            let connector_data = ConnectorData {
                connector,
                connector_name: ConnectorEnum::Calida,
            };

            let connector_integration: BoxedConnectorIntegrationV2<
                '_,
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<DefaultPCIHolder>,
                PaymentsResponseData,
            > = connector_data.connector.get_connector_integration_v2();

            let request = connector_integration.build_request_v2(&req).unwrap();
            let req_body = request.as_ref().map(|request_val| {
                let masked_request = match request_val.body.as_ref() {
                    Some(request_content) => match request_content {
                        RequestContent::Json(i)
                        | RequestContent::FormUrlEncoded(i)
                        | RequestContent::Xml(i) => i.masked_serialize().unwrap_or(
                            json!({ "error": "failed to mask serialize connector request"}),
                        ),
                        RequestContent::FormData(_) => json!({"request_type": "FORM_DATA"}),
                        RequestContent::RawBytes(_) => json!({"request_type": "RAW_BYTES"}),
                    },
                    None => serde_json::Value::Null,
                };
                masked_request
            });
            println!("request: {req_body:?}");
            assert_eq!(
                req_body.as_ref().unwrap()["reference"],
                "conn_ref_123456789"
            );
        }

        #[test]
        fn test_build_request_connector_config_shop_name() {
            let api_key = "test_calida_api_key_config".to_string();
            let req: RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<DefaultPCIHolder>,
                PaymentsResponseData,
            > = RouterDataV2 {
                flow: PhantomData::<Authorize>,
                resource_common_data: PaymentFlowData {
                    raw_connector_status: None,
                    vault_headers: None,
                    merchant_id: common_utils::id_type::MerchantId::default(),
                    customer_id: None,
                    connector_customer: Some("conn_cust_987654".to_string()),
                    payment_id: "pay_abcdef123456".to_string(),
                    attempt_id: "attempt_123456abcdef".to_string(),
                    status: common_enums::AttemptStatus::Pending,
                    payment_method: common_enums::PaymentMethod::Wallet,
                    payment_method_type: None,
                    description: Some("Payment for order #12345".to_string()),
                    return_url: Some("https://www.google.com".to_string()),
                    order_details: None,
                    address: domain_types::payment_address::PaymentAddress::new(
                        None,
                        Some(domain_types::payment_address::Address {
                            address: Some(domain_types::payment_address::AddressDetails {
                                first_name: Some(Secret::new("John".to_string())),
                                last_name: Some(Secret::new("Doe".to_string())),
                                line1: Some(Secret::new("123 Main St".to_string())),
                                city: Some(Secret::new("Anytown".to_string())),
                                zip: Some(Secret::new("12345".to_string())),
                                country: Some(common_enums::CountryAlpha2::US),
                                ..Default::default()
                            }),
                            phone: None,
                            email: None,
                        }),
                        None,
                        None,
                    ),
                    auth_type: common_enums::AuthenticationType::NoThreeDs,
                    connector_feature_data: None,
                    captured_money: None,
                    authorized_money: None,
                    access_token: None,
                    session_token: None,
                    reference_id: None,
                    connector_order_id: None,
                    preprocessing_id: None,
                    connector_api_version: None,
                    connector_request_reference_id: "conn_ref_123456789".to_string(),
                    test_mode: None,
                    connector_http_status_code: None,
                    connectors: Connectors {
                        calida: ConnectorParams {
                            base_url: "https://api.calida.com/".to_string(),
                            dispute_base_url: None,
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                    .into(),
                    external_latency: None,
                    connector_response_headers: None,
                    raw_connector_response: None,
                    typed_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                    capturable_money: None,
                    money: None,
                    connector_response: None,
                    recurring_mandate_payment_data: None,
                    l2_l3_data: None,
                    merchant_request_id: None,
                    sender_payment_instrument_id: None,
                    settlement_status: None,
                    connector_returned_payment_method_details: None,
                },
                connector_config: ConnectorSpecificConfig::Calida {
                    api_key: Secret::new(api_key),
                    base_url: None,
                    shop_name: Some(Secret::new("test_shop".to_string())),
                },
                request: PaymentsAuthorizeData {
                    purpose_of_payment: None,
                    risk_assessment_data: None,
                    split_settlement: None,
                    customer_document_details: None,
                    customer_date_of_birth: None,
                    authentication_data: None,
                    connector_testing_data: None,
                    currency_conversion_data: None,
                    access_token: None,
                    payment_method_data: PaymentMethodData::Wallet(WalletData::BluecodeRedirect {}),
                    money: authorization_data().money,
                    order_tax_amount: None,
                    surcharge_money: None,
                    email: Some(
                        Email::try_from("test@example.com".to_string())
                            .expect("Failed to parse email"),
                    ),
                    customer_name: None,
                    currency: common_enums::Currency::USD,
                    confirm: true,
                    capture_method: None,
                    integrity_object: None,
                    router_return_url: Some("https://www.google.com".to_string()),
                    webhook_url: Some("https://webhook.site/".to_string()),
                    complete_authorize_url: None,
                    mandate_id: None,
                    setup_future_usage: None,
                    off_session: None,
                    is_stored_credential: None,
                    browser_info: None,
                    order_category: None,
                    session_token: None,
                    enrolled_for_3ds: Some(false),
                    related_transaction_id: None,
                    payment_experience: None,
                    payment_method_type: None,
                    customer_id: Some(
                        common_utils::id_type::CustomerId::try_from(Cow::from(
                            "cus_123456789".to_string(),
                        ))
                        .unwrap(),
                    ),
                    request_incremental_authorization: Some(false),
                    metadata: None,
                    merchant_order_id: None,
                    shipping_cost: None,
                    merchant_account_id: None,
                    merchant_config_currency: None,
                    all_keys_required: None,
                    customer_acceptance: None,
                    split_payments: None,
                    request_extended_authorization: None,
                    setup_mandate_details: None,
                    enable_overcapture: None,
                    integrity_specifications: None,
                    connector_feature_data: None,
                    billing_descriptor: None,
                    enable_partial_authorization: None,
                    locale: None,
                    continue_redirection_url: None,
                    redirect_response: None,
                    threeds_method_comp_ind: None,
                    tokenization: None,
                    is_account_funding_transaction: None,
                    recipient_details: None,
                    sender_details: None,
                    business_country: None,
                    merchant_details: None,
                    enable_avs_check: None,
                    enable_account_name_verification: None,
                    payment_expiry: None,
                    connector_location_id: None,
                    additional_connector_details: None,
                    customer: None,
                    mit_category: None,
                    payment_channel: None,
                    domain_data: None,
                    partner_merchant_identifier_details: None,
                },
                response: Err(ErrorResponse::default()),
            };

            let connector: BoxedConnector<DefaultPCIHolder> = Box::new(Calida::new());
            let connector_data = ConnectorData {
                connector,
                connector_name: ConnectorEnum::Calida,
            };

            let connector_integration: BoxedConnectorIntegrationV2<
                '_,
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<DefaultPCIHolder>,
                PaymentsResponseData,
            > = connector_data.connector.get_connector_integration_v2();

            let request = connector_integration.build_request_v2(&req).unwrap();
            let req_body = request.as_ref().map(|request_val| {
                let masked_request = match request_val.body.as_ref() {
                    Some(request_content) => match request_content {
                        RequestContent::Json(i)
                        | RequestContent::FormUrlEncoded(i)
                        | RequestContent::Xml(i) => i.masked_serialize().unwrap_or(
                            json!({ "error": "failed to mask serialize connector request"}),
                        ),
                        RequestContent::FormData(_) => json!({"request_type": "FORM_DATA"}),
                        RequestContent::RawBytes(_) => json!({"request_type": "RAW_BYTES"}),
                    },
                    None => serde_json::Value::Null,
                };
                masked_request
            });
            println!("request: {req_body:?}");
            assert_eq!(
                req_body.as_ref().unwrap()["reference"],
                "conn_ref_123456789"
            );
            assert_eq!(req_body.as_ref().unwrap()["shop_name"], "test_shop");
        }

        #[test]
        fn test_build_request_missing_fields() {
            let api_key = "test_calida_api_key_missing".to_string();
            let req: RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<DefaultPCIHolder>,
                PaymentsResponseData,
            > = RouterDataV2 {
                flow: PhantomData::<Authorize>,
                resource_common_data: PaymentFlowData {
                    raw_connector_status: None,
                    vault_headers: None,
                    merchant_id: common_utils::id_type::MerchantId::default(),
                    customer_id: None,
                    connector_customer: None,
                    payment_id: "".to_string(),
                    attempt_id: "".to_string(),
                    status: common_enums::AttemptStatus::Pending,
                    payment_method: common_enums::PaymentMethod::Wallet,
                    payment_method_type: None,
                    description: None,
                    return_url: None,
                    order_details: None,
                    address: domain_types::payment_address::PaymentAddress::new(
                        None, None, None, None,
                    ),
                    auth_type: common_enums::AuthenticationType::NoThreeDs,
                    connector_feature_data: None,
                    captured_money: None,
                    authorized_money: None,
                    access_token: None,
                    session_token: None,
                    reference_id: None,
                    connector_order_id: None,
                    preprocessing_id: None,
                    connector_api_version: None,
                    connector_request_reference_id: "".to_string(),
                    test_mode: None,
                    connector_http_status_code: None,
                    connectors: Connectors {
                        calida: ConnectorParams {
                            base_url: "https://api.calida.com/".to_string(),
                            dispute_base_url: None,
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                    .into(),
                    external_latency: None,
                    connector_response_headers: None,
                    raw_connector_response: None,
                    typed_connector_response: None,
                    raw_connector_request: None,
                    typed_connector_request: None,
                    capturable_money: None,
                    money: None,
                    connector_response: None,
                    recurring_mandate_payment_data: None,
                    l2_l3_data: None,
                    merchant_request_id: None,
                    sender_payment_instrument_id: None,
                    connector_returned_payment_method_details: None,
                    settlement_status: None,
                },
                connector_config: ConnectorSpecificConfig::Calida {
                    api_key: Secret::new(api_key),
                    base_url: None,
                    shop_name: None,
                },
                request: PaymentsAuthorizeData {
                    purpose_of_payment: None,
                    risk_assessment_data: None,
                    split_settlement: None,
                    customer_document_details: None,
                    customer_date_of_birth: None,
                    payment_method_data: PaymentMethodData::Wallet(WalletData::BluecodeRedirect {}),
                    authentication_data: None,
                    connector_testing_data: None,
                    currency_conversion_data: None,
                    access_token: None,
                    money: authorization_data().money,
                    order_tax_amount: None,
                    surcharge_money: None,
                    email: None,
                    customer_name: None,
                    currency: common_enums::Currency::USD,
                    confirm: true,
                    capture_method: None,
                    router_return_url: None,
                    webhook_url: None,
                    complete_authorize_url: None,
                    mandate_id: None,
                    setup_future_usage: None,
                    off_session: None,
                    is_stored_credential: None,
                    browser_info: None,
                    integrity_object: None,
                    order_category: None,
                    session_token: None,
                    enrolled_for_3ds: Some(false),
                    related_transaction_id: None,
                    payment_experience: None,
                    payment_method_type: None,
                    customer_id: None,
                    request_incremental_authorization: Some(false),
                    metadata: None,
                    merchant_order_id: None,
                    shipping_cost: None,
                    merchant_account_id: None,
                    merchant_config_currency: None,
                    all_keys_required: None,
                    customer_acceptance: None,
                    split_payments: None,
                    request_extended_authorization: None,
                    setup_mandate_details: None,
                    enable_overcapture: None,
                    integrity_specifications: None,
                    connector_feature_data: None,
                    billing_descriptor: None,
                    enable_partial_authorization: None,
                    locale: None,
                    continue_redirection_url: None,
                    redirect_response: None,
                    threeds_method_comp_ind: None,
                    tokenization: None,
                    is_account_funding_transaction: None,
                    recipient_details: None,
                    sender_details: None,
                    business_country: None,
                    merchant_details: None,
                    enable_avs_check: None,
                    enable_account_name_verification: None,
                    payment_expiry: None,
                    connector_location_id: None,
                    additional_connector_details: None,
                    customer: None,
                    mit_category: None,
                    payment_channel: None,
                    domain_data: None,
                    partner_merchant_identifier_details: None,
                },
                response: Err(ErrorResponse::default()),
            };

            let connector: BoxedConnector<DefaultPCIHolder> = Box::new(Calida::new());
            let connector_data = ConnectorData {
                connector,
                connector_name: ConnectorEnum::Calida,
            };

            let connector_integration: BoxedConnectorIntegrationV2<
                '_,
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<DefaultPCIHolder>,
                PaymentsResponseData,
            > = connector_data.connector.get_connector_integration_v2();

            let result = connector_integration.build_request_v2(&req);
            assert!(result.is_err(), "Expected error for missing fields");
        }
    }
}
