#![doc = document_features::document_features!()]

/// The official npm `package.json` JSON schema, embedded verbatim from the
/// `schemas/package.json` file at the crate root.
///
/// This is the same file the [package](package) module's structs are
/// generated from at build time and the payload printed by
/// `confy schema package`.
pub const PACKAGE_JSON_SCHEMA: &str = include_str!("../schemas/package.json");

/// The official `Cargo.toml` JSON schema, embedded verbatim from the
/// `schemas/cargo.json` file at the crate root.
///
/// This is the same file the [cargo](cargo) module's structs are generated
/// from at build time and the payload printed by `confy schema cargo`.
pub const CARGO_TOML_SCHEMA: &str = include_str!("../schemas/cargo.json");

/// The official Deno `deno.json` JSON schema, embedded verbatim from the
/// `schemas/deno.json` file at the crate root.
///
/// This is the same file the [deno](deno) module's structs are generated
/// from at build time and the payload printed by `confy schema deno`.
pub const DENO_JSON_SCHEMA: &str = include_str!("../schemas/deno.json");

/// The official `pyproject.toml` JSON schema, embedded verbatim from the
/// `schemas/pyproject.json` file at the crate root.
///
/// This is the same file the [pyproject](pyproject) module's structs are
/// generated from at build time and the payload printed by
/// `confy schema pyproject`.
pub const PYPROJECT_TOML_SCHEMA: &str = include_str!("../schemas/pyproject.json");

#[cfg(feature = "pyproject")]
/// `pyproject.toml` [Config](confique::Config) feature enablable, entry point at [pyproject `ConfigRoot`](pyproject::ConfigRoot)
pub mod pyproject {
    include!(concat!(env!("OUT_DIR"), "/pyproject.rs"));
}
#[cfg(feature = "deno")]
/// `deno.json` [Config](confique::Config) feature enablable, entry point at [deno `ConfigRoot`](deno::ConfigRoot)
pub mod deno {
    include!(concat!(env!("OUT_DIR"), "/deno.rs"));
}
#[cfg(feature = "package")]
/// `package.json` [Config](confique::Config) feature enablable, entry point at [package `ConfigRoot`](package::ConfigRoot)
pub mod package {
    include!(concat!(env!("OUT_DIR"), "/package.rs"));
}
#[cfg(feature = "cargo")]
/// `Cargo.toml` [Config](confique::Config) feature enablable, entry point at [cargo `ConfigRoot`](cargo::ConfigRoot)

pub mod cargo {
    include!(concat!(env!("OUT_DIR"), "/cargo.rs"));
}

#[cfg(test)]
mod tests;
