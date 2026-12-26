use std::{collections::BTreeMap, env, fs, path::Path};

use serde_json::Value;
use syn::visit_mut::VisitMut;
use typify::{TypeSpace, TypeSpacePatch, TypeSpaceSettings};

/// Rewrite fully-qualified `::std::option::Option` type paths (typify
/// output) into `std::option::Option`.
///
/// confique's derive macro only recognizes `Option` paths *without* a
/// leading colon; on typify's verbatim output every generated field is
/// misread as a required configuration value and the derived layered
/// loader rejects any file that does not set all ~50 fields.
struct StripLeadingColonFromStdOption;

fn is_std_option_path(path: &syn::Path) -> bool {
    path.segments.len() == 3
        && path.segments[0].ident == "std"
        && path.segments[1].ident == "option"
        && path.segments[2].ident == "Option"
}

impl VisitMut for StripLeadingColonFromStdOption {
    fn visit_type_path_mut(&mut self, ty: &mut syn::TypePath) {
        if ty.path.leading_colon.is_some() && is_std_option_path(&ty.path) {
            ty.path.leading_colon = None;
        }
        syn::visit_mut::visit_type_path_mut(self, ty);
    }
}

/// Wrap every non-`Option` field of the `confique::Config`-derived
/// `ConfigRoot` structs in `::std::option::Option`.
///
/// typify emits bare `Vec` / `Map` / enum fields for array, free-form
/// object and defaulted schema properties. confique's derive cannot see
/// serde defaults (and only accepts literal `#[config(default = ...)]`
/// values), so those fields are misread as *required* and the derived
/// layered loader rejects any file that omits them. `Option` fields are
/// what confique treats as optional, so the generated structs become
/// uniformly optional — the semantics a config schema implies.
///
/// The serde attributes of wrapped fields are adjusted accordingly: the
/// serde `default` entries are dropped (serde yields `None` for a missing
/// `Option` field by itself) and `skip_serializing_if` is pointed at
/// `Option::is_none`. `rename` / `flatten` / `deserialize_with` entries
/// are kept verbatim. The synthesized `Default` impls of the wrapped
/// structs route every remaining concrete initializer through `Some`.
#[derive(Default)]
struct WrapNonOptionFieldsInOption {
    /// Wrapped field names per struct, i.e. the members whose synthesized
    /// `Default` initializers need `Some(...)` wrapping.
    wrapped_fields: std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
}

impl WrapNonOptionFieldsInOption {
    fn derives_confique(attrs: &[syn::Attribute]) -> bool {
        attrs.iter().any(|attr| {
            let syn::Meta::List(list) = &attr.meta else {
                return false;
            };
            attr.path().is_ident("derive") && list.tokens.to_string().contains("confique")
        })
    }

    fn wrap_serde_attr(attr: &mut syn::Attribute) {
        let Ok(args) = attr.parse_args_with(
            syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
        ) else {
            return;
        };
        let mut kept = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::new();
        for meta in args {
            match &meta {
                // `default` and `default = "..."` are superseded by serde's
                // built-in `None` for a missing `Option` field, and the old
                // `skip_serializing_if` target no longer matches the new
                // `Option` field type.
                syn::Meta::Path(path) if path.is_ident("default") => {}
                syn::Meta::NameValue(nv)
                    if nv.path.is_ident("default") || nv.path.is_ident("skip_serializing_if") => {}
                _ => kept.push(meta),
            }
        }
        kept.push(syn::parse_quote!(
            skip_serializing_if = "std::option::Option::is_none"
        ));
        let list = syn::MetaList {
            path: syn::parse_quote!(serde),
            delimiter: syn::MacroDelimiter::Paren(Default::default()),
            tokens: syn::parse_quote!(#kept),
        };
        attr.meta = syn::Meta::List(list);
    }

    fn wrap_default_impl_fn(
        method: &mut syn::ImplItemFn,
        wrapped: &std::collections::BTreeSet<String>,
    ) {
        for stmt in &mut method.block.stmts {
            let syn::Stmt::Expr(syn::Expr::Struct(literal), _) = stmt else {
                continue;
            };
            for value in &mut literal.fields {
                let syn::Member::Named(ident) = &value.member else {
                    continue;
                };
                if !wrapped.contains(&ident.to_string()) {
                    continue;
                }
                let inner = value.expr.clone();
                value.expr = syn::parse_quote!(::std::option::Option::Some(#inner));
            }
        }
    }
}

impl VisitMut for WrapNonOptionFieldsInOption {
    fn visit_item_struct_mut(&mut self, structure: &mut syn::ItemStruct) {
        if Self::derives_confique(&structure.attrs) {
            let mut wrapped = std::collections::BTreeSet::new();
            if let syn::Fields::Named(named) = &mut structure.fields {
                for field in &mut named.named {
                    let syn::Type::Path(type_path) = &field.ty else {
                        continue;
                    };
                    if is_std_option_path(&type_path.path) {
                        continue;
                    }
                    let Some(member) = field.ident.as_ref() else {
                        continue;
                    };
                    wrapped.insert(member.to_string());
                    let inner = field.ty.clone();
                    field.ty = syn::parse_quote!(::std::option::Option<#inner>);
                    for attr in &mut field.attrs {
                        if attr.path().is_ident("serde") {
                            Self::wrap_serde_attr(attr);
                        }
                    }
                }
            }
            self.wrapped_fields
                .insert(structure.ident.to_string(), wrapped);
        }
        syn::visit_mut::visit_item_struct_mut(self, structure);
    }

    fn visit_item_impl_mut(&mut self, imp: &mut syn::ItemImpl) {
        let syn::Type::Path(self_ty) = &*imp.self_ty else {
            return;
        };
        let Some(self_name) = self_ty.path.segments.last().map(|s| s.ident.to_string()) else {
            return;
        };
        let Some(wrapped) = self.wrapped_fields.get(&self_name).cloned() else {
            return;
        };
        for item in &mut imp.items {
            if let syn::ImplItem::Fn(method) = item
                && method.sig.ident == "default"
            {
                Self::wrap_default_impl_fn(method, &wrapped);
            }
        }
        syn::visit_mut::visit_item_impl_mut(self, imp);
    }
}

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
/// * `"default": null` on a nullable property (cargo's `[profile]` knobs):
///   the explicit default keeps typify from folding the `[X, null]` union
///   into `Option<X>`, so the field is emitted without `Option`, its
///   deserializer fills the enum's `Null` unit variant for missing keys and
///   the `Null` value then serialises as the unit type, which TOML rejects
///   outright. For a property whose type admits `null` the explicit default
///   is redundant — a missing key and an explicit `null` are the same
///   language — so the entry is dropped and the field becomes a plain,
///   skipped-when-absent `Option`.
fn normalize_schema(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for child in map.values_mut() {
                normalize_schema(child);
            }
            if map.get("default").is_some_and(Value::is_null) {
                map.remove("default");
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
    settings.with_patch(root_to_rename, &patch);

    let mut type_space = TypeSpace::new(&settings);
    type_space.add_root_schema(schema).unwrap();

    let mut file = syn::parse2::<syn::File>(type_space.to_stream().unwrap()).unwrap();
    WrapNonOptionFieldsInOption::default().visit_file_mut(&mut file);
    StripLeadingColonFromStdOption.visit_file_mut(&mut file);
    let contents = prettyplease::unparse(&file);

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
