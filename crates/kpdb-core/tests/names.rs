//! Names that become file names or paths must not leave their folder.
mod common;

use kpdb_core::names::{is_contained, is_slug, join_contained};

#[test]
fn relative_paths_stay_inside_their_root() {
    for ok in ["a.py", "core/models.py", "a/b/c.txt"] {
        assert!(is_contained(ok), "{ok}");
    }
    for bad in [
        "",
        "..",
        "../x",
        "a/../../x",
        "/etc/passwd",
        "a\\..\\x",
        "C:\\x",
        "C:x",
        "a\0b",
        "./x/../..",
    ] {
        assert!(!is_contained(bad), "{bad:?}");
    }
    let root = std::path::Path::new("/p/src");
    assert_eq!(
        join_contained(root, "core/models.py").unwrap(),
        root.join("core/models.py")
    );
    assert!(join_contained(root, "../evil.py").is_none());
}

#[test]
fn slug_rule_is_shared() {
    assert!(is_slug("a-b_c9"));
    assert!(!is_slug("A"));
    assert!(!is_slug(""));
}

#[test]
fn django_app_labels_that_are_paths_are_errors() {
    for manifest in [
        "format_version = 1\n\n[targets.django]\ndefault_app = \"../evil\"\n",
        "format_version = 1\n\n[groups.g]\nname = \"G\"\n\n[targets.django.apps]\ng = \"a/b\"\n",
    ] {
        let dir = common::project(&[("kpdb.toml", manifest)]);
        let opened = kpdb_core::open(&dir);
        assert!(
            opened
                .diagnostics
                .iter()
                .any(|d| d.code == kpdb_core::diagnostic::code::INVALID_APP_LABEL),
            "{manifest}: {:?}",
            opened.diagnostics
        );
    }
}
