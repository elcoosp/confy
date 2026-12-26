//! Benchmarks for the typify-generated typed config parsing.
//!
//! Each benchmark deserializes a realistic document of one ecosystem
//! through the generated `ConfigRoot` serde API — the same path the
//! `confy config` subcommand exercises — so the schema-derived structs
//! stay benchmarked like the rest of the pipeline.

use std::hint::black_box;

use confy_jschema_configs::{
    cargo::ConfigRoot as CargoConfigRoot, deno::ConfigRoot as DenoConfigRoot,
    package::ConfigRoot as PackageConfigRoot, pyproject::ConfigRoot as PyprojectConfigRoot,
};
use criterion::Criterion;

/// A realistic `package.json` document: metadata plus dependency tables.
const PACKAGE_JSON: &str = r#"{
    "name": "@scope/bench",
    "version": "1.2.3",
    "description": "a realistic package document",
    "license": "MIT",
    "keywords": ["bench", "typed"],
    "dependencies": { "serde": "^1.0.0", "left-pad": "1.3.0" },
    "scripts": { "build": "echo build", "test": "echo test" }
}"#;

/// A realistic `deno.json` document: tasks plus import specifiers.
const DENO_JSON: &str = r#"{
    "tasks": { "check": "deno check", "fmt": "deno fmt" },
    "imports": { "std-path": "jsr:@std/path@^1.0.0", "react": "npm:react@^18.0.0" }
}"#;

/// A realistic `Cargo.toml` manifest: metadata plus mixed dependencies,
/// profile knobs of every accepted shape and a workspace-inherited field.
const CARGO_TOML: &str = "[package]\n\
name = \"bench-crate\"\n\
version = \"1.2.3\"\n\
license = \"MIT\"\n\
authors = { workspace = true }\n\
\n\
[dependencies]\n\
serde = { version = \"1.0\", features = [\"derive\"] }\n\
sibling = { path = \"../sibling\" }\n\
\n\
[profile.release]\n\
opt-level = 3\n\
debug = 1\n\
\n\
[profile.dev]\n\
opt-level = \"s\"\n\
debug = \"full\"\n";

/// A realistic `pyproject.toml` document: PEP 621 project table.
const PYPROJECT_TOML: &str = "[project]\n\
name = \"bench-py\"\n\
version = \"1.2.3\"\n\
license = \"MIT\"\n\
dependencies = [\"httpx>=0.27\", \"stringcase~=1.2.0\"]\n";

/// Deserialize the four documents through the typed serde API.
fn parse_typed_documents() {
    let package: PackageConfigRoot = serde_json::from_str(PACKAGE_JSON).unwrap();
    let deno: DenoConfigRoot = serde_json::from_str(DENO_JSON).unwrap();
    let cargo: CargoConfigRoot = toml::from_str(CARGO_TOML).unwrap();
    let pyproject: PyprojectConfigRoot = toml::from_str(PYPROJECT_TOML).unwrap();
    let _ = (
        black_box(package),
        black_box(deno),
        black_box(cargo),
        black_box(pyproject),
    );
}

fn bench_typed_parse(c: &mut Criterion) {
    c.bench_function("typed-parse/four-ecosystem-documents", |b| {
        b.iter(parse_typed_documents)
    });
}

fn main() {
    // Hand-rolled equivalent of `criterion_group!` + `criterion_main!`: the
    // macro generates an undocumented `pub fn benches` that the workspace
    // `missing_docs` lint would flag, so the bench functions are invoked
    // directly instead.
    let mut criterion = Criterion::default().configure_from_args();
    bench_typed_parse(&mut criterion);
}
