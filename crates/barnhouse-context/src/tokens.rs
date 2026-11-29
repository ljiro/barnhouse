//! Token estimation. Counts are model-neutral estimates; the method is
//! disclosed in every packet as `barnhouse_domain::context::TOKEN_ESTIMATION_METHOD`.

/// Fixed per-item overhead for headers and formatting.
pub const ITEM_OVERHEAD_TOKENS: u32 = 8;

/// `ceil(utf8_chars / 4) + 8`.
pub fn estimate_tokens(text: &str) -> u32 {
    let chars = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
    chars.div_ceil(4).saturating_add(ITEM_OVERHEAD_TOKENS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates() {
        assert_eq!(estimate_tokens(""), 8);
        assert_eq!(estimate_tokens("abcd"), 9);
        assert_eq!(estimate_tokens("abcde"), 10);
        assert_eq!(estimate_tokens("ééé"), 9, "counts characters, not bytes");
    }
}
