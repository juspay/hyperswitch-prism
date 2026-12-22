// Kount unit tests. Production modules (`kount.rs`, `transformers.rs`) stay
// free of `#[cfg(test)]` blocks — connector-specific coverage lives here only.

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[allow(clippy::expect_used)]
#[allow(clippy::indexing_slicing)]
#[allow(clippy::panic)]
#[allow(clippy::unreachable)]
mod tests {
    use hyperswitch_masking::Secret;

    use super::super::transformers::{kount_custom_field_warning_count, kount_custom_fields};

    fn metadata(json: &str) -> Secret<String> {
        Secret::new(json.to_owned())
    }

    /// `metadata.customFields` parsing: absent is silent `None`, a valid
    /// object of native scalars is kept verbatim, and a bad entry is dropped
    /// on its own — every other entry is still sent. A block that is not a
    /// JSON object sends nothing.
    #[test]
    fn metadata_custom_fields_absent_or_valid() {
        // Missing key, missing metadata, and explicit JSON null are not errors.
        assert_eq!(
            kount_custom_fields(Some(&metadata(r#"{"merchantOrderId": "o1"}"#))),
            None
        );
        assert_eq!(kount_custom_fields(None), None);
        assert_eq!(
            kount_custom_fields(Some(&metadata(r#"{"customFields": null}"#))),
            None
        );
        assert_eq!(
            kount_custom_fields(Some(&metadata(r#"{"customFields": {}}"#))),
            None
        );

        // Valid: object of native scalars, passed through verbatim.
        let parsed = kount_custom_fields(Some(&metadata(
            r#"{"customFields": {"mdf1": "gold", "AdultCount": 2, "isGift": true}, "userIp": "1.2.3.4"}"#,
        )))
        .expect("valid customFields must parse");
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed.get("mdf1").unwrap(), &serde_json::json!("gold"));
        assert_eq!(parsed.get("AdultCount").unwrap(), &serde_json::json!(2));
        assert_eq!(parsed.get("isGift").unwrap(), &serde_json::json!(true));
    }

    #[test]
    fn metadata_custom_fields_non_object_block_sends_nothing() {
        assert_eq!(
            kount_custom_fields(Some(&metadata(r#"{"customFields": "oops"}"#))),
            None
        );
        assert_eq!(
            kount_custom_fields(Some(&metadata(r#"{"customFields": ["a"]}"#))),
            None
        );
        assert_eq!(
            kount_custom_fields(Some(&metadata(r#"{"customFields": 7}"#))),
            None
        );
        // Unparseable metadata sends nothing either.
        assert_eq!(kount_custom_fields(Some(&metadata("not json"))), None);
    }

    #[test]
    fn metadata_custom_fields_null_entry_is_skipped() {
        let parsed = kount_custom_fields(Some(&metadata(
            r#"{"customFields": {"absent": null, "ok": 1}}"#,
        )))
        .expect("the non-null entry must still be sent");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed.get("ok").unwrap(), &serde_json::json!(1));
        assert!(!parsed.contains_key("absent"));

        // Only null entries: nothing left to send.
        assert_eq!(
            kount_custom_fields(Some(&metadata(r#"{"customFields": {"absent": null}}"#))),
            None
        );
    }

    #[test]
    fn metadata_custom_fields_bad_entry_dropped_others_sent() {
        let expect_only_ok = |json: &str| {
            let parsed = kount_custom_fields(Some(&metadata(json)))
                .expect("the valid entries must still be sent");
            assert_eq!(parsed.len(), 2, "input: {json}");
            assert_eq!(parsed.get("ok").unwrap(), &serde_json::json!(1));
            assert_eq!(parsed.get("alsoOk").unwrap(), &serde_json::json!("v"));
        };

        // Nested object value.
        expect_only_ok(r#"{"customFields": {"bad": {"nested": 1}, "ok": 1, "alsoOk": "v"}}"#);
        // Array value.
        expect_only_ok(r#"{"customFields": {"bad": [1, 2], "ok": 1, "alsoOk": "v"}}"#);
        // Key over 32 chars (33 here), with a number value.
        expect_only_ok(
            r#"{"customFields": {"this-key-is-far-too-long-for-kount": 1, "ok": 1, "alsoOk": "v"}}"#,
        );
        // Key over 32 chars with a string value.
        expect_only_ok(
            r#"{"customFields": {"this-key-is-far-too-long-for-kount": "s", "ok": 1, "alsoOk": "v"}}"#,
        );
        // String value over 256 chars.
        let long_value = "x".repeat(257);
        expect_only_ok(&format!(
            r#"{{"customFields": {{"bad": "{long_value}", "ok": 1, "alsoOk": "v"}}}}"#
        ));

        // Boundaries are kept: a 32-char key and a 256-char value.
        let key_32 = "k".repeat(32);
        let value_256 = "x".repeat(256);
        let parsed = kount_custom_fields(Some(&metadata(&format!(
            r#"{{"customFields": {{"{key_32}": "{value_256}"}}}}"#
        ))))
        .expect("limit-sized entries are valid");
        assert_eq!(parsed.get(&key_32).unwrap(), &serde_json::json!(value_256));

        // Every entry bad: nothing left to send.
        assert_eq!(
            kount_custom_fields(Some(&metadata(
                r#"{"customFields": {"bad": [1], "worse": {}}}"#
            ))),
            None
        );
    }

    #[test]
    fn custom_field_warnings_are_counted() {
        let warnings = vec![
            serde_json::json!("invalid custom field: cdf jp_test_count is stored as a number but was not sent as a number"),
            serde_json::json!("some other warning"),
            serde_json::json!({"code": "not-a-string"}),
        ];
        assert_eq!(kount_custom_field_warning_count(&warnings), 1);
        assert_eq!(kount_custom_field_warning_count(&[]), 0);
    }
}
