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
