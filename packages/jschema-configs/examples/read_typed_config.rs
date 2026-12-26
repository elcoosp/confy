//! Parse a `package.json` into the typify-generated typed struct and load
//! the same typed config through confique's layered [`Config`](confique::Config)
//! builder.
//!
//! This is the end-to-end consumer path of the generated API: the JSON
//! document is deserialized into the typed `ConfigRoot`, and the same
//! struct is loaded through confique's TOML file layer (confique's native
//! layered formats are TOML/YAML/JSON5), proving the generated structs and
//! the `confique` derive work with real input.
//!
//! Run with:
//!
//! ```text
//! cargo run -p confy-jschema-configs --example read_typed_config
//! ```

use std::fs;
use std::path::PathBuf;

use confy_jschema_configs::package::ConfigRoot;

/// The sample `package.json` deserialized through the typed serde API.
const SAMPLE_JSON: &str = r#"{
    "name": "confy-example",
    "version": "0.2.0",
    "license": "MIT",
    "description": "one typed config, two read paths"
}"#;

/// The same config in confique's layered TOML format.
const SAMPLE_TOML: &str = r#"name = "confy-example"
version = "0.2.0"
license = "MIT"
description = "one typed config, two read paths"
"#;

fn write_samples() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join("confy-example-typed-config");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("package.json"), SAMPLE_JSON)?;
    fs::write(dir.join("package.toml"), SAMPLE_TOML)?;
    Ok(dir)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = write_samples()?;

    // Direct serde deserialization into the typify-generated struct.
    let raw = fs::read_to_string(dir.join("package.json"))?;
    let typed: ConfigRoot = serde_json::from_str(&raw)?;
    println!(
        "typed name:    {}",
        typed.name.as_deref().map_or("<absent>", String::as_str)
    );
    println!(
        "typed version: {}",
        typed.version.as_deref().unwrap_or("<absent>")
    );
    println!(
        "typed license: {}",
        typed.license.as_deref().map_or("<absent>", String::as_str)
    );

    // The same typed config through confique's layered Config builder,
    // using the `confique::Config` derive the build script attaches to
    // `ConfigRoot`. The generated `ConfigRoot::builder()` is typify's
    // struct builder, so the trait method is called fully qualified to
    // get confique's `Builder<ConfigRoot>`.
    let layered = <ConfigRoot as confique::Config>::builder()
        .file(dir.join("package.toml"))
        .load()?;
    println!(
        "layered name:  {}",
        layered.name.as_deref().map_or("<absent>", String::as_str)
    );

    Ok(())
}
