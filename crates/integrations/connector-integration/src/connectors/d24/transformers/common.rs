/// `invoice_id` is constrained to `^[A-Za-z0-9-_]*$` (max 128).
pub(super) fn sanitize_invoice_id(reference: &str) -> String {
    reference
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(128)
        .collect()
}
