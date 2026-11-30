//! `kpdb sync ef`: a three-way merge between the Project, the EF code and
//! the stored Baseline, against a Project folder and an EF folder whose
//! entities and configuration are generated (`*.g.cs`, fully owned).
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

const MANIFEST: &str = r#"format_version = 1
name = "shop"

[tables.customer]
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"
identity = true

[tables.customer.fields.name]
type = "string"
length = 40

[tables.customer.fields.email]
type = "string"
length = 80
nullable = true

[tables.invoice]
primary_key = ["id"]

[tables.invoice.fields.id]
type = "integer"
identity = true

[tables.invoice.fields.customer_id]
type = "integer"

[tables.invoice.fields.total]
type = "decimal"
precision = 10
scale = 2

[tables.invoice.foreign_keys.fk_customer]
fields = ["customer_id"]
references = "customer"
on_delete = "cascade"
"#;

fn run(dir: &Path, args: &[&str], stdin: &str) -> (String, String, i32) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kpdb"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap(),
    )
}

/// A Project folder and, in `ef/`, the EF code exported from it.
fn project_with(manifest: &str) -> PathBuf {
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("kpdb-sync-ef-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("kpdb.toml"), manifest).unwrap();
    let (out, err, code) = run(&dir, &["export", "ef", "--out", "ef"], "");
    assert_eq!(code, 0, "{out}{err}");
    dir
}

fn project() -> PathBuf {
    project_with(MANIFEST)
}

fn manifest(dir: &Path) -> String {
    fs::read_to_string(dir.join("kpdb.toml")).unwrap()
}

fn read(dir: &Path, rel: &str) -> String {
    fs::read_to_string(dir.join("ef").join(rel)).unwrap()
}

fn sync(dir: &Path, extra: &[&str]) -> (String, String, i32) {
    let mut args: Vec<&str> = vec!["sync", "ef", "--path", "ef"];
    args.extend_from_slice(extra);
    run(dir, &args, "")
}

#[test]
fn a_project_and_code_in_agreement_have_nothing_to_sync() {
    let dir = project();
    let (out, err, code) = sync(&dir, &["--check"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("Nothing to sync"), "{out}");
    assert!(!dir.join("sync/ef.sync.toml").exists());
    // applying records the Baseline and nothing else
    let before = (manifest(&dir), read(&dir, "Customer.g.cs"));
    let (out, err, code) = sync(&dir, &["--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(dir.join("sync/ef.sync.toml").is_file(), "{out}");
    assert_eq!((manifest(&dir), read(&dir, "Customer.g.cs")), before);
}

/// A synced pair: Baseline recorded, nothing pending.
fn synced() -> PathBuf {
    let dir = project();
    let (out, err, code) = sync(&dir, &["--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    dir
}

fn edit_code(dir: &Path, rel: &str, from: &str, to: &str) {
    let text = read(dir, rel);
    assert!(text.contains(from), "`{from}` not in {rel}");
    fs::write(dir.join("ef").join(rel), text.replace(from, to)).unwrap();
}

fn edit_project(dir: &Path, from: &str, to: &str) {
    let text = manifest(dir);
    assert!(text.contains(from), "`{from}` not in the manifest");
    fs::write(dir.join("kpdb.toml"), text.replace(from, to)).unwrap();
}

#[test]
fn a_change_made_in_an_owned_file_reaches_the_project() {
    let dir = synced();
    edit_code(
        &dir,
        "CustomerConfiguration.g.cs",
        "HasMaxLength(40)",
        "HasMaxLength(60)",
    );
    let (out, err, status) = sync(&dir, &["--check"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("length: 40 -> 60"), "{out}");
    assert!(
        manifest(&dir).contains("length = 40"),
        "check writes nothing"
    );
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(manifest(&dir).contains("length = 60"));
    // the owned file is regenerated from the merged Project
    assert!(read(&dir, "CustomerConfiguration.g.cs").contains("HasMaxLength(60)"));
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

#[test]
fn different_attributes_merge_and_the_same_attribute_is_a_conflict() {
    let dir = synced();
    // code: name 40 -> 60; Project: name 40 -> 70 (conflict) and email 80 -> 90
    edit_code(
        &dir,
        "CustomerConfiguration.g.cs",
        "HasMaxLength(40)",
        "HasMaxLength(60)",
    );
    edit_project(&dir, "length = 40", "length = 70");
    edit_project(&dir, "length = 80", "length = 90");
    let (out, _, status) = sync(&dir, &["--check"]);
    assert_eq!(status, 1, "{out}");
    assert!(
        out.contains("conflict [customer/field:name/length]"),
        "{out}"
    );
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 1, "unresolved conflict: {out}{err}");
    // the unconflicted change went to the code; the conflicted one stayed
    let cfg = read(&dir, "CustomerConfiguration.g.cs");
    assert!(cfg.contains("HasMaxLength(60)"), "{cfg}");
    assert!(cfg.contains("HasMaxLength(90)"), "{cfg}");
    assert!(manifest(&dir).contains("length = 70"));
    // settle it for the code
    let (out, err, status) = sync(
        &dir,
        &["--yes", "--resolve", "customer/field:name/length=code"],
    );
    assert_eq!(status, 0, "{out}{err}");
    assert!(manifest(&dir).contains("length = 60"));
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

#[test]
fn prefer_project_settles_every_conflict_in_favour_of_the_project() {
    let dir = synced();
    edit_code(
        &dir,
        "CustomerConfiguration.g.cs",
        "HasMaxLength(40)",
        "HasMaxLength(60)",
    );
    edit_project(&dir, "length = 40", "length = 70");
    let (out, err, status) = sync(&dir, &["--yes", "--prefer", "project"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(read(&dir, "CustomerConfiguration.g.cs").contains("HasMaxLength(70)"));
    assert!(manifest(&dir).contains("length = 70"));
}

const PRODUCT: &str = r#"
[tables.product]
primary_key = ["id"]

[tables.product.fields.id]
type = "integer"
identity = true

[tables.product.fields.title]
type = "string"
length = 30
"#;

#[test]
fn a_table_new_in_the_project_is_generated() {
    let dir = synced();
    fs::write(dir.join("kpdb.toml"), manifest(&dir) + PRODUCT).unwrap();
    let (out, err, status) = sync(&dir, &["--check"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("code (Product.g.cs): add"), "{out}");
    assert!(
        !dir.join("ef/Product.g.cs").exists(),
        "check writes nothing"
    );
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(read(&dir, "Product.g.cs").contains("// kpdb:product"));
    assert!(read(&dir, "ShopDbContext.g.cs").contains("Product"));
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

const TAG: &str = r#"using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Metadata.Builders;

namespace Shop;

public class Tag
{
    public int Id { get; set; }
    public string Name { get; set; } = null!;
}

public class TagConfiguration : IEntityTypeConfiguration<Tag>
{
    public void Configure(EntityTypeBuilder<Tag> builder)
    {
        builder.ToTable("tag");
        builder.HasKey(e => e.Id);
        builder.Property(e => e.Name).HasMaxLength(20).IsRequired();
    }
}
"#;

#[test]
fn a_table_new_in_hand_written_code_is_imported_on_confirmation_and_not_generated() {
    let dir = synced();
    fs::write(dir.join("ef/Tag.cs"), TAG).unwrap();
    // the Plan is shown first; declining writes nothing
    let (out, _, status) = run(&dir, &["sync", "ef", "--path", "ef"], "n\n");
    assert_eq!(status, 1, "{out}");
    assert!(out.contains("project: add table"), "{out}");
    assert!(out.contains("Apply 1 changes?"), "{out}");
    assert!(!manifest(&dir).contains("tables.tag"));
    // confirming imports it
    let (out, err, status) = run(&dir, &["sync", "ef", "--path", "ef"], "y\n");
    assert_eq!(status, 0, "{out}{err}");
    assert!(
        manifest(&dir).contains("[tables.tag]"),
        "{}",
        manifest(&dir)
    );
    assert!(manifest(&dir).contains("length = 20"));
    // declared twice if generated: the hand-written class stays the only one
    assert!(!dir.join("ef/Tag.g.cs").exists());
    assert_eq!(read(&dir, "Tag.cs"), TAG);
    assert!(out.contains("KP1463"), "{out}");
    let (out, _, status) = sync(&dir, &["--check"]);
    assert_eq!(status, 0, "{out}");
    assert!(out.contains("Nothing to sync"), "{out}");
}

const EMAIL: &str =
    "\n[tables.customer.fields.email]\ntype = \"string\"\nlength = 80\nnullable = true\n";

#[test]
fn a_deletion_in_the_project_reaches_the_code_only_with_allow_delete() {
    let dir = synced();
    edit_project(&dir, EMAIL, "");
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("KP1461"), "{out}");
    assert!(read(&dir, "Customer.g.cs").contains("Email"));
    // still pending next time
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("KP1461"), "{out}");
    let (out, err, status) = sync(&dir, &["--yes", "--allow-delete"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(!read(&dir, "Customer.g.cs").contains("Email"));
    assert!(!read(&dir, "CustomerConfiguration.g.cs").contains("Email"));
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

#[test]
fn a_deletion_in_the_code_reaches_the_project_only_with_allow_delete() {
    let dir = synced();
    edit_code(
        &dir,
        "Customer.g.cs",
        "    // kpdb:customer.email\n    public string? Email { get; set; }\n",
        "",
    );
    edit_code(
        &dir,
        "CustomerConfiguration.g.cs",
        "        builder.Property(e => e.Email)\n            .HasColumnName(\"email\")\n            .HasMaxLength(80);\n\n",
        "",
    );
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("KP1461"), "{out}");
    assert!(manifest(&dir).contains("fields.email"));
    let (out, err, status) = sync(&dir, &["--yes", "--allow-delete"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(!manifest(&dir).contains("fields.email"));
}

#[test]
fn a_table_deleted_in_the_project_has_its_files_removed_with_allow_delete() {
    let dir = synced();
    let text = manifest(&dir);
    let cut = text.find("[tables.invoice]").unwrap();
    fs::write(dir.join("kpdb.toml"), &text[..cut]).unwrap();
    let (out, err, status) = sync(&dir, &["--yes", "--allow-delete"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(!dir.join("ef/Invoice.g.cs").exists());
    assert!(!dir.join("ef/InvoiceConfiguration.g.cs").exists());
    assert!(!read(&dir, "ShopDbContext.g.cs").contains("Invoice"));
    assert!(!read(&dir, "Customer.g.cs").contains("Invoice"));
}

#[test]
fn unmapped_constructs_are_reported_and_their_objects_never_altered_or_removed() {
    let dir = synced();
    edit_code(
        &dir,
        "InvoiceConfiguration.g.cs",
        "        ConfigureExtra(builder);",
        "        builder.HasDiscriminator<string>(\"Kind\");\n\n        ConfigureExtra(builder);",
    );
    let invoice = (
        read(&dir, "Invoice.g.cs"),
        read(&dir, "InvoiceConfiguration.g.cs"),
    );
    // another change goes through meanwhile, even with deletions allowed
    edit_project(&dir, "length = 40", "length = 50");
    let (out, err, status) = sync(&dir, &["--yes", "--allow-delete"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("KP1410"), "inheritance is reported: {out}");
    assert!(out.contains("KP1467"), "the Object is kept: {out}");
    assert!(read(&dir, "CustomerConfiguration.g.cs").contains("HasMaxLength(50)"));
    assert_eq!(
        (
            read(&dir, "Invoice.g.cs"),
            read(&dir, "InvoiceConfiguration.g.cs")
        ),
        invoice,
        "unmapped files are never rewritten"
    );
    assert!(manifest(&dir).contains("[tables.invoice]"), "never removed");
    // the Baseline still knows it, so it keeps being left alone
    let baseline = fs::read_to_string(dir.join("sync/ef.sync.toml")).unwrap();
    assert!(baseline.contains("invoice"), "{baseline}");
}

#[test]
fn a_failed_apply_leaves_files_and_baseline_unchanged() {
    let dir = synced();
    let baseline = fs::read_to_string(dir.join("sync/ef.sync.toml")).unwrap();
    // a Project change for the code, and a new Table in a Group whose folder
    // cannot be created (a file is in the way)
    let m = manifest(&dir).replace("length = 40", "length = 50")
        + "\n[groups.extra]\n\n[tables.tag]\ngroup = \"extra\"\nprimary_key = [\"id\"]\n\n[tables.tag.fields.id]\ntype = \"integer\"\nidentity = true\n";
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    fs::write(dir.join("ef/Extra"), "i am a file").unwrap();
    let before = (
        read(&dir, "CustomerConfiguration.g.cs"),
        read(&dir, "ShopDbContext.g.cs"),
        manifest(&dir),
    );
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 1, "{out}{err}");
    assert!(out.contains("KP1470"), "{out}{err}");
    assert_eq!(
        (
            read(&dir, "CustomerConfiguration.g.cs"),
            read(&dir, "ShopDbContext.g.cs"),
            manifest(&dir)
        ),
        before
    );
    assert_eq!(
        fs::read_to_string(dir.join("sync/ef.sync.toml")).unwrap(),
        baseline
    );
    assert_eq!(read(&dir, "Extra"), "i am a file");
}

/// What the EF import does not give back as exported: a unique constraint
/// (reads as a unique index), enum value db strings, a foreign key without
/// `on_delete`, and Groups (namespaces).
const GAPS: &str = r#"format_version = 1
name = "shop"

[groups.sales]

[tables.customer]
group = "sales"
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"

[tables.customer.fields.email]
type = "string"
length = 80

[tables.customer.unique.uq_customer_email]
fields = ["email"]

[tables.invoice]
group = "sales"
primary_key = ["id"]

[tables.invoice.fields.id]
type = "integer"

[tables.invoice.fields.customer_id]
type = "integer"

[tables.invoice.fields.status]
type = "enum"
enum = "invoice_status"

[tables.invoice.foreign_keys.fk_customer]
fields = ["customer_id"]
references = "customer"

[enums.invoice_status.values.open]
value = "O"

[enums.invoice_status.values.paid_in_full]
value = "P"
"#;

fn gaps() -> PathBuf {
    let dir = project_with(GAPS);
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(
        !out.contains("project:") && !out.contains("code ("),
        "{out}"
    );
    dir
}

#[test]
fn what_the_import_does_not_round_trip_is_not_a_difference() {
    let dir = gaps();
    let (out, _, status) = sync(&dir, &["--check"]);
    assert_eq!(status, 0, "{out}");
    assert!(out.contains("Nothing to sync"), "{out}");
    // one real change is the only change: no spurious updates for the
    // unique constraint, the enum, the foreign key or the namespace
    let path = "Sales/CustomerConfiguration.g.cs";
    edit_code(&dir, path, "HasMaxLength(80)", "HasMaxLength(100)");
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("Sync plan for EF (`ef`): 1 changes"), "{out}");
    let m = manifest(&dir);
    assert!(m.contains("length = 100"), "{m}");
    assert!(
        m.contains("[tables.customer.unique.uq_customer_email]"),
        "{m}"
    );
    assert!(!m.contains("indexes"), "{m}");
    assert!(m.contains("value = \"P\""), "{m}");
    assert!(!m.contains("on_delete"), "{m}");
}

#[test]
fn a_unique_constraint_dropped_in_code_is_a_deletion_not_a_silent_change() {
    let dir = gaps();
    edit_code(
        &dir,
        "Sales/CustomerConfiguration.g.cs",
        "\n            .IsUnique();",
        ";",
    );
    let (out, err, status) = sync(&dir, &["--check"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("remove unique uq_customer_email"), "{out}");
    assert!(out.contains("add index uq_customer_email"), "{out}");
}

#[test]
fn a_member_added_to_an_enum_in_code_reaches_the_project() {
    let dir = gaps();
    edit_code(
        &dir,
        "InvoiceStatus.g.cs",
        "    PaidInFull,\n",
        "    PaidInFull,\n    Void,\n",
    );
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    let m = manifest(&dir);
    assert!(m.contains("[enums.invoice_status.values.void]"), "{m}");
    assert!(m.contains("value = \"P\""), "existing db strings stay: {m}");
}

#[test]
fn moving_a_table_to_another_group_moves_its_owned_files() {
    let dir = gaps();
    edit_project(
        &dir,
        "[tables.customer]\ngroup = \"sales\"",
        "[groups.crm]\n\n[tables.customer]\ngroup = \"crm\"",
    );
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(!dir.join("ef/Sales/Customer.g.cs").exists());
    assert!(!dir.join("ef/Sales/CustomerConfiguration.g.cs").exists());
    assert!(read(&dir, "Crm/Customer.g.cs").contains("namespace Shop.Crm;"));
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

#[test]
fn a_formatting_only_edit_of_an_owned_file_is_left_alone() {
    let dir = synced();
    edit_code(
        &dir,
        "Customer.g.cs",
        "// kpdb:customer\n",
        "// kpdb:customer\n// a note\n",
    );
    let before = read(&dir, "Customer.g.cs");
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert_eq!(read(&dir, "Customer.g.cs"), before);
}

#[test]
fn the_json_output_has_the_django_shape() {
    let dir = synced();
    edit_code(
        &dir,
        "CustomerConfiguration.g.cs",
        "HasMaxLength(40)",
        "HasMaxLength(60)",
    );
    edit_project(&dir, "length = 80", "length = 90");
    let (out, err, status) = sync(&dir, &["--json", "--check"]);
    assert_eq!(status, 0, "{out}{err}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["applied"], false);
    assert_eq!(v["code_path"], "ef");
    assert_eq!(v["project_changes"][0]["id"], "customer");
    assert_eq!(v["code_changes"][0]["id"], "customer");
    assert_eq!(v["code_changes"][0]["file"], "Customer.g.cs");
}

#[test]
fn the_code_folder_defaults_to_the_only_ef_source() {
    let dir = project_with(&format!(
        "{MANIFEST}\n[sources.code]\nkind = \"ef\"\ndialect = \"postgresql\"\npath = \"ef\"\n"
    ));
    let (out, err, status) = run(&dir, &["sync", "ef", "--check"], "");
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("Nothing to sync"), "{out}");
    let (out, _, status) = run(&project(), &["sync", "ef", "--check"], "");
    assert_eq!(status, 1, "{out}");
}

#[test]
fn a_project_change_to_a_hand_declared_table_is_reported_not_carried() {
    let dir = synced();
    fs::write(dir.join("ef/Tag.cs"), TAG).unwrap();
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    edit_project(&dir, "length = 20", "length = 25");
    let (out, err, status) = sync(&dir, &["--yes", "--allow-delete"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("KP1462"), "{out}");
    assert_eq!(read(&dir, "Tag.cs"), TAG);
    assert!(!dir.join("ef/Tag.g.cs").exists());
    assert!(manifest(&dir).contains("length = 25"));
}

const HAND_WRITTEN: &str = "namespace Shop;\n\npublic partial class Customer\n{\n    // hand-written, not for kpdb\n    public string Label => Name + \" <\" + Email + \">\";\n}\n";

#[test]
fn a_change_made_in_the_project_regenerates_the_owned_files_and_spares_hand_written_ones() {
    let dir = synced();
    fs::write(dir.join("ef/Customer.cs"), HAND_WRITTEN).unwrap();
    edit_project(&dir, "length = 40", "length = 50");
    let (out, err, status) = sync(&dir, &["--check"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("length: 40 -> 50"), "{out}");
    assert!(read(&dir, "CustomerConfiguration.g.cs").contains("HasMaxLength(40)"));
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(read(&dir, "CustomerConfiguration.g.cs").contains("HasMaxLength(50)"));
    assert_eq!(read(&dir, "Customer.cs"), HAND_WRITTEN);
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

fn crlf(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn breaks(text: &str) -> (usize, usize) {
    let crlf = text.matches("\r\n").count();
    (crlf, text.matches('\n').count() - crlf)
}

/// Every file under `dir`, by relative path, as bytes-as-text.
fn tree(dir: &Path) -> std::collections::BTreeMap<String, String> {
    fn walk(base: &Path, d: &Path, out: &mut std::collections::BTreeMap<String, String>) {
        for e in fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                let rel = p
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, fs::read_to_string(&p).unwrap());
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

#[test]
fn a_crlf_project_and_crlf_code_keep_their_line_endings_through_a_sync() {
    let dir = project();
    // the whole checkout has CRLF, as git's autocrlf leaves it on Windows
    fs::write(dir.join("kpdb.toml"), crlf(&manifest(&dir))).unwrap();
    for (rel, text) in tree(&dir.join("ef")) {
        fs::write(dir.join("ef").join(rel), crlf(&text)).unwrap();
    }
    let before = tree(&dir);

    // in agreement: only the Baseline is written; nothing is rewritten in LF
    let (out, err, code) = sync(&dir, &["--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    let after = tree(&dir);
    for (path, text) in &before {
        assert_eq!(after.get(path), Some(text), "{path} was rewritten");
    }

    // a Project change regenerates the owned files; they stay CRLF, and the manifest too
    edit_project(&dir, "length = 40", "length = 60");
    let (out, err, code) = sync(&dir, &["--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    let after = tree(&dir);
    let changed: Vec<&String> = after
        .iter()
        .filter(|(p, t)| before.get(*p) != Some(*t))
        .map(|(p, _)| p)
        .collect();
    assert!(!changed.is_empty());
    for (path, text) in &after {
        if path.starts_with("sync/") {
            continue; // the Baseline is a file kpdb writes
        }
        assert_eq!(breaks(text).1, 0, "{path} has bare LF line breaks");
    }
    assert!(manifest(&dir).contains("length = 60\r\n"));
}
