//! Token estimation. Counts are model-neutral estimates; the method is
//! disclosed in every packet as `barnhouse_domain::context::TOKEN_ESTIMATION_METHOD`.

/// Fixed per-item overhead for headers and formatting.
pub const ITEM_OVERHEAD_TOKENS: u32 = 8;

/// [`estimate_text`] plus a fixed per-item allowance.
pub fn estimate_tokens(text: &str) -> u32 {
    estimate_text(text).saturating_add(ITEM_OVERHEAD_TOKENS)
}

/// `ceil(utf8_chars / 3.5)`, for text exactly as it will be read (rendered
/// items and packets). Calibrated on rendered packets of the public
/// TypeScript tasks: `o200k_base` gave 1.117 tokens per `chars / 4` (code
/// alone is close to 4 characters per token; paths, separators and
/// Markdown are denser). Claude's tokenizer is not public and counts more.
pub fn estimate_text(text: &str) -> u32 {
    let chars = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
    chars.saturating_mul(2).div_ceil(7)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates() {
        assert_eq!(estimate_tokens(""), 8);
        assert_eq!(estimate_text("abcdefg"), 2);
        assert_eq!(estimate_text("abcdefgh"), 3);
        assert_eq!(estimate_text(&"x".repeat(3_500)), 1_000);
        assert_eq!(estimate_text("ééé"), 1, "counts characters, not bytes");
    }
}
