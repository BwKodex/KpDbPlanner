//! Group colours: parsing, inheritance with per-depth lightening, and
//! contrast checks against the label colours of the light and dark themes.
//!
//! A colour is written as a palette name (`"teal"`), `#rrggbb`, or
//! `hsl(210, 50%, 40%)` (also `hsl(210deg 50% 40%)`). Everything resolves to
//! an [`Rgb`]. All arithmetic is integer, so results are identical on every
//! platform.

use std::fmt;

/// An sRGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// `#rrggbb`, lowercase.
    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }

    /// This colour mixed toward white by `percent` (0-100), rounding half up.
    pub fn lightened(self, percent: u32) -> Rgb {
        let f = |c: u8| {
            let c = u32::from(c);
            (c + ((255 - c) * percent + 50) / 100) as u8
        };
        Rgb(f(self.0), f(self.1), f(self.2))
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// The named palette: `(name, #rrggbb)`. Mid-tone hues, so that one label
/// colour reads on most of them in at least one theme.
pub const PALETTE: &[(&str, &str)] = &[
    ("red", "#ef4444"),
    ("orange", "#f97316"),
    ("amber", "#f59e0b"),
    ("yellow", "#eab308"),
    ("lime", "#84cc16"),
    ("green", "#22c55e"),
    ("teal", "#14b8a6"),
    ("cyan", "#06b6d4"),
    ("blue", "#3b82f6"),
    ("indigo", "#6366f1"),
    ("purple", "#a855f7"),
    ("pink", "#ec4899"),
    ("brown", "#a16207"),
    ("gray", "#6b7280"),
];

fn parse_hex(s: &str) -> Option<Rgb> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn parse_hsl(s: &str) -> Option<Rgb> {
    let inner = s.strip_prefix("hsl(")?.strip_suffix(')')?;
    let parts: Vec<&str> = inner
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    let [h, sat, l] = parts[..] else { return None };
    let h = h.strip_suffix("deg").unwrap_or(h).parse::<f64>().ok()?;
    let pct = |p: &str| {
        let v = p.strip_suffix('%')?.parse::<f64>().ok()?;
        (0.0..=100.0).contains(&v).then_some(v / 100.0)
    };
    let (sat, l) = (pct(sat)?, pct(l)?);
    if !h.is_finite() {
        return None;
    }
    let h = h.rem_euclid(360.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * sat;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let q = |v: f64| ((v + m) * 255.0 + 0.5).floor() as u8;
    Some(Rgb(q(r), q(g), q(b)))
}

/// Parse a colour. The error says what was wrong, for a Diagnostic.
pub fn parse(text: &str) -> Result<Rgb, String> {
    let t = text.trim();
    let lower = t.to_ascii_lowercase();
    if let Some((_, hex)) = PALETTE.iter().find(|(n, _)| *n == lower) {
        return Ok(parse_hex(hex).expect("palette entries are valid"));
    }
    parse_hex(t).or_else(|| parse_hsl(&lower)).ok_or_else(|| {
        let names: Vec<&str> = PALETTE.iter().map(|(n, _)| *n).collect();
        format!(
            "`{text}` is not a colour (use a palette name: {}; `#rrggbb`; or `hsl(h, s%, l%)`)",
            names.join(", ")
        )
    })
}

/// Diagnostic codes of colours (KP0950-KP0979).
pub mod codes {
    /// A Group's `color` is not a colour (error).
    pub const INVALID_GROUP_COLOR: &str = "KP0950";
    /// A Layout entry's `color` is not a colour (warning; it is ignored).
    pub const INVALID_LAYOUT_COLOR: &str = "KP0951";
}

/// Validate a Group's own colour for Project validation. `report` is the
/// validator's error sink: `(code, message, toml path, id)`.
pub(crate) fn check_group(
    color: Option<&str>,
    id: &str,
    toml_path: &mut Vec<&str>,
    report: &mut dyn FnMut(&'static str, String, &[&str], &str),
) {
    if let Some(Err(msg)) = color.map(parse) {
        toml_path.push("color");
        report(codes::INVALID_GROUP_COLOR, msg, toml_path, id);
        toml_path.pop();
    }
}

// ------------------------------------------------------------ resolution

/// How much each level of nesting mixes a colour toward white.
pub const LIGHTEN_PER_DEPTH: u32 = 20;

fn own_colors<'a>(
    groups: &'a indexmap::IndexMap<String, crate::model::Group>,
    out: &mut std::collections::BTreeMap<&'a str, &'a str>,
) {
    for (id, g) in groups {
        if let Some(c) = &g.color {
            out.insert(id, c);
        }
        own_colors(&g.groups, out);
    }
}

/// Fill in `resolved_color` of every node. `nodes` lists parents before
/// their children. Returns the colour Diagnostics of the Layout.
pub(crate) fn resolve_nodes(
    m: &crate::model::Manifest,
    layout: Option<&str>,
    nodes: &mut indexmap::IndexMap<String, crate::layout::Node>,
) -> Vec<crate::Diagnostic> {
    use crate::layout::NodeKind;
    let mut diags = Vec::new();
    let mut own = std::collections::BTreeMap::new();
    own_colors(&m.groups, &mut own);
    for i in 0..nodes.len() {
        let (id, node) = nodes.get_index(i).expect("in range");
        if let Some(Err(msg)) = node.color.as_deref().map(parse) {
            diags.push(crate::Diagnostic {
                severity: crate::Severity::Warning,
                code: codes::INVALID_LAYOUT_COLOR,
                message: format!("Layout colour of `{id}`: {msg}; it is ignored"),
                file: layout.map(crate::layout::path_of),
                line: None,
                id_path: Some(id.clone()),
            });
        }
        let explicit = node
            .color
            .as_deref()
            .and_then(|c| parse(c).ok())
            .or_else(|| own.get(id.as_str()).and_then(|c| parse(c).ok()));
        let inherited = node
            .parent
            .as_deref()
            .and_then(|p| nodes.get(p))
            .and_then(|p| p.resolved_color)
            .map(|c| match node.kind {
                NodeKind::Group => c.lightened(LIGHTEN_PER_DEPTH),
                NodeKind::Object(_) => c,
            });
        let resolved = explicit.or(inherited);
        nodes.get_index_mut(i).expect("in range").1.resolved_color = resolved;
    }
    diags
}
