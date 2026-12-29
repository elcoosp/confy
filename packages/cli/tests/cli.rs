//! Integration tests running the real `confy` binary.

use assert_cmd::Command;
use predicates::str::contains;
use std::fs;
use tempfile::tempdir;

#[test]
fn binary_reports_version_and_help() {
    Command::cargo_bin("confy")
        .unwrap()
        .arg("--version")
        .assert()
        .success()
        .stdout(contains("confy"));
    Command::cargo_bin("confy")
        .unwrap()
        .arg("--help")
        .assert()
        .success()
        .stdout(contains("Usage:"));
}

#[test]
fn binary_detect_meta_check_flow() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{ "name": "x", "version": "1.0" }"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("deno.json"),
        r#"{ "name": "x", "version": "1.0" }"#,
    )
    .unwrap();

    Command::cargo_bin("confy")
        .unwrap()
        .arg("detect")
        .arg(dir.path())
        .assert()
        .success()
        .stdout(contains("package.json"));

    Command::cargo_bin("confy")
        .unwrap()
        .arg("meta")
        .arg(dir.path())
        .arg("--format")
        .arg("json")
        .assert()
        .success()
        .stdout(contains("\"name\": \"x\""));

    Command::cargo_bin("confy")
        .unwrap()
        .arg("check")
        .arg(dir.path())
        .assert()
        .success()
        .stdout(contains("agree"));

    // A differing file makes `check` exit with code 1 and list mismatches.
    fs::write(
        dir.path().join("deno.json"),
        r#"{ "name": "x", "version": "2.0" }"#,
    )
    .unwrap();
    Command::cargo_bin("confy")
        .unwrap()
        .arg("check")
        .arg(dir.path())
        .assert()
        .failure()
        .stderr(contains("metadata mismatch"));

    // A parse failure is reported with exit code 2.
    fs::write(dir.path().join("deno.json"), "{ nope").unwrap();
    Command::cargo_bin("confy")
        .unwrap()
        .arg("check")
        .arg(dir.path())
        .assert()
        .failure()
        .stderr(contains("error:"));
}

#[test]
fn binary_scan_reports_nested_tree() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{ "name": "root", "version": "1.0" }"#,
    )
    .unwrap();
    let nested = dir.path().join("packages").join("lib");
    fs::create_dir_all(&nested).unwrap();
    fs::write(
        nested.join("Cargo.toml"),
        "[package]\nname = \"lib\"\nversion = \"1.0\"\n",
    )
    .unwrap();

    // Scan lists both groups in the JSON report. The path fragment is
    // serialised through JSON so Windows backslashes are escaped the same
    // way the CLI escapes them.
    let nested_config = nested.join("Cargo.toml").to_string_lossy().into_owned();
    let quoted = serde_json::to_string(&nested_config).unwrap();
    let expected_path = quoted.trim_matches('"').to_string();
    Command::cargo_bin("confy")
        .unwrap()
        .arg("scan")
        .arg(dir.path())
        .assert()
        .success()
        .stdout(contains(expected_path))
        .stdout(contains("\"root\""));

    // A clean tree passes `scan --check`.
    Command::cargo_bin("confy")
        .unwrap()
        .arg("scan")
        .arg("--check")
        .arg(dir.path())
        .assert()
        .success()
        .stdout(contains("agree"));

    // A directory disagreeing with itself fails with exit code 1.
    fs::write(
        nested.join("deno.json"),
        r#"{ "name": "lib", "version": "2.0" }"#,
    )
    .unwrap();
    Command::cargo_bin("confy")
        .unwrap()
        .arg("scan")
        .arg("--check")
        .arg(dir.path())
        .assert()
        .failure()
        .stderr(contains("metadata mismatch"));

    // An unknown root is an error (exit code 2).
    Command::cargo_bin("confy")
        .unwrap()
        .arg("scan")
        .arg(dir.path().join("missing"))
        .assert()
        .failure();
}

#[test]
fn binary_config_prints_typed_structs_for_all_kinds() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{ "name": "typed", "version": "1.2.3", "license": "MIT" }"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("deno.json"),
        r#"{ "tasks": { "check": "deno check" } }"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"typed\"\nversion = \"1.2.3\"\n\n[dependencies]\nserde = { version = \"1.0\", features = [\"derive\"] }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("pyproject.toml"),
        "[project]\nname = \"typed\"\nversion = \"1.2.3\"\ndependencies = [\"httpx>=0.27\"]\n",
    )
    .unwrap();

    // package.json: the typed output carries the schema-typed fields.
    Command::cargo_bin("confy")
        .unwrap()
        .arg("config")
        .arg(dir.path().join("package.json"))
        .assert()
        .success()
        .stdout(contains("\"name\": \"typed\""))
        .stdout(contains("\"version\": \"1.2.3\""));

    // deno.json: the tasks table round-trips through the typed struct.
    Command::cargo_bin("confy")
        .unwrap()
        .arg("config")
        .arg(dir.path().join("deno.json"))
        .assert()
        .success()
        .stdout(contains("deno check"));

    // Cargo.toml: a TOML document parsed through the typed serde API.
    Command::cargo_bin("confy")
        .unwrap()
        .arg("config")
        .arg(dir.path().join("Cargo.toml"))
        .assert()
        .success()
        .stdout(contains("\"serde\""));

    // pyproject.toml: PEP 621 tables through the typed serde API.
    Command::cargo_bin("confy")
        .unwrap()
        .arg("config")
        .arg(dir.path().join("pyproject.toml"))
        .assert()
        .success()
        .stdout(contains("httpx"));
}

#[test]
fn binary_config_toml_format_and_errors() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("package.json"), r#"{ "name": "typed" }"#).unwrap();

    // --format toml renders the typed document as TOML.
    Command::cargo_bin("confy")
        .unwrap()
        .arg("config")
        .arg(dir.path().join("package.json"))
        .arg("--format")
        .arg("toml")
        .assert()
        .success()
        .stdout(contains("name = \"typed\""));

    // An unknown config file kind is an error (exit 2).
    fs::write(dir.path().join("README.md"), "nope").unwrap();
    Command::cargo_bin("confy")
        .unwrap()
        .arg("config")
        .arg(dir.path().join("README.md"))
        .assert()
        .failure();

    // A missing file is an error (exit 2).
    Command::cargo_bin("confy")
        .unwrap()
        .arg("config")
        .arg(dir.path().join("missing.json"))
        .assert()
        .failure();

    // A parse failure is reported with exit code 2.
    fs::write(dir.path().join("package.json"), "{ nope").unwrap();
    Command::cargo_bin("confy")
        .unwrap()
        .arg("config")
        .arg(dir.path().join("package.json"))
        .assert()
        .failure()
        .stderr(contains("error:"));
}

// README §CLI usage: `$ confy config Cargo.toml` — "parse one config file
// through the typed, schema-generated structs". A real workspace-member
// manifest inherits its package fields from the workspace root with
// `field = { workspace = true }` — this crate's own Cargo.toml inherits
// version/authors/license/repository/keywords/categories that way, so the
// typed Cargo parser must accept it end to end through the binary.
#[test]
fn binary_config_parses_this_repos_workspace_member_manifest() {
    let manifest = format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR"));
    Command::cargo_bin("confy")
        .unwrap()
        .arg("config")
        .arg(&manifest)
        .assert()
        .success()
        .stdout(contains("confy-cli"))
        .stdout(contains("\"workspace\""));
}

#[test]
fn binary_schema_prints_json() {
    Command::cargo_bin("confy")
        .unwrap()
        .arg("schema")
        .arg("package")
        .assert()
        .success()
        .stdout(contains("JSON schema for NPM package.json files"));
    Command::cargo_bin("confy")
        .unwrap()
        .arg("schema")
        .arg("cargo")
        .assert()
        .success()
        .stdout(contains("TomlManifest"));
}
