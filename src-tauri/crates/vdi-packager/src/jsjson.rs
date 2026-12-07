//! JavaScript-compatible JSON helpers (`JSON.parse` / `JSON.stringify` semantics)
//! so that manifests, deltas and sandbox files are byte-identical to the legacy
//! Node.js packager.
//!
//! - Object key order follows JS rules: array-index keys first (ascending), then
//!   string keys in insertion order.
//! - Numbers are formatted like `Number.prototype.toString`.
//! - Strings are escaped exactly like `JSON.stringify` (non-ASCII is kept raw).

use serde_json::{Map, Value};

/// `JSON.parse` equivalent (keys reordered like a JS object).
pub fn parse(text: &str) -> Result<Value, serde_json::Error> {
    let v: Value = serde_json::from_str(text)?;
    Ok(js_order(v))
}

fn is_array_index(k: &str) -> Option<u64> {
    if k.is_empty() || k.len() > 10 || !k.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if k.len() > 1 && k.starts_with('0') {
        return None;
    }
    let n: u64 = k.parse().ok()?;
    if n < 4_294_967_295 {
        Some(n)
    } else {
        None
    }
}

/// Recursively reorder object keys the way V8 enumerates them.
pub fn js_order(v: Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.into_iter().map(js_order).collect()),
        Value::Object(m) => {
            let mut idx: Vec<(u64, String, Value)> = Vec::new();
            let mut rest: Vec<(String, Value)> = Vec::new();
            for (k, val) in m {
                let val = js_order(val);
                match is_array_index(&k) {
                    Some(n) => idx.push((n, k, val)),
                    None => rest.push((k, val)),
                }
            }
            if idx.is_empty() {
                return Value::Object(rest.into_iter().collect());
            }
            idx.sort_by_key(|(n, _, _)| *n);
            let mut out = Map::new();
            for (_, k, val) in idx {
                out.insert(k, val);
            }
            for (k, val) in rest {
                out.insert(k, val);
            }
            Value::Object(out)
        }
        other => other,
    }
}

/// `deepEqual` from the legacy script (numbers compared as IEEE doubles).
pub fn deep_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| deep_equal(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x
                    .iter()
                    .all(|(k, v)| y.get(k).map(|w| deep_equal(v, w)).unwrap_or(false))
        }
        _ => false,
    }
}

/// `extractJsonDelta(baseObj, targetObj)` from the legacy script.
pub fn extract_json_delta(base: &Map<String, Value>, target: &Map<String, Value>) -> Map<String, Value> {
    let mut delta = Map::new();
    for (key, t_val) in target {
        let Some(b_val) = base.get(key) else {
            delta.insert(key.clone(), t_val.clone());
            continue;
        };
        if let (Value::Object(bo), Value::Object(to)) = (b_val, t_val) {
            let sub = extract_json_delta(bo, to);
            if !sub.is_empty() {
                delta.insert(key.clone(), Value::Object(sub));
            }
        } else if !deep_equal(b_val, t_val) {
            delta.insert(key.clone(), t_val.clone());
        }
    }
    delta
}

/// Leaf counter mirroring `engine.js`'s `countLeaves`.
pub fn count_leaves(v: &Value) -> usize {
    match v {
        Value::Object(map) => {
            if map.is_empty() {
                1
            } else {
                map.values().map(count_leaves).sum()
            }
        }
        _ => 1,
    }
}

/// Returns `true` when `target` deletes any key that existed in `base` or replaces a nested object
/// with a primitive/array/smaller value that would shrink leaf count (requiring Tier 2 hunk patching).
pub fn has_key_deletions_or_shrink(base: &Map<String, Value>, target: &Map<String, Value>) -> bool {
    for (k, b_val) in base {
        let Some(t_val) = target.get(k) else {
            return true;
        };
        match (b_val, t_val) {
            (Value::Object(bo), Value::Object(to)) => {
                if has_key_deletions_or_shrink(bo, to) {
                    return true;
                }
            }
            (Value::Object(_), _) => {
                if count_leaves(t_val) < count_leaves(b_val) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Recursively deep-merges `src` into `dst` (used when combining JSON deltas across non-contiguous commits).
pub fn merge_json_objects(dst: &mut Map<String, Value>, src: &Map<String, Value>) {
    for (k, v) in src {
        match (dst.get_mut(k), v) {
            (Some(Value::Object(dst_sub)), Value::Object(src_sub)) => {
                merge_json_objects(dst_sub, src_sub);
            }
            _ => {
                dst.insert(k.clone(), v.clone());
            }
        }
    }
}

/// `JSON.stringify(v)` (indent = None) or `JSON.stringify(v, null, indent)`.
pub fn stringify(v: &Value, indent: Option<&str>) -> String {
    let mut out = String::new();
    let indent = indent.filter(|s| !s.is_empty());
    write_value(&mut out, v, indent, 0);
    out
}

fn push_indent(out: &mut String, indent: &str, depth: usize) {
    for _ in 0..depth {
        out.push_str(indent);
    }
}

fn write_value(out: &mut String, v: &Value, indent: Option<&str>, depth: usize) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&format_number(n)),
        Value::String(s) => quote_into(out, s),
        Value::Array(a) => {
            if a.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if let Some(ind) = indent {
                    out.push('\n');
                    push_indent(out, ind, depth + 1);
                }
                write_value(out, item, indent, depth + 1);
            }
            if let Some(ind) = indent {
                out.push('\n');
                push_indent(out, ind, depth);
            }
            out.push(']');
        }
        Value::Object(m) => {
            if m.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (k, item)) in m.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if let Some(ind) = indent {
                    out.push('\n');
                    push_indent(out, ind, depth + 1);
                }
                quote_into(out, k);
                out.push(':');
                if indent.is_some() {
                    out.push(' ');
                }
                write_value(out, item, indent, depth + 1);
            }
            if let Some(ind) = indent {
                out.push('\n');
                push_indent(out, ind, depth);
            }
            out.push('}');
        }
    }
}

fn quote_into(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

const MAX_SAFE: u64 = 9_007_199_254_740_992; // 2^53

fn format_number(n: &serde_json::Number) -> String {
    if let Some(u) = n.as_u64() {
        if u <= MAX_SAFE {
            return u.to_string();
        }
        return js_number_to_string(u as f64);
    }
    if let Some(i) = n.as_i64() {
        if i.unsigned_abs() <= MAX_SAFE {
            return i.to_string();
        }
        return js_number_to_string(i as f64);
    }
    js_number_to_string(n.as_f64().unwrap_or(0.0))
}

/// `Number.prototype.toString()` for finite doubles (ECMA-262 Number::toString).
pub fn js_number_to_string(x: f64) -> String {
    if !x.is_finite() {
        return "null".to_string();
    }
    if x == 0.0 {
        return "0".to_string();
    }
    if x < 0.0 {
        return format!("-{}", js_number_to_string(-x));
    }
    // Shortest round-trip digits via Rust's LowerExp: "d.ddddde[-]N".
    let e_repr = format!("{x:e}");
    let (mant, exp) = e_repr.split_once('e').unwrap_or((&e_repr, "0"));
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let e: i64 = exp.parse().unwrap_or(0);
    let k = digits.len() as i64;
    let n = e + 1;
    if (k..=21).contains(&n) {
        let mut s = digits;
        for _ in 0..(n - k) {
            s.push('0');
        }
        s
    } else if (1..=21).contains(&n) {
        let (a, b) = digits.split_at(n as usize);
        format!("{a}.{b}")
    } else if (-5..=0).contains(&n) {
        let mut s = String::from("0.");
        for _ in 0..(-n) {
            s.push('0');
        }
        s.push_str(&digits);
        s
    } else {
        let sign = if n - 1 >= 0 { '+' } else { '-' };
        let ex = (n - 1).abs();
        if k == 1 {
            format!("{digits}e{sign}{ex}")
        } else {
            format!("{}.{}e{sign}{ex}", &digits[..1], &digits[1..])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_like_js() {
        assert_eq!(js_number_to_string(1.0), "1");
        assert_eq!(js_number_to_string(1.5), "1.5");
        assert_eq!(js_number_to_string(0.000001), "0.000001");
        assert_eq!(js_number_to_string(0.0000001), "1e-7");
        assert_eq!(js_number_to_string(1e21), "1e+21");
        assert_eq!(js_number_to_string(123456789012345680000.0), "123456789012345680000");
        assert_eq!(js_number_to_string(-2.5e-10), "-2.5e-10");
        assert_eq!(stringify(&parse("[1.0, -0, 12345678901234567890]").unwrap(), None), "[1,0,12345678901234567000]");
    }

    #[test]
    fn key_order_and_indent() {
        let v = parse(r#"{"b":1,"2":2,"a":{"x":[],"y":{}},"1":"\u0001\n\"é"}"#).unwrap();
        assert_eq!(
            stringify(&v, None),
            "{\"1\":\"\\u0001\\n\\\"é\",\"2\":2,\"b\":1,\"a\":{\"x\":[],\"y\":{}}}"
        );
        assert_eq!(
            stringify(&parse(r#"{"a":[1,{"b":2}]}"#).unwrap(), Some("  ")),
            "{\n  \"a\": [\n    1,\n    {\n      \"b\": 2\n    }\n  ]\n}"
        );
    }

    #[test]
    fn delta() {
        let b = parse(r#"{"a":1,"o":{"x":1,"y":2},"arr":[1,2]}"#).unwrap();
        let t = parse(r#"{"a":1.0,"o":{"x":1,"y":3,"z":4},"arr":[1,2],"n":"new"}"#).unwrap();
        let d = extract_json_delta(b.as_object().unwrap(), t.as_object().unwrap());
        assert_eq!(stringify(&Value::Object(d), None), r#"{"o":{"y":3,"z":4},"n":"new"}"#);
    }
}
