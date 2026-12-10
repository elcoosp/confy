use std::{collections::BTreeMap, env, fs, path::Path};

use serde_json::Value;
use typify::{TypeSpace, TypeSpacePatch, TypeSpaceSettings};

/// Normalize schema shapes that typify 0.10's typespace backend rejects or
/// mishandles, without changing the accepted language:
///
/// * `anyOf`/`oneOf` branches wrapped in a single-element `allOf` carrying a
///   `description` (the shape schemars emits for cargo's inheritable fields):
///   the description counts as metadata, which defeats typify's mutual
///   exclusivity check, so it falls back to a flattened-union struct.
///   Unwrapping the `allOf` (keeping sibling keys) restores the intended
///   untagged enum.
/// * `anyOf`/`oneOf` unions of a plain `string` with a string enum (e.g.
///   `definitions.license` in `package.json`: any string, or one of the
///   known SPDX identifiers): the enum is a subset of the string branch, so
///   the union is not mutually exclusive and becomes a flattened-union
///   struct with `#[serde(flatten)]` on a `String`, which typespace rejects
///   as `InvalidFlatten` and which never round-tripped under typify 0.8
///   either. A plain string accepts the same language.
fn normalize_schema(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for child in map.values_mut() {
                normalize_schema(child);
            }
            for key in ["anyOf", "oneOf"] {
                let Some(subs) = map.get_mut(key).and_then(Value::as_array_mut) else {
                    continue;
                };
                for branch in subs.iter_mut() {
                    unwrap_single_all_of(branch);
                }
            }
            for key in ["anyOf", "oneOf"] {
                if is_string_enum_union(map.get(key)) {
                    map.remove(key);
                    map.insert("type".to_string(), Value::String("string".to_string()));
                }
            }
        }
        Value::Array(items) => {
            for child in items {
                normalize_schema(child);
            }
        }
        _ => {}
    }
}

fn unwrap_single_all_of(branch: &mut Value) {
    let Value::Object(map) = branch else {
        return;
    };
    let Some(all_of) = map.get("allOf") else {
        return;
    };
    let Some([single]) = all_of.as_array().map(Vec::as_slice) else {
        return;
    };
    let Value::Object(mut inner) = single.clone() else {
        return;
    };
    let mut outer = map.clone();
    outer.remove("allOf");
    for (key, val) in outer {
        inner.entry(key).or_insert(val);
    }
    *branch = Value::Object(inner);
}

fn is_string_enum_union(subs: Option<&Value>) -> bool {
    let Some(subs) = subs.and_then(Value::as_array) else {
        return false;
    };
    let has_plain_string = subs.iter().any(|sub| {
        sub.as_object().is_some_and(|o| {
            o.len() == 1
                && o.get("type").is_some_and(Value::is_string)
                && o["type"] == Value::String("string".to_string())
        })
    });
    let has_string_enum = subs.iter().any(|sub| {
        sub.as_object()
            .and_then(|o| o.get("enum"))
            .and_then(Value::as_array)
            .is_some_and(|values| values.iter().all(Value::is_string))
    });
    has_plain_string && has_string_enum
}

/// Splice `$ref` branches that point at a union definition into the parent
/// union (`anyOf`/`oneOf` are associative). Typify's exclusivity check works
/// pairwise on the branches it sees; a branch that is itself a union
/// (`InheritableDependency` -> `TomlDependency_for_String` -> string |
/// detailed) hides the pairwise exclusions one level down and falls back to
/// a flattened-union struct. After splicing, the branches are the same
/// schemas, just compared directly.
fn expand_union_refs(value: &mut Value, defs: &BTreeMap<String, Value>) {
    match value {
        Value::Object(map) => {
            for child in map.values_mut() {
                expand_union_refs(child, defs);
            }
            for key in ["anyOf", "oneOf"] {
                let Some(subs) = map.get(key).and_then(Value::as_array) else {
                    continue;
                };
                let mut expanded = Vec::new();
                for branch in subs.clone() {
                    expand_branch(branch, defs, &mut Vec::new(), &mut expanded);
                }
                map.insert(key.to_string(), Value::Array(expanded));
            }
        }
        Value::Array(items) => {
            for child in items {
                expand_union_refs(child, defs);
            }
        }
        _ => {}
    }
}

fn expand_branch(
    branch: Value,
    defs: &BTreeMap<String, Value>,
    seen: &mut Vec<String>,
    out: &mut Vec<Value>,
) {
    let Value::Object(map) = &branch else {
        out.push(branch);
        return;
    };
    let Some(name) = map
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|r| r.rsplit('/').next())
    else {
        out.push(branch);
        return;
    };
    if seen.iter().any(|s| s == name) {
        out.push(branch);
        return;
    }
    let Some(target) = defs.get(name).and_then(Value::as_object) else {
        out.push(branch);
        return;
    };
    let Some((_, subs)) = ["anyOf", "oneOf"].iter().find_map(|k| {
        target
            .get(*k)
            .and_then(Value::as_array)
            .map(|subs| (*k, subs.clone()))
    }) else {
        out.push(branch);
        return;
    };
    seen.push(name.to_string());
    let mut outer: BTreeMap<String, Value> = map
        .iter()
        .filter(|(k, _)| *k != "$ref")
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    for sub in subs {
        let Value::Object(mut sub_map) = sub else {
            out.push(sub);
            continue;
        };
        for (k, v) in &outer {
            sub_map.entry(k.clone()).or_insert_with(|| v.clone());
        }
        expand_branch(Value::Object(sub_map), defs, seen, out);
    }
    outer.clear();
}

fn build_schema(name: &str, root_to_rename: &str) {
    let content = fs::read_to_string(format!("schemas/{name}.json")).unwrap();
    let mut value: Value = serde_json::from_str(&content).unwrap();
    normalize_schema(&mut value);
    let defs: BTreeMap<String, Value> = ["definitions", "$defs"]
        .iter()
        .find_map(|k| value.get(*k).and_then(Value::as_object))
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    expand_union_refs(&mut value, &defs);
    let schema = serde_json::from_value::<schemars::schema::RootSchema>(value).unwrap();

    let mut patch = TypeSpacePatch::default();
    patch.with_rename("ConfigRoot");
    #[cfg(feature = "confique")]
    patch.with_derive("confique::Config");

    let mut settings = TypeSpaceSettings::default();
    settings
        .map_typespace_settings(|s| s.with_struct_builder(true))
        .with_patch(root_to_rename, &patch);

    let mut type_space = TypeSpace::new(&settings);
    type_space.add_root_schema(schema).unwrap();

    let contents =
        prettyplease::unparse(&syn::parse2::<syn::File>(type_space.to_stream().unwrap()).unwrap());

    let mut out_file = Path::new(&env::var("OUT_DIR").unwrap()).to_path_buf();
    out_file.push(format!("{name}.rs"));
    fs::write(out_file, contents).unwrap();
}

fn main() {
    println!("cargo:rerun-if-changed=schemas");
    build_schema(
        "pyproject",
        "JsonSchemaForPythonProjectMetadataAndConfiguration",
    );
    build_schema("deno", "DenoConfigurationFileSchema");
    build_schema("package", "JsonSchemaForNpmPackageJsonFiles");
    build_schema("cargo", "TomlManifest");
}
