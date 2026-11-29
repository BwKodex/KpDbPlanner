use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use kpdb_core::diagnostic::code;
use kpdb_core::view::{FieldView, Listing, Shown};
use kpdb_core::{Diagnostic, Opened, Project, Severity};
use serde::Serialize;

/// Version of the `--json` output shape. Independent of the Project's
/// format_version; bump it only for breaking changes to the JSON.
const JSON_SCHEMA_VERSION: u32 = 1;

/// Exit codes: 0 ok, 1 errors found, 2 usage (clap's own usage-error code).
const EXIT_OK: u8 = 0;
const EXIT_ERRORS: u8 = 1;

#[derive(Parser)]
#[command(name = "kpdb", version, about = "KpDbPlanner command-line tool")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Args)]
struct Common {
    /// Project folder or manifest file.
    #[arg(long, short = 'p', default_value = ".", global = true)]
    project: PathBuf,
    /// Machine-readable output.
    #[arg(long, global = true)]
    json: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Check a Project and report Diagnostics.
    Validate(#[command(flatten)] Common),
    /// List the Groups and Objects of a Project.
    List(#[command(flatten)] Common),
    /// Show one Object, Group or Field (`table.field`) by Id.
    Show {
        id: String,
        #[command(flatten)]
        common: Common,
    },
}

#[derive(Serialize)]
struct Envelope<T: Serialize> {
    schema_version: u32,
    #[serde(flatten)]
    body: T,
}

#[derive(Serialize)]
struct Failure<'a> {
    ok: bool,
    diagnostics: &'a [Diagnostic],
}

fn print_json<T: Serialize>(body: T) {
    let env = Envelope {
        schema_version: JSON_SCHEMA_VERSION,
        body,
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&env).expect("serialisable")
    );
}

fn print_diagnostics(diags: &[Diagnostic], json: bool, ok: bool) {
    if json {
        print_json(Failure {
            ok,
            diagnostics: diags,
        });
    } else {
        for d in diags {
            print!("{}", d.render());
        }
    }
}

fn exit(code: u8) -> ExitCode {
    ExitCode::from(code)
}

/// Open a Project for a read command; on errors report them and return None.
fn open_clean(common: &Common) -> Option<(Project, Vec<Diagnostic>)> {
    let Opened {
        project,
        diagnostics,
    } = kpdb_core::open(&common.project);
    match project {
        Some(p) if !diagnostics.iter().any(Diagnostic::is_error) => Some((p, diagnostics)),
        _ => {
            print_diagnostics(&diagnostics, common.json, false);
            None
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Validate(common) => {
            let opened = kpdb_core::open(&common.project);
            let ok = !opened.has_errors();
            if common.json {
                print_json(Failure {
                    ok,
                    diagnostics: &opened.diagnostics,
                });
            } else if opened.diagnostics.is_empty() {
                println!("OK: no problems found");
            } else {
                print_diagnostics(&opened.diagnostics, false, ok);
            }
            exit(if ok { EXIT_OK } else { EXIT_ERRORS })
        }
        Command::List(common) => {
            let Some((project, _warnings)) = open_clean(&common) else {
                return exit(EXIT_ERRORS);
            };
            let listing = project.list();
            if common.json {
                print_json(listing);
            } else {
                print_listing(&listing);
            }
            exit(EXIT_OK)
        }
        Command::Show { id, common } => {
            let Some((project, _warnings)) = open_clean(&common) else {
                return exit(EXIT_ERRORS);
            };
            match project.show(&id) {
                Some(shown) => {
                    if common.json {
                        print_json(shown);
                    } else {
                        print_shown(&shown);
                    }
                    exit(EXIT_OK)
                }
                None => {
                    let d = Diagnostic {
                        severity: Severity::Error,
                        code: code::UNKNOWN_ID,
                        message: format!("no Object, Group or Field with Id `{id}`"),
                        file: Some(project.file.clone()),
                        line: None,
                        id_path: Some(id),
                    };
                    print_diagnostics(&[d], common.json, false);
                    exit(EXIT_ERRORS)
                }
            }
        }
    }
}

fn print_listing(l: &Listing) {
    println!("Groups");
    for g in &l.groups {
        let mut depth = 0;
        let mut parent = g.parent.as_deref();
        while let Some(p) = parent {
            depth += 1;
            parent = l
                .groups
                .iter()
                .find(|x| x.id == p)
                .and_then(|x| x.parent.as_deref());
        }
        println!("{}{}  {}", "  ".repeat(depth + 1), g.id, g.display_name);
    }
    println!("Objects");
    for o in &l.objects {
        println!(
            "  {}  {}  {}  [{}]",
            o.kind,
            o.id,
            o.display_name,
            o.group.as_deref().unwrap_or("(root)")
        );
    }
}

fn nullability(f: &FieldView) -> String {
    let mut s = if f.nullable { "null" } else { "not null" }.to_string();
    if f.identity {
        s.push_str("  identity");
    }
    s
}

fn print_shown(s: &Shown) {
    match s {
        Shown::Table(t) => {
            println!("table {}", t.id);
            println!("  display name: {}", t.display_name);
            println!("  db name: {}", t.db_name);
            println!("  group: {}", t.group.as_deref().unwrap_or("(root)"));
            if let Some(c) = &t.comment {
                println!("  comment: {c}");
            }
            println!("  primary key: {}", t.primary_key.join(", "));
            println!("  fields:");
            for f in &t.fields {
                println!("    {}  {}  {}", f.id, f.type_label(), nullability(f));
            }
            if !t.foreign_keys.is_empty() {
                println!("  foreign keys:");
                for k in &t.foreign_keys {
                    println!(
                        "    {}  ({}) -> {}({})",
                        k.id,
                        k.fields.join(", "),
                        k.references,
                        k.references_fields.join(", ")
                    );
                }
            }
        }
        Shown::Group(g) => {
            println!("group {}", g.id);
            println!("  display name: {}", g.display_name);
            println!("  parent: {}", g.parent.as_deref().unwrap_or("(root)"));
            if let Some(c) = &g.comment {
                println!("  comment: {c}");
            }
            println!("  groups: {}", g.groups.join(", "));
            println!("  objects: {}", g.objects.join(", "));
        }
        Shown::Field(f) => {
            println!("field {}", f.id);
            println!("  type: {}", f.field.type_label());
            println!("  {}", nullability(&f.field));
        }
    }
}
