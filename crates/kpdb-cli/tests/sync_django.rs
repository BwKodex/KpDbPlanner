//! `kpdb sync django`: a three-way merge between the Project, the code and
//! the stored Baseline, against a Project folder and a Django folder.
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

/// A Project folder and, in `web/`, the Django code exported from it.
fn project() -> PathBuf {
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("kpdb-sync-dj-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("kpdb.toml"), MANIFEST).unwrap();
    let (out, err, code) = run(&dir, &["export", "django", "--out", "web"], "");
    assert_eq!(code, 0, "{out}{err}");
    dir
}

fn models(dir: &Path) -> String {
    fs::read_to_string(dir.join("web/core/models.py")).unwrap()
}

fn manifest(dir: &Path) -> String {
    fs::read_to_string(dir.join("kpdb.toml")).unwrap()
}

const SYNC: [&str; 3] = ["sync", "django", "--path"];

fn sync(dir: &Path, extra: &[&str]) -> (String, String, i32) {
    let mut args: Vec<&str> = SYNC.to_vec();
    args.push("web");
    args.extend_from_slice(extra);
    run(dir, &args, "")
}

#[test]
fn a_project_and_code_in_agreement_have_nothing_to_sync() {
    let dir = project();
    let (out, err, code) = sync(&dir, &["--check"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("Nothing to sync"), "{out}");
    assert!(!dir.join("sync/django.sync.toml").exists());
    // applying records the Baseline and nothing else
    let before = (manifest(&dir), models(&dir));
    let (out, err, code) = sync(&dir, &["--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(dir.join("sync/django.sync.toml").is_file(), "{out}");
    assert_eq!((manifest(&dir), models(&dir)), before);
}

/// A synced pair: Baseline recorded, nothing pending.
fn synced() -> PathBuf {
    let dir = project();
    let (out, err, code) = sync(&dir, &["--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    dir
}

#[test]
fn a_change_made_in_code_reaches_the_project() {
    let dir = synced();
    let code = models(&dir).replace("max_length=40", "max_length=60");
    fs::write(dir.join("web/core/models.py"), &code).unwrap();
    let (out, err, status) = sync(&dir, &["--check"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("length: 40 -> 60"), "{out}");
    assert!(
        manifest(&dir).contains("length = 40"),
        "check writes nothing"
    );
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    let m = manifest(&dir);
    assert!(
        m.contains("length = 60") && !m.contains("length = 40"),
        "{m}"
    );
    assert_eq!(models(&dir), code, "the code was not touched");
    let (out, _, status) = sync(&dir, &["--check"]);
    assert_eq!(status, 0, "{out}");
    assert!(out.contains("Nothing to sync"), "{out}");
}

/// The generated models with hand-written code around the schema: an
/// import, a comment, a method, a helper function and a manager.
fn hand_edited(dir: &Path) -> String {
    let code = models(dir)
        .replace(
            "from django.db import models\n",
            "import logging\nfrom django.db import models\n\nlog = logging.getLogger(__name__)  # not schema\n",
        )
        .replace(
            "    class Meta:\n        db_table = \"customer\"",
            "    # Display helper: hand-written\n    def __str__(self):\n        return f\"{self.name} <{self.email}>\"\n\n    class Meta:\n        db_table = \"customer\"",
        )
        + "\n\ndef helper(customer):\n    \"\"\"Not a model.\"\"\"\n    return customer.name.strip()\n";
    fs::write(dir.join("web/core/models.py"), &code).unwrap();
    code
}

#[test]
fn a_change_made_in_the_project_patches_only_the_schema_in_code() {
    let dir = synced();
    let code = hand_edited(&dir);
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(
        out.contains("Nothing to sync"),
        "hand-written code is not schema: {out}"
    );

    let m = manifest(&dir).replace("length = 40", "length = 50");
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    let (out, err, status) = sync(&dir, &["--check"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(
        out.contains("code (") && out.contains("length: 40 -> 50"),
        "{out}"
    );
    assert_eq!(models(&dir), code, "check writes nothing");
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert_eq!(
        models(&dir),
        code.replace("max_length=40", "max_length=50"),
        "only the schema-bearing argument changed"
    );
    assert_eq!(manifest(&dir), m, "the Project is as the user left it");
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

#[test]
fn different_attributes_merge_and_the_same_attribute_is_a_conflict() {
    let dir = synced();
    // code changes the length of `name`; the Project makes `email` required
    let code = models(&dir).replace("max_length=40", "max_length=60");
    fs::write(dir.join("web/core/models.py"), &code).unwrap();
    let m = manifest(&dir).replace("length = 80\nnullable = true", "length = 80");
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(manifest(&dir).contains("length = 60"));
    assert!(
        !models(&dir).contains("null=True, db_column=\"email\""),
        "{}",
        models(&dir)
    );
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");

    // both change the length of `name`, differently
    let code = models(&dir).replace("max_length=60", "max_length=70");
    fs::write(dir.join("web/core/models.py"), &code).unwrap();
    let m = manifest(&dir).replace("length = 60", "length = 90");
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    let (out, _, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 1, "{out}");
    assert!(
        out.contains("conflict [customer/field:name/length]"),
        "{out}"
    );
    assert!(
        out.contains("Project `90`") && out.contains("code `70`"),
        "{out}"
    );
    assert_eq!(
        (manifest(&dir), models(&dir)),
        (m.clone(), code.clone()),
        "left alone"
    );

    let (out, _, status) = sync(&dir, &["--yes", "--prefer", "project"]);
    assert_eq!(status, 0, "{out}");
    assert_eq!(models(&dir), code.replace("max_length=70", "max_length=90"));
    assert_eq!(manifest(&dir), m);
    // and the other way round
    let code = models(&dir).replace("max_length=90", "max_length=11");
    fs::write(dir.join("web/core/models.py"), &code).unwrap();
    let m = manifest(&dir).replace("length = 90", "length = 12");
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    let (out, _, status) = sync(
        &dir,
        &["--yes", "--resolve", "customer/field:name/length=code"],
    );
    assert_eq!(status, 0, "{out}");
    assert!(manifest(&dir).contains("length = 11"));
    assert_eq!(models(&dir), code);
}

const SUPPLIER: &str = "\n\nclass Supplier(models.Model):\n    name = models.CharField(max_length=30)\n    rating = models.IntegerField(null=True)  # hand-written\n\n    def __str__(self):\n        return self.name\n";

#[test]
fn a_model_added_by_hand_is_imported_on_confirmation() {
    let dir = synced();
    let code = models(&dir) + SUPPLIER;
    fs::write(dir.join("web/core/models.py"), &code).unwrap();
    let (out, err, status) = sync(&dir, &["--check"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("project: add table `core_supplier`"), "{out}");
    assert!(!manifest(&dir).contains("supplier"), "check writes nothing");
    // declining writes nothing
    let (out, _, status) = run(&dir, &["sync", "django", "--path", "web"], "n\n");
    assert_eq!(status, 1, "{out}");
    assert!(!manifest(&dir).contains("supplier"));
    // answering y imports it
    let (out, err, status) = run(&dir, &["sync", "django", "--path", "web"], "y\n");
    assert_eq!(status, 0, "{out}{err}");
    let m = manifest(&dir);
    assert!(
        m.contains("[tables.core_supplier.fields.rating]") && m.contains("nullable = true"),
        "{m}"
    );
    // the model is marked, so renames survive; nothing else changed
    let marked = models(&dir);
    assert!(
        marked.contains("class Supplier(models.Model):  # kpdb:core_supplier\n"),
        "{marked}"
    );
    assert!(
        marked.contains("max_length=30)  # kpdb:core_supplier.name\n"),
        "{marked}"
    );
    assert!(
        marked.contains("null=True)  # hand-written  # kpdb:core_supplier.rating\n"),
        "{marked}"
    );
    assert!(marked.contains("    def __str__(self):\n        return self.name\n"));
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

#[test]
fn a_table_added_to_the_project_is_generated_into_the_code() {
    let dir = synced();
    let code = hand_edited(&dir);
    sync(&dir, &["--yes"]);
    let m = manifest(&dir)
        + "\n[tables.tag]\nprimary_key = [\"id\"]\n\n[tables.tag.fields.id]\ntype = \"integer\"\nidentity = true\n\n[tables.tag.fields.label]\ntype = \"string\"\nlength = 20\n";
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    let after = models(&dir);
    assert!(
        after.starts_with(&code),
        "existing code is untouched, new model appended"
    );
    assert!(
        after.contains("class Tag(models.Model):  # kpdb:tag\n"),
        "{after}"
    );
    assert!(
        after.contains(
            "label = models.CharField(max_length=20, db_column=\"label\")  # kpdb:tag.label"
        ),
        "{after}"
    );
    assert_eq!(manifest(&dir), m);
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

fn without_invoice(manifest: &str) -> String {
    let at = manifest.find("[tables.invoice]").unwrap();
    manifest[..at].trim_end().to_string() + "\n"
}

#[test]
fn deleting_a_table_in_the_project_removes_its_model_only_with_allow_delete() {
    let dir = synced();
    let code = hand_edited(&dir);
    sync(&dir, &["--yes"]);
    let m = without_invoice(&manifest(&dir));
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    let (out, _, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}");
    assert!(
        out.contains("KP1451") && out.contains("--allow-delete"),
        "{out}"
    );
    assert_eq!(models(&dir), code, "nothing is deleted without the flag");
    let (out, _, status) = sync(&dir, &["--yes", "--allow-delete"]);
    assert_eq!(status, 0, "{out}");
    let after = models(&dir);
    assert!(!after.contains("Invoice"), "{after}");
    assert!(after.contains("def helper(customer):"), "{after}");
    assert!(
        after.starts_with(code.split("\n\nclass Invoice").next().unwrap()),
        "{after}"
    );
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

#[test]
fn deleting_a_model_in_the_code_removes_its_table_only_with_allow_delete() {
    let dir = synced();
    let code = models(&dir);
    let at = code.find("\n\nclass Invoice").unwrap();
    fs::write(dir.join("web/core/models.py"), &code[..at]).unwrap();
    let (out, _, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}");
    assert!(out.contains("KP1451"), "{out}");
    assert!(manifest(&dir).contains("[tables.invoice]"));
    let (out, err, status) = sync(&dir, &["--yes", "--allow-delete"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(!manifest(&dir).contains("invoice"), "{}", manifest(&dir));
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

#[test]
fn fields_added_and_deleted_on_either_side_carry_over() {
    let dir = synced();
    let code = hand_edited(&dir);
    sync(&dir, &["--yes"]);
    // the Project drops `email` and adds `phone`; the code adds `vip` and drops `total`
    let m = manifest(&dir).replace(
        "[tables.customer.fields.email]\ntype = \"string\"\nlength = 80\nnullable = true\n",
        "[tables.customer.fields.phone]\ntype = \"string\"\nlength = 15\nnullable = true\n",
    );
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    let edited = code
        .replace(
            "    # Display helper",
            "    vip = models.BooleanField(default=False)\n\n    # Display helper",
        )
        .replace(
            "    total = models.DecimalField(max_digits=10, decimal_places=2, db_column=\"total\")  # kpdb:invoice.total\n",
            "",
        );
    assert_ne!(edited, code);
    fs::write(dir.join("web/core/models.py"), &edited).unwrap();
    let (out, err, status) = sync(&dir, &["--yes", "--allow-delete"]);
    assert_eq!(status, 0, "{out}{err}");
    let after = models(&dir);
    assert!(after.contains("phone = models.CharField(max_length=15, null=True, db_column=\"phone\")  # kpdb:customer.phone"), "{after}");
    assert!(!after.contains("email = "), "{after}");
    assert!(
        after.contains("vip = models.BooleanField(default=False)  # kpdb:customer.vip"),
        "{after}"
    );
    let p = manifest(&dir);
    assert!(
        p.contains("[tables.customer.fields.vip]") && !p.contains("invoice.fields.total"),
        "{p}"
    );
    assert!(
        p.contains("[tables.customer.fields.phone]") && !p.contains("fields.email"),
        "{p}"
    );
    assert!(
        after.contains("def __str__") && after.contains("log = logging"),
        "{after}"
    );
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

#[test]
fn db_names_and_comments_changed_in_the_project_are_patched_into_the_code() {
    let dir = synced();
    let code = hand_edited(&dir);
    sync(&dir, &["--yes"]);
    let m = manifest(&dir)
        .replace(
            "[tables.customer]\n",
            "[tables.customer]\ndb_name = \"clients\"\ncomment = \"Who buys\"\n",
        )
        .replace(
            "[tables.customer.fields.name]\n",
            "[tables.customer.fields.name]\ndb_name = \"full_name\"\n",
        );
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    let after = models(&dir);
    assert!(after.contains("db_table = \"clients\""), "{after}");
    assert!(
        after.contains("db_column=\"full_name\")  # kpdb:customer.name"),
        "{after}"
    );
    assert!(after.contains("\"\"\"Who buys\"\"\""), "{after}");
    assert!(
        after.contains("def __str__") && after.contains("log = logging"),
        "{after}"
    );
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
    let _ = code;
}

#[test]
fn a_column_renamed_in_code_keeps_its_id_through_the_marker() {
    let dir = synced();
    let code = models(&dir).replace(
        "email = models.CharField(max_length=80, null=True, db_column=\"email\")",
        "email = models.CharField(max_length=80, null=True, db_column=\"mail\")",
    );
    fs::write(dir.join("web/core/models.py"), &code).unwrap();
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    let m = manifest(&dir);
    assert!(
        m.contains("[tables.customer.fields.email]") && m.contains("db_name = \"mail\""),
        "{m}"
    );
    assert_eq!(models(&dir), code);
}

#[test]
fn a_failed_apply_leaves_files_and_baseline_unchanged() {
    let dir = synced();
    let baseline = fs::read_to_string(dir.join("sync/django.sync.toml")).unwrap();
    // a Project change for the code, and a new Table whose app folder cannot
    // be created (a file is in the way)
    let m = manifest(&dir).replace("length = 40", "length = 50")
        + "\n[tables.tag]\nprimary_key = [\"id\"]\n\n[tables.tag.fields.id]\ntype = \"integer\"\nidentity = true\n";
    let m = m.replace("[tables.tag]\n", "[tables.tag]\ngroup = \"extra\"\n");
    let m = m.replace(
        "[tables.customer]\n",
        "[groups.extra]\n\n[tables.customer]\n",
    );
    let m = m + "\n[targets.django.apps]\nextra = \"blocked\"\n";
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    fs::write(dir.join("web/blocked"), "i am a file").unwrap();
    let before = (models(&dir), manifest(&dir));
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 1, "{out}{err}");
    assert!(out.contains("KP1459"), "{out}{err}");
    assert_eq!((models(&dir), manifest(&dir)), before);
    assert_eq!(
        fs::read_to_string(dir.join("sync/django.sync.toml")).unwrap(),
        baseline
    );
    assert_eq!(
        fs::read_to_string(dir.join("web/blocked")).unwrap(),
        "i am a file"
    );
}

#[test]
fn foreign_keys_and_indexes_changed_in_the_project_are_patched() {
    let dir = synced();
    hand_edited(&dir);
    sync(&dir, &["--yes"]);
    let m = manifest(&dir)
        .replace("on_delete = \"cascade\"", "on_delete = \"restrict\"")
        + "\n[tables.customer.indexes.by_name]\nfields = [\"name\"]\n\n[tables.customer.unique.uq_email]\nfields = [\"email\"]\n";
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    let after = models(&dir);
    assert!(after.contains("on_delete=models.RESTRICT"), "{after}");
    assert!(
        after.contains("models.Index(fields=[\"name\"], name=\"customer_by_name\")"),
        "{after}"
    );
    assert!(
        after.contains("models.UniqueConstraint(fields=[\"email\"], name=\"uq_email\")")
            || after.contains("UniqueConstraint"),
        "{after}"
    );
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
    // and removing them again
    let m2 = m.replace(
        "\n[tables.customer.indexes.by_name]\nfields = [\"name\"]\n",
        "",
    );
    fs::write(dir.join("kpdb.toml"), &m2).unwrap();
    let (out, err, status) = sync(&dir, &["--yes", "--allow-delete"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(
        !models(&dir).contains("customer_by_name"),
        "{}",
        models(&dir)
    );
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

#[test]
fn the_per_field_override_slot_pins_the_class_and_arguments_in_the_code() {
    let dir = synced();
    let pinned = models(&dir).replace(
        "email = models.CharField(max_length=80, null=True, db_column=\"email\")",
        "email = models.EmailField(max_length=80, null=True, validators=[check_mail], db_column=\"email\")",
    );
    fs::write(dir.join("web/core/models.py"), &pinned).unwrap();
    let slot = "[tables.customer.fields.email]\nx-django = { class = \"EmailField\", kwargs = { validators = \"[check_mail]\" } }\n";
    let m = manifest(&dir).replace("[tables.customer.fields.email]\n", slot);
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert_eq!(models(&dir), pinned);
    // a change of the length reaches the code; the class and validators stay
    let m = manifest(&dir).replace("length = 80", "length = 90");
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert_eq!(
        models(&dir),
        pinned.replace("max_length=80", "max_length=90")
    );
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

#[test]
fn what_cannot_be_patched_is_reported_and_stays_pending() {
    let dir = synced();
    let m = manifest(&dir).replacen("primary_key = [\"id\"]", "primary_key = [\"name\"]", 1);
    fs::write(dir.join("kpdb.toml"), &m).unwrap();
    let before = models(&dir);
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(
        out.contains("KP1452") && out.contains("primary_key"),
        "{out}"
    );
    assert!(out.contains("KP1455"), "{out}");
    assert!(models(&dir).contains("class Invoice") && before.contains("class Invoice"));
    // still pending next time
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("KP1452"), "{out}");
}

#[test]
fn json_output_describes_the_plan() {
    let dir = synced();
    let code = models(&dir).replace("max_length=40", "max_length=60");
    fs::write(dir.join("web/core/models.py"), code).unwrap();
    let (out, _, status) = sync(&dir, &["--json"]);
    assert_eq!(status, 0, "{out}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["applied"], false);
    assert_eq!(v["project_changes"][0]["id"], "customer");
    assert!(
        manifest(&dir).contains("length = 40"),
        "json without --yes never writes"
    );
}

fn crlf(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// (CRLF line breaks, bare LF line breaks)
fn breaks(text: &str) -> (usize, usize) {
    let crlf = text.matches("\r\n").count();
    (crlf, text.matches('\n').count() - crlf)
}

#[test]
fn a_crlf_project_and_crlf_code_keep_their_line_endings_through_a_sync() {
    let dir = project();
    fs::write(dir.join("kpdb.toml"), crlf(&manifest(&dir))).unwrap();
    fs::write(dir.join("web/core/models.py"), crlf(&models(&dir))).unwrap();
    let before = (manifest(&dir), models(&dir));

    // in agreement: nothing but the Baseline is written
    let (out, err, code) = sync(&dir, &["--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(
        (manifest(&dir), models(&dir)),
        before,
        "an unchanged CRLF Project and code are not rewritten"
    );

    // a change in code reaches the Project: one line of the manifest differs, still CRLF
    let code_text = models(&dir).replace("max_length=40", "max_length=60");
    fs::write(dir.join("web/core/models.py"), &code_text).unwrap();
    let (out, err, code) = sync(&dir, &["--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    let m = manifest(&dir);
    assert_eq!(breaks(&m).1, 0, "the manifest is still CRLF: {m:?}");
    assert_eq!(
        m,
        before.0.replace("length = 40", "length = 60"),
        "only the changed line differs"
    );
    assert_eq!(models(&dir), code_text, "the code was not touched");

    // a change in the Project reaches the code: one argument differs, still CRLF
    let m2 = m.replace("length = 80", "length = 90");
    fs::write(dir.join("kpdb.toml"), &m2).unwrap();
    let (out, err, code) = sync(&dir, &["--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(
        models(&dir),
        code_text.replace("max_length=80", "max_length=90")
    );
    assert_eq!(manifest(&dir), m2);
}
