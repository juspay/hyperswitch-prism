use super::*;

/// Strip the leading `"3DS"` from a protocol string. `"3DS2.3.1"` → `"2.3.1"`.
/// Returns `None` if input is `None` or doesn't start with `"3DS"`.
fn protocol_to_msg_version(protocol: Option<&str>) -> Option<String> {
    protocol.and_then(|p| p.strip_prefix("3DS").map(|s| s.to_string()))
}

// ===== 3DS Response shared helpers =====

/// Build a `RedirectForm` from whichever 3DS-response field is populated.
/// Precedence: structured `acs_redirect_form` first (the most parser-friendly
/// shape and the one returned on challenge flows), then either of the HTML
/// fragments (`redirect_html_template` for the full ACS auto-POST page,
/// `tds_method_content` for the DDC iframe). Returns `None` when none of
/// these are present (frictionless / no DDC).
pub(super) fn build_threeds_redirection(response: &GetnetThreeDsResponse) -> Option<RedirectForm> {
    if let Some(form) = response.acs_redirect_form.as_ref() {
        let method = match form.method.as_deref() {
            Some(m) if m.eq_ignore_ascii_case("GET") => Method::Get,
            _ => Method::Post,
        };
        let mut form_fields = std::collections::HashMap::new();
        if let Some(creq) = form.creq.as_ref() {
            form_fields.insert("creq".to_string(), creq.peek().clone());
        }
        if let Some(sd) = form.three_ds_session_data.as_ref() {
            form_fields.insert("threeDSSessionData".to_string(), sd.peek().clone());
        }
        return Some(RedirectForm::Form {
            endpoint: form.action_url.clone(),
            method,
            form_fields,
        });
    }
    if let Some(html) = response
        .redirect_html_template
        .as_ref()
        .filter(|s| !s.is_empty())
    {
        return Some(RedirectForm::Html {
            html_data: html.clone(),
        });
    }
    if let Some(html) = response
        .tds_method_content
        .as_ref()
        .filter(|s| !s.is_empty())
    {
        return Some(RedirectForm::Html {
            html_data: html.clone(),
        });
    }
    None
}

/// Build the `AuthenticationData` payload that travels between flows.
/// Always populated with whichever fields the response carried.
pub(super) fn build_threeds_authentication_data(
    response: &GetnetThreeDsResponse,
) -> AuthenticationData {
    let message_version = protocol_to_msg_version(response.protocol.as_deref())
        .and_then(|v| common_utils::types::SemanticVersion::from_str(&v).ok());
    AuthenticationData {
        trans_status: None,
        eci: response.eci.clone(),
        cavv: response.cavv.clone(),
        ucaf_collection_indicator: None,
        // Map Globalgetnet `transaction_id` -> AuthenticationData.threeds_server_transaction_id.
        threeds_server_transaction_id: response.transaction_id.clone(),
        message_version,
        ds_trans_id: response.ds_trans_id.clone(),
        acs_transaction_id: None,
        // Map Globalgetnet `xid` -> AuthenticationData.transaction_id.
        transaction_id: response.xid.clone(),
        network_params: None,
        exemption_indicator: None,
        created_at: None,
        challenge_code: None,
        challenge_cancel: None,
        challenge_code_reason: None,
        message_extension: None,
        authentication_type: None,
        acs_signed_content: None,
        acs_reference_number: None,
        directory_server_id: None,
        scheme_id: None,
        authentication_stage: None,
    }
}

/// Map the three-state Globalgetnet status to a UCS `AttemptStatus`.
pub(super) fn threeds_status_to_attempt(status: Option<&GetnetThreeDsStatus>) -> AttemptStatus {
    match status {
        Some(GetnetThreeDsStatus::Authenticated) => AttemptStatus::AuthenticationSuccessful,
        Some(GetnetThreeDsStatus::Denied) => AttemptStatus::AuthenticationFailed,
        Some(GetnetThreeDsStatus::PendingChallenge)
        | Some(GetnetThreeDsStatus::PendingEnrolmentContinue)
        | Some(GetnetThreeDsStatus::Pending) => AttemptStatus::AuthenticationPending,
        Some(GetnetThreeDsStatus::Unknown) | None => AttemptStatus::AuthenticationPending,
    }
}
