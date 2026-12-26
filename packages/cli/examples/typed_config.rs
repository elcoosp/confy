//! Parse config files through the typed, schema-generated `ConfigRoot`
//! structs — the library path behind the `confy config` subcommand.
//!
//! The example writes a minimal `package.json` and `Cargo.toml` into a
//! scratch directory, then drives [`confy_cli::run`] exactly the way the
//! binary does: the parsed [`Cli`](confy_cli::Cli) selects the `config`
//! subcommand, the file is deserialized into the typify-generated typed
//! struct of its ecosystem, and the typed document is printed as JSON.
//!
//! Run with:
//!
//! ```text
//! cargo run -p confy-cli --example typed_config
//! ```

use std::fs;
use std::path::PathBuf;

use confy_cli::{Cli, Command, Format, run};

fn main() -> std::process::ExitCode {
    // Scratch documents of both document families: JSON (package.json)
    // and TOML (Cargo.toml).
    let dir = std::env::temp_dir().join("confy-example-typed-config");
    fs::create_dir_all(&dir).expect("scratch directory is creatable");
    let package = write(
        dir.join("package.json"),
        r#"{ "name": "confy-example", "version": "0.2.0" }"#,
    );
    let cargo = write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"confy-example\"\nversion = \"0.2.0\"\n",
    );

    for path in [package, cargo] {
        println!("typed parse of {}:", path.display());
        let cli = Cli {
            command: Command::Config {
                path,
                format: Format::Json,
            },
        };
        let code = run(cli).expect("the typed parse succeeds");
        if code != std::process::ExitCode::SUCCESS {
            return code;
        }
    }
    std::process::ExitCode::SUCCESS
}

/// Write `contents` to `path` and return the path for error messages.
fn write(path: PathBuf, contents: &str) -> PathBuf {
    fs::write(&path, contents)
        .unwrap_or_else(|error| panic!("failed to write {}: {error}", path.display()));
    path
}
