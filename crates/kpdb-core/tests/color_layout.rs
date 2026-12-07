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
    // an Object with no colour of its own takes the complement (the hue
    // turned half way round) of its Group's colour
    assert_eq!(hex(&l, "in_leaf").as_deref(), Some("#7a6f66"));
    // nothing to inherit from
    assert_eq!(hex(&l, "other"), None);
    assert_eq!(hex(&l, "plain"), None);
}

#[test]
fn an_invalid_group_colour_is_an_error_pointing_at_the_key() {
    let text = NESTED.replace("#102030", "bluish");
    let dir = project(&[("kpdb.toml", &text)]);
    let s = Session::open(&dir).unwrap();
    let d: Vec<_> = s
        .diagnostics()
        .iter()
        .filter(|d| d.code == "KP0950")
        .collect();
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
    let d: Vec<_> = l
        .diagnostics
        .iter()
        .filter(|d| d.code == "KP0951")
        .collect();
    assert_eq!(d.len(), 1, "{:?}", l.diagnostics);
    assert_eq!(d[0].severity, kpdb_core::Severity::Warning);
    assert_eq!(d[0].file.as_deref(), Some("layouts/alt.toml"));
    assert_eq!(d[0].id_path.as_deref(), Some("top"));
    // falls back to the Group's own colour
    assert_eq!(hex(&l, "top").as_deref(), Some("#102030"));
}

fn contrast_codes(diags: &[kpdb_core::Diagnostic], id: &str) -> Vec<String> {
    let mut v: Vec<String> = diags
        .iter()
        .filter(|d| (d.code == "KP0952" || d.code == "KP0953") && d.id_path.as_deref() == Some(id))
        .map(|d| d.code.to_string())
        .collect();
    v.sort();
    v
}

const THREE: &str = r##"format_version = 1

[groups.pale]
color = "#fde047"

[groups.black]
color = "#000000"

[groups.mid]
color = "#777777"

[groups.fine]
color = "#3b82f6"
"##;

#[test]
fn low_contrast_group_colours_warn_per_theme() {
    let dir = project(&[("kpdb.toml", THREE)]);
    let s = Session::open(&dir).unwrap();
    let d = s.diagnostics();
    // pale yellow: fine with dark text (light theme), washed out under
    // the dark theme's light text
    assert_eq!(contrast_codes(d, "pale"), ["KP0953"]);
    // black: the reverse
    assert_eq!(contrast_codes(d, "black"), ["KP0952"]);
    // mid-tones read in both
    assert!(contrast_codes(d, "mid").is_empty());
    assert!(contrast_codes(d, "fine").is_empty());
    let w = d.iter().find(|d| d.code == "KP0953").unwrap();
    assert_eq!(w.severity, kpdb_core::Severity::Warning);
    assert!(w.message.contains("dark theme"), "{}", w.message);
}

#[test]
fn low_contrast_layout_overrides_and_inherited_colours_warn_too() {
    // A Layout override is the user's choice, so it is reported with that
    // Layout (the Group's own colour is reported with the Project).
    let layout = "format_version = 1\n\n[entries.top]\ncolor = \"#fde047\"\n";
    let dir = project(&[("kpdb.toml", NESTED), ("layouts/alt.toml", layout)]);
    let l = Session::open(&dir).unwrap().resolve_layout(Some("alt"));
    assert_eq!(contrast_codes(&l.diagnostics, "top"), ["KP0953"]);
}

#[test]
fn an_inherited_colour_that_starts_failing_is_reported_where_it_starts() {
    // #969696 and its lightened child #ababab read under the dark theme's
    // light label; the grandchild #bcbcbc, one step paler, does not.
    let dir = project(&[("kpdb.toml", &NESTED.replace("#102030", "#969696"))]);
    let s = Session::open(&dir).unwrap();
    let l = s.layout();
    assert_eq!(hex(&l, "leaf").as_deref(), Some("#bcbcbc"));
    assert!(contrast_codes(&l.diagnostics, "top").is_empty());
    assert!(contrast_codes(&l.diagnostics, "mid").is_empty());
    assert_eq!(contrast_codes(&l.diagnostics, "leaf"), ["KP0953"]);
    assert!(contrast_codes(s.diagnostics(), "top").is_empty());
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

#[test]
fn an_objects_own_layout_colour_is_used_as_it_is() {
    let layout = "format_version = 1\n\n[entries.in_leaf]\ncolor = \"#336699\"\n";
    let dir = project(&[("kpdb.toml", NESTED), ("layouts/alt.toml", layout)]);
    let l = Session::open(&dir).unwrap().resolve_layout(Some("alt"));
    assert_eq!(hex(&l, "in_leaf").as_deref(), Some("#336699"));
}

#[test]
fn the_complement_turns_the_hue_half_way_round_and_keeps_lightness() {
    use kpdb_core::color::Rgb;
    assert_eq!(Rgb(0xf5, 0x86, 0x0a).complement().to_hex(), "#0a79f5");
    assert_eq!(Rgb(0xfd, 0xe0, 0x47).complement().to_hex(), "#4764fd");
    // greys have no hue to turn
    assert_eq!(Rgb(0x80, 0x80, 0x80).complement(), Rgb(0x80, 0x80, 0x80));
}

#[test]
fn the_label_stays_the_themes_unless_it_would_be_hard_to_read() {
    use kpdb_core::color::{contrast, label_for, Rgb, Theme, MIN_CONTRAST};
    // a pale fill: the light theme's dark label is fine
    assert_eq!(
        label_for(Theme::Light, Rgb(0xff, 0xf0, 0xd0)),
        Theme::Light.label()
    );
    // a dark fill in the light theme: switch to the light label
    let dark = Rgb(0x10, 0x20, 0x40);
    assert_eq!(label_for(Theme::Light, dark), Theme::Dark.label());
    // a pale fill in the dark theme: switch to the dark label
    let pale = Rgb(0xfd, 0xe0, 0x47);
    assert_eq!(label_for(Theme::Dark, pale), Theme::Light.label());
    for (t, f) in [(Theme::Light, dark), (Theme::Dark, pale)] {
        assert!(contrast(f, label_for(t, f)) >= MIN_CONTRAST);
    }
}
