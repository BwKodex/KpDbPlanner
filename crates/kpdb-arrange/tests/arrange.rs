mod shapes;

use kpdb_arrange::*;

fn leaf(id: &str, parent: Option<usize>) -> Node {
    Node {
        id: id.into(),
        parent,
        kind: Kind::Leaf { w: 192, h: 128 },
        existing: None,
    }
}

fn link(a: usize, b: usize, weight: u32) -> Link {
    Link { a, b, weight }
}

#[test]
fn flat_tables_do_not_overlap() {
    let nodes: Vec<Node> = (0..12).map(|i| leaf(&format!("t{i}"), None)).collect();
    let links = (0..11).map(|i| link(i, i + 1, 1)).collect();
    let input = Input {
        nodes,
        links,
        root: None,
        keep_existing: false,
    };
    let out = arrange(&input).unwrap();
    assert_eq!(shapes::overlap_and_containment(&input, &out), (0, 0));
}

/// Group `g` (0) holds a0..a3 (2..5) and Group `h` (1), which holds b0..b3.
fn tiny_nested() -> Input {
    let mut input = Input::default();
    for (id, parent) in [("g", None), ("h", Some(0))] {
        input.nodes.push(Node {
            id: id.into(),
            parent,
            kind: Kind::Group { collapsed: false },
            existing: None,
        });
    }
    for i in 0..4 {
        input.nodes.push(leaf(&format!("a{i}"), Some(0)));
    }
    for i in 0..4 {
        input.nodes.push(leaf(&format!("b{i}"), Some(1)));
    }
    input.links.push(link(2, 6, 2));
    input.links.push(link(3, 4, 1));
    input
}

#[test]
fn cancelled_before_start_returns_cancelled() {
    let input = tiny_nested();
    let always = || true;
    let r = arrange_with(
        &input,
        &mut Options {
            cancel: Some(&always),
            ..Options::default()
        },
    );
    assert_eq!(r.unwrap_err(), Cancelled);
}

#[test]
fn progress_counts_every_group_including_the_project() {
    let input = tiny_nested();
    let mut seen = Vec::new();
    let mut cb = |p: Progress| seen.push((p.groups_done, p.groups_total));
    arrange_with(
        &input,
        &mut Options {
            progress: Some(&mut cb),
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(seen, vec![(1, 3), (2, 3), (3, 3)]);
}

#[test]
fn nested_groups_contain_their_children_without_overlap() {
    let input = tiny_nested();
    let out = arrange(&input).unwrap();
    assert_eq!(shapes::overlap_and_containment(&input, &out), (0, 0));
}

#[test]
fn arranging_a_subtree_leaves_the_rest_unplaced() {
    let mut input = tiny_nested();
    input.root = Some(1);
    let out = arrange(&input).unwrap();
    assert!(out.placements[0].is_none() && out.placements[2].is_none());
    assert!(out.placements[1].is_none(), "the root Group is in `root`");
    assert!(out.placements[6..].iter().all(Option::is_some));
    let root = out.root.unwrap();
    assert!(root.w > 0 && root.h > 0);
    assert_eq!(shapes::overlap_and_containment(&input, &out), (0, 0));
}

#[test]
fn keep_existing_never_moves_placed_nodes_and_places_only_the_rest() {
    let mut input = tiny_nested();
    // a0 and a1 already have positions, deliberately in a bad spot
    input.nodes[2].existing = Some((400, 200));
    input.nodes[3].existing = Some((24, 600));
    input.keep_existing = true;
    let out = arrange(&input).unwrap();
    let (a0, a1) = (out.placements[2].unwrap(), out.placements[3].unwrap());
    assert_eq!((a0.x, a0.y, a0.placed), (400, 200, false));
    assert_eq!((a1.x, a1.y, a1.placed), (24, 600, false));
    for i in [1, 4, 5] {
        assert!(out.placements[i].unwrap().placed, "node {i} had no entry");
    }
    assert_eq!(shapes::overlap_and_containment(&input, &out), (0, 0));
}

#[test]
fn same_input_gives_identical_output() {
    let s = shapes::nested(3, 200, 3);
    let a = arrange(&s.input).unwrap();
    let b = arrange(&s.input).unwrap();
    assert_eq!(shapes::digest(&a), shapes::digest(&b));
}
