//! The canvas link tooltip: a link in the scene is explained on demand —
//! which end is the parent and which the child, through which columns, with
//! what referential actions.

use std::path::{Path, PathBuf};

use kpdb_app::{AppCore, ThemeName};
use kpdb_bench::Shape;

fn open(name: &str) -> (AppCore, PathBuf) {
    let dir = std::env::temp_dir().join(format!("kpdb-linkdetails-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    kpdb_bench::generate(&Shape::small(false), &dir).unwrap();
    let app = AppCore::new();
    app.open_project(Path::new(&dir)).expect("opens");
    (app, dir)
}

#[test]
fn a_foreign_key_link_names_the_child_and_the_parent() {
    let (app, _dir) = open("fk");
    let scene = app.scene(ThemeName::Light).unwrap();
    let link = scene
        .links
        .iter()
        .find(|l| l.kind == "fk" && l.from == "t0001")
        .expect("t0001 has a foreign key to t0000");
    assert_eq!(link.name, "fk_parent", "the scene says which constraint");

    let d = app
        .link_details(&link.from, &link.to, &link.kind, &link.name)
        .unwrap();
    assert_eq!(d.kind, "fk");
    assert_eq!(d.name.as_deref(), Some("fk_parent"));
    assert_eq!(
        (d.from.id.as_str(), d.from.role.as_str()),
        ("t0001", "child")
    );
    assert_eq!(d.from.columns, ["parent_id"]);
    assert_eq!((d.to.id.as_str(), d.to.role.as_str()), ("t0000", "parent"));
    assert_eq!(
        d.to.columns,
        ["id"],
        "no explicit target columns: the primary key"
    );
    assert_eq!(d.on_delete.as_deref(), Some("cascade"));
    assert_eq!(d.relationship.as_deref(), Some("one-to-many"));
    assert_eq!(d.optional, Some(true), "parent_id is nullable");
}

#[test]
fn a_link_that_no_longer_exists_is_refused() {
    let (app, _dir) = open("gone");
    let err = app
        .link_details("t0001", "t0000", "fk", "no_such_fk")
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1501");
}

mod common;

const ONE_AND_MANY: &str = r#"format_version = 1
name = "shop"

[tables.customer]
primary_key = ["id"]
[tables.customer.fields.id]
type = "integer"

[tables.profile]
primary_key = ["customer_id"]
[tables.profile.fields.customer_id]
type = "integer"
[tables.profile.foreign_keys.fk_customer]
fields = ["customer_id"]
references = "customer"

[tables.invoice]
primary_key = ["id"]
[tables.invoice.fields.id]
type = "integer"
[tables.invoice.fields.customer_id]
type = "integer"
[tables.invoice.foreign_keys.fk_customer]
fields = ["customer_id"]
references = "customer"

[tables.login]
primary_key = ["id"]
[tables.login.fields.id]
type = "integer"
[tables.login.fields.customer_id]
type = "integer"
[tables.login.unique.one_per_customer]
fields = ["customer_id"]
[tables.login.foreign_keys.fk_customer]
fields = ["customer_id"]
references = "customer"

[views.customer_names]
depends_on = ["customer"]
"#;

#[test]
fn a_scene_link_says_whether_it_is_one_to_one_or_one_to_many() {
    let e = common::env(ONE_AND_MANY, &[]);
    let scene = e.app.scene(ThemeName::Light).unwrap();
    let card = |from: &str| {
        scene
            .links
            .iter()
            .find(|l| l.from == from)
            .unwrap_or_else(|| panic!("no link from {from}"))
            .cardinality
            .clone()
    };
    assert_eq!(
        card("invoice"),
        "many",
        "an ordinary foreign key: one parent, many children"
    );
    assert_eq!(card("profile"), "one", "the foreign key is the primary key");
    assert_eq!(card("login"), "one", "the foreign key column is unique");
    assert_eq!(
        card("customer_names"),
        "",
        "a view dependency has no cardinality"
    );
}

#[test]
fn the_cardinality_the_scene_shows_is_the_one_the_tooltip_explains() {
    let e = common::env(ONE_AND_MANY, &[]);
    let scene = e.app.scene(ThemeName::Light).unwrap();
    for l in scene.links.iter().filter(|l| l.kind == "fk") {
        let d = e
            .app
            .link_details(&l.from, &l.to, &l.kind, &l.name)
            .unwrap();
        let expect = if d.relationship.as_deref() == Some("one-to-one") {
            "one"
        } else {
            "many"
        };
        assert_eq!(l.cardinality, expect, "{}", l.from);
    }
}
