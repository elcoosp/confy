//! Tests for the embedded official JSON schemas.
//!
//! The schema constants are the payload served by `confy schema` and the
//! input of the build script's typify codegen; these tests pin the
//! contract that each constant embeds a non-empty, syntactically valid
//! JSON schema document and that the four payloads are distinct.

use serde_json::Value;

use crate::{CARGO_TOML_SCHEMA, DENO_JSON_SCHEMA, PACKAGE_JSON_SCHEMA, PYPROJECT_TOML_SCHEMA};

fn assert_valid_root_schema(payload: &str) -> Value {
    let value: Value = serde_json::from_str(payload)
        .unwrap_or_else(|error| panic!("embedded schema is not valid JSON: {error}"));
    let object = value.as_object().expect("schema root is a JSON object");
    assert!(
        object.contains_key("properties") || object.contains_key("$schema"),
        "schema root carries neither `properties` nor `$schema`"
    );
    assert!(
        payload.len() > 1_000,
        "embedded schema looks truncated: {} bytes",
        payload.len()
    );
    value
}

#[test]
fn package_json_schema_is_a_valid_root_schema() {
    let schema = assert_valid_root_schema(PACKAGE_JSON_SCHEMA);
    assert!(
        schema.get("properties").is_some_and(|properties| {
            properties.get("name").is_some() && properties.get("version").is_some()
        }),
        "package.json schema describes name and version"
    );
}

#[test]
fn cargo_toml_schema_is_a_valid_root_schema() {
    let schema = assert_valid_root_schema(CARGO_TOML_SCHEMA);
    assert!(
        schema.pointer("/properties/package").is_some(),
        "cargo schema describes the [package] table"
    );
}

#[test]
fn deno_json_schema_is_a_valid_root_schema() {
    let schema = assert_valid_root_schema(DENO_JSON_SCHEMA);
    assert!(
        schema.get("properties").is_some_and(|properties| {
            properties.get("imports").is_some() || properties.get("tasks").is_some()
        }),
        "deno schema describes the imports/tasks tables"
    );
}

#[test]
fn pyproject_toml_schema_is_a_valid_root_schema() {
    let schema = assert_valid_root_schema(PYPROJECT_TOML_SCHEMA);
    assert!(
        schema.pointer("/properties/project").is_some(),
        "pyproject schema describes the [project] table"
    );
}

#[test]
fn the_four_embedded_schemas_are_distinct_documents() {
    let schemas = [
        PACKAGE_JSON_SCHEMA,
        CARGO_TOML_SCHEMA,
        DENO_JSON_SCHEMA,
        PYPROJECT_TOML_SCHEMA,
    ];
    for (left_index, left) in schemas.iter().enumerate() {
        for right in &schemas[left_index + 1..] {
            assert_ne!(left, right, "two embedded schemas are identical");
        }
    }
}

// README §Generate: "optionally deriving [confique]'s layered `Config`".
// The derive only produces a usable layered loader when confique's macro
// recognizes typify's `std::option::Option` field paths as optional; the
// build script strips the leading colon typify emits to make that happen.
#[test]
#[cfg(feature = "package")]
fn confique_layered_load_accepts_a_partial_config() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("package.toml");
    std::fs::write(&path, "name = \"partial-load\"\n").unwrap();

    let loaded = <crate::package::ConfigRoot as confique::Config>::builder()
        .file(&path)
        .load()
        .expect("a file setting one field loads with all fields optional");
    assert_eq!(
        loaded.name.as_deref().map(String::as_str),
        Some("partial-load")
    );
    assert!(loaded.version.is_none(), "unset fields stay absent");
}

// The cargo schema's semver `pattern` must survive into the generated
// string validation: a corrupted pattern (escaped with literal `/`
// instead of `\`) rejects every real version string and makes any
// versioned Cargo.toml unparseable through the typed API.
#[test]
#[cfg(feature = "cargo")]
fn cargo_typed_config_parses_a_versioned_manifest() {
    use crate::cargo::TomlPackageVersion;

    let manifest = "[package]\nname = \"typed\"\nversion = \"1.2.3\"\n";
    let typed: crate::cargo::ConfigRoot = toml::from_str(manifest)
        .expect("a minimal manifest with a semver version parses into the typed config");
    let package = typed.package.expect("the [package] table is present");
    let version = package.version.expect("the version field is present");
    assert!(
        matches!(version, TomlPackageVersion::String(ref version) if version.as_str() == "1.2.3"),
        "the version parses as a plain semver string: {version:?}"
    );

    // A prerelease + build-metadata version exercises the whole pattern.
    let manifest = "[package]\nname = \"typed\"\nversion = \"0.1.0-alpha.1+build.5\"\n";
    let typed: crate::cargo::ConfigRoot =
        toml::from_str(manifest).expect("a full semver version parses");
    let package = typed.package.expect("the [package] table is present");
    let version = package.version.expect("the version field is present");
    assert!(
        matches!(version, TomlPackageVersion::String(ref version) if version.as_str() == "0.1.0-alpha.1+build.5"),
        "the full semver version parses: {version:?}"
    );
}
