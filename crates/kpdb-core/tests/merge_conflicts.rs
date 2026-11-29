//! Conflicts, convergence, elements and whole-Object removal in the merge.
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
fn the_same_attribute_changed_on_both_sides_is_a_conflict_until_resolved() {
    let base = state(&[("field:x", "type", "integer")]);
    let project = state(&[("field:x", "type", "decimal")]);
    let source = state(&[("field:x", "type", "string")]);
    let m = merge_object("t", Some(&base), Some(&project), Some(&source), &none());
    assert!(m.edits.is_empty());
    assert_eq!(m.conflicts.len(), 1);
    assert_eq!(m.conflicts[0].key, "t/field:x/type");
    assert_eq!(m.conflicts[0].project.as_deref(), Some("decimal"));
    assert_eq!(m.conflicts[0].source.as_deref(), Some("string"));

    let mut r = Resolutions::default();
    r.by_key.insert("t/field:x/type".into(), Resolution::Source);
    let m = merge_object("t", Some(&base), Some(&project), Some(&source), &r);
    assert!(m.conflicts.is_empty());
    assert_eq!(m.edits.len(), 1);
    r.by_key
        .insert("t/field:x/type".into(), Resolution::Project);
    let m = merge_object("t", Some(&base), Some(&project), Some(&source), &r);
    assert!(m.conflicts.is_empty() && m.edits.is_empty());
}

#[test]
fn both_sides_making_the_same_change_is_not_a_conflict() {
    let base = state(&[("field:x", "type", "integer")]);
    let both = state(&[("field:x", "type", "string")]);
    let m = merge_object("t", Some(&base), Some(&both), Some(&both), &none());
    assert!(m.edits.is_empty() && m.conflicts.is_empty());
}

#[test]
fn elements_added_and_removed_in_the_source_follow_the_project() {
    let base = state(&[
        ("field:a", "type", "integer"),
        ("field:b", "type", "integer"),
    ]);
    let source = state(&[
        ("field:a", "type", "integer"),
        ("field:c", "type", "string"),
    ]);
    let m = merge_object("t", Some(&base), Some(&base), Some(&source), &none());
    assert_eq!(m.edits.len(), 2);
    assert!(matches!(&m.edits[0], Edit::RemoveElement { element } if element == "field:b"));
    assert!(matches!(&m.edits[1], Edit::AddElement { element, .. } if element == "field:c"));
    // the Project edited field b: removing it is a conflict
    let project = state(&[
        ("field:a", "type", "integer"),
        ("field:b", "type", "string"),
    ]);
    let m = merge_object("t", Some(&base), Some(&project), Some(&source), &none());
    assert_eq!(m.conflicts.len(), 1);
    assert_eq!(m.conflicts[0].key, "t/field:b");
}

#[test]
fn removing_an_object_needs_the_project_to_be_unchanged() {
    let base = state(&[("", "comment", "a")]);
    let m = merge_object("t", Some(&base), Some(&base), None, &none());
    assert_eq!(m.action, Action::Remove);
    let project = state(&[("", "comment", "mine")]);
    let m = merge_object("t", Some(&base), Some(&project), None, &none());
    assert_eq!(m.action, Action::None);
    assert_eq!(m.conflicts[0].key, "t");
    // Project-only Objects (no Baseline) are never removed
    let m = merge_object("t", None, Some(&project), None, &none());
    assert_eq!(m.action, Action::None);
    assert!(m.conflicts.is_empty());
}
