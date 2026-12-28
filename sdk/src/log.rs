//! VRChat's log.

use crate::is_readable;

/// The most prefixes in `log_prefixes`.
pub const LOG_PREFIXES_MAX: usize = 8;

/// The longest log prefix, in bytes.
pub const LOG_PREFIX_MAX: usize = 128;

/// The longest log line an extension receives, in bytes. Longer ones are cut.
pub const LOG_LINE_MAX: usize = 64 * 1024;

/// The start of `text`, at most `max` bytes, cut at a character boundary.
pub fn cut_to(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Whether `prefix` is valid: text of at most [`LOG_PREFIX_MAX`] bytes, without
/// control characters.
pub(crate) fn is_log_prefix(prefix: &str) -> bool {
    !prefix.is_empty() && prefix.len() <= LOG_PREFIX_MAX && prefix.chars().all(is_readable)
}
