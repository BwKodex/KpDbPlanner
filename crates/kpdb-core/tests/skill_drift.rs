//! The committed Agent skill (`.agents/skills/kpdb-project/`) must match the
//! files embedded in `kpdb-core`, marker line excepted.

use std::path::PathBuf;

/// Lines of `text` without the marker line (`{marker}` in the embedded text,
/// the expanded `kpdb-agent-skill:` line in a saved copy).
fn without_marker(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| {
            let l = l.trim();
            l != "{marker}" && !l.contains("kpdb-agent-skill:")
        })
        .collect()
}

fn check(name: &str, embedded: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.agents/skills/kpdb-project")
        .join(name);
    let committed = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    assert_eq!(
        without_marker(&committed),
        without_marker(embedded),
        "{} drifted from crates/kpdb-core/src/skill/{name}; the embedded file is the source of truth (re-run `kpdb skill install`)",
        path.display()
    );
}

#[test]
fn committed_skill_matches_embedded() {
    check("SKILL.md", include_str!("../src/skill/SKILL.md"));
    check("reference.md", include_str!("../src/skill/reference.md"));
}
