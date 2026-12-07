//! Table colours: a Table takes the complement of its Group's colour unless it
//! has a colour of its own (set per Layout), and the label colour follows the
//! contrast with the fill.

mod common;

use kpdb_app::{Attr, EditRequest, ThemeName};

const MANIFEST: &str = r##"format_version = 1

[groups.sales]
color = "#f5860a"

[tables.order]
group = "sales"

[tables.order.fields.id]
type = "integer"

[tables.loose]

[tables.loose.fields.id]
type = "integer"
"##;

fn fill(app: &kpdb_app::AppCore, theme: ThemeName, id: &str) -> Option<String> {
    let scene = app.scene(theme).unwrap();
    scene
        .nodes
        .iter()
        .find(|n| n.id == id)
        .unwrap()
        .fill
        .clone()
}

#[test]
fn a_table_in_a_coloured_group_is_drawn_in_the_complementary_colour() {
    let e = common::env(MANIFEST, &[]);
    let group = fill(&e.app, ThemeName::Light, "sales").unwrap();
    let table = fill(&e.app, ThemeName::Light, "order").unwrap();
    assert_ne!(group, table);
    // complement of #f5860a is #0a79f5, mixed 40% toward the white surface
    assert_eq!(table, "#6caff9");
    assert_eq!(fill(&e.app, ThemeName::Light, "loose"), None);
}

#[test]
fn a_table_colour_can_be_set_and_cleared_and_is_undoable() {
    let e = common::env(MANIFEST, &[]);
    let set = |c: Option<&str>| {
        e.app
            .edit(EditRequest::SetLayoutColor {
                id: "order".into(),
                color: c.map(String::from),
            })
            .unwrap()
    };
    set(Some("#22c55e"));
    assert_eq!(
        fill(&e.app, ThemeName::Light, "order").as_deref(),
        Some("#7adc9e")
    );
    assert_eq!(
        e.app.inspector("order").unwrap().color.as_deref(),
        Some("#22c55e")
    );
    set(None);
    assert_eq!(
        fill(&e.app, ThemeName::Light, "order").as_deref(),
        Some("#6caff9")
    );
    assert_eq!(e.app.inspector("order").unwrap().color, None);
    e.app.undo().unwrap();
    assert_eq!(
        e.app.inspector("order").unwrap().color.as_deref(),
        Some("#22c55e")
    );
    let bad = e.app.edit(EditRequest::SetLayoutColor {
        id: "order".into(),
        color: Some("bluish".into()),
    });
    assert!(bad.is_err());
    let _ = Attr {
        key: String::new(),
        value: None,
    };
}

#[test]
fn the_text_colour_is_black_or_white_for_the_best_contrast_with_the_fill() {
    let e = common::env(MANIFEST, &[]);
    e.app
        .edit(EditRequest::SetLayoutColor {
            id: "loose".into(),
            color: Some("#fde047".into()),
        })
        .unwrap();
    let text = |theme, id: &str| {
        let sc = e.app.scene(theme).unwrap();
        sc.nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
            .text_color
            .clone()
    };
    // pale yellow: black in both themes (it stays light enough even mixed toward dark)
    assert_eq!(text(ThemeName::Light, "loose").as_deref(), Some("#000000"));
    assert_eq!(text(ThemeName::Dark, "loose").as_deref(), Some("#000000"));
    // navy goes deep in the dark theme: white
    e.app
        .edit(EditRequest::SetLayoutColor {
            id: "loose".into(),
            color: Some("#0a1a40".into()),
        })
        .unwrap();
    assert_eq!(text(ThemeName::Dark, "loose").as_deref(), Some("#ffffff"));
    // no colour, no override: the theme's own label is used
    e.app
        .edit(EditRequest::SetLayoutColor {
            id: "loose".into(),
            color: None,
        })
        .unwrap();
    assert_eq!(text(ThemeName::Light, "loose"), None);
}

#[test]
fn a_text_colour_can_be_set_by_hand_and_cleared() {
    let e = common::env(MANIFEST, &[]);
    let node = |id: &str| {
        let sc = e.app.scene(ThemeName::Light).unwrap();
        sc.nodes.into_iter().find(|n| n.id == id).unwrap()
    };
    e.app
        .edit(EditRequest::SetLayoutTextColor {
            id: "order".into(),
            color: Some("#336699".into()),
        })
        .unwrap();
    let n = node("order");
    assert_eq!(n.text_color.as_deref(), Some("#336699"));
    assert_eq!(n.text_manual, Some(true));
    // an uncoloured node can have one too
    e.app
        .edit(EditRequest::SetLayoutTextColor {
            id: "loose".into(),
            color: Some("red".into()),
        })
        .unwrap();
    assert_eq!(node("loose").text_color.as_deref(), Some("#ef4444"));
    assert_eq!(
        e.app.inspector("order").unwrap().text_color.as_deref(),
        Some("#336699")
    );
    let bad = e.app.edit(EditRequest::SetLayoutTextColor {
        id: "order".into(),
        color: Some("bluish".into()),
    });
    assert!(bad.is_err());
    e.app
        .edit(EditRequest::SetLayoutTextColor {
            id: "order".into(),
            color: None,
        })
        .unwrap();
    let n = node("order");
    assert_eq!(n.text_manual, None);
    assert_ne!(n.text_color.as_deref(), Some("#336699"));
}

#[test]
fn a_diagnostic_names_the_element_by_its_display_name_too() {
    let manifest = r##"format_version = 1

[groups.sales]
display_name = "Sales team"
color = "bluish"

[tables.order]
group = "sales"
display_name = "Customer orders"

[tables.order.fields.id]
type = "integer"
"##;
    let e = common::env(manifest, &[]);
    let diags = e.app.diagnostics().unwrap();
    let d = diags
        .iter()
        .find(|d| d.id_path.as_deref() == Some("sales"))
        .expect("a Diagnostic for the Group");
    assert!(
        d.message.contains("`bluish`") && d.message.ends_with("(display name: Sales team)"),
        "{}",
        d.message
    );
}
