//! Byte-identical output: the arrangement of fixed synthetic inputs is
//! compared with checked-in files, on every OS in CI (ADR 0007).
//! Regenerate with `UPDATE_GOLDEN=1 cargo test -p kpdb-arrange --test golden`.

mod shapes;

use kpdb_arrange::*;

fn dump(input: &Input, a: &Arrangement) -> String {
    let mut s = String::new();
    for (n, p) in input.nodes.iter().zip(&a.placements) {
        match p {
            Some(p) => s.push_str(&format!(
                "{} {} {} {}x{} @{},{}\n",
                n.id, p.x, p.y, p.w, p.h, p.ox, p.oy
            )),
            None => s.push_str(&format!("{} -\n", n.id)),
        }
    }
    s
}

fn golden(name: &str, input: &Input) {
    let out = arrange(input).unwrap();
    let text = dump(input, &out);
    let path = format!("{}/tests/golden/{name}.txt", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default();
    // Checked-in files may have CRLF on Windows checkouts.
    assert_eq!(
        text,
        want.replace("\r\n", "\n"),
        "{name} differs from {path}"
    );
}

#[test]
fn nested_arrangement_matches_golden() {
    golden("nested", &shapes::nested(5, 150, 3).input);
}

#[test]
fn flat_arrangement_matches_golden() {
    golden("flat", &shapes::flat(9, 120).input);
}

#[test]
fn hub_heavy_arrangement_matches_golden() {
    golden("hub", &shapes::hubby(4, 150, 3).input);
}
