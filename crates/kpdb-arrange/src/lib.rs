//! Auto-arrange: a bottom-up, relationship-aware, force-directed layout over
//! a plain data model (ADR 0007). Pure integer maths, no dependencies.

/// What a node is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A Group; its box is derived from its children. A collapsed Group is
    /// drawn as a fixed tile.
    Group { collapsed: bool },
    /// A Table or other Object with a known size.
    Leaf { w: i64, h: i64 },
}

#[derive(Debug, Clone)]
pub struct Node {
    pub id: String,
    /// Index of the parent Group; `None` is the Project root.
    pub parent: Option<usize>,
    pub kind: Kind,
    /// An existing position (anchor relative to the parent) for
    /// keep-existing mode.
    pub existing: Option<(i64, i64)>,
}

/// A weighted relationship between two nodes (a foreign key, a view
/// dependency, a trigger).
#[derive(Debug, Clone, Copy)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    pub weight: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Input {
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    /// The Group to arrange (`None`: the whole Project).
    pub root: Option<usize>,
    pub keep_existing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
    pub ox: i64,
    pub oy: i64,
    pub placed: bool,
}

#[derive(Debug, Clone)]
pub struct Arrangement {
    pub placements: Vec<Option<Placement>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

pub fn arrange(_input: &Input) -> Result<Arrangement, Cancelled> {
    todo!()
}
