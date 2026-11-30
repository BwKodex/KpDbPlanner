//! Seam: commands for the non-Table Object kinds (views, procedures,
//! triggers, sequences, enums).

mod common;

use common::project;
use kpdb_core::command::{
    AddObject, DeleteEnumValue, EditObject, ObjectAttr, Session, SetEnumValue,
};
use kpdb_core::model::ObjectKind;

const SHOP: &str = r#"format_version = 1

[groups.sales]

[tables.customer]
group = "sales"
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"
"#;

#[test]
fn add_a_view_with_dependencies_into_a_group() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    let applied = s
        .apply(&AddObject {
            kind: ObjectKind::View,
            id: None,
            group: Some("sales".into()),
            enum_values: vec![],
            attrs: vec![
                ObjectAttr::DbName(Some("v_customer".into())),
                ObjectAttr::DependsOn(vec!["customer".into()]),
                ObjectAttr::Definition(Some("select * from customer".into())),
            ],
        })
        .unwrap();
    assert_eq!(applied.changed_ids, vec!["v_customer".to_string()]);
    let v = &s.project().manifest.views["v_customer"];
    assert_eq!(v.group.as_deref(), Some("sales"));
    assert_eq!(v.depends_on, vec!["customer"]);
    assert!(s.undo().unwrap());
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SHOP);
}

#[test]
fn a_trigger_on_an_unknown_table_is_rejected() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    let err = s
        .apply(&AddObject {
            kind: ObjectKind::Trigger,
            id: Some("audit".into()),
            group: None,
            enum_values: vec![],
            attrs: vec![ObjectAttr::Table("ghost".into())],
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0119");
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SHOP);
}

#[test]
fn edit_any_object_by_id_and_reject_a_wrong_attribute_for_its_kind() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&AddObject {
        kind: ObjectKind::Sequence,
        id: Some("invoice_no".into()),
        group: None,
        enum_values: vec![],
        attrs: vec![ObjectAttr::Start(Some(1000))],
    })
    .unwrap();
    s.apply(&EditObject {
        id: "invoice_no".into(),
        attrs: vec![
            ObjectAttr::Increment(Some(5)),
            ObjectAttr::Comment(Some("numbers".into())),
        ],
    })
    .unwrap();
    let q = &s.project().manifest.sequences["invoice_no"];
    assert_eq!((q.start, q.increment), (Some(1000), Some(5)));
    let err = s
        .apply(&EditObject {
            id: "invoice_no".into(),
            attrs: vec![ObjectAttr::Definition(Some("x".into()))],
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0802");
    let err = s
        .apply(&EditObject {
            id: "nothing".into(),
            attrs: vec![],
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0601");
}

#[test]
fn enum_values_are_added_replaced_and_deleted() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&AddObject {
        kind: ObjectKind::Enum,
        id: Some("status".into()),
        group: None,
        enum_values: vec!["active".into()],
        attrs: vec![],
    })
    .unwrap();
    s.apply(&SetEnumValue {
        enum_id: "status".into(),
        key: "closed".into(),
        value: None,
        display_name: Some("Closed".into()),
    })
    .unwrap();
    s.apply(&SetEnumValue {
        enum_id: "status".into(),
        key: "closed".into(),
        value: Some("C".into()),
        display_name: None,
    })
    .unwrap();
    let e = &s.project().manifest.enums["status"];
    assert_eq!(e.values["closed"].value.as_deref(), Some("C"));
    assert_eq!(e.values["closed"].display_name, None);
    s.apply(&DeleteEnumValue {
        enum_id: "status".into(),
        key: "closed".into(),
    })
    .unwrap();
    assert_eq!(s.project().manifest.enums["status"].values.len(), 1);
    // an enum cannot be left without values
    let err = s
        .apply(&DeleteEnumValue {
            enum_id: "status".into(),
            key: "active".into(),
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0111");
    while s.undo().unwrap() {}
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SHOP);
}
