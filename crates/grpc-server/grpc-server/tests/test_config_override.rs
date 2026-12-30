#![allow(clippy::expect_used)]
#![allow(clippy::unwrap_used)]
#![allow(clippy::unwrap_in_result)]
#![allow(clippy::as_conversions)]
#![allow(clippy::unnecessary_cast)]
#![allow(clippy::print_stdout)]
#![allow(clippy::panic_in_result_fn)]

#[cfg(test)]
mod unit {
    use common_utils::{config_patch::Patch, consts};
    use config_patch_derive::Patch as PatchDerive;
    use grpc_server::utils::merge_config_with_override;
    use serde::{Deserialize, Serialize};
    use serde_json::json;
    use std::fmt::Debug;
    use std::sync::Arc;
    use ucs_env::configs;
    use ucs_env::configs::Config;

    fn base_config() -> Config {
        Config::new().expect("default config should load")
    }

    fn apply_override(override_json: serde_json::Value) -> Arc<Config> {
        merge_config_with_override(override_json.to_string(), base_config())
            .expect("override should succeed")
    }

    fn apply_override_with_base(
        override_json: serde_json::Value,
        base_config: Config,
    ) -> Arc<Config> {
        merge_config_with_override(override_json.to_string(), base_config)
            .expect("override should succeed")
    }

    #[test]
    fn test_common_environment_override() {
        let override_json = json!({
            "common": {
                "environment": "sandbox"
            },
        });
        let new_config = apply_override(override_json);
        assert_eq!(new_config.common.environment, consts::Env::Sandbox);
    }

    #[test]
    fn test_server_override() {
        let override_json = json!({
            "server": {
                "host": "127.0.0.2",
                "port": 5555,
                "type": "http"
            },
        });
        let new_config = apply_override(override_json);
        assert_eq!(new_config.server.host.as_str(), "127.0.0.2");
        assert_eq!(new_config.server.port, 5555);
        assert_eq!(new_config.server.type_, configs::ServiceType::Http);
    }

    #[test]
    fn test_metrics_override() {
        let override_json = json!({
            "metrics": {
                "host": "127.0.0.3",
                "port": 9091
            },
        });
        let new_config = apply_override(override_json);
        assert_eq!(new_config.metrics.host.as_str(), "127.0.0.3");
        assert_eq!(new_config.metrics.port, 9091);
    }

    #[test]
    // Verifies console overrides are accepted without changing Kafka settings.
    fn test_log_console_override() {
        let base = base_config();
        let kafka = base.log.kafka.clone();
        let config = apply_override_with_base(
            json!({"log": {"console": {"enabled": true, "level": "DEBUG"}}}),
            base,
        );
        assert!(config.log.console.enabled);
        assert_eq!(config.log.console.level.into_level(), tracing::Level::DEBUG);
        assert_eq!(config.log.kafka, kafka);
    }

    #[test]
    fn test_empty_override_is_noop() {
        let mut base_config = base_config();
        base_config.server.port = 61234;

        let result = merge_config_with_override(String::new(), base_config.clone());
        assert!(
            result.is_ok(),
            "empty override should be treated as no override"
        );
        let new_config = result.expect("should get config");

        assert_eq!(new_config.server.port, 61234);
    }

    #[test]
    // Verifies a partial Kafka logging override retains the configured brokers and topic.
    fn test_log_kafka_partial_override() {
        let mut base = base_config();
        base.log.kafka = Some(ucs_env::logger::config::LogKafka {
            brokers: vec!["localhost:9092".to_string()],
            topic: "test-logs".to_string(),
            ..Default::default()
        });
        let config = apply_override_with_base(json!({"log": {"kafka": {"level": "ERROR"}}}), base);
        let kafka = config.log.kafka.as_ref().expect("Kafka config is retained");
        assert_eq!(kafka.level.into_level(), tracing::Level::ERROR);
        assert_eq!(kafka.brokers, vec!["localhost:9092"]);
        assert_eq!(kafka.topic, "test-logs");
    }

    #[test]
    fn test_events_override_rejected() {
        let result = merge_config_with_override(
            json!({"events": {"enabled": true, "connector_events": {"topic": "another-topic"}}})
                .to_string(),
            base_config(),
        );
        assert!(
            result.is_err(),
            "operator-controlled settings must be rejected"
        );
    }

    #[test]
    fn test_events_transformations_override_rejected() {
        let result = merge_config_with_override(
            json!({"events": {"transformations": {"new_key": "new_value"}}}).to_string(),
            base_config(),
        );
        assert!(
            result.is_err(),
            "operator-controlled settings must be rejected"
        );
    }

    #[test]
    fn test_lineage_override() {
        let override_json = json!({
            "lineage": {
                "enabled": true,
                "header_name": "x-lineage-test",
                "field_prefix": "test_"
            },
        });
        let new_config = apply_override(override_json);
        assert!(new_config.lineage.enabled);
        assert_eq!(new_config.lineage.header_name.as_str(), "x-lineage-test");
        assert_eq!(new_config.lineage.field_prefix.as_str(), "test_");
    }

    #[test]
    fn test_unmasked_headers_override_rejected() {
        let result = merge_config_with_override(
            json!({"unmasked_headers": {"keys": ["authorization", "x-connector-config"]}})
                .to_string(),
            base_config(),
        );
        assert!(
            result.is_err(),
            "operator-controlled settings must be rejected"
        );
    }

    #[test]
    fn test_deployment_config_overrides_rejected() {
        for field in [
            "proxy",
            "health",
            "connectors",
            "test",
            "webhook_source_verification_call",
        ] {
            let override_json = json!({ (field): {} });
            let result = merge_config_with_override(override_json.to_string(), base_config());
            assert!(result.is_err(), "{field} must be configured at deployment");
        }
    }

    #[test]
    fn test_allowed_override_preserves_deployment_config() {
        let mut base = base_config();
        base.test.enabled = true;
        base.test.mock_server_url = Some("http://mock.example".to_string());
        let config =
            apply_override_with_base(json!({"api_tags": {"tags": {"psync": "PSYNC_TAG"}}}), base);
        let test_context = config
            .test
            .create_test_context("test-request")
            .expect("configured test context should be valid")
            .expect("test context should remain enabled");
        assert_eq!(test_context.mock_server_url, "http://mock.example");
    }

    #[test]
    fn test_api_tags_override() {
        let override_json = json!({
            "api_tags": {
                "tags": { "psync": "PSYNC_TAG" }
            },
        });
        let new_config = apply_override(override_json);
        assert_eq!(
            new_config.api_tags.tags.get("psync").map(String::as_str),
            Some("PSYNC_TAG")
        );
    }

    #[test]
    // Verifies an explicit null clears an existing optional Kafka logging config.
    fn test_log_kafka_null_override_clears() {
        let mut base = base_config();
        base.log.kafka = Some(ucs_env::logger::config::LogKafka::default());
        let config = apply_override_with_base(json!({"log": {"kafka": null}}), base);
        assert!(config.log.kafka.is_none());
    }

    #[test]
    fn test_null_on_non_optional_is_noop() {
        let mut base_config = base_config();
        base_config.server.host = "127.0.0.9".to_string();

        let override_json = json!({
            "server": {
                "host": null
            },
        });
        let new_config = apply_override_with_base(override_json, base_config);
        assert_eq!(new_config.server.host.as_str(), "127.0.0.9");
    }

    #[test]
    fn test_unknown_keys_error() {
        let base_config = base_config();
        let override_json = json!({
            "unknown_section": {
                "value": "nope"
            },
        });
        let result = merge_config_with_override(override_json.to_string(), base_config);
        assert!(result.is_err(), "unknown keys should error");
    }

    #[derive(Debug, Default, PatchDerive, PartialEq)]
    struct GenericInner {
        flag: bool,
    }

    #[derive(Debug, Default, PatchDerive, PartialEq)]
    struct GenericWrapper<T> {
        inner: T,
    }

    #[derive(Debug, Default, PatchDerive, PartialEq)]
    struct OptionalGenericWrapper<T> {
        inner: Option<T>,
    }

    #[test]
    fn test_generic_nested_patch_applies() {
        let mut base = GenericWrapper {
            inner: GenericInner { flag: false },
        };

        let patch = GenericWrapperPatch::<GenericInnerPatch> {
            inner: Some(GenericInnerPatch { flag: Some(true) }),
        };

        base.apply(patch);
        assert!(base.inner.flag);
    }

    #[test]
    fn test_generic_optional_nested_patch_applies() {
        let mut base = OptionalGenericWrapper::<GenericInner> { inner: None };

        let patch = OptionalGenericWrapperPatch::<GenericInnerPatch> {
            inner: Some(Some(GenericInnerPatch { flag: Some(true) })),
        };

        base.apply(patch);
        assert_eq!(base.inner.as_ref().map(|value| value.flag), Some(true));
    }

    #[derive(Debug, Default, PartialEq, PatchDerive)]
    struct JsonInner {
        value: u32,
    }

    #[derive(Debug, Default, PartialEq, PatchDerive)]
    struct JsonAssoc {
        value: u32,
    }

    trait AssocTrait {
        type Assoc;
        type AssocPatch: Debug + Serialize + for<'de> Deserialize<'de>;
    }

    #[derive(Debug, Default, PartialEq)]
    struct Concrete;

    impl AssocTrait for Concrete {
        type Assoc = JsonAssoc;
        type AssocPatch = JsonAssocPatch;
    }

    #[derive(Debug, Default, PartialEq, PatchDerive)]
    struct JsonWrapper<T> {
        inner: T,
    }

    #[derive(Debug, Default, PartialEq, PatchDerive)]
    struct JsonWrapperOpt<T> {
        inner: Option<T>,
    }

    #[derive(PatchDerive)]
    struct JsonHolder<T: AssocTrait> {
        #[patch(patch_type = <T as AssocTrait>::AssocPatch)]
        assoc: <T as AssocTrait>::Assoc,
    }

    #[derive(PatchDerive)]
    struct JsonHolderOpt<T: AssocTrait> {
        #[patch(patch_type = <T as AssocTrait>::AssocPatch)]
        assoc: Option<<T as AssocTrait>::Assoc>,
    }

    #[test]
    fn test_generic_nested_patch_from_json() {
        let mut value = JsonWrapper {
            inner: JsonInner { value: 1 },
        };
        let patch: JsonWrapperPatch<JsonInnerPatch> =
            serde_json::from_str(r#"{"inner":{"value":2}}"#).expect("patch should deserialize");

        value.apply(patch);

        assert_eq!(value.inner.value, 2);
    }

    #[test]
    fn test_generic_optional_nested_patch_from_json() {
        let mut value = JsonWrapperOpt::<JsonInner> { inner: None };
        let patch: JsonWrapperOptPatch<JsonInnerPatch> =
            serde_json::from_str(r#"{"inner":{"value":3}}"#).expect("patch should deserialize");

        value.apply(patch);

        assert_eq!(value.inner.as_ref().map(|inner| inner.value), Some(3));
    }

    #[test]
    fn test_generic_optional_nested_clear_from_json() {
        let mut value = JsonWrapperOpt::<JsonInner> {
            inner: Some(JsonInner { value: 9 }),
        };
        let patch: JsonWrapperOptPatch<JsonInnerPatch> =
            serde_json::from_str(r#"{"inner":null}"#).expect("patch should deserialize");

        value.apply(patch);

        assert_eq!(value.inner, None);
    }

    #[test]
    fn test_qself_patch_type_apply() {
        let mut value = JsonHolder::<Concrete> {
            assoc: JsonAssoc { value: 1 },
        };
        let patch = JsonHolderPatch::<Concrete> {
            assoc: Some(JsonAssocPatch { value: Some(2) }),
        };

        value.apply(patch);

        assert_eq!(value.assoc.value, 2);
    }

    #[test]
    fn test_qself_patch_type_optional_insert() {
        let mut value = JsonHolderOpt::<Concrete> { assoc: None };
        let patch = JsonHolderOptPatch::<Concrete> {
            assoc: Some(Some(JsonAssocPatch { value: Some(5) })),
        };

        value.apply(patch);

        assert_eq!(value.assoc, Some(JsonAssoc { value: 5 }));
    }

    #[test]
    fn test_qself_patch_type_optional_clear() {
        let mut value = JsonHolderOpt::<Concrete> {
            assoc: Some(JsonAssoc { value: 9 }),
        };
        let patch = JsonHolderOptPatch::<Concrete> { assoc: Some(None) };

        value.apply(patch);

        assert_eq!(value.assoc, None);
    }
}
