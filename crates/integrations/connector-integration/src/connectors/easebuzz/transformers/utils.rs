use super::*;

/// Extract the inner string from a `StringMajorUnit` for use in hash computation.
pub(super) fn string_major_unit_to_string(amount: &StringMajorUnit) -> String {
    amount.get_amount_as_string()
}
