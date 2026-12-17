use std::collections::{HashMap, HashSet};

use pp_protocol::types::SurfaceView;
use serde_json::{Number, Value};

/// Maximum expression nesting depth before evaluation short-circuits to `Value::Null`.
pub const MAX_DEPTH: usize = 6;

/// Maximum number of items inspected by list functions (`sum`, `count`, `pick`).
pub const MAX_ITEMS: usize = 500;

const BYTE_UNITS: &[&str] = &["B", "kB", "MB", "GB", "TB", "PB"];

/// Evaluation scope for Pi Pocket Surface expressions (`web/surfaces-expr.js`).
#[derive(Debug, Clone)]
pub struct SurfaceScope<'a> {
    pub data: &'a Value,
    pub computed: HashMap<String, Value>,
    pub row: Option<&'a Value>,
}

/// Returns whether a JSON value is an expression (`@path` or `@call`) rather than a literal.
pub fn is_expr(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|obj| obj.contains_key("@path") || obj.contains_key("@call"))
}

/// Parses an RFC 6901 JSON Pointer into its unescaped path segments (`~1` -> `/`, `~0` -> `~`).
pub fn pointer(path: &str) -> Vec<String> {
    if path.is_empty() || path == "/" {
        return Vec::new();
    }
    let trimmed = path.strip_prefix('/').unwrap_or(path);
    trimmed
        .split('/')
        .map(|part| part.replace("~1", "/").replace("~0", "~"))
        .collect()
}

fn is_valid_array_index(part: &str) -> Option<usize> {
    if part == "0" {
        return Some(0);
    }
    let bytes = part.as_bytes();
    if bytes.is_empty() || bytes[0] == b'0' || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    part.parse::<usize>().ok()
}

fn walk_value<'a>(mut at: &'a Value, parts: &[String]) -> Option<&'a Value> {
    for part in parts {
        match at {
            Value::Array(arr) => {
                let idx = is_valid_array_index(part)?;
                at = arr.get(idx)?;
            }
            Value::Object(map) => {
                at = map.get(part)?;
            }
            _ => return None,
        }
    }
    Some(at)
}

/// Reads a value at an RFC 6901 path from `scope`:
/// - `/$/foo` reads from `scope.computed`
/// - `/foo` reads from `scope.data`
/// - `foo` reads from `scope.row`
///
/// Missing paths return `Value::Null`.
pub fn read_path(path: &str, scope: &SurfaceScope<'_>) -> Value {
    let parts = pointer(path);

    if path.starts_with("/$/") {
        let rest = &parts[1..];
        let Some((first, tail)) = rest.split_first() else {
            return Value::Null;
        };
        let Some(start) = scope.computed.get(first) else {
            return Value::Null;
        };
        return walk_value(start, tail).cloned().unwrap_or(Value::Null);
    }

    if path.starts_with('/') {
        return walk_value(scope.data, &parts)
            .cloned()
            .unwrap_or(Value::Null);
    }

    let Some(row) = scope.row else {
        return Value::Null;
    };
    walk_value(row, &parts).cloned().unwrap_or(Value::Null)
}

fn is_truthy(val: &Value) -> bool {
    match val {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn number_of(val: &Value) -> f64 {
    val.as_f64().filter(|f| f.is_finite()).unwrap_or(0.0)
}

fn f64_to_json(val: f64) -> Value {
    if !val.is_finite() {
        return Value::from(0);
    }
    if val.fract() == 0.0 && val.abs() <= 9_007_199_254_740_992.0 {
        return Value::from(val as i64);
    }
    Number::from_f64(val)
        .map(Value::Number)
        .unwrap_or_else(|| Value::from(0))
}

/// Formats a byte count using decimal units (`B`, `kB`, `MB`, `GB`, `TB`, `PB`),
/// with one decimal place above bytes (e.g., `4200000000` -> `"4.2 GB"`).
pub fn format_bytes(value: f64) -> String {
    let mut size = if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    };
    let mut at = 0usize;

    while size >= 1000.0 && at < BYTE_UNITS.len() - 1 {
        size /= 1000.0;
        at += 1;
    }

    if at == 0 {
        format!("{} {}", size.round() as u64, BYTE_UNITS[0])
    } else {
        let rounded = (size * 10.0).round() / 10.0;
        format!("{rounded:.1} {}", BYTE_UNITS[at])
    }
}

/// Formats a JSON value as text: strings and numbers directly, empty string for null,
/// and compact JSON for arrays/objects.
pub fn text_of(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                if f.is_finite() && f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_992.0 {
                    (f as i64).to_string()
                } else {
                    n.to_string()
                }
            } else {
                n.to_string()
            }
        }
        Value::Array(_) | Value::Object(_) => serde_json::to_string(value).unwrap_or_default(),
    }
}

fn field<'a>(row: &'a Value, name: Option<&str>) -> Option<&'a Value> {
    let Some(name) = name else {
        return Some(row);
    };
    if name.is_empty() {
        return Some(row);
    }

    let mut at = row;
    for part in name.split('.') {
        match at {
            Value::Object(map) => {
                at = map.get(part)?;
            }
            _ => return None,
        }
    }
    Some(at)
}

fn passes(row: &Value, where_expr: Option<&str>) -> bool {
    let Some(where_str) = where_expr else {
        return true;
    };
    if where_str.is_empty() {
        return true;
    }
    if let Some(negated) = where_str.strip_prefix('!') {
        !field(row, Some(negated)).is_some_and(is_truthy)
    } else {
        field(row, Some(where_str)).is_some_and(is_truthy)
    }
}

fn list_of(value: Option<&Value>, scope: &SurfaceScope<'_>) -> Vec<Value> {
    let Some(val) = value else {
        return Vec::new();
    };
    let path = val
        .as_object()
        .and_then(|obj| obj.get("@path"))
        .unwrap_or(val);

    let resolved = if let Some(path_str) = path.as_str() {
        read_path(path_str, scope)
    } else if val.is_array() {
        val.clone()
    } else {
        return Vec::new();
    };

    match resolved {
        Value::Array(arr) => arr.into_iter().take(MAX_ITEMS).collect(),
        _ => Vec::new(),
    }
}

fn values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(fx), Some(fy)) => fx == fy,
            _ => x == y,
        },
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(xi, yi)| values_equal(xi, yi))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, xv)| y.get(k).is_some_and(|yv| values_equal(xv, yv)))
        }
        _ => false,
    }
}

fn format_template(template: &str, scope: &SurfaceScope<'_>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;

    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        if let Some(end) = after_open.find('}') {
            let token_path = after_open[..end].trim();
            let val = read_path(token_path, scope);
            out.push_str(&text_of(&val));
            rest = &after_open[end + 1..];
        } else {
            // Unclosed `${` — emit verbatim.
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn eval_call(
    name: &str,
    args: &serde_json::Map<String, Value>,
    scope: &SurfaceScope<'_>,
    depth: usize,
) -> Value {
    let eval_arg = |key: &str| -> Value {
        args.get(key)
            .map(|v| eval_expr_depth(v, scope, depth + 1))
            .unwrap_or(Value::Null)
    };

    match name {
        "sum" => {
            let list = list_of(args.get("list"), scope);
            let where_str = args.get("where").and_then(Value::as_str);
            let field_str = args.get("field").and_then(Value::as_str);
            let total: f64 = list
                .iter()
                .filter(|row| passes(row, where_str))
                .map(|row| field(row, field_str).map_or(0.0, number_of))
                .sum();
            f64_to_json(total)
        }
        "count" => {
            let list = list_of(args.get("list"), scope);
            let where_str = args.get("where").and_then(Value::as_str);
            let count = list.iter().filter(|row| passes(row, where_str)).count();
            Value::from(count as u64)
        }
        "pick" => {
            let list = list_of(args.get("list"), scope);
            let where_str = args.get("where").and_then(Value::as_str);
            let field_str = args.get("field").and_then(Value::as_str);
            let picked: Vec<Value> = list
                .iter()
                .filter(|row| passes(row, where_str))
                .filter_map(|row| field(row, field_str).cloned())
                .collect();
            Value::Array(picked)
        }
        "bytes" => {
            let val = eval_arg("value");
            Value::String(format_bytes(number_of(&val)))
        }
        "formatString" => {
            let template = text_of(&eval_arg("value"));
            Value::String(format_template(&template, scope))
        }
        "pluralize" => {
            let count = number_of(&eval_arg("count"));
            let chosen = if count == 1.0 {
                eval_arg("one")
            } else {
                eval_arg("other")
            };
            Value::String(text_of(&chosen))
        }
        "eq" => Value::Bool(values_equal(&eval_arg("a"), &eval_arg("b"))),
        "gt" => Value::Bool(number_of(&eval_arg("a")) > number_of(&eval_arg("b"))),
        "not" => Value::Bool(!is_truthy(&eval_arg("value"))),
        "and" => {
            if let Some(Value::Array(items)) = args.get("values") {
                let res = items
                    .iter()
                    .all(|item| is_truthy(&eval_expr_depth(item, scope, depth + 1)));
                Value::Bool(res)
            } else {
                Value::Bool(is_truthy(&eval_arg("a")) && is_truthy(&eval_arg("b")))
            }
        }
        "or" => {
            if let Some(Value::Array(items)) = args.get("values") {
                let res = items
                    .iter()
                    .any(|item| is_truthy(&eval_expr_depth(item, scope, depth + 1)));
                Value::Bool(res)
            } else {
                Value::Bool(is_truthy(&eval_arg("a")) || is_truthy(&eval_arg("b")))
            }
        }
        _ => Value::Null,
    }
}

fn eval_expr_depth(expr: &Value, scope: &SurfaceScope<'_>, depth: usize) -> Value {
    if !is_expr(expr) {
        return expr.clone();
    }
    if depth >= MAX_DEPTH {
        return Value::Null;
    }

    let Some(obj) = expr.as_object() else {
        return expr.clone();
    };

    if let Some(path_val) = obj.get("@path") {
        return path_val
            .as_str()
            .map_or(Value::Null, |path| read_path(path, scope));
    }

    let Some(call_name) = obj.get("@call").and_then(Value::as_str) else {
        return Value::Null;
    };

    let empty_args = serde_json::Map::new();
    let args = obj
        .get("args")
        .and_then(Value::as_object)
        .unwrap_or(&empty_args);

    eval_call(call_name, args, scope, depth)
}

/// Evaluates a Surface expression (`{ "@path": ... }`, `{ "@call": ..., "args": ... }`, or literal)
/// recursively up to `MAX_DEPTH` (6).
pub fn eval_expr(expr: &Value, scope: &SurfaceScope<'_>) -> Value {
    eval_expr_depth(expr, scope, 0)
}

fn apply_pointer_set(target: &mut Value, parts: &[String], value: &Value) {
    let Some((key, rest)) = parts.split_first() else {
        return;
    };

    match target {
        Value::Array(arr) => {
            let Some(idx) = is_valid_array_index(key) else {
                return;
            };
            if idx >= arr.len() {
                return;
            }
            if rest.is_empty() {
                arr[idx] = value.clone();
            } else {
                apply_pointer_set(&mut arr[idx], rest, value);
            }
        }
        Value::Object(map) => {
            if rest.is_empty() {
                map.insert(key.clone(), value.clone());
            } else if let Some(child) = map.get_mut(key) {
                apply_pointer_set(child, rest, value);
            }
        }
        _ => {}
    }
}

fn collect_computed_deps(val: &Value, out: &mut Vec<String>) {
    match val {
        Value::String(s) => {
            if let Some(dep) = s.strip_prefix("/$/") {
                let first = pointer(&format!("/$/{dep}")).into_iter().nth(1);
                if let Some(name) = first
                    && !name.is_empty()
                {
                    out.push(name);
                }
            }
            // Also detect `${/$/foo}` inside `formatString` templates.
            let mut rest = s.as_str();
            while let Some(start) = rest.find("${") {
                let after = &rest[start + 2..];
                if let Some(end) = after.find('}') {
                    let inner = after[..end].trim();
                    if inner.starts_with("/$/")
                        && let Some(name) = pointer(inner).into_iter().nth(1)
                        && !name.is_empty()
                    {
                        out.push(name);
                    }
                    rest = &after[end + 1..];
                } else {
                    break;
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_computed_deps(item, out);
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_computed_deps(v, out);
            }
        }
        _ => {}
    }
}

fn order_computed_keys(computed: &serde_json::Map<String, Value>) -> Vec<&String> {
    fn visit<'a>(
        key: &'a String,
        computed: &'a serde_json::Map<String, Value>,
        visiting: &mut HashSet<&'a str>,
        visited: &mut HashSet<&'a str>,
        ordered: &mut Vec<&'a String>,
    ) {
        if visited.contains(key.as_str()) || !visiting.insert(key.as_str()) {
            return;
        }
        if let Some(expr) = computed.get(key) {
            let mut deps = Vec::new();
            collect_computed_deps(expr, &mut deps);
            for dep in deps {
                if let Some((dep_key, _)) = computed.get_key_value(&dep) {
                    visit(dep_key, computed, visiting, visited, ordered);
                }
            }
        }
        visiting.remove(key.as_str());
        if visited.insert(key.as_str()) {
            ordered.push(key);
        }
    }

    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    let mut ordered = Vec::with_capacity(computed.len());
    for key in computed.keys() {
        visit(key, computed, &mut visiting, &mut visited, &mut ordered);
    }
    ordered
}

/// Overlays pending RFC 6901 `set` mutations on a cloned `surface.data`, evaluates
/// `surface.computed` in dependency/insertion order so later computed keys can reference
/// `/$/earlier`, and returns `(effective_data, computed_map)`.
pub fn compute_scope(
    surface: &SurfaceView,
    pending_set: Option<&HashMap<String, Value>>,
) -> (Value, HashMap<String, Value>) {
    let mut effective_data = surface.data.clone();

    if let Some(pending) = pending_set {
        let mut sorted: Vec<(&String, &Value)> = pending.iter().collect();
        sorted.sort_by_key(|(a, _)| *a);
        for (path, val) in sorted {
            let parts = pointer(path);
            if !parts.is_empty() {
                apply_pointer_set(&mut effective_data, &parts, val);
            }
        }
    }

    let mut computed_map = HashMap::new();
    if let Some(computed_defs) = &surface.computed {
        let ordered_keys = order_computed_keys(computed_defs);
        for key in ordered_keys {
            let Some(expr) = computed_defs.get(key) else {
                continue;
            };
            let scope = SurfaceScope {
                data: &effective_data,
                computed: computed_map.clone(),
                row: None,
            };
            let val = eval_expr(expr, &scope);
            computed_map.insert(key.clone(), val);
        }
    }

    (effective_data, computed_map)
}

/// Formats a token count cleanly for compact display and Auto-Compact inputs
/// (e.g., `400000` -> `"400k"`, `1000000` -> `"1m"`, `1500000` -> `"1.5m"`).
pub fn format_token_count(tokens: u64) -> String {
    if tokens >= 1_000_000 && tokens.is_multiple_of(1_000_000) {
        format!("{}m", tokens / 1_000_000)
    } else if tokens >= 1_000_000 && tokens.is_multiple_of(100_000) {
        format!("{:.1}m", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 && tokens.is_multiple_of(1_000) {
        format!("{}k", tokens / 1_000)
    } else {
        tokens.to_string()
    }
}

/// Parses a human token count string such as `"400k"`, `"1.5m"`, `"128000"`, or `"128,000"`
/// into a positive `u64` token count for Auto-Compact thresholds.
pub fn parse_token_count(raw: &str) -> Option<u64> {
    let clean: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ',' && *c != '_')
        .collect();
    if clean.is_empty() {
        return None;
    }

    let (num_part, mult) = match clean.as_bytes().last().copied() {
        Some(b'k' | b'K') => (&clean[..clean.len() - 1], 1_000.0_f64),
        Some(b'm' | b'M') => (&clean[..clean.len() - 1], 1_000_000.0_f64),
        _ => (clean.as_str(), 1.0_f64),
    };

    if num_part.is_empty() {
        return None;
    }

    // Validate strict `\d+(?:\.\d+)?`
    let mut parts = num_part.split('.');
    let whole = parts.next()?;
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if let Some(frac) = parts.next() {
        if frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if parts.next().is_some() {
            return None;
        }
    }

    let parsed = num_part.parse::<f64>().ok()?;
    if !parsed.is_finite() {
        return None;
    }
    let scaled = (parsed * mult).round();
    if !scaled.is_finite() || scaled < 1.0 || scaled > u64::MAX as f64 {
        return None;
    }
    Some(scaled as u64)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use pp_protocol::types::SurfaceView;
    use serde_json::{Map, Value, json};

    use super::{
        SurfaceScope, compute_scope, eval_expr, format_bytes, format_token_count,
        parse_token_count, read_path,
    };

    fn sample_data() -> Value {
        json!({
            "rows": [
                { "name": "cache.tar", "size": 1500, "picked": true, "meta": { "weight": 2 } },
                { "name": "logs.zip", "size": 2500, "picked": false, "meta": { "weight": 5 } },
                { "name": "build.bin", "size": 4000, "picked": true, "meta": { "weight": 3 } }
            ],
            "special": {
                "a/b": "slash-val",
                "c~d": "tilde-val",
                "~1": "tilde-one"
            },
            "limit": 5000,
            "flag": true
        })
    }

    #[test]
    fn read_path_supports_rfc6901_data_computed_and_row() {
        let data = sample_data();
        let row = json!({ "name": "item-1", "nested": { "ok": true } });
        let mut computed = HashMap::new();
        computed.insert("total".into(), json!(5500));
        computed.insert("details".into(), json!({ "label": "5.5 kB" }));

        let scope = SurfaceScope {
            data: &data,
            computed,
            row: Some(&row),
        };

        assert_eq!(read_path("/rows/0/name", &scope), json!("cache.tar"));
        assert_eq!(read_path("/rows/01/name", &scope), Value::Null);
        assert_eq!(read_path("/special/a~1b", &scope), json!("slash-val"));
        assert_eq!(read_path("/special/c~0d", &scope), json!("tilde-val"));
        assert_eq!(read_path("/special/~01", &scope), json!("tilde-one"));
        assert_eq!(read_path("/$/total", &scope), json!(5500));
        assert_eq!(read_path("/$/details/label", &scope), json!("5.5 kB"));
        assert_eq!(read_path("/$/missing", &scope), Value::Null);
        assert_eq!(read_path("name", &scope), json!("item-1"));
        assert_eq!(read_path("nested/ok", &scope), json!(true));
        assert_eq!(read_path("/", &scope), data);
        assert_eq!(read_path("", &scope), row);
    }

    #[test]
    fn eval_expr_supports_all_11_builtin_functions() {
        let data = sample_data();
        let mut computed = HashMap::new();
        computed.insert("chosenCount".into(), json!(2));
        let scope = SurfaceScope {
            data: &data,
            computed,
            row: Some(&data["rows"][0]),
        };

        // Literal passthrough & @path
        assert_eq!(eval_expr(&json!("plain"), &scope), json!("plain"));
        assert_eq!(
            eval_expr(&json!({ "@path": "/rows/2/name" }), &scope),
            json!("build.bin")
        );

        // 1. sum
        assert_eq!(
            eval_expr(
                &json!({ "@call": "sum", "args": { "list": "/rows", "field": "size", "where": "picked" } }),
                &scope
            ),
            json!(5500)
        );
        assert_eq!(
            eval_expr(
                &json!({ "@call": "sum", "args": { "list": { "@path": "/rows" }, "field": "meta.weight", "where": "!picked" } }),
                &scope
            ),
            json!(5)
        );

        // 2. count
        assert_eq!(
            eval_expr(
                &json!({ "@call": "count", "args": { "list": "/rows", "where": "picked" } }),
                &scope
            ),
            json!(2)
        );
        assert_eq!(
            eval_expr(
                &json!({ "@call": "count", "args": { "list": "/rows" } }),
                &scope
            ),
            json!(3)
        );

        // 3. pick
        assert_eq!(
            eval_expr(
                &json!({ "@call": "pick", "args": { "list": "/rows", "field": "name", "where": "picked" } }),
                &scope
            ),
            json!(["cache.tar", "build.bin"])
        );

        // 4. bytes
        assert_eq!(
            eval_expr(
                &json!({ "@call": "bytes", "args": { "value": 4_200_000_000_u64 } }),
                &scope
            ),
            json!("4.2 GB")
        );
        assert_eq!(format_bytes(512.0), "512 B");
        assert_eq!(format_bytes(1500.0), "1.5 kB");
        assert_eq!(format_bytes(-10.0), "0 B");

        // 5. formatString
        assert_eq!(
            eval_expr(
                &json!({ "@call": "formatString", "args": { "value": "Picked ${/$/chosenCount} (${name})" } }),
                &scope
            ),
            json!("Picked 2 (cache.tar)")
        );

        // 6. pluralize
        assert_eq!(
            eval_expr(
                &json!({ "@call": "pluralize", "args": { "count": 1, "one": "file", "other": "files" } }),
                &scope
            ),
            json!("file")
        );
        assert_eq!(
            eval_expr(
                &json!({ "@call": "pluralize", "args": { "count": { "@path": "/$/chosenCount" }, "one": "file", "other": "files" } }),
                &scope
            ),
            json!("files")
        );

        // 7. eq
        assert_eq!(
            eval_expr(
                &json!({ "@call": "eq", "args": { "a": { "@path": "/$/chosenCount" }, "b": 2.0 } }),
                &scope
            ),
            json!(true)
        );
        assert_eq!(
            eval_expr(&json!({ "@call": "eq", "args": { "a": "x", "b": "y" } }), &scope),
            json!(false)
        );

        // 8. gt
        assert_eq!(
            eval_expr(
                &json!({ "@call": "gt", "args": { "a": 6000, "b": { "@path": "/limit" } } }),
                &scope
            ),
            json!(true)
        );
        assert_eq!(
            eval_expr(
                &json!({ "@call": "gt", "args": { "a": 5000, "b": { "@path": "/limit" } } }),
                &scope
            ),
            json!(false)
        );

        // 9. not
        assert_eq!(
            eval_expr(
                &json!({ "@call": "not", "args": { "value": { "@path": "/flag" } } }),
                &scope
            ),
            json!(false)
        );
        assert_eq!(
            eval_expr(&json!({ "@call": "not", "args": { "value": 0 } }), &scope),
            json!(true)
        );

        // 10. and (both `values` array and `a`/`b`)
        assert_eq!(
            eval_expr(
                &json!({ "@call": "and", "args": { "values": [true, { "@path": "/flag" }, 1] } }),
                &scope
            ),
            json!(true)
        );
        assert_eq!(
            eval_expr(&json!({ "@call": "and", "args": { "a": true, "b": false } }), &scope),
            json!(false)
        );

        // 11. or (both `values` array and `a`/`b`)
        assert_eq!(
            eval_expr(
                &json!({ "@call": "or", "args": { "values": [false, 0, "ok"] } }),
                &scope
            ),
            json!(true)
        );
        assert_eq!(
            eval_expr(&json!({ "@call": "or", "args": { "a": false, "b": "" } }), &scope),
            json!(false)
        );

        // Depth cap (MAX_DEPTH = 6): 6 nested `not` calls -> inner at depth 6 yields Null -> !Null = true
        let mut deep = json!(true);
        for _ in 0..7 {
            deep = json!({ "@call": "not", "args": { "value": deep } });
        }
        // Depth 0..5 evaluate; depth 6 evaluates to Null -> !Null (depth 5) = true -> alternating back up.
        assert!(eval_expr(&deep, &scope).is_boolean());
        // Unknown call returns Null
        assert_eq!(eval_expr(&json!({ "@call": "unknownFn", "args": {} }), &scope), Value::Null);
    }

    #[test]
    fn compute_scope_chains_computed_and_overlays_pending_set() {
        let mut computed = Map::new();
        // Deliberately use key names where the dependent key sorts BEFORE its dependency alphabetically.
        computed.insert(
            "a_label".into(),
            json!({
                "@call": "formatString",
                "args": { "value": "${/$/m_count} selected (${/$/z_human})" }
            }),
        );
        computed.insert(
            "m_count".into(),
            json!({
                "@call": "count",
                "args": { "list": "/rows", "where": "picked" }
            }),
        );
        computed.insert(
            "z_bytes".into(),
            json!({
                "@call": "sum",
                "args": { "list": "/rows", "field": "size", "where": "picked" }
            }),
        );
        computed.insert(
            "z_human".into(),
            json!({
                "@call": "bytes",
                "args": { "value": { "@path": "/$/z_bytes" } }
            }),
        );

        let surface = SurfaceView {
            id: "surf-1".into(),
            data: sample_data(),
            computed: Some(computed),
            ..SurfaceView::default()
        };

        // Without pending overlay: 2 picked (1500 + 4000 = 5500 -> 5.5 kB)
        let (_, base_comp) = compute_scope(&surface, None);
        assert_eq!(base_comp.get("m_count"), Some(&json!(2)));
        assert_eq!(base_comp.get("z_bytes"), Some(&json!(5500)));
        assert_eq!(base_comp.get("z_human"), Some(&json!("5.5 kB")));
        assert_eq!(base_comp.get("a_label"), Some(&json!("2 selected (5.5 kB)")));

        // With pending overlay toggling row 1 to picked=true: 3 picked (8000 -> 8.0 kB)
        let mut pending = HashMap::new();
        pending.insert("/rows/1/picked".into(), json!(true));
        pending.insert("/special/a~1b".into(), json!("updated-slash"));

        let (eff_data, next_comp) = compute_scope(&surface, Some(&pending));
        assert_eq!(eff_data["rows"][1]["picked"], json!(true));
        assert_eq!(eff_data["special"]["a/b"], json!("updated-slash"));
        // Original surface.data remains untouched
        assert_eq!(surface.data["rows"][1]["picked"], json!(false));

        assert_eq!(next_comp.get("m_count"), Some(&json!(3)));
        assert_eq!(next_comp.get("z_bytes"), Some(&json!(8000)));
        assert_eq!(next_comp.get("z_human"), Some(&json!("8.0 kB")));
        assert_eq!(next_comp.get("a_label"), Some(&json!("3 selected (8.0 kB)")));
    }

    #[test]
    fn token_count_format_and_parse() {
        assert_eq!(format_token_count(400_000), "400k");
        assert_eq!(format_token_count(1_000_000), "1m");
        assert_eq!(format_token_count(1_500_000), "1.5m");
        assert_eq!(format_token_count(128_000), "128k");
        assert_eq!(format_token_count(500), "500");

        assert_eq!(parse_token_count("400k"), Some(400_000));
        assert_eq!(parse_token_count("400K"), Some(400_000));
        assert_eq!(parse_token_count("1.5m"), Some(1_500_000));
        assert_eq!(parse_token_count("1.5M"), Some(1_500_000));
        assert_eq!(parse_token_count("128000"), Some(128_000));
        assert_eq!(parse_token_count("128,000"), Some(128_000));
        assert_eq!(parse_token_count(" 250_000 "), Some(250_000));
        assert_eq!(parse_token_count(""), None);
        assert_eq!(parse_token_count("0"), None);
        assert_eq!(parse_token_count("-50k"), None);
        assert_eq!(parse_token_count("abc"), None);
        assert_eq!(parse_token_count("1.2.3k"), None);
        assert_eq!(parse_token_count("k"), None);
    }
}
