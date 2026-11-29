//! Seam: `EditField` with the less common Field attributes (precision,
//! scale, unsigned, timezone, default).

mod common;
use common::project;
use kpdb_core::command::{EditField, FieldEdit, Session};
use kpdb_core::model::Literal;

const SRC: &str = r#"format_version = 1

[tables.t]
primary_key = ["a"]

[tables.t.fields.a]
type = "decimal"
"#;

fn edit(s: &mut Session, e: FieldEdit) {
    s.apply(&EditField {
        table: "t".into(),
        id: "a".into(),
        edits: vec![e],
    })
    .unwrap();
}

#[test]
fn precision_scale_unsigned_and_timezone_are_written_and_removable() {
    let dir = project(&[("kpdb.toml", SRC)]);
    let mut s = Session::open(&dir).unwrap();
    edit(&mut s, FieldEdit::Precision(Some(12)));
    edit(&mut s, FieldEdit::Scale(Some(2)));
    let f = &s.project().manifest.tables["t"].fields["a"];
    assert_eq!((f.precision, f.scale), (Some(12), Some(2)));
    edit(&mut s, FieldEdit::Scale(None));
    assert_eq!(s.project().manifest.tables["t"].fields["a"].scale, None);

    edit(&mut s, FieldEdit::Precision(None));
    edit(&mut s, FieldEdit::Type("integer".into()));
    edit(&mut s, FieldEdit::Unsigned(true));
    assert_eq!(
        s.project().manifest.tables["t"].fields["a"].unsigned,
        Some(true)
    );
    edit(&mut s, FieldEdit::Unsigned(false));
    assert_eq!(s.project().manifest.tables["t"].fields["a"].unsigned, None);

    edit(&mut s, FieldEdit::Type("datetime".into()));
    edit(&mut s, FieldEdit::Timezone(true));
    assert_eq!(
        s.project().manifest.tables["t"].fields["a"].timezone,
        Some(true)
    );
}

#[test]
fn a_default_is_replaced_as_a_whole() {
    let dir = project(&[("kpdb.toml", SRC)]);
    let mut s = Session::open(&dir).unwrap();
    edit(&mut s, FieldEdit::DefaultValue(Some(Literal::Int(5))));
    let d = s.project().manifest.tables["t"].fields["a"]
        .default
        .as_ref()
        .unwrap();
    assert_eq!(d.value, Some(Literal::Int(5)));
    edit(&mut s, FieldEdit::DefaultExpression(Some("now()".into())));
    let d = s.project().manifest.tables["t"].fields["a"]
        .default
        .as_ref()
        .unwrap();
    assert_eq!(
        (d.value.clone(), d.expression.as_deref()),
        (None, Some("now()"))
    );
    edit(&mut s, FieldEdit::DefaultSequence(None));
    assert!(s.project().manifest.tables["t"].fields["a"]
        .default
        .is_none());
}
