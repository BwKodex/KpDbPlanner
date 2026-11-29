use kpdb_arrange::*;

fn leaf(id: &str, parent: Option<usize>) -> Node {
    Node {
        id: id.into(),
        parent,
        kind: Kind::Leaf { w: 192, h: 128 },
        existing: None,
    }
}

#[test]
fn flat_tables_do_not_overlap() {
    let nodes: Vec<Node> = (0..12).map(|i| leaf(&format!("t{i}"), None)).collect();
    let links = (0..11)
        .map(|i| Link {
            a: i,
            b: i + 1,
            weight: 1,
        })
        .collect();
    let input = Input {
        nodes,
        links,
        root: None,
        keep_existing: false,
    };
    let out = arrange(&input).unwrap();
    let ps: Vec<Placement> = out.placements.iter().map(|p| p.unwrap()).collect();
    for i in 0..ps.len() {
        for j in i + 1..ps.len() {
            let (a, b) = (ps[i], ps[j]);
            let apart =
                a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
            assert!(apart, "{i} overlaps {j}");
        }
    }
}
