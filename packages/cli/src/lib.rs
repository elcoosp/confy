//! `confy` command line interface: detect project config files, extract and
//! compare their metadata, scan whole repository trees recursively, parse
//! single files through the typed schema-generated config structs, and
//! print the embedded ecosystem JSON schemas.
//!
//! All logic lives in the library target so it is unit-testable; `main.rs`
//! is a thin wrapper around [`run`].
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, anyhow};
use clap::{Parser, Subcommand, ValueEnum};
use confy_jschema_configs::{
    CARGO_TOML_SCHEMA, DENO_JSON_SCHEMA, PACKAGE_JSON_SCHEMA, PYPROJECT_TOML_SCHEMA,
    cargo::ConfigRoot as CargoConfigRoot, deno::ConfigRoot as DenoConfigRoot,
    package::ConfigRoot as PackageConfigRoot, pyproject::ConfigRoot as PyprojectConfigRoot,
};
use confy_project_meta::{ConfigFile, MetadataError, ProjectMetadata};
use confy_project_tree::{ProjectTree, ScanOptions};

/// Embedded JSON schemas of the four ecosystems, served verbatim from the
/// `confy-jschema-configs` crate — the same payloads its typify codegen
/// consumes at build time.
const SCHEMA_PACKAGE: &str = PACKAGE_JSON_SCHEMA;
const SCHEMA_CARGO: &str = CARGO_TOML_SCHEMA;
const SCHEMA_DENO: &str = DENO_JSON_SCHEMA;
const SCHEMA_PYPROJECT: &str = PYPROJECT_TOML_SCHEMA;

/// Output format for the `meta` subcommand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// Pretty printed JSON (default).
    Json,
    /// Pretty printed TOML.
    Toml,
}

/// Config kind accepted by the `schema` subcommand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SchemaKind {
    /// npm `package.json` schema.
    Package,
    /// Rust `Cargo.toml` schema.
    Cargo,
    /// Deno `deno.json` schema.
    Deno,
    /// Python `pyproject.toml` schema.
    Pyproject,
}

impl SchemaKind {
    const fn schema(self) -> &'static str {
        match self {
            Self::Package => SCHEMA_PACKAGE,
            Self::Cargo => SCHEMA_CARGO,
            Self::Deno => SCHEMA_DENO,
            Self::Pyproject => SCHEMA_PYPROJECT,
        }
    }
}

/// One parsed config file with its path, as rendered by `confy meta`.
#[derive(serde::Serialize)]
struct MetaEntry {
    path: String,
    #[serde(flatten)]
    metadata: ProjectMetadata,
}

/// Root document of `confy meta` output.
#[derive(serde::Serialize)]
struct MetaOutput<'a> {
    configs: &'a [MetaEntry],
}

/// Detect project config files, extract and compare their metadata.
#[derive(Debug, Parser)]
#[command(
    name = "confy",
    version,
    about = "Detect project config files, extract and compare their metadata",
    after_help = "Exit codes: 0 success, 1 metadata mismatch, 2 error"
)]
pub struct Cli {
    /// Subcommand to execute.
    #[command(subcommand)]
    pub command: Command,
}

/// Available `confy` subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// List the config files detected in a directory.
    Detect {
        /// Directory to scan.
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// Print the normalised metadata of every detected config file.
    Meta {
        /// Directory to scan.
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Output format.
        #[arg(short, long, value_enum, default_value = "json")]
        format: Format,
    },
    /// Check that every detected config file agrees on its metadata.
    Check {
        /// Directory to scan.
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// Recursively scan a directory tree for config files and report the
    /// metadata of every project directory found.
    Scan {
        /// Root directory to scan recursively.
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Output format.
        #[arg(short, long, value_enum, default_value = "json")]
        format: Format,
        /// Also verify that the config files of every directory agree
        /// (exit 1 on any mismatch).
        #[arg(long)]
        check: bool,
        /// Also descend into hidden directories.
        #[arg(long)]
        include_hidden: bool,
        /// Maximum directory depth relative to the root.
        #[arg(long, default_value_t = 64)]
        max_depth: usize,
        /// Additional directory names to prune (repeatable).
        #[arg(long = "ignore", value_name = "NAME")]
        ignore: Vec<String>,
    },
    /// Print one of the embedded ecosystem JSON schemas.
    Schema {
        /// Ecosystem schema to print.
        kind: SchemaKind,
    },
    /// Parse one config file into the typed, schema-generated `ConfigRoot`
    /// of its ecosystem and print the typed document.
    Config {
        /// Config file to parse (`package.json`, `Cargo.toml`, `deno.json`
        /// or `pyproject.toml`; the kind is inferred from the file name).
        path: PathBuf,
        /// Output format.
        #[arg(short, long, value_enum, default_value = "json")]
        format: Format,
    },
}

/// Execute a parsed [`Cli`], returning the process exit code.
///
/// # Errors
///
/// Returns any I/O or serialisation error encountered while running the
/// selected subcommand.
pub fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    match cli.command {
        Command::Detect { dir } => detect(&dir),
        Command::Meta { dir, format } => meta(&dir, format),
        Command::Check { dir } => check(&dir),
        Command::Scan {
            dir,
            format,
            check,
            include_hidden,
            max_depth,
            ignore,
        } => scan(
            &dir,
            format,
            check,
            &ScanOptions::default()
                .with_max_depth(max_depth)
                .with_include_hidden(include_hidden)
                .with_extra_ignored_dirs(ignore),
        ),
        Command::Schema { kind } => {
            println!("{}", kind.schema());
            Ok(ExitCode::SUCCESS)
        }
        Command::Config { path, format } => config(&path, format),
    }
}

fn detect(dir: &Path) -> anyhow::Result<ExitCode> {
    let detected = ConfigFile::detect_all(dir);
    if detected.is_empty() {
        return Err(anyhow!("no config files found in {}", dir.display()));
    }
    for config in detected {
        println!("{config}");
    }
    Ok(ExitCode::SUCCESS)
}

fn meta(dir: &Path, format: Format) -> anyhow::Result<ExitCode> {
    let configs = ConfigFile::detect_all(dir);
    if configs.is_empty() {
        return Err(anyhow!("no config files found in {}", dir.display()));
    }
    let entries: Vec<MetaEntry> = configs
        .iter()
        .map(|config| {
            let metadata = ProjectMetadata::from_config(config)
                .with_context(|| format!("failed to parse {}", config.path().display()))?;
            Ok(MetaEntry {
                path: config.to_string(),
                metadata,
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    match format {
        Format::Json => println!(
            "{}",
            serde_json::to_string_pretty(&MetaOutput { configs: &entries })?
        ),
        Format::Toml => println!(
            "{}",
            toml::to_string_pretty(&MetaOutput { configs: &entries })?
        ),
    }
    Ok(ExitCode::SUCCESS)
}

fn check(dir: &Path) -> anyhow::Result<ExitCode> {
    match ProjectMetadata::check_config_files_equality(dir) {
        Ok(()) => {
            println!("all config files in {} agree", dir.display());
            Ok(ExitCode::SUCCESS)
        }
        Err(MetadataError::NoFilesFound) => {
            Err(anyhow!("no config files found in {}", dir.display()))
        }
        Err(MetadataError::Mismatch { path, mismatches }) => {
            eprintln!("metadata mismatch in {path}:");
            for mismatch in mismatches {
                eprintln!("  - {mismatch}");
            }
            Ok(ExitCode::from(1))
        }
        Err(error) => Err(error.into()),
    }
}

fn scan(
    dir: &Path,
    format: Format,
    check: bool,
    options: &ScanOptions,
) -> anyhow::Result<ExitCode> {
    let tree = ProjectTree::scan(dir, options)?;
    if tree.groups.is_empty() && tree.issues.is_empty() {
        return Err(anyhow!("no config files found in {}", dir.display()));
    }
    if !tree.issues.is_empty() {
        for issue in &tree.issues {
            eprintln!("warning: {issue}");
        }
    }
    match format {
        Format::Json => println!("{}", serde_json::to_string_pretty(&tree)?),
        Format::Toml => println!("{}", toml::to_string_pretty(&tree)?),
    }
    if check {
        let mismatches = tree.check_group_consistency();
        if !mismatches.is_empty() {
            for mismatch in &mismatches {
                eprintln!("{mismatch}");
            }
            return Ok(ExitCode::from(1));
        }
        println!("all {} project groups agree", tree.groups.len());
    }
    Ok(ExitCode::SUCCESS)
}

/// Parse one config file into the typify-generated typed `ConfigRoot`
/// structs of `confy-jschema-configs` and print the typed document.
///
/// The kind is inferred from the final path component, mirroring
/// [`ConfigFile::from_path`]; JSON documents (`package.json`, `deno.json`)
/// go through `serde_json`, TOML documents (`Cargo.toml`,
/// `pyproject.toml`) through `toml`.
fn config(path: &Path, format: Format) -> anyhow::Result<ExitCode> {
    let contents = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    match file_name.as_ref() {
        "package.json" => {
            let typed =
                serde_json::from_str::<PackageConfigRoot>(&contents).with_context(|| {
                    format!(
                        "failed to parse {} as the typed package.json config",
                        path.display()
                    )
                })?;
            print_typed(&typed, format)?;
        }
        "deno.json" => {
            let typed = serde_json::from_str::<DenoConfigRoot>(&contents).with_context(|| {
                format!(
                    "failed to parse {} as the typed deno.json config",
                    path.display()
                )
            })?;
            print_typed(&typed, format)?;
        }
        "Cargo.toml" => {
            let typed = toml::from_str::<CargoConfigRoot>(&contents).with_context(|| {
                format!(
                    "failed to parse {} as the typed Cargo.toml config",
                    path.display()
                )
            })?;
            print_typed(&typed, format)?;
        }
        "pyproject.toml" => {
            let typed = toml::from_str::<PyprojectConfigRoot>(&contents).with_context(|| {
                format!(
                    "failed to parse {} as the typed pyproject.toml config",
                    path.display()
                )
            })?;
            print_typed(&typed, format)?;
        }
        other => {
            return Err(anyhow!(
                "unknown config file kind: {} (expected package.json, \
                 Cargo.toml, deno.json or pyproject.toml, got {other:?})",
                path.display()
            ));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Render one typed config document in the selected output format.
fn print_typed<T: serde::Serialize>(typed: &T, format: Format) -> anyhow::Result<()> {
    match format {
        Format::Json => println!("{}", serde_json::to_string_pretty(typed)?),
        Format::Toml => println!("{}", toml::to_string_pretty(typed)?),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn write_pkg(dir: &Path, name: &str, version: &str) {
        fs::write(
            dir.join("package.json"),
            format!(r#"{{ "name": "{name}", "version": "{version}" }}"#),
        )
        .unwrap();
    }

    #[test]
    fn detect_lists_and_errors_on_empty() {
        let dir = tempdir().unwrap();
        write_pkg(dir.path(), "x", "1.0");
        let cli = Cli::try_parse_from(["confy", "detect", dir.path().to_str().unwrap()]).unwrap();
        let output = run(cli).unwrap();
        assert_eq!(output, ExitCode::SUCCESS);

        let empty = tempdir().unwrap();
        let cli = Cli::try_parse_from(["confy", "detect", empty.path().to_str().unwrap()]).unwrap();
        assert!(run(cli).is_err());
    }

    #[test]
    fn meta_prints_json_and_toml() {
        let dir = tempdir().unwrap();
        write_pkg(dir.path(), "x", "1.0");
        for format in ["json", "toml"] {
            let cli = Cli::try_parse_from([
                "confy",
                "meta",
                dir.path().to_str().unwrap(),
                "--format",
                format,
            ])
            .unwrap();
            assert_eq!(run(cli).unwrap(), ExitCode::SUCCESS);
        }
        let empty = tempdir().unwrap();
        let cli = Cli::try_parse_from(["confy", "meta", empty.path().to_str().unwrap()]).unwrap();
        assert!(run(cli).is_err());
    }

    #[test]
    fn meta_reports_parse_errors() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("package.json"), "{ nope").unwrap();
        let cli = Cli::try_parse_from(["confy", "meta", dir.path().to_str().unwrap()]).unwrap();
        assert!(run(cli).is_err());
    }

    #[test]
    fn check_exit_codes() {
        let dir = tempdir().unwrap();
        write_pkg(dir.path(), "x", "1.0");
        let cli = Cli::try_parse_from(["confy", "check", dir.path().to_str().unwrap()]).unwrap();
        assert_eq!(run(cli).unwrap(), ExitCode::SUCCESS);

        fs::write(
            dir.path().join("deno.json"),
            r#"{ "name": "x", "version": "2.0" }"#,
        )
        .unwrap();
        let cli = Cli::try_parse_from(["confy", "check", dir.path().to_str().unwrap()]).unwrap();
        assert_eq!(run(cli).unwrap(), ExitCode::from(1));

        let empty = tempdir().unwrap();
        let cli = Cli::try_parse_from(["confy", "check", empty.path().to_str().unwrap()]).unwrap();
        assert!(run(cli).is_err());
    }

    #[test]
    fn check_reports_parse_errors() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("package.json"), "{ nope").unwrap();
        let cli = Cli::try_parse_from(["confy", "check", dir.path().to_str().unwrap()]).unwrap();
        assert!(run(cli).is_err());
    }

    #[test]
    fn schema_prints_each_kind() {
        for kind in ["package", "cargo", "deno", "pyproject"] {
            let cli = Cli::try_parse_from(["confy", "schema", kind]).unwrap();
            assert_eq!(run(cli).unwrap(), ExitCode::SUCCESS);
        }
        assert!(Cli::try_parse_from(["confy", "schema", "nope"]).is_err());
    }

    // README §Why confy: "Ship a single static CLI that bundles all of the
    // above." The `schema` payloads must therefore be the public constants
    // of `confy-jschema-configs`, not a private copy of the schema files.
    #[test]
    fn schema_payloads_are_the_jschema_configs_public_consts() {
        assert_eq!(SchemaKind::Package.schema(), PACKAGE_JSON_SCHEMA);
        assert_eq!(SchemaKind::Cargo.schema(), CARGO_TOML_SCHEMA);
        assert_eq!(SchemaKind::Deno.schema(), DENO_JSON_SCHEMA);
        assert_eq!(SchemaKind::Pyproject.schema(), PYPROJECT_TOML_SCHEMA);
    }

    #[test]
    fn scan_prints_json_and_toml_reports() {
        let dir = tempdir().unwrap();
        write_pkg(dir.path(), "x", "1.0");
        for format in ["json", "toml"] {
            let cli = Cli::try_parse_from([
                "confy",
                "scan",
                dir.path().to_str().unwrap(),
                "--format",
                format,
            ])
            .unwrap();
            assert_eq!(run(cli).unwrap(), ExitCode::SUCCESS);
        }
    }

    #[test]
    fn scan_empty_dir_is_an_error() {
        let dir = tempdir().unwrap();
        let cli = Cli::try_parse_from(["confy", "scan", dir.path().to_str().unwrap()]).unwrap();
        assert!(run(cli).is_err());
    }

    #[test]
    fn scan_missing_root_is_an_error() {
        let dir = tempdir().unwrap();
        let missing = dir.path().join("missing");
        let cli = Cli::try_parse_from(["confy", "scan", missing.to_str().unwrap()]).unwrap();
        assert!(run(cli).is_err());
    }

    #[test]
    fn scan_warns_about_parse_issues_and_succeeds() {
        let dir = tempdir().unwrap();
        write_pkg(dir.path(), "x", "1.0");
        // A broken file does not abort the scan: it is reported as a
        // warning on stderr while the report still prints.
        fs::write(dir.path().join("Cargo.toml"), "[[[ nope").unwrap();
        let cli = Cli::try_parse_from(["confy", "scan", dir.path().to_str().unwrap()]).unwrap();
        assert_eq!(run(cli).unwrap(), ExitCode::SUCCESS);
    }

    #[test]
    fn scan_check_exit_codes() {
        let dir = tempdir().unwrap();
        write_pkg(dir.path(), "x", "1.0");
        let cli = Cli::try_parse_from(["confy", "scan", "--check", dir.path().to_str().unwrap()])
            .unwrap();
        assert_eq!(run(cli).unwrap(), ExitCode::SUCCESS);

        // A nested directory disagreeing with itself triggers exit 1.
        let nested = dir.path().join("nested");
        fs::create_dir_all(&nested).unwrap();
        fs::write(
            nested.join("package.json"),
            r#"{ "name": "x", "version": "1.0" }"#,
        )
        .unwrap();
        fs::write(
            nested.join("deno.json"),
            r#"{ "name": "x", "version": "2.0" }"#,
        )
        .unwrap();
        let cli = Cli::try_parse_from(["confy", "scan", "--check", dir.path().to_str().unwrap()])
            .unwrap();
        assert_eq!(run(cli).unwrap(), ExitCode::from(1));
    }

    #[test]
    fn scan_options_flags_prune_and_include_dirs() {
        let dir = tempdir().unwrap();
        write_pkg(dir.path(), "root", "1.0");

        // An extra ignored directory hides its own disagreeing configs.
        let vendor = dir.path().join("vendor");
        fs::create_dir_all(&vendor).unwrap();
        write_pkg(&vendor, "vendor", "1.0");
        fs::write(
            vendor.join("deno.json"),
            r#"{ "name": "vendor", "version": "2.0" }"#,
        )
        .unwrap();
        let cli = Cli::try_parse_from(["confy", "scan", "--check", dir.path().to_str().unwrap()])
            .unwrap();
        assert_eq!(run(cli).unwrap(), ExitCode::from(1));
        let cli = Cli::try_parse_from([
            "confy",
            "scan",
            "--check",
            "--ignore",
            "vendor",
            dir.path().to_str().unwrap(),
        ])
        .unwrap();
        assert_eq!(run(cli).unwrap(), ExitCode::SUCCESS);

        // Hidden directories are skipped by default and included on request.
        let hidden = dir.path().join(".hidden");
        fs::create_dir_all(&hidden).unwrap();
        write_pkg(&hidden, "hidden", "1.0");
        fs::write(
            hidden.join("deno.json"),
            r#"{ "name": "hidden", "version": "2.0" }"#,
        )
        .unwrap();
        let cli = Cli::try_parse_from([
            "confy",
            "scan",
            "--check",
            "--ignore",
            "vendor",
            dir.path().to_str().unwrap(),
        ])
        .unwrap();
        assert_eq!(run(cli).unwrap(), ExitCode::SUCCESS);
        let cli = Cli::try_parse_from([
            "confy",
            "scan",
            "--check",
            "--ignore",
            "vendor",
            "--include-hidden",
            dir.path().to_str().unwrap(),
        ])
        .unwrap();
        assert_eq!(run(cli).unwrap(), ExitCode::from(1));

        // Depth limiting prunes nested groups.
        let deep = dir.path().join("a").join("b");
        fs::create_dir_all(&deep).unwrap();
        write_pkg(&deep, "deep", "1.0");
        fs::write(
            deep.join("deno.json"),
            r#"{ "name": "deep", "version": "2.0" }"#,
        )
        .unwrap();
        let cli = Cli::try_parse_from([
            "confy",
            "scan",
            "--check",
            "--ignore",
            "vendor",
            "--max-depth",
            "1",
            dir.path().to_str().unwrap(),
        ])
        .unwrap();
        assert_eq!(run(cli).unwrap(), ExitCode::SUCCESS);
        let cli = Cli::try_parse_from([
            "confy",
            "scan",
            "--check",
            "--ignore",
            "vendor",
            "--max-depth",
            "2",
            dir.path().to_str().unwrap(),
        ])
        .unwrap();
        assert_eq!(run(cli).unwrap(), ExitCode::from(1));
    }

    // README §Why confy: "Ship a single static CLI that bundles all of the
    // above" — the typed, schema-generated `ConfigRoot` structs of every
    // ecosystem are reachable through the `config` subcommand, for both the
    // JSON (package.json / deno.json) and TOML (Cargo.toml /
    // pyproject.toml) document families.
    #[test]
    fn config_prints_typed_documents_of_all_kinds() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{ "name": "typed", "version": "1.2.3" }"#,
        )
        .unwrap();
        fs::write(
            dir.path().join("deno.json"),
            r#"{ "tasks": { "check": "deno check" } }"#,
        )
        .unwrap();
        fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"typed\"\nversion = \"1.2.3\"\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("pyproject.toml"),
            "[project]\nname = \"typed\"\nversion = \"1.2.3\"\n",
        )
        .unwrap();

        for file_name in ["package.json", "deno.json", "Cargo.toml", "pyproject.toml"] {
            let cli = Cli::try_parse_from([
                "confy",
                "config",
                dir.path().join(file_name).to_str().unwrap(),
            ])
            .unwrap();
            assert_eq!(run(cli).unwrap(), ExitCode::SUCCESS, "json of {file_name}");

            let cli = Cli::try_parse_from([
                "confy",
                "config",
                dir.path().join(file_name).to_str().unwrap(),
                "--format",
                "toml",
            ])
            .unwrap();
            assert_eq!(run(cli).unwrap(), ExitCode::SUCCESS, "toml of {file_name}");
        }
    }

    #[test]
    fn config_reports_read_parse_and_kind_errors() {
        let dir = tempdir().unwrap();

        // Missing file.
        let cli = Cli::try_parse_from([
            "confy",
            "config",
            dir.path().join("missing.json").to_str().unwrap(),
        ])
        .unwrap();
        assert!(run(cli).is_err());

        // Invalid JSON content for a JSON kind.
        fs::write(dir.path().join("package.json"), "{ nope").unwrap();
        let cli = Cli::try_parse_from([
            "confy",
            "config",
            dir.path().join("package.json").to_str().unwrap(),
        ])
        .unwrap();
        assert!(run(cli).is_err());

        // Invalid JSON content for the second JSON kind.
        fs::write(dir.path().join("deno.json"), "{ nope").unwrap();
        let cli = Cli::try_parse_from([
            "confy",
            "config",
            dir.path().join("deno.json").to_str().unwrap(),
        ])
        .unwrap();
        assert!(run(cli).is_err());

        // Invalid TOML content for a TOML kind.
        fs::write(dir.path().join("Cargo.toml"), "[[[ nope").unwrap();
        let cli = Cli::try_parse_from([
            "confy",
            "config",
            dir.path().join("Cargo.toml").to_str().unwrap(),
        ])
        .unwrap();
        assert!(run(cli).is_err());

        // Invalid TOML content for the second TOML kind.
        fs::write(dir.path().join("pyproject.toml"), "[[[ nope").unwrap();
        let cli = Cli::try_parse_from([
            "confy",
            "config",
            dir.path().join("pyproject.toml").to_str().unwrap(),
        ])
        .unwrap();
        assert!(run(cli).is_err());

        // Unknown config file kind.
        fs::write(dir.path().join("README.md"), "nope").unwrap();
        let cli = Cli::try_parse_from([
            "confy",
            "config",
            dir.path().join("README.md").to_str().unwrap(),
        ])
        .unwrap();
        assert!(run(cli).is_err());
    }
}
