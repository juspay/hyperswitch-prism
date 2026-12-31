use std::collections::HashMap;
use std::sync::Arc;

use common_utils::metadata::{HeaderMaskingConfig, MaskedMetadata};
use domain_types::{
    connector_types::ConnectorEnum,
    router_data::{
        AsiapaySecureHashAlgorithm, ConnectorSpecificConfig, PaysafeAchAccountId,
        PaysafeApplePayAccountId, PaysafeCardAccountId, PaysafeInteracAccountId,
        PaysafePaymentMethodDetails, PaysafeRedirectAccountId, RapidconnectPaymentChannel,
    },
};
use hyperswitch_masking::Secret;

pub(crate) fn load_config() -> Arc<ucs_env::configs::Config> {
    ffi::utils::load_config(ffi::handlers::payments::EMBEDDED_DEVELOPMENT_CONFIG)
        .expect("Failed to load dev config")
}

pub(crate) fn make_masked_metadata() -> MaskedMetadata {
    MaskedMetadata::new(
        tonic::metadata::MetadataMap::new(),
        HeaderMaskingConfig::default(),
    )
}

pub(crate) fn dummy_auth(connector: &ConnectorEnum) -> ConnectorSpecificConfig {
    let k = || Secret::new("probe_key".to_string());
    let s = || Secret::new("probe_secret".to_string());
    let m = || Secret::new("probe_merchant".to_string());
    let u = || Secret::new("probe_user".to_string());
    let p = || Secret::new("probe_pass".to_string());
    let id = || Secret::new("probe_id".to_string());

    match connector {
        ConnectorEnum::Stripe => ConnectorSpecificConfig::Stripe {
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Calida => ConnectorSpecificConfig::Calida {
            api_key: k(),
            base_url: None,
            shop_name: None,
        },
        ConnectorEnum::Celero => ConnectorSpecificConfig::Celero {
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Helcim => ConnectorSpecificConfig::Helcim {
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Mifinity => {
            // Load mifinity-specific metadata from connector_metadata
            let mifinity_meta = crate::config::connector_feature_data_json(connector);
            let (brand_id, dest_acct) = if let Some(meta_str) = mifinity_meta {
                // Try to parse the JSON to extract brand_id and destination_account_number
                if let Ok(meta_json) = serde_json::from_str::<serde_json::Value>(&meta_str) {
                    let brand = meta_json
                        .get("brand_id")
                        .and_then(|v| v.as_str())
                        .map(|s| Secret::new(s.to_string()));
                    let dest = meta_json
                        .get("destination_account_number")
                        .and_then(|v| v.as_str())
                        .map(|s| Secret::new(s.to_string()));
                    (brand, dest)
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };
            ConnectorSpecificConfig::Mifinity {
                key: k(),
                base_url: None,
                brand_id,
                destination_account_number: dest_acct,
            }
        }
        ConnectorEnum::Multisafepay => ConnectorSpecificConfig::Multisafepay {
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Nexixpay => ConnectorSpecificConfig::Nexixpay {
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Shift4 => ConnectorSpecificConfig::Shift4 {
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Stax => ConnectorSpecificConfig::Stax {
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Xendit => ConnectorSpecificConfig::Xendit {
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Revolut => ConnectorSpecificConfig::Revolut {
            secret_api_key: k(),
            signing_secret: None,
            base_url: None,
        },
        ConnectorEnum::Bambora => ConnectorSpecificConfig::Bambora {
            merchant_id: m(),
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Nexinets => ConnectorSpecificConfig::Nexinets {
            merchant_id: m(),
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Razorpay => ConnectorSpecificConfig::Razorpay {
            api_key: k(),
            api_secret: Some(s()),
            base_url: None,
        },
        ConnectorEnum::RazorpayV2 => ConnectorSpecificConfig::RazorpayV2 {
            api_key: k(),
            api_secret: Some(s()),
            base_url: None,
        },
        ConnectorEnum::Aci => ConnectorSpecificConfig::Aci {
            api_key: k(),
            entity_id: id(),
            base_url: None,
        },
        ConnectorEnum::Airwallex => ConnectorSpecificConfig::Airwallex {
            api_key: k(),
            client_id: id(),
            base_url: None,
        },
        ConnectorEnum::Authorizedotnet => ConnectorSpecificConfig::Authorizedotnet {
            name: u(),
            transaction_key: k(),
            base_url: None,
        },
        ConnectorEnum::Billwerk => ConnectorSpecificConfig::Billwerk {
            api_key: k(),
            public_api_key: Secret::new("probe_pub_key".to_string()),
            base_url: None,
            secondary_base_url: None,
        },
        ConnectorEnum::Bluesnap => ConnectorSpecificConfig::Bluesnap {
            username: u(),
            password: p(),
            base_url: None,
        },
        ConnectorEnum::Cashfree => ConnectorSpecificConfig::Cashfree {
            app_id: id(),
            secret_key: k(),
            base_url: None,
        },
        ConnectorEnum::Cryptopay => ConnectorSpecificConfig::Cryptopay {
            api_key: k(),
            api_secret: s(),
            base_url: None,
        },
        ConnectorEnum::Datatrans => ConnectorSpecificConfig::Datatrans {
            merchant_id: m(),
            password: p(),
            base_url: None,
        },
        ConnectorEnum::Globalpay => ConnectorSpecificConfig::Globalpay {
            app_id: id(),
            app_key: k(),
            account_name: Some(Secret::new("probe_account_name".to_string())),
            base_url: None,
        },
        ConnectorEnum::Hipay => ConnectorSpecificConfig::Hipay {
            api_key: k(),
            api_secret: s(),
            base_url: None,
            secondary_base_url: None,
            third_base_url: None,
        },
        ConnectorEnum::Jpmorgan => ConnectorSpecificConfig::Jpmorgan {
            client_id: id(),
            thumbprint: Secret::new("556061FA4124C0F67000112233445566778899AA".to_string()),
            // Dummy RSA key for offline field probing; never a merchant credential.
            private_key: Secret::new("LS0tLS1CRUdJTiBQUklWQVRFIEtFWS0tLS0tCk1JSUV2Z0lCQURBTkJna3Foa2lHOXcwQkFRRUZBQVNDQktnd2dnU2tBZ0VBQW9JQkFRQ05aT0hXdHBUdVFPQUUKcmoyNUV3L0lkcXNVR3RuRDRDcHh3Z003OEc3bmtJRUZmVExKSHY2N29tR3M4MVA0cElSYVhtNW1nRlRQUDBEago2WCtxSG01K3JzOHRRbk9wM3JRZGxRNVdGOHdHZGRrNnFaTmxReGhyQnYwd3dqYm8vbEdzMzYwUi9MZVJWNE10Cm1IMEd3bjNiQnVEMUtJMjdFZnhHU1pEZERkQy9UbHV2QjdISkRDbUFoTFljMW55U2JmNDIzWU9QclkxdjREWVAKRUVFVmZHc09qcVU5dWt4eEphb3F0MStpM2hxOFpPN3M3dlVPUm05Zm1hSys3ME1uTm5lcUk0Zk5rTEUxTDBiWgp5VHQ1bUVUa3FSY0xnVlRzc0wrT3h6dmlsaGNBbUdiKzRqZ0tSdmEwUzVOdmw5UHVWeVR6T2FCNTV2MjFWbFcvCjBxTjF0M2R0QWdNQkFBRUNnZ0VBRmJQa1k1dnhlWU12dE1nM09ubk4zd3ZkUlRWbk00VHNQdVhKV3FFL0JLck8KTGFvdFAyaFRMK01aY2FpRkVtY28xdU41RFV2K3VJam05dW9DUHlSelVBZnVUa040UHNkV01pdzNpbk5yVE8vagpLMDZZRElwTjdJVDRHL2NvNG41c0h2TFRrb0tOMHB0SGRwb3ZVVTJpYjhTN01YdDJDeFFVVURMcEwyVDRJNW95CjluYnZxdmJ4OGl2VlJWWjF1OHpvRVhjUlpOVWRtOTdTVTluZmVMVmJ1MzAwRTYvc2gwZmlSY2YxUUF6ZDNnWk8KcjVCcko1anJUamhaOWZ4SXByU043VHExRkZacW85NnJFSXp4REhiaTdaWVE1RG9MWUlwYi9rWkdMVmwrVVREUworbUdYcDZDSU9UT09DWERoWE8weUhQcE9jMEV6dnUxekg5dHBmdlU5NlFLQmdRREd0Wm5NK3grbWVYQVZEeFpaCjEvY3N0NUFFbWsxYzVpbGl5ZExXV29UaUNEdktsNDZIbzV2RFk3RkluVUU3Z0tzY0hiem9wb1RaZUt0SU1XZlkKdkxlMWRKOXpUVkZ3ang3QVpRYmxPZTUyTTNDNnFMMHB5QUZzWks4bGRvaFBucG1CQ0JWdVlwVGZ6bzk1MmpLRApPdWhNYzZSaVRLejlqNEY2eFhRUkRKK1VEd0tCZ1FDMktPL0lPQjJONkl3aWhvRWhicTE4ZEVlalJLM0g1b1l5CkYrSjZ1MEJPNVFNMXN5OFNWejNBb1NJQnRtRHFqNVdabGhnQkd3UmY2OU4xUDY3SER5THdnOGZyVlBJWnAwMi8KcXhuZjdRcGdXYThwWU9qK3JYQUMyU1I2YmVVQVJQUnREUFhDZXprWGV5U2M2TFdjb1BGYkRCNWdiTnVnanRyQwpHMFVTVHN0UXd3S0JnQXh5U1l6dVdlQXFrUnV3a3p6VGF6Y1ExR09GYXIwYjZaRzNoSTVLb3pJcFE5MS91cnpDClFicHVYeWRtT2pUSTdXN1lhZ0hFbEdPdXpFTzhYSDNWN0VmZ1l6QnNzbUl6aE1DV1UyVStTTEo4ckYzMHZjeUYKSzVtbmdOVCs1TERnQlV0d3Z5N24yOTFjNmQyL0RoVHNOcXE3UDV1c285VktETmtzendWV1hoUi9Bb0dCQUpwbgpZckJsR0hBVUlNeVhGRmZCVjk1NU5jdm55Q0g4ZmQxeUwyLzJ6dERSQUFLQnFyR3lMMDdiaGxiTFA2VXpKZ3gwCmxFNURsMWF6TDU5ZjVvY21obWcyVzd4WFdZdHpLOHorZkVVNXlLVFpBRWRqdEx0RFNnR3dDMktYU2hnTFd1QWcKcnlRMWpMUWhsbXhHT01MV0RSOHV5NFRTWU92Y2l3TWpXRTNuYWlFL0FvR0JBSnR0cEZDTElSbU9HcFZxUG5LZwprMEJwZHJOUDkyM2c4UGxiVXhVbk1LK1RsUXViZXlmSnRZbHRKQUlkZnhybnpmNnJjRjJVd1cvOElRRTRKMjlKCjJCdVJaUTB6RGxidmRhck44U1hOOEoyeDBISUJDdGR0aHh5Y2EyT0owR3pLZFd6aXlQNXF1TFlGYU1DSGRRTmYKNFp2dGo3dkpsb3ppNUN2Rzh1amFnT2djCi0tLS0tRU5EIFBSSVZBVEUgS0VZLS0tLS0=".to_string()),
            resource_id: id(),
            merchant_id: [
                common_enums::Currency::USD,
                common_enums::Currency::CAD,
                common_enums::Currency::EUR,
                common_enums::Currency::GBP,
                common_enums::Currency::JPY,
            ]
            .into_iter()
            .map(|currency| (currency, m()))
            .collect(),
            base_url: None,
            secondary_base_url: None,
            company_name: Some(Secret::new("ProbeCompany".to_string())),
            product_name: Some(Secret::new("ProbeProduct".to_string())),
            merchant_purchase_description: Some(Secret::new("Probe Purchase".to_string())),
            statement_descriptor: Some(Secret::new("PROBE".to_string())),
        },
        ConnectorEnum::Loonio => ConnectorSpecificConfig::Loonio {
            merchant_id: m(),
            merchant_token: k(),
            base_url: None,
        },
        ConnectorEnum::Paysafe => ConnectorSpecificConfig::Paysafe {
            username: u(),
            password: p(),
            base_url: None,
            account_id: Some(PaysafePaymentMethodDetails {
                card: Some(HashMap::from([(
                    common_enums::enums::Currency::USD,
                    PaysafeCardAccountId {
                        no_three_ds: Some(Secret::new("probe_acct_no3ds".to_string())),
                        three_ds: Some(Secret::new("probe_acct_3ds".to_string())),
                    },
                )])),
                ach: Some(HashMap::from([(
                    common_enums::enums::Currency::USD,
                    PaysafeAchAccountId {
                        account_id: Some(Secret::new("probe_ach_acct".to_string())),
                    },
                )])),
                interac: Some(HashMap::from([(
                    common_enums::enums::Currency::CAD,
                    PaysafeInteracAccountId {
                        three_ds: Some(Secret::new("probe_interac_acct".to_string())),
                    },
                )])),
                apple_pay: Some(HashMap::from([(
                    common_enums::enums::Currency::USD,
                    PaysafeApplePayAccountId {
                        encrypt: Some(Secret::new("probe_applepay_encrypt".to_string())),
                        decrypt: Some(Secret::new("probe_applepay_decrypt".to_string())),
                    },
                )])),
                skrill: Some(HashMap::from([(
                    common_enums::enums::Currency::EUR,
                    PaysafeRedirectAccountId {
                        three_ds: Some(Secret::new("probe_skrill_acct".to_string())),
                    },
                )])),
                skrill_one_tap: None,
                neteller: None,
                pay_safe_card: Some(HashMap::from([(
                    common_enums::enums::Currency::EUR,
                    PaysafeRedirectAccountId {
                        three_ds: Some(Secret::new("probe_paysafecard_acct".to_string())),
                    },
                )])),
            }),
        },
        ConnectorEnum::Payu => ConnectorSpecificConfig::Payu {
            api_key: k(),
            api_secret: s(),
            base_url: None,
        },
        ConnectorEnum::Placetopay => ConnectorSpecificConfig::Placetopay {
            login: u(),
            tran_key: k(),
            base_url: None,
        },
        ConnectorEnum::Peachpayments => {
            // Load peachpayments-specific metadata from connector_metadata
            let peach_meta = crate::config::connector_feature_data_json(connector);
            let (client_merchant_ref_id, merchant_route_id) = if let Some(meta_str) = peach_meta {
                // Try to parse the JSON to extract fields
                if let Ok(meta_json) = serde_json::from_str::<serde_json::Value>(&meta_str) {
                    let client_ref = meta_json
                        .get("client_merchant_reference_id")
                        .and_then(|v| v.as_str())
                        .map(|s| Secret::new(s.to_string()));
                    let route_id = meta_json
                        .get("merchant_payment_method_route_id")
                        .and_then(|v| v.as_str())
                        .map(|s| Secret::new(s.to_string()));
                    (client_ref, route_id)
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };
            ConnectorSpecificConfig::Peachpayments {
                api_key: k(),
                tenant_id: s(),
                base_url: None,
                client_merchant_reference_id: client_merchant_ref_id,
                merchant_payment_method_route_id: merchant_route_id,
            }
        }
        ConnectorEnum::Ppro => ConnectorSpecificConfig::Ppro {
            api_key: k(),
            merchant_id: m(),
            base_url: None,
            webhook_secret: None,
        },
        ConnectorEnum::Powertranz => ConnectorSpecificConfig::Powertranz {
            power_tranz_id: id(),
            power_tranz_password: p(),
            base_url: None,
        },
        ConnectorEnum::Rapyd => ConnectorSpecificConfig::Rapyd {
            access_key: k(),
            secret_key: s(),
            country_of_incorporation: Some(common_enums::CountryAlpha2::IS),
            base_url: None,
        },
        ConnectorEnum::Authipay => ConnectorSpecificConfig::Authipay {
            api_key: k(),
            api_secret: s(),
            base_url: None,
        },
        ConnectorEnum::Fiservemea => ConnectorSpecificConfig::Fiservemea {
            api_key: k(),
            api_secret: s(),
            base_url: None,
        },
        ConnectorEnum::Mollie => ConnectorSpecificConfig::Mollie {
            api_key: k(),
            profile_token: None,
            base_url: None,
            secondary_base_url: None,
        },
        ConnectorEnum::Moneris => ConnectorSpecificConfig::Moneris {
            client_secret: s(),
            merchant_id: m(),
            client_id: id(),
            base_url: None,
        },
        ConnectorEnum::Etisalat => ConnectorSpecificConfig::Etisalat {
            user_name: u(),
            password: p(),
            customer: m(),
            base_url: None,
        },
        ConnectorEnum::Merchante => ConnectorSpecificConfig::Merchante {
            profile_id: id(),
            profile_key: k(),
            base_url: None,
        },
        ConnectorEnum::Nmi => ConnectorSpecificConfig::Nmi {
            api_key: k(),
            public_key: None,
            base_url: None,
        },
        ConnectorEnum::AbsaSanlam => ConnectorSpecificConfig::AbsaSanlam {
            api_key: k(),
            merchant_id: m(),
            base_url: None,
        },
        ConnectorEnum::Payme => ConnectorSpecificConfig::Payme {
            seller_payme_id: id(),
            payme_client_key: None,
            base_url: None,
        },
        ConnectorEnum::Braintree => {
            // Load braintree-specific metadata from connector_feature_data
            let braintree_meta = crate::config::connector_feature_data_json(connector);
            let (merchant_acct_id, merchant_config_currency) =
                if let Some(meta_str) = braintree_meta {
                    // Try to parse the JSON to extract fields
                    if let Ok(meta_json) = serde_json::from_str::<serde_json::Value>(&meta_str) {
                        let acct_id = meta_json
                            .get("merchant_account_id")
                            .and_then(|v| v.as_str())
                            .map(|s| Secret::new(s.to_string()));
                        let currency = meta_json
                            .get("merchant_config_currency")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        (acct_id, currency)
                    } else {
                        (None, None)
                    }
                } else {
                    (None, None)
                };
            ConnectorSpecificConfig::Braintree {
                public_key: k(),
                private_key: s(),
                base_url: None,
                merchant_account_id: merchant_acct_id
                    .or(Some(Secret::new("probe_merchant_account".to_string()))),
                merchant_config_currency: merchant_config_currency.or(Some("USD".to_string())),
                apple_pay_supported_networks: vec![],
                apple_pay_merchant_capabilities: vec![],
                apple_pay_label: None,
                gpay_merchant_name: None,
                gpay_merchant_id: None,
                gpay_allowed_auth_methods: vec![],
                gpay_allowed_card_networks: vec![],
                paypal_client_id: None,
                gpay_gateway_merchant_id: None,
            }
        }
        ConnectorEnum::Truelayer => {
            // Load truelayer-specific metadata from connector_metadata
            let truelayer_meta = crate::config::connector_feature_data_json(connector);
            let (merchant_acct_id, acct_holder_name, private_key_val, kid_val) =
                if let Some(meta_str) = truelayer_meta {
                    // Try to parse the JSON to extract fields
                    if let Ok(meta_json) = serde_json::from_str::<serde_json::Value>(&meta_str) {
                        let merchant_id = meta_json
                            .get("merchant_account_id")
                            .and_then(|v| v.as_str())
                            .map(|s| Secret::new(s.to_string()));
                        let acct_name = meta_json
                            .get("account_holder_name")
                            .and_then(|v| v.as_str())
                            .map(|s| Secret::new(s.to_string()));
                        let pkey = meta_json
                            .get("private_key")
                            .and_then(|v| v.as_str())
                            .map(|s| Secret::new(s.to_string()));
                        let kid_value = meta_json
                            .get("kid")
                            .and_then(|v| v.as_str())
                            .map(|s| Secret::new(s.to_string()));
                        (merchant_id, acct_name, pkey, kid_value)
                    } else {
                        (None, None, None, None)
                    }
                } else {
                    (None, None, None, None)
                };
            ConnectorSpecificConfig::Truelayer {
                client_id: id(),
                client_secret: s(),
                base_url: None,
                secondary_base_url: None,
                merchant_account_id: merchant_acct_id,
                account_holder_name: acct_holder_name,
                private_key: private_key_val,
                kid: kid_val,
            }
        }
        ConnectorEnum::Worldpay => ConnectorSpecificConfig::Worldpay {
            username: u(),
            password: p(),
            entity_id: id(),
            base_url: None,
            merchant_name: Some(Secret::new("Probe Merchant".to_string())),
        },
        ConnectorEnum::Adyen => ConnectorSpecificConfig::Adyen {
            api_key: k(),
            merchant_account: m(),
            review_key: None,
            base_url: None,
            dispute_base_url: None,
            endpoint_prefix: None,
        },
        ConnectorEnum::Bankofamerica => ConnectorSpecificConfig::BankOfAmerica {
            api_key: k(),
            merchant_account: m(),
            // Must be valid base64 — used for HMAC-SHA256 signing
            api_secret: Secret::new("cHJvYmVfc2VjcmV0".to_string()),
            base_url: None,
        },
        ConnectorEnum::Bamboraapac => ConnectorSpecificConfig::Bamboraapac {
            username: u(),
            password: p(),
            account_number: Secret::new("probe_acct_num".to_string()),
            base_url: None,
        },
        ConnectorEnum::Barclaycard => ConnectorSpecificConfig::Barclaycard {
            api_key: k(),
            merchant_account: m(),
            // Must be valid base64 — used for HMAC-SHA256 signing
            api_secret: Secret::new("cHJvYmVfc2VjcmV0".to_string()),
            base_url: None,
        },
        ConnectorEnum::Checkout => ConnectorSpecificConfig::Checkout {
            api_key: k(),
            api_secret: s(),
            processing_channel_id: id(),
            connector_client_id: None,
            connector_currency_account_id: None,
            base_url: None,
        },
        ConnectorEnum::Cybersource => ConnectorSpecificConfig::Cybersource {
            api_key: k(),
            merchant_account: m(),
            // Must be valid base64 — used for HMAC-SHA256 signing in header generation
            api_secret: Secret::new("cHJvYmVfc2VjcmV0".to_string()),
            base_url: None,
            disable_avs: None,
            disable_cvn: None,
        },
        ConnectorEnum::Dlocal => ConnectorSpecificConfig::Dlocal {
            x_login: u(),
            x_trans_key: k(),
            secret: s(),
            base_url: None,
        },
        ConnectorEnum::Elavon => ConnectorSpecificConfig::Elavon {
            ssl_merchant_id: m(),
            ssl_user_id: u(),
            ssl_pin: Secret::new("probe_pin".to_string()),
            base_url: None,
            ssl_vendor_id: None,
        },
        ConnectorEnum::Fiserv => ConnectorSpecificConfig::Fiserv {
            api_key: k(),
            merchant_account: m(),
            api_secret: s(),
            base_url: None,
            terminal_id: None,
        },
        ConnectorEnum::Fiuu => ConnectorSpecificConfig::Fiuu {
            merchant_id: m(),
            verify_key: k(),
            secret_key: s(),
            base_url: None,
            secondary_base_url: None,
        },
        ConnectorEnum::Getnet => ConnectorSpecificConfig::Getnet {
            api_key: k(),
            api_secret: s(),
            seller_id: id(),
            base_url: None,
        },
        ConnectorEnum::Gigadat => ConnectorSpecificConfig::Gigadat {
            security_token: k(),
            access_token: Secret::new("probe_access_token".to_string()),
            campaign_id: id(),
            base_url: None,
            site: Some("probe_site".to_string()),
        },
        ConnectorEnum::Hyperpg => ConnectorSpecificConfig::Hyperpg {
            username: u(),
            password: p(),
            merchant_id: m(),
            base_url: None,
        },
        ConnectorEnum::Iatapay => ConnectorSpecificConfig::Iatapay {
            client_id: id(),
            merchant_id: m(),
            client_secret: s(),
            base_url: None,
        },
        ConnectorEnum::Noon => ConnectorSpecificConfig::Noon {
            api_key: k(),
            business_identifier: id(),
            application_identifier: Secret::new("probe_app_id".to_string()),
            base_url: None,
        },
        ConnectorEnum::Novalnet => ConnectorSpecificConfig::Novalnet {
            product_activation_key: k(),
            payment_access_key: Secret::new("probe_payment_access".to_string()),
            tariff_id: id(),
            base_url: None,
        },
        ConnectorEnum::Nuvei => ConnectorSpecificConfig::Nuvei {
            merchant_id: m(),
            merchant_site_id: id(),
            merchant_secret: s(),
            base_url: None,
        },
        ConnectorEnum::Phonepe => ConnectorSpecificConfig::Phonepe {
            merchant_id: m(),
            salt_key: k(),
            salt_index: Secret::new("1".to_string()),
            base_url: None,
        },
        ConnectorEnum::Redsys => ConnectorSpecificConfig::Redsys {
            merchant_id: m(),
            terminal_id: id(),
            // Must be valid base64 decoding to 24 bytes (3-key 3DES key) —
            // used in des_encrypt() for HMAC signing. "probe_secret" contains '_'
            // which is invalid in standard base64 and causes RequestEncodingFailed.
            sha256_pwd: Secret::new("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".to_string()),
            base_url: None,
        },
        ConnectorEnum::Silverflow => ConnectorSpecificConfig::Silverflow {
            api_key: k(),
            api_secret: s(),
            merchant_acceptor_key: m(),
            base_url: None,
        },
        ConnectorEnum::Trustpay => ConnectorSpecificConfig::Trustpay {
            api_key: k(),
            project_id: id(),
            secret_key: s(),
            base_url: None,
            base_url_bank_redirects: None,
        },
        ConnectorEnum::Trustpayments => ConnectorSpecificConfig::Trustpayments {
            username: u(),
            password: p(),
            site_reference: Secret::new("probe_site_ref".to_string()),
            base_url: None,
        },
        ConnectorEnum::Tsys => ConnectorSpecificConfig::Tsys {
            device_id: id(),
            transaction_key: k(),
            developer_id: Secret::new("probe_dev_id".to_string()),
            base_url: None,
        },
        ConnectorEnum::Wellsfargo => ConnectorSpecificConfig::Wellsfargo {
            api_key: k(),
            merchant_account: m(),
            // Must be valid base64 — used for HMAC-SHA256 signing
            api_secret: Secret::new("cHJvYmVfc2VjcmV0".to_string()),
            base_url: None,
        },
        ConnectorEnum::Worldpayvantiv => ConnectorSpecificConfig::Worldpayvantiv {
            user: u(),
            password: p(),
            merchant_id: Some(m()),
            merchant_id_by_currency: None,
            base_url: None,
            report_group: None,
            merchant_config_currency: None,
            secondary_base_url: None,
        },
        ConnectorEnum::Worldpayxml => ConnectorSpecificConfig::Worldpayxml {
            api_username: u(),
            api_password: p(),
            merchant_code: Secret::new("probe_merchant_code".to_string()),
            base_url: None,
            issuer_id: None,
            organizational_unit_id: None,
            jwt_mac_key: None,
        },
        ConnectorEnum::Zift => ConnectorSpecificConfig::Zift {
            user_name: u(),
            password: p(),
            account_id: id(),
            base_url: None,
        },
        ConnectorEnum::Paypal => ConnectorSpecificConfig::Paypal {
            client_id: id(),
            client_secret: s(),
            payer_id: None,
            base_url: None,
        },
        ConnectorEnum::Forte => ConnectorSpecificConfig::Forte {
            api_access_id: id(),
            organization_id: Secret::new("probe_org_id".to_string()),
            location_id: Secret::new("probe_loc_id".to_string()),
            api_secret_key: k(),
            base_url: None,
        },
        ConnectorEnum::Paybox => ConnectorSpecificConfig::Paybox {
            site: Secret::new("probe_site".to_string()),
            rank: Secret::new("probe_rank".to_string()),
            key: k(),
            merchant_id: m(),
            base_url: None,
        },
        ConnectorEnum::Paytm => ConnectorSpecificConfig::Paytm {
            merchant_id: m(),
            // Paytm checksum encryption requires an AES key of exactly
            // 16, 24, or 32 bytes. Keep this synthetic probe key at 16 bytes
            // so supported Paytm flows remain discoverable by field-probe.
            merchant_key: Secret::new("probe_paytm_key1".to_string()),
            website: Secret::new("probe_website".to_string()),
            client_id: None,
            base_url: None,
        },
        ConnectorEnum::Volt => ConnectorSpecificConfig::Volt {
            username: u(),
            password: p(),
            client_id: id(),
            client_secret: s(),
            base_url: None,
            secondary_base_url: None,
        },
        ConnectorEnum::Cashtocode => ConnectorSpecificConfig::Cashtocode {
            auth_key_map: HashMap::new(),
            base_url: None,
        },
        ConnectorEnum::Payload => ConnectorSpecificConfig::Payload {
            auth_key_map: HashMap::from([(
                common_enums::enums::Currency::USD,
                Secret::new(serde_json::json!({
                    "api_key": "probe_key",
                    "processing_account_id": null
                })),
            )]),
            base_url: None,
        },
        ConnectorEnum::Revolv3 => ConnectorSpecificConfig::Revolv3 {
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Finix => ConnectorSpecificConfig::Finix {
            finix_user_name: u(),
            finix_password: p(),
            merchant_identity_id: id(),
            merchant_id: m(),
            base_url: None,
        },
        ConnectorEnum::Trustly => ConnectorSpecificConfig::Trustly {
            username: u(),
            password: p(),
            private_key: s(),
            base_url: None,
        },
        ConnectorEnum::Fiservcommercehub => ConnectorSpecificConfig::Fiservcommercehub {
            api_key: k(),
            secret: s(),
            merchant_id: m(),
            terminal_id: id(),
            base_url: None,
        },
        ConnectorEnum::Itaubank => ConnectorSpecificConfig::Itaubank {
            client_id: id(),
            client_secret: s(),
            certificates: None,
            private_key: None,
            base_url: None,
        },
        ConnectorEnum::PinelabsOnline => ConnectorSpecificConfig::PinelabsOnline {
            client_id: id(),
            client_secret: s(),
            base_url: None,
        },
        ConnectorEnum::Easebuzz => ConnectorSpecificConfig::Easebuzz {
            api_key: s(),
            api_salt: s(),
            base_url: None,
            secondary_base_url: None,
        },
        ConnectorEnum::Imerchantsolutions => ConnectorSpecificConfig::Imerchantsolutions {
            api_key: k(),
            merchant_id: Some(m()),
            base_url: None,
        },
        ConnectorEnum::Axisbank => ConnectorSpecificConfig::Axisbank {
            merchant_kid: k(),
            juspay_kid: k(),
            merchant_private_key: s(),
            juspay_public_key: s(),
            base_url: None,
        },
        ConnectorEnum::Maya => ConnectorSpecificConfig::Maya {
            public_key: k(),
            secret_key: s(),
            base_url: None,
        },
        ConnectorEnum::GlobalpaymentsRealex => ConnectorSpecificConfig::GlobalpaymentsRealex {
            shared_secret: s(),
            merchant_id: m(),
            account: Secret::new("internet".to_string()),
            refund_password: p(),
            base_url: None,
        },
        ConnectorEnum::TsysTransit => ConnectorSpecificConfig::TsysTransit {
            device_id: id(),
            transaction_key: k(),
            developer_id: s(),
            base_url: None,
            merchant_street_address: None,
            customer_service_phone_number: None,
            merchant_url: None,
        },
        ConnectorEnum::TwocTwopPaco => ConnectorSpecificConfig::TwocTwopPaco {
            access_token: s(),
            office_id: s(),
            paco_kid: s(),
            merchant_signing_private_key: s(),
            merchant_encryption_private_key: s(),
            paco_signing_public_key: s(),
            paco_encryption_public_key: s(),
            response_audience: None,
            base_url: None,
        },
        ConnectorEnum::Juspay => ConnectorSpecificConfig::Juspay {
            api_key: k(),
            merchant_id: m(),
            juspay_encryption_public_key: Some(s()),
            response_decryption_private_key: Some(s()),
            card_sync_key_id: Some(s()),
            base_url: None,
        },
        ConnectorEnum::Glomopay => ConnectorSpecificConfig::Glomopay {
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Payconex => ConnectorSpecificConfig::Payconex {
            api_key: k(),
            account_id: m(),
            base_url: None,
        },
        ConnectorEnum::Tamara => ConnectorSpecificConfig::Tamara {
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Hyperswitch => ConnectorSpecificConfig::Hyperswitch {
            api_key: k(),
            base_url: None,
        },

        ConnectorEnum::Qwikcilver => ConnectorSpecificConfig::Qwikcilver {
            bootstrap_bearer_token: k(),
            terminal_id: k(),
            username: k(),
            password: k(),
            base_url: None,
        },
        ConnectorEnum::Flywire => ConnectorSpecificConfig::Flywire {
            api_key: s(),
            shared_secret: None,
            recipient_id: "ZENDD".to_string(),
            base_url: None,
        },
        ConnectorEnum::Affirm => ConnectorSpecificConfig::Affirm {
            public_key: u(),
            private_key: p(),
            base_url: None,
        },
        ConnectorEnum::Givepayments => ConnectorSpecificConfig::Givepayments {
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Grabpay => ConnectorSpecificConfig::Grabpay {
            partner_id: k(),
            partner_secret: k(),
            client_id: k(),
            client_secret: k(),
            merchant_id: k(),
            base_url: None,
        },
        ConnectorEnum::Tesouro => ConnectorSpecificConfig::Tesouro {
            api_key: k(),
            key1: k(),
            api_secret: k(),
            base_url: None,
        },
        ConnectorEnum::Boost => ConnectorSpecificConfig::Boost {
            client_id: k(),
            merchant_secret: k(),
            public_key: None,
            base_url: None,
        },
        ConnectorEnum::Citigate => ConnectorSpecificConfig::Citigate {
            api_key: k(),
            key1: k(),
            base_url: None,
        },
        ConnectorEnum::Paynearme => ConnectorSpecificConfig::Paynearme {
            api_key: k(),
            key1: k(),
            base_url: None,
        },
        ConnectorEnum::Ilixium => ConnectorSpecificConfig::Ilixium {
            api_key: k(),
            key1: k(),
            api_secret: k(),
            base_url: None,
        },
        ConnectorEnum::ElavonPg => ConnectorSpecificConfig::ElavonPg {
            api_key: k(),
            key1: k(),
            base_url: None,
        },
        ConnectorEnum::GlobalpaymentsHeartland => {
            ConnectorSpecificConfig::GlobalpaymentsHeartland {
                api_key: k(),
                base_url: None,
            }
        }
        ConnectorEnum::Worldpayraft => ConnectorSpecificConfig::Worldpayraft {
            license: k(),
            merchant_id: k(),
            base_url: None,
            stp_bank_id: Some(Secret::new("0000".to_string())),
            stp_terminal_id: Some(Secret::new("001".to_string())),
        },
        ConnectorEnum::Payhound => ConnectorSpecificConfig::Payhound {
            api_key: k(),
            api_secret: k(),
            base_url: None,
        },
        ConnectorEnum::JpmorganOrbital => ConnectorSpecificConfig::JpmorganOrbital {
            username: k(),
            password: k(),
            merchant_id: k(),
            // Stratus + terminal 001 is the combination every Orbital example uses;
            // both are mandatory in a real request, so the probe must supply them.
            bin: Some("000001".to_string()),
            terminal_id: Some("001".to_string()),
            base_url: None,
            merchant_config_currency: None,
        },
        ConnectorEnum::Paydotcom => ConnectorSpecificConfig::Paydotcom {
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Saferpay => ConnectorSpecificConfig::Saferpay {
            api_key: k(),
            key1: k(),
            api_secret: k(),
            key2: k(),
            base_url: None,
        },
        ConnectorEnum::Travelhub => ConnectorSpecificConfig::Travelhub {
            username: k(),
            password: k(),
            merchant_id: k(),
            base_url: None,
        },
        ConnectorEnum::Eron => ConnectorSpecificConfig::Eron {
            api_key: k(),
            key1: k(),
            api_secret: k(),
            base_url: None,
        },
        ConnectorEnum::Payhere => ConnectorSpecificConfig::Payhere {
            app_id: k(),
            merchant_id: k(),
            app_secret: k(),
            merchant_secret: k(),
            base_url: None,
        },
        ConnectorEnum::Revpay => ConnectorSpecificConfig::Revpay {
            merchant_id: k(),
            merchant_key: k(),
            key_index: k(),
            base_url: None,
        },
        ConnectorEnum::PeachpaymentsV2 => ConnectorSpecificConfig::PeachpaymentsV2 {
            threeds_profile_id: k(),
            no_threeds_profile_id: Some(k()),
            publishable_key: k(),
            merchant_id: k(),
            payment_response_hash_key: k(),
            api_key: k(),
            base_url: None,
        },
        ConnectorEnum::Betterpayment => ConnectorSpecificConfig::Betterpayment {
            api_key: k(),
            api_password: k(),
            webhook_key: Some(k()),
            base_url: None,
        },
        ConnectorEnum::Reddot => ConnectorSpecificConfig::Reddot {
            mid: k(),
            secret: k(),
            acquirer: Some("OTHERS".to_string()),
            base_url: None,
        },
        // `project_id` must be numeric: the connector parses it into the integer
        // `general.project_id`, so the generic `k()` dummy would fail every probed flow.
        ConnectorEnum::Ecommpay => ConnectorSpecificConfig::Ecommpay {
            project_id: Secret::new("12345".to_string()),
            secret_key: k(),
            base_url: None,
        },
        ConnectorEnum::Asiapay => ConnectorSpecificConfig::Asiapay {
            merchant_id: k(),
            login_id: k(),
            password: k(),
            secure_hash_secret: k(),
            secure_hash_algorithm: Some(AsiapaySecureHashAlgorithm::Sha1),
            base_url: None,
        },
        ConnectorEnum::Fire => ConnectorSpecificConfig::Fire {
            client_id: k(),
            client_key: k(),
            refresh_token: k(),
            ican_to: k(),
            base_url: None,
        },
        ConnectorEnum::Kgp => ConnectorSpecificConfig::Kgp {
            api_key: k(),
            public_key: Some(k()),
            base_url: None,
            secondary_base_url: None,
        },
        ConnectorEnum::Ipay => ConnectorSpecificConfig::Ipay {
            username: u(),
            password: p(),
            base_url: None,
        },
        ConnectorEnum::Rapidconnect => ConnectorSpecificConfig::Rapidconnect {
            group_id: id(),
            terminal_id: id(),
            tpp_id: id(),
            payment_channel: RapidconnectPaymentChannel::Ecommerce {
                merchant_id: id(),
                datawire_id: id(),
                merchant_website_url: "www.example.com".to_string(),
            },
            customer_service_phone_number: None,
            merchant_category_code: None,
            merchant_name: None,
            merchant_street_address: None,
            merchant_city: None,
            merchant_state: None,
            merchant_postal_code: None,
            base_url: None,
        },
        ConnectorEnum::Pingpong => ConnectorSpecificConfig::Pingpong {
            acc_id: id(),
            client_id: k(),
            secret_salt: s(),
            base_url: None,
        },

    }
}
