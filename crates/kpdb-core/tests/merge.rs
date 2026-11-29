//! The three-way merge of one Object: Source vs Project vs Baseline, per
//! attribute. Source-agnostic: it sees only attribute states.
use kpdb_core::merge::{merge_object, Action, Edit, ObjectState, Resolution, Resolutions, Val};

fn state(attrs: &[(&str, &str, &str)]) -> ObjectState {
    let mut s = ObjectState::default();
    for (el, a, v) in attrs {
        s.set(el, a, Val::Str((*v).to_string()));
    }
    s
}

fn none() -> Resolutions {
    Resolutions::default()
}

#[test]
fn a_change_on_one_side_only_is_taken_or_kept() {
    let base = state(&[("", "comment", "a"), ("field:x", "type", "integer")]);
    // Source changed the type; Project untouched: take it.
    let source = state(&[("", "comment", "a"), ("field:x", "type", "string")]);
    let m = merge_object("t", Some(&base), Some(&base), Some(&source), &none());
    assert!(m.conflicts.is_empty());
    assert_eq!(
        m.edits,
        [Edit::Set {
            element: "field:x".into(),
            attr: "type".into(),
            from: Some(Val::Str("integer".into())),
            to: Some(Val::Str("string".into())),
        }]
    );
    // Project changed the comment; Source untouched: keep Project's.
    let project = state(&[("", "comment", "mine"), ("field:x", "type", "integer")]);
    let m = merge_object("t", Some(&base), Some(&project), Some(&base), &none());
    assert!(m.conflicts.is_empty() && m.edits.is_empty());
    assert_eq!(m.action, Action::None);
    let _ = Resolution::Source;
}
