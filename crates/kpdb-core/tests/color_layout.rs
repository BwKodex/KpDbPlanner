//! Seam: `Session::layout()` and `Session::open` with Group colours in the
//! manifest and colour overrides in Layout files.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::Session;
use kpdb_core::layout::Resolved;

static N: AtomicU32 = AtomicU32::new(0);

fn project(files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-colorl-{}-{}",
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

/// `top` is coloured; `mid` and `leaf` are nested without a colour;
/// `other` is a sibling Group without one; `plain` is a Table at the root.
const NESTED: &str = r##"format_version = 1

[groups.top]
color = "#102030"

[groups.top.groups.mid]

[groups.top.groups.mid.groups.leaf]

[groups.other]

[tables.in_leaf]
group = "leaf"

[tables.in_leaf.fields.id]
type = "integer"

[tables.plain]

[tables.plain.fields.id]
type = "integer"
"##;

fn hex(l: &Resolved, id: &str) -> Option<String> {
    l.nodes[id].resolved_color.map(|c| c.to_hex())
}

#[test]
fn nested_groups_inherit_their_parent_colour_lightened_per_depth() {
    let dir = project(&[("kpdb.toml", NESTED)]);
    let l = Session::open(&dir).unwrap().layout();
    assert_eq!(hex(&l, "top").as_deref(), Some("#102030"));
    // each level mixes 20% toward white
    assert_eq!(hex(&l, "mid").as_deref(), Some("#404d59"));
    assert_eq!(hex(&l, "leaf").as_deref(), Some("#66717a"));
    // Objects take their Group's colour as it is
    assert_eq!(hex(&l, "in_leaf").as_deref(), Some("#66717a"));
    // nothing to inherit from
    assert_eq!(hex(&l, "other"), None);
    assert_eq!(hex(&l, "plain"), None);
}

#[test]
fn an_invalid_group_colour_is_an_error_pointing_at_the_key() {
    let text = NESTED.replace("#102030", "bluish");
    let dir = project(&[("kpdb.toml", &text)]);
    let s = Session::open(&dir).unwrap();
    let d: Vec<_> = s.diagnostics().iter().filter(|d| d.code == "KP0950").collect();
    assert_eq!(d.len(), 1, "{:?}", s.diagnostics());
    assert_eq!(d[0].severity, kpdb_core::Severity::Error);
    assert_eq!(d[0].id_path.as_deref(), Some("top"));
    assert!(d[0].message.contains("bluish"));
    assert_eq!(d[0].line, Some(4));
    // an invalid colour counts as none
    assert_eq!(hex(&s.layout(), "top"), None);
}

#[test]
fn an_invalid_layout_colour_is_a_warning_and_is_ignored() {
    let layout = "format_version = 1\n\n[entries.top]\ncolor = \"nope\"\n";
    let dir = project(&[("kpdb.toml", NESTED), ("layouts/alt.toml", layout)]);
    let l = Session::open(&dir).unwrap().resolve_layout(Some("alt"));
    let d: Vec<_> = l.diagnostics.iter().filter(|d| d.code == "KP0951").collect();
    assert_eq!(d.len(), 1, "{:?}", l.diagnostics);
    assert_eq!(d[0].severity, kpdb_core::Severity::Warning);
    assert_eq!(d[0].file.as_deref(), Some("layouts/alt.toml"));
    assert_eq!(d[0].id_path.as_deref(), Some("top"));
    // falls back to the Group's own colour
    assert_eq!(hex(&l, "top").as_deref(), Some("#102030"));
}

#[test]
fn a_layout_override_beats_the_groups_own_colour_and_is_inherited() {
    let layout = r##"format_version = 1

[entries.top]
color = "#ff0000"

[entries.leaf]
color = "hsl(0, 0%, 0%)"
"##;
    let dir = project(&[("kpdb.toml", NESTED), ("layouts/alt.toml", layout)]);
    let s = Session::open(&dir).unwrap();
    let alt = s.resolve_layout(Some("alt"));
    assert_eq!(hex(&alt, "top").as_deref(), Some("#ff0000"));
    // mid inherits the override, one step lighter: 255, 51, 51
    assert_eq!(hex(&alt, "mid").as_deref(), Some("#ff3333"));
    // leaf's own override wins over inheritance
    assert_eq!(hex(&alt, "leaf").as_deref(), Some("#000000"));
    assert_eq!(hex(&alt, "in_leaf").as_deref(), Some("#000000"));
    // another Layout is unaffected
    let plain = s.resolve_layout(None);
    assert_eq!(hex(&plain, "top").as_deref(), Some("#102030"));
}
