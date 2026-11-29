//! Seam: `Session::apply` with `SetGroupColor` and `SetLayoutColor`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::{Session, SetGroupColor, SetLayoutColor};

static N: AtomicU32 = AtomicU32::new(0);

fn project(files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-colorc-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    for (name, content) in files {
        let p = dir.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }
    dir
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

const SINGLE: &str = r##"format_version = 1

# the billing domain
[groups.billing]
display_name = "Billing" # shown on the canvas

[groups.billing.groups.invoices]
color = "red"

[groups.other]

[tables.invoice]
group = "invoices"

[tables.invoice.fields.id]
type = "integer"
"##;

fn hex(s: &Session, id: &str) -> Option<String> {
    s.layout().nodes[id].resolved_color.map(|c| c.to_hex())
}

#[test]
fn set_group_color_writes_the_group_and_keeps_comments() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&SetGroupColor::new("billing", Some("#336699")))
        .unwrap();
    assert_eq!(hex(&s, "billing").as_deref(), Some("#336699"));
    // the nested Group had its own colour, which stays
    assert_eq!(hex(&s, "invoices").as_deref(), Some("#ef4444"));
    s.save().unwrap();
    let text = read(&dir, "kpdb.toml");
    assert!(text.contains("# the billing domain"));
    assert!(text.contains("display_name = \"Billing\" # shown on the canvas"));
    assert!(text.contains(
        "[groups.billing]\ndisplay_name = \"Billing\" # shown on the canvas\ncolor = \"#336699\""
    ));
    // replacing and removing
    s.apply(&SetGroupColor::new("invoices", Some("teal")))
        .unwrap();
    assert_eq!(hex(&s, "invoices").as_deref(), Some("#14b8a6"));
    s.apply(&SetGroupColor::new("invoices", None)).unwrap();
    // nothing of its own: inherits billing's, lightened (51,102,153 -> +20%)
    assert_eq!(hex(&s, "invoices").as_deref(), Some("#5c85ad"));
    s.undo().unwrap();
    assert_eq!(hex(&s, "invoices").as_deref(), Some("#14b8a6"));
}

#[test]
fn set_group_color_rejects_invalid_colours_and_unknown_groups() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    let e = s
        .apply(&SetGroupColor::new("billing", Some("bluish")))
        .unwrap_err();
    assert_eq!(e.diagnostics[0].code, "KP0950");
    let e = s
        .apply(&SetGroupColor::new("nope", Some("blue")))
        .unwrap_err();
    assert_eq!(e.diagnostics[0].code, "KP0601");
    assert!(!s.is_dirty());
}

#[test]
fn set_group_color_in_a_split_project_edits_group_toml() {
    let dir = project(&[
        ("kpdb.toml", "format_version = 1\n"),
        ("billing/group.toml", "display_name = \"Billing\"\n"),
        ("billing/invoices/group.toml", ""),
    ]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&SetGroupColor::new("invoices", Some("purple")))
        .unwrap();
    s.save().unwrap();
    assert_eq!(
        read(&dir, "billing/invoices/group.toml"),
        "color = \"purple\"\n"
    );
    assert_eq!(hex(&s, "invoices").as_deref(), Some("#a855f7"));
}

#[test]
fn set_layout_color_overrides_only_in_that_layout() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&SetLayoutColor::new("alt", "invoices", Some("blue")))
        .unwrap();
    s.save().unwrap();
    let text = read(&dir, "layouts/alt.toml");
    assert!(text.contains("[entries.invoices]"), "{text}");
    assert!(text.contains("color = \"blue\""), "{text}");
    assert_eq!(
        s.resolve_layout(Some("alt")).nodes["invoices"]
            .resolved_color
            .unwrap()
            .to_hex(),
        "#3b82f6"
    );
    // the Group's own colour is untouched
    assert_eq!(hex(&s, "invoices").as_deref(), Some("#ef4444"));
    assert!(!read(&dir, "kpdb.toml").contains("blue"));
    // clearing removes the override, and the then-empty entry
    s.apply(&SetLayoutColor::new("alt", "invoices", None))
        .unwrap();
    assert!(!s
        .file_text("layouts/alt.toml")
        .unwrap()
        .contains("invoices"));
}

#[test]
fn set_layout_color_validates() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    let e = s
        .apply(&SetLayoutColor::new("alt", "invoices", Some("#12")))
        .unwrap_err();
    assert_eq!(e.diagnostics[0].code, "KP0950");
    let e = s
        .apply(&SetLayoutColor::new("alt", "ghost", Some("blue")))
        .unwrap_err();
    assert_eq!(e.diagnostics[0].code, "KP0601");
    let e = s
        .apply(&SetLayoutColor::new("Bad Name", "invoices", Some("blue")))
        .unwrap_err();
    assert_eq!(e.diagnostics[0].code, "KP0854");
}
