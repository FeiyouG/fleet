//! TypeScript types from the OpenAPI document's schemas, for clients written in TypeScript
//! (the desktop app's `src/api/generated.ts`). Covers the JSON Schema `schemars` emits for
//! fleet's types: objects, arrays, tuples (`prefixItems`), maps, string enums, `const` tags,
//! `oneOf` / `anyOf` / `allOf`, nullable type lists and `$ref`.

use serde_json::Value;
use std::fmt::Write;

/// Where the generated file lives in the repo.
pub fn committed_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/src/api/generated.ts")
}

/// Every schema of `doc` as an exported TypeScript type, sorted by name.
pub fn generate(doc: &Value) -> String {
    let mut out = String::from(
        "// Generated from openapi/fleet.json by fleet-core (server::openapi_ts). Do not edit:\n\
         // change the Rust types, then run `FLEET_BLESS=1 cargo test -p fleet-core openapi`.\n\
         /* eslint-disable */\n",
    );
    let schemas = doc["components"]["schemas"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    let mut names: Vec<&String> = schemas.keys().collect();
    names.sort();
    for name in names {
        let s = &schemas[name];
        out.push('\n');
        doc_comment(&mut out, s, "");
        if is_plain_object(s) {
            let _ = writeln!(out, "export interface {name} {}", object(s, ""));
        } else {
            let _ = writeln!(out, "export type {name} = {};", ty(s, ""));
        }
    }
    out
}

fn is_plain_object(s: &Value) -> bool {
    s.get("properties").is_some()
        && s.get("oneOf").is_none()
        && s.get("anyOf").is_none()
        && s.get("allOf").is_none()
        && s["type"] == "object"
}

fn doc_comment(out: &mut String, s: &Value, indent: &str) {
    if let Some(d) = s.get("description").and_then(Value::as_str) {
        let d = d.replace("*/", "* /");
        let lines: Vec<&str> = d.lines().collect();
        if lines.len() == 1 {
            let _ = writeln!(out, "{indent}/** {} */", lines[0]);
        } else {
            let _ = writeln!(out, "{indent}/**");
            for l in lines {
                let _ = writeln!(out, "{indent} * {l}");
            }
            let _ = writeln!(out, "{indent} */");
        }
    }
}

fn object(s: &Value, indent: &str) -> String {
    let props = s["properties"].as_object().cloned().unwrap_or_default();
    let required: Vec<&str> = s["required"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let inner = format!("{indent}  ");
    let mut keys: Vec<&String> = props.keys().collect();
    keys.sort();
    let mut out = String::from("{\n");
    for k in keys {
        let p = &props[k];
        doc_comment(&mut out, p, &inner);
        let opt = if required.contains(&k.as_str()) {
            ""
        } else {
            "?"
        };
        let key = if k.chars().all(|c| c.is_alphanumeric() || c == '_') {
            k.clone()
        } else {
            format!("{k:?}")
        };
        let _ = writeln!(out, "{inner}{key}{opt}: {};", ty(p, &inner));
    }
    if let Some(ap) = s.get("additionalProperties").filter(|v| v.is_object()) {
        let _ = writeln!(out, "{inner}[key: string]: {};", ty(ap, &inner));
    }
    out.push_str(indent);
    out.push('}');
    out
}

fn union(parts: Vec<String>) -> String {
    let mut seen: Vec<String> = vec![];
    for p in parts {
        if !seen.contains(&p) {
            seen.push(p);
        }
    }
    match seen.len() {
        0 => "never".into(),
        1 => seen.remove(0),
        _ => seen
            .into_iter()
            .map(|p| {
                if p.contains(" | ") || p.contains(" & ") {
                    format!("({p})")
                } else {
                    p
                }
            })
            .collect::<Vec<_>>()
            .join(" | "),
    }
}

/// The TypeScript type of one schema.
fn ty(s: &Value, indent: &str) -> String {
    match s {
        Value::Bool(true) => return "unknown".into(),
        Value::Bool(false) => return "never".into(),
        _ => {}
    }
    if let Some(r) = s.get("$ref").and_then(Value::as_str) {
        return r.rsplit('/').next().unwrap_or("unknown").to_string();
    }
    if let Some(c) = s.get("const") {
        return c.to_string();
    }
    if let Some(e) = s.get("enum").and_then(Value::as_array) {
        return union(e.iter().map(Value::to_string).collect());
    }
    for k in ["oneOf", "anyOf"] {
        if let Some(v) = s.get(k).and_then(Value::as_array) {
            let mut parts: Vec<String> = v.iter().map(|x| ty(x, indent)).collect();
            // `{ "type": "object", "oneOf": [...] }` style: the variants carry the shape.
            if s.get("properties").is_some() {
                let base = object(s, indent);
                parts = parts.into_iter().map(|p| format!("{base} & {p}")).collect();
            }
            return union(parts);
        }
    }
    if let Some(v) = s.get("allOf").and_then(Value::as_array) {
        return v
            .iter()
            .map(|x| ty(x, indent))
            .collect::<Vec<_>>()
            .join(" & ");
    }
    let types: Vec<String> = match &s["type"] {
        Value::String(t) => vec![t.clone()],
        Value::Array(a) => a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        _ => vec![],
    };
    if types.is_empty() {
        return "unknown".into();
    }
    union(
        types
            .iter()
            .map(|t| match t.as_str() {
                "string" => "string".into(),
                "integer" | "number" => "number".into(),
                "boolean" => "boolean".into(),
                "null" => "null".into(),
                "array" => {
                    if let Some(p) = s.get("prefixItems").and_then(Value::as_array) {
                        format!(
                            "[{}]",
                            p.iter()
                                .map(|x| ty(x, indent))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    } else {
                        let item = s
                            .get("items")
                            .map(|i| ty(i, indent))
                            .unwrap_or("unknown".into());
                        if item.contains(' ') {
                            format!("({item})[]")
                        } else {
                            format!("{item}[]")
                        }
                    }
                }
                "object" => {
                    if s.get("properties").is_some() {
                        object(s, indent)
                    } else if let Some(ap) = s.get("additionalProperties").filter(|v| v.is_object())
                    {
                        format!("Record<string, {}>", ty(ap, indent))
                    } else {
                        "Record<string, unknown>".into()
                    }
                }
                _ => "unknown".into(),
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn schema_shapes_become_typescript() {
        assert_eq!(
            ty(&json!({"type": ["string", "null"]}), ""),
            "string | null"
        );
        assert_eq!(
            ty(
                &json!({"type": "array", "items": {"$ref": "#/components/schemas/A"}}),
                ""
            ),
            "A[]"
        );
        assert_eq!(
            ty(
                &json!({"type": "array", "prefixItems": [{"type": "string"}, {"type": "string"}]}),
                ""
            ),
            "[string, string]"
        );
        assert_eq!(ty(&json!({"enum": ["a", "b"]}), ""), "\"a\" | \"b\"");
        assert_eq!(
            ty(
                &json!({"type": "object", "additionalProperties": {"type": "string"}}),
                ""
            ),
            "Record<string, string>"
        );
        let tagged = json!({"oneOf": [
            {"type": "object", "properties": {"state": {"const": "gone"}}, "required": ["state"]},
            {"type": "object", "properties": {"state": {"const": "error"}, "reason": {"type": "string"}}, "required": ["state", "reason"]}
        ]});
        assert_eq!(
            ty(&tagged, ""),
            "{\n  state: \"gone\";\n} | {\n  reason: string;\n  state: \"error\";\n}"
        );
    }

    /// The desktop app's generated types match the document.
    #[test]
    fn generated_typescript_is_current() {
        let want = generate(&super::super::openapi::document());
        let path = committed_path();
        if std::env::var_os("FLEET_BLESS").is_some() {
            std::fs::write(&path, &want).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            have == want,
            "{} is stale: run FLEET_BLESS=1 cargo test -p fleet-core openapi",
            path.display()
        );
    }
}
