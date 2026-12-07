mod django_cmd;
mod ef_import;
mod import_cmd;
mod live;

use std::path::PathBuf;
use std::process::ExitCode;

mod layout_cmd;
mod lifecycle;
mod skill_cmd;
mod sync_cmd;

use clap::{Parser, Subcommand};
use kpdb_core::convert::{ConvertError, Storage};
use kpdb_core::diagnostic::code;
use kpdb_core::model::{Literal, ObjectKind};
use kpdb_core::view::{DefaultView, FieldView, Head, Listing, Shown};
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
    List {
        /// Only list Objects of this kind.
        #[arg(long, value_parser = ObjectKind::ALL.map(ObjectKind::as_str))]
        kind: Option<String>,
        #[command(flatten)]
        common: Common,
    },
    /// Convert a Project between single-file and split storage, in place.
    Convert {
        /// The storage form to convert to.
        #[arg(long, value_parser = ["split", "single"])]
        to: String,
        #[command(flatten)]
        common: Common,
    },
    /// Create a new Project in the Project folder.
    Init(lifecycle::InitArgs),
    /// Print the JSON Schema of the Project file format.
    Schema(lifecycle::SchemaArgs),
    /// Upgrade a Project to the current format version.
    Migrate(lifecycle::MigrateArgs),
    /// Show one Object, Group or Field (`table.field`) by Id.
    Show {
        id: String,
        #[command(flatten)]
        common: Common,
    },
    /// Import a Source (SQL DDL) as a Plan; apply it on confirmation.
    Import(import_cmd::ImportArgs),
    /// Work with Layouts.
    Layout {
        #[command(subcommand)]
        command: layout_cmd::LayoutCommand,
    },
    /// Save the Agent skill (how an AI agent edits a Project) into your repository.
    Skill {
        #[command(subcommand)]
        command: skill_cmd::SkillCommand,
    },
    /// Sync a Project with the code of a Target (three-way merge).
    Sync {
        #[command(subcommand)]
        target: SyncTarget,
    },
    /// Export a Project to a Target.
    Export {
        #[command(subcommand)]
        target: ExportTarget,
    },
}

#[derive(Subcommand)]
enum SyncTarget {
    /// Sync with the models of a Django project.
    Django(sync_cmd::SyncArgs),
    /// Sync with the EF Core entities of a .NET project.
    Ef(sync_cmd::SyncArgs),
}

#[derive(Subcommand)]
enum ExportTarget {
    /// Generate EF Core entities, configuration and a DbContext.
    Ef {
        /// Output folder, relative to the current directory.
        #[arg(long, default_value = "ef")]
        out: PathBuf,
        #[command(flatten)]
        common: Common,
    },
    /// Generate Django models (one `models.py` per app).
    Django {
        /// Folder to write `<app>/models.py` files into.
        #[arg(long, default_value = "export/django")]
        out: PathBuf,
        #[command(flatten)]
        common: Common,
    },
    /// Write the schema as DBML (one `schema.dbml` file).
    Dbml {
        /// Folder to write into.
        #[arg(long, default_value = "dbml")]
        out: PathBuf,
        #[command(flatten)]
        common: Common,
    },
    /// Write draft 2020-12 JSON Schema (one file, or one per Group when split).
    Jsonschema {
        /// Folder to write into.
        #[arg(long, default_value = "jsonschema")]
        out: PathBuf,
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

#[derive(Serialize)]
struct ConvertOk<'a> {
    ok: bool,
    to: &'a str,
    written: &'a [String],
    removed: &'a [String],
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
        Command::List { kind, common } => {
            let Some((project, _warnings)) = open_clean(&common) else {
                return exit(EXIT_ERRORS);
            };
            let listing = project.list(kind.as_deref().and_then(ObjectKind::parse));
            if common.json {
                print_json(listing);
            } else {
                print_listing(&listing);
            }
            exit(EXIT_OK)
        }
        Command::Convert { to, common } => {
            let target = if to == "split" {
                Storage::Split
            } else {
                Storage::Single
            };
            match kpdb_core::convert::convert(&common.project, target) {
                Ok(report) => {
                    if common.json {
                        print_json(ConvertOk {
                            ok: true,
                            to: &to,
                            written: &report.written,
                            removed: &report.removed,
                        });
                    } else {
                        println!("Converted to {to} storage");
                        for f in &report.written {
                            println!("  wrote {f}");
                        }
                        for f in &report.removed {
                            println!("  removed {f}");
                        }
                    }
                    exit(EXIT_OK)
                }
                Err(ConvertError::Invalid(diags)) => {
                    print_diagnostics(&diags, common.json, false);
                    exit(EXIT_ERRORS)
                }
                Err(ConvertError::Refused(msg) | ConvertError::Io(msg)) => {
                    let d = Diagnostic {
                        severity: Severity::Error,
                        code: code::CONVERT,
                        message: msg,
                        file: None,
                        line: None,
                        id_path: None,
                    };
                    print_diagnostics(&[d], common.json, false);
                    exit(EXIT_ERRORS)
                }
            }
        }
        Command::Init(args) => lifecycle::init(args),
        Command::Schema(args) => lifecycle::schema(args),
        Command::Migrate(args) => lifecycle::migrate(args),
        Command::Import(args) => import_cmd::run(args),
        Command::Layout { command } => layout_cmd::run(command),
        Command::Skill { command } => skill_cmd::run(command),
        Command::Sync {
            target: SyncTarget::Django(args),
        } => sync_cmd::run_django(args),
        Command::Sync {
            target: SyncTarget::Ef(args),
        } => sync_cmd::run_ef(args),
        Command::Export {
            target: ExportTarget::Ef { out, common },
        } => export_ef(&out, &common),
        Command::Export {
            target: ExportTarget::Django { out, common },
        } => django_cmd::run(&out, &common),
        Command::Export {
            target: ExportTarget::Dbml { out, common },
        } => export_dbml(&out, &common),
        Command::Export {
            target: ExportTarget::Jsonschema { out, common },
        } => export_jsonschema(&out, &common),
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

#[derive(Serialize)]
struct ExportOk<'a> {
    ok: bool,
    written: &'a [String],
}

/// Write exported files under `out`; returns the paths as shown to people.
fn write_export(
    out: &std::path::Path,
    files: &[kpdb_core::export::jsonschema::ExportFile],
) -> Result<Vec<String>, String> {
    let mut shown = Vec::new();
    for f in files {
        let Some(path) = kpdb_core::names::join_contained(out, &f.path) else {
            return Err(format!(
                "refusing to write `{}`: outside the output folder",
                f.path
            ));
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        std::fs::write(&path, &f.content)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        shown.push(format!(
            "{}/{}",
            out.to_string_lossy().replace('\\', "/"),
            f.path
        ));
    }
    Ok(shown)
}

#[derive(Serialize)]
struct EfExportOk<'a> {
    ok: bool,
    out: String,
    written: &'a [String],
    unchanged: usize,
    report: &'a [Diagnostic],
}

fn export_ef(out: &std::path::Path, common: &Common) -> ExitCode {
    let Some((project, _warnings)) = open_clean(common) else {
        return exit(EXIT_ERRORS);
    };
    let mut output = kpdb_core::export::ef::generate(&project);
    let previous: Vec<String> = output
        .files
        .iter()
        .filter_map(|f| kpdb_core::names::join_contained(out, &f.path))
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect();
    let renames = kpdb_core::export::ef::renames(&previous, &output.files, &project);
    output.report.extend(renames);
    let (mut written, mut unchanged) = (Vec::new(), 0);
    for f in &output.files {
        let Some(path) = kpdb_core::names::join_contained(out, &f.path) else {
            let d = Diagnostic {
                severity: Severity::Error,
                code: code::EXPORT_IO,
                message: format!("refusing to write `{}`: outside the output folder", f.path),
                file: None,
                line: None,
                id_path: None,
            };
            print_diagnostics(&[d], common.json, false);
            return exit(EXIT_ERRORS);
        };
        if std::fs::read_to_string(&path).is_ok_and(|old| old == f.content) {
            unchanged += 1;
            continue;
        }
        let result = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, &f.content));
        if let Err(e) = result {
            let d = Diagnostic {
                severity: Severity::Error,
                code: code::EXPORT_IO,
                message: format!("cannot write {}: {e}", path.display()),
                file: None,
                line: None,
                id_path: None,
            };
            print_diagnostics(&[d], common.json, false);
            return exit(EXIT_ERRORS);
        }
        written.push(f.path.clone());
    }
    if common.json {
        print_json(EfExportOk {
            ok: true,
            out: out.display().to_string(),
            written: &written,
            unchanged,
            report: &output.report,
        });
    } else {
        println!(
            "Exported EF Core model to {}: {} files written, {unchanged} unchanged",
            out.display(),
            written.len()
        );
        for d in &output.report {
            print!("{}", d.render());
        }
    }
    exit(EXIT_OK)
}

fn export_dbml(out: &std::path::Path, common: &Common) -> ExitCode {
    let Some((project, _warnings)) = open_clean(common) else {
        return exit(EXIT_ERRORS);
    };
    let files = [kpdb_core::export::jsonschema::ExportFile {
        path: "schema.dbml".into(),
        content: kpdb_core::export::dbml::export(&project),
    }];
    match write_export(out, &files) {
        Ok(written) => {
            if common.json {
                print_json(ExportOk {
                    ok: true,
                    written: &written,
                });
            } else {
                for w in &written {
                    println!("wrote {w}");
                }
            }
            exit(EXIT_OK)
        }
        Err(message) => {
            let d = Diagnostic {
                severity: Severity::Error,
                code: code::EXPORT_IO,
                message,
                file: None,
                line: None,
                id_path: None,
            };
            print_diagnostics(&[d], common.json, false);
            exit(EXIT_ERRORS)
        }
    }
}

fn export_jsonschema(out: &std::path::Path, common: &Common) -> ExitCode {
    let Some((project, _warnings)) = open_clean(common) else {
        return exit(EXIT_ERRORS);
    };
    let dir = if common.project.is_dir() {
        common.project.as_path()
    } else {
        common.project.parent().unwrap_or(std::path::Path::new("."))
    };
    let split = kpdb_core::split::is_split(dir);
    let files = kpdb_core::export::jsonschema::export(&project, split);
    match write_export(out, &files) {
        Ok(written) => {
            if common.json {
                print_json(ExportOk {
                    ok: true,
                    written: &written,
                });
            } else {
                for w in &written {
                    println!("wrote {w}");
                }
            }
            exit(EXIT_OK)
        }
        Err(message) => {
            let d = Diagnostic {
                severity: Severity::Error,
                code: code::EXPORT_IO,
                message,
                file: None,
                line: None,
                id_path: None,
            };
            print_diagnostics(&[d], common.json, false);
            exit(EXIT_ERRORS)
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
            group_label(&o.group_path)
        );
    }
}

/// A Group path as shown to people: `sales/invoicing`, or `(root)`.
fn group_label(path: &[String]) -> String {
    if path.is_empty() {
        "(root)".into()
    } else {
        path.join("/")
    }
}

fn nullability(f: &FieldView) -> String {
    let mut s = if f.nullable { "null" } else { "not null" }.to_string();
    if f.identity {
        s.push_str("  identity");
    }
    s
}

fn literal(l: &Literal) -> String {
    match l {
        Literal::Str(s) => serde_json::to_string(s).expect("string"),
        Literal::Bool(b) => b.to_string(),
        Literal::Int(i) => i.to_string(),
        Literal::Float(f) => f.to_string(),
    }
}

fn default_label(d: &DefaultView) -> String {
    if let Some(v) = &d.value {
        format!("default value {}", literal(v))
    } else if let Some(e) = &d.expression {
        format!("default expression {e}")
    } else if let Some(s) = &d.sequence {
        format!("default sequence {s}")
    } else {
        "default (empty)".into()
    }
}

/// The attributes a Field line shows after its type and nullability.
fn field_extras(f: &FieldView) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(d) = &f.default {
        out.push(default_label(d));
    }
    for (dialect, native) in &f.native {
        out.push(format!("native {dialect}={native}"));
    }
    out
}

fn print_head(h: &Head) {
    println!("{} {}", h.kind, h.id);
    println!("  display name: {}", h.display_name);
    println!("  db name: {}", h.db_name);
    println!("  group: {}", group_label(&h.group_path));
    if let Some(c) = &h.comment {
        println!("  comment: {c}");
    }
}

fn print_definition(d: &Option<String>) {
    if let Some(d) = d {
        println!("  definition: {d}");
    }
}

fn print_shown(s: &Shown) {
    match s {
        Shown::Table(t) => {
            println!("table {}", t.id);
            println!("  display name: {}", t.display_name);
            println!("  db name: {}", t.db_name);
            println!("  group: {}", group_label(&t.group_path));
            if let Some(c) = &t.comment {
                println!("  comment: {c}");
            }
            println!("  primary key: {}", t.primary_key.join(", "));
            println!("  fields:");
            for f in &t.fields {
                let mut line = format!("    {}  {}  {}", f.id, f.type_label(), nullability(f));
                for extra in field_extras(f) {
                    line.push_str("  ");
                    line.push_str(&extra);
                }
                println!("{line}");
            }
            if !t.unique.is_empty() {
                println!("  unique:");
                for u in &t.unique {
                    let db = u
                        .db_name
                        .as_ref()
                        .map_or(String::new(), |d| format!("  db_name={d}"));
                    println!("    {}  ({}){db}", u.id, u.fields.join(", "));
                }
            }
            if !t.indexes.is_empty() {
                println!("  indexes:");
                for ix in &t.indexes {
                    let unique = if ix.unique { "  unique" } else { "" };
                    let db = ix
                        .db_name
                        .as_ref()
                        .map_or(String::new(), |d| format!("  db_name={d}"));
                    println!("    {}  ({}){unique}{db}", ix.id, ix.fields.join(", "));
                }
            }
            if !t.checks.is_empty() {
                println!("  checks:");
                for c in &t.checks {
                    let db = c
                        .db_name
                        .as_ref()
                        .map_or(String::new(), |d| format!("  db_name={d}"));
                    println!("    {}  {}{db}", c.id, c.expression);
                }
            }
            if !t.foreign_keys.is_empty() {
                println!("  foreign keys:");
                for k in &t.foreign_keys {
                    let target = if k.references_fields.is_empty() {
                        k.references.clone()
                    } else {
                        format!("{}({})", k.references, k.references_fields.join(", "))
                    };
                    let mut line = format!("    {}  ({}) -> {target}", k.id, k.fields.join(", "));
                    if let Some(a) = &k.on_delete {
                        line.push_str(&format!("  on_delete={a}"));
                    }
                    if let Some(a) = &k.on_update {
                        line.push_str(&format!("  on_update={a}"));
                    }
                    if let Some(d) = &k.db_name {
                        line.push_str(&format!("  db_name={d}"));
                    }
                    println!("{line}");
                }
            }
        }
        Shown::View(v) => {
            print_head(&v.head);
            println!("  depends on: {}", v.depends_on.join(", "));
            print_definition(&v.definition);
        }
        Shown::Procedure(p) => {
            print_head(&p.head);
            print_definition(&p.definition);
        }
        Shown::Trigger(t) => {
            print_head(&t.head);
            println!("  table: {}", t.table);
            if let Some(timing) = &t.timing {
                println!("  timing: {timing}");
            }
            println!("  events: {}", t.events.join(", "));
            print_definition(&t.definition);
        }
        Shown::Sequence(s) => {
            print_head(&s.head);
            if let Some(v) = s.start {
                println!("  start: {v}");
            }
            if let Some(v) = s.increment {
                println!("  increment: {v}");
            }
            if let Some(v) = s.min_value {
                println!("  min value: {v}");
            }
            if let Some(v) = s.max_value {
                println!("  max value: {v}");
            }
            if let Some(v) = s.cycle {
                println!("  cycle: {v}");
            }
        }
        Shown::Enum(e) => {
            print_head(&e.head);
            println!("  values:");
            for v in &e.values {
                let mut line = format!("    {}  value={}", v.id, v.value);
                if let Some(d) = &v.display_name {
                    line.push_str(&format!("  display={d}"));
                }
                if let Some(c) = &v.comment {
                    line.push_str(&format!("  comment={c}"));
                }
                println!("{line}");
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
            for extra in field_extras(&f.field) {
                println!("  {extra}");
            }
        }
    }
}
