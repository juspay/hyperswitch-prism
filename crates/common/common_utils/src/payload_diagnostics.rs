//! Small, value-free summaries for payload decoding failures.

use serde_json::Value;

const MAX_INSPECT_BYTES: usize = 16 * 1024;
const MAX_FIELDS: usize = 24;
const MAX_DEPTH: usize = 4;

// Only emit fixed schema vocabulary. Map keys and XML names can be supplied by callers.
const FIELD_NAMES: &[&str] = &[
    "Envelope",
    "Body",
    "Fault",
    "code",
    "data",
    "detail",
    "details",
    "error",
    "errors",
    "event",
    "eventType",
    "event_type",
    "faultcode",
    "faultstring",
    "field",
    "gatewayResponse",
    "id",
    "message",
    "reason",
    "response",
    "status",
    "timestamp",
    "transactionId",
    "type",
];

#[derive(Debug, Default)]
struct Fields {
    known: Vec<String>,
    unknown: usize,
    inspected: usize,
}

impl Fields {
    fn record(&mut self, name: &[u8], prefix: &str) -> Option<String> {
        if self.inspected == MAX_FIELDS {
            return None;
        }
        self.inspected += 1;
        let Some(key) = FIELD_NAMES.iter().find(|key| key.as_bytes() == name) else {
            self.unknown += 1;
            return None;
        };
        let path = format!("{prefix}{key}");
        if !self.known.contains(&path) {
            self.known.push(path.clone());
        }
        Some(path)
    }

    fn json(&mut self, value: &Value, prefix: &str, depth: usize) {
        if depth == MAX_DEPTH || self.inspected == MAX_FIELDS {
            return;
        }
        match value {
            Value::Object(object) => {
                for (key, child) in object.iter().take(MAX_FIELDS) {
                    let key_path = self.record(key.as_bytes(), prefix);
                    let nested = key_path
                        .map(|path| format!("{path}."))
                        .unwrap_or_else(|| format!("{prefix}<unknown>."));
                    self.json(child, &nested, depth + 1);
                    if self.inspected == MAX_FIELDS {
                        break;
                    }
                }
            }
            Value::Array(array) => {
                for element in array.iter().take(MAX_FIELDS) {
                    self.json(element, prefix, depth + 1);
                    if self.inspected == MAX_FIELDS {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
}

fn body_format(body: &[u8], content_type: Option<&str>) -> &'static str {
    let media = content_type
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let first = body.iter().find(|byte| !byte.is_ascii_whitespace());
    match first {
        None => "empty",
        Some(b'{' | b'[') => "json",
        Some(b'<') if media == "text/html" => "html",
        Some(b'<') => {
            let prefix = body
                .iter()
                .copied()
                .skip_while(u8::is_ascii_whitespace)
                .take(16)
                .map(|byte| byte.to_ascii_lowercase())
                .collect::<Vec<_>>();
            if prefix.starts_with(b"<html") || prefix.starts_with(b"<!doctype html") {
                "html"
            } else {
                "xml"
            }
        }
        Some(_) if media == "application/json" || media.ends_with("+json") => "json",
        Some(_) if media == "application/x-www-form-urlencoded" => "form",
        Some(_) if std::str::from_utf8(body).is_ok() => "text",
        Some(_) => "binary",
    }
}

fn fields_for(body: &[u8], format: &str) -> Option<Fields> {
    if body.len() > MAX_INSPECT_BYTES {
        return None;
    }
    let mut fields = Fields::default();
    match format {
        "json" => fields.json(&serde_json::from_slice(body).ok()?, "", 0),
        "xml" => {
            use quick_xml::events::Event;
            let mut reader = quick_xml::Reader::from_reader(body);
            while fields.inspected < MAX_FIELDS {
                match reader.read_event().ok()? {
                    Event::Start(tag) | Event::Empty(tag) => {
                        fields.record(tag.local_name().as_ref(), "");
                        for attribute in tag.attributes().take(MAX_FIELDS - fields.inspected) {
                            fields.record(attribute.ok()?.key.local_name().as_ref(), "@");
                        }
                    }
                    Event::Eof => return Some(fields),
                    _ => {}
                }
            }
        }
        "form" => {
            for (key, _) in url::form_urlencoded::parse(body).take(MAX_FIELDS) {
                fields.record(key.as_bytes(), "");
            }
        }
        _ => return None,
    }
    Some(fields)
}

/// Emit a diagnostic on the existing request span. The caller can skip structure inspection
/// when response masking already records it for the same payload.
pub fn log_parse_failure(
    stage: &'static str,
    http_status: Option<u16>,
    body: &[u8],
    content_type: Option<&str>,
    inspect_structure: bool,
) {
    if !tracing::enabled!(tracing::Level::WARN) {
        return;
    }

    let body_bytes = body.len();
    let body = crate::bytes_utils::strip_utf8_bom(body);
    let prefix = body.get(..MAX_INSPECT_BYTES).unwrap_or(body);
    let format = body_format(prefix, content_type);
    let fields = inspect_structure
        .then(|| fields_for(body, format))
        .flatten();
    tracing::warn!(
        parse_stage = stage,
        upstream_http_status = http_status,
        payload_format = format,
        payload_bytes = body_bytes,
        structure_inspected = fields.is_some(),
        known_fields = ?fields.as_ref().map(|summary| &summary.known),
        unknown_field_count = fields.as_ref().map(|summary| summary.unknown),
        "Payload parsing failed"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_reports_only_known_names() {
        let fields = fields_for(
            br#"{"error":{"message":"example","dynamic-key":false}}"#,
            "json",
        )
        .expect("valid JSON");
        assert_eq!(fields.known, ["error", "error.message"]);
        assert_eq!(fields.unknown, 1);
    }

    #[test]
    fn xml_and_form_report_names_without_values() {
        let xml = fields_for(
            br#"<error id="example"><code>example</code></error>"#,
            "xml",
        )
        .expect("valid XML");
        let form = fields_for(b"error=example&message=example", "form").expect("valid form");
        assert_eq!(xml.known, ["error", "@id", "code"]);
        assert_eq!(form.known, ["error", "message"]);
    }

    #[test]
    fn malformed_and_large_payloads_have_no_field_summary() {
        assert!(fields_for(b"{", "json").is_none());
        assert!(fields_for(&vec![b' '; MAX_INSPECT_BYTES + 1], "json").is_none());
    }
}
