//! `init`, `schema` and `migrate`: Project lifecycle and versioning.

use std::process::ExitCode;

use kpdb_core::lifecycle::{self, InitOptions};
use kpdb_core::migrate::{self, Mode};
use kpdb_core::model::DIALECTS;
use kpdb_core::project::CURRENT_FORMAT_VERSION;
use kpdb_core::schema;
use serde::Serialize;

use crate::{exit, print_diagnostics, print_json, Common, EXIT_ERRORS, EXIT_OK};

#[derive(clap::Args)]
pub struct InitArgs {
    /// Project name recorded in the manifest.
    #[arg(long)]
    name: Option<String>,
    /// Target Dialect; repeat for several.
    #[arg(long = "dialect", value_parser = DIALECTS.to_vec())]
    dialects: Vec<String>,
    #[command(flatten)]
    common: Common,
}

#[derive(clap::Args)]
pub struct SchemaArgs {
    /// Format version to print the schema for (default: the current one).
    #[arg(long)]
    version: Option<u32>,
}

#[derive(clap::Args)]
pub struct MigrateArgs {
    /// Show pending changes without writing anything.
    #[arg(long)]
    check: bool,
    #[command(flatten)]
    common: Common,
}

#[derive(Serialize)]
struct InitOk<'a> {
    ok: bool,
    format_version: u32,
    written: &'a [String],
}

pub fn init(args: InitArgs) -> ExitCode {
    let opts = InitOptions {
        name: args.name,
        dialects: args.dialects,
    };
    match lifecycle::init(&args.common.project, &opts) {
        Ok(report) => {
            if args.common.json {
                print_json(InitOk {
                    ok: true,
                    format_version: CURRENT_FORMAT_VERSION,
                    written: &report.written,
                });
            } else {
                println!("Created a Project (format_version {CURRENT_FORMAT_VERSION})");
                for f in &report.written {
                    println!("  wrote {f}");
                }
            }
            exit(EXIT_OK)
        }
        Err(d) => {
            print_diagnostics(&[d], args.common.json, false);
            exit(EXIT_ERRORS)
        }
    }
}

pub fn schema(args: SchemaArgs) -> ExitCode {
    let version = args.version.unwrap_or(CURRENT_FORMAT_VERSION);
    match schema::schema_for(version) {
        Some(s) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&s).expect("serialisable")
            );
            exit(EXIT_OK)
        }
        None => {
            let mut d = lifecycle::lifecycle_diag(
                lifecycle::codes::UNKNOWN_SCHEMA_VERSION,
                format!(
                    "no schema for format_version {version}; this kpdb knows versions 1 to {CURRENT_FORMAT_VERSION}"
                ),
            );
            d.file = None;
            print_diagnostics(&[d], false, false);
            exit(EXIT_ERRORS)
        }
    }
}

#[derive(Serialize)]
struct ChangeJson {
    file: String,
    diff: Vec<String>,
}

#[derive(Serialize)]
struct MigrateOk {
    ok: bool,
    from: u32,
    to: u32,
    check: bool,
    written: bool,
    steps: Vec<String>,
    changes: Vec<ChangeJson>,
}

pub fn migrate(args: MigrateArgs) -> ExitCode {
    let mode = if args.check { Mode::Check } else { Mode::Apply };
    let report = match migrate::migrate(&args.common.project, &migrate::registry(), mode) {
        Ok(r) => r,
        Err(diags) => {
            print_diagnostics(&diags, args.common.json, false);
            return exit(EXIT_ERRORS);
        }
    };
    if args.common.json {
        print_json(MigrateOk {
            ok: true,
            from: report.from,
            to: report.to,
            check: args.check,
            written: report.written,
            steps: report.steps.clone(),
            changes: report
                .changes
                .iter()
                .map(|c| ChangeJson {
                    file: c.file.clone(),
                    diff: c.diff(),
                })
                .collect(),
        });
        return exit(EXIT_OK);
    }
    if report.from == report.to {
        println!(
            "Project is at format_version {}; nothing to migrate",
            report.from
        );
        return exit(EXIT_OK);
    }
    println!("Migrating format_version {} to {}", report.from, report.to);
    for s in &report.steps {
        println!("  step: {s}");
    }
    for c in &report.changes {
        println!("  {}", c.file);
        for line in c.diff() {
            println!("    {line}");
        }
    }
    if report.written {
        println!("Migrated {} file(s)", report.changes.len());
    } else {
        println!("Check only: nothing was written");
    }
    exit(EXIT_OK)
}
