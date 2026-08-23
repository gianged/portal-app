//! Duration literals used by `#[cache(ttl = "...")]`.

use syn::{Error, LitStr, Result};

/// Accepted suffixes and the seconds each one is worth.
const UNITS: [(char, u64); 3] = [('s', 1), ('m', 60), ('h', 3600)];

/// Parses `"30s"`, `"5m"`, or `"2h"` into whole seconds. Rejects a missing or
/// unknown suffix, a non-numeric count, overflow, and zero.
pub fn parse(lit: &LitStr) -> Result<u64> {
    let raw = lit.value();
    let mut chars = raw.chars();
    let suffix = chars.next_back();
    let count = chars.as_str();

    suffix
        .and_then(|unit| UNITS.iter().find(|(accepted, _)| *accepted == unit))
        .zip(count.parse::<u64>().ok())
        .and_then(|((_, per_unit), count)| count.checked_mul(*per_unit))
        .filter(|seconds| *seconds > 0)
        .ok_or_else(|| {
            Error::new_spanned(
                lit,
                format!(r#"expected a non-zero duration like "30s", "5m", or "2h", got `{raw}`"#),
            )
        })
}
