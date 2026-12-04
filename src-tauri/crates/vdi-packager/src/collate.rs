//! Emulation of JavaScript `String.prototype.localeCompare` (ICU root / en-US
//! collation, default options) for the characters that appear in repository
//! paths. The legacy packager sorts entries with `a.path.localeCompare(b.path)`,
//! so plain byte ordering would produce a different manifest / file order.
//!
//! ICU compares strings level by level: first the primary weights of the whole
//! string (case-insensitive, punctuation is NOT ignorable), then the tertiary
//! weights (lowercase before uppercase). The printable-ASCII primary order
//! below was generated from Node.js (`Intl.Collator('en-US')`).

use std::cmp::Ordering;

/// Printable ASCII characters ordered by ICU primary weight (letters lowercase only).
const PRIMARY_ORDER: &[u8] =
    b" _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789abcdefghijklmnopqrstuvwxyz";

fn primary(c: char) -> Option<u32> {
    if c.is_ascii() {
        let lc = c.to_ascii_lowercase() as u8;
        // Control characters are completely ignorable in ICU.
        return PRIMARY_ORDER
            .iter()
            .position(|&b| b == lc)
            .map(|i| i as u32 + 1);
    }
    // Non-ASCII: approximate by code point, after all ASCII characters.
    Some(0x1000 + c as u32)
}

fn tertiary(c: char) -> u32 {
    u32::from(c.is_uppercase())
}

fn keys(s: &str) -> (Vec<u32>, Vec<u32>) {
    let mut p = Vec::with_capacity(s.len());
    let mut t = Vec::with_capacity(s.len());
    for c in s.chars() {
        if let Some(w) = primary(c) {
            p.push(w);
            t.push(tertiary(c));
        }
    }
    (p, t)
}

/// `a.localeCompare(b)` equivalent (returns an [`Ordering`]).
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }
    let (pa, ta) = keys(a);
    let (pb, tb) = keys(b);
    pa.cmp(&pb).then_with(|| ta.cmp(&tb)).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_node_sample_order() {
        let mut v = vec!["a-b", "ab", "a_b", "a.b", "a/b", "aB", "Ab", "ab"];
        v.sort_by(|a, b| locale_compare(a, b));
        assert_eq!(v, vec!["a_b", "a-b", "a.b", "a/b", "ab", "ab", "aB", "Ab"]);
    }

    #[test]
    fn path_order() {
        let mut v = vec![
            "src/app/x/x.ts",
            "src/app/x.ts",
            "src/App.ts",
            "src/_a.ts",
            "src/b.ts",
            "src/app/x-y.ts",
        ];
        v.sort_by(|a, b| locale_compare(a, b));
        assert_eq!(
            v,
            vec![
                "src/_a.ts",
                "src/App.ts",
                "src/app/x-y.ts",
                "src/app/x.ts",
                "src/app/x/x.ts",
                "src/b.ts",
            ]
        );
    }
}
