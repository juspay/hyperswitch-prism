use domain_types::errors::{IntegrationError, IntegrationErrorContext};
use error_stack::Report;

fn invalid_url(field_name: &'static str, message: &str) -> Report<IntegrationError> {
    IntegrationError::InvalidDataFormat {
        field_name,
        context: IntegrationErrorContext {
            suggested_action: Some(message.into()),
            ..Default::default()
        },
    }
    .into()
}

/// Parse an absolute HTTP(S) URL without embedded credentials or a fragment.
/// Do not attach the supplied URL to errors: callbacks can contain secrets.
pub fn validate_http_url(
    value: &str,
    field_name: &'static str,
) -> Result<url::Url, Report<IntegrationError>> {
    let message = "Supply an absolute HTTP(S) URL without embedded credentials or a fragment";
    let parsed = url::Url::parse(value).map_err(|_| invalid_url(field_name, message))?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.fragment().is_some()
    {
        return Err(invalid_url(field_name, message));
    }
    Ok(parsed)
}

/// Validate connectors configured with an API root, rather than a versioned path.
pub fn validate_api_root_url(
    value: &str,
    field_name: &'static str,
) -> Result<(), Report<IntegrationError>> {
    let parsed = validate_http_url(value, field_name)?;
    if !matches!(parsed.path(), "" | "/") || parsed.query().is_some() {
        return Err(invalid_url(
            field_name,
            "Supply an HTTP(S) API root without a path or query",
        ));
    }
    Ok(())
}
