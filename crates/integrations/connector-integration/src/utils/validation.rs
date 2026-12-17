use std::ops::RangeInclusive;

/// Check digit-only identifiers without parsing away significant leading zeros.
pub fn is_ascii_digits_in_range(value: &str, length: RangeInclusive<usize>) -> bool {
    !value.is_empty()
        && length.contains(&value.len())
        && value.bytes().all(|byte| byte.is_ascii_digit())
}

/// Count Unicode characters, rather than UTF-8 bytes. Whitespace-only values
/// are invalid; otherwise preserve the caller's original value.
pub fn is_non_blank_with_max_length(value: &str, max_length: usize) -> bool {
    !value.trim().is_empty() && value.chars().count() <= max_length
}

/// Parse a nonzero provider identifier, rejecting negatives and overflow.
pub fn parse_positive_u64(value: &str) -> Option<u64> {
    value.parse::<u64>().ok().filter(|value| *value > 0)
}
