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
        self.mixed(Rgb(255, 255, 255), percent)
    }

    /// This colour mixed toward `other` by `percent` (0-100), rounding half
    /// up. Integer arithmetic only.
    pub fn mixed(self, other: Rgb, percent: u32) -> Rgb {
        let f = |a: u8, b: u8| {
            ((u32::from(a) * (100 - percent) + u32::from(b) * percent + 50) / 100) as u8
        };
        Rgb(f(self.0, other.0), f(self.1, other.1), f(self.2, other.2))
    }
}

impl Rgb {
    /// The complementary colour: the hue turned half way round, saturation
    /// and lightness kept. Greys come back unchanged.
    pub fn complement(self) -> Rgb {
        let (r, g, b) = (
            f64::from(self.0) / 255.0,
            f64::from(self.1) / 255.0,
            f64::from(self.2) / 255.0,
        );
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let d = max - min;
        if d == 0.0 {
            return self;
        }
        let l = (max + min) / 2.0;
        let s = d / (1.0 - (2.0 * l - 1.0).abs());
        let h = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        } * 60.0;
        let h = (h + 180.0) % 360.0;
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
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
        Rgb(q(r), q(g), q(b))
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
    /// A colour has too little contrast with the light theme's label
    /// (warning).
    pub const LOW_CONTRAST_LIGHT: &str = "KP0952";
    /// A colour has too little contrast with the dark theme's label
    /// (warning).
    pub const LOW_CONTRAST_DARK: &str = "KP0953";
    /// A Layout entry's `text_color` is not a colour (warning; it is
    /// ignored).
    pub const INVALID_LAYOUT_TEXT_COLOR: &str = "KP0954";
}

/// The two themes a Group colour is drawn under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

/// The label colour in the light theme: near-black.
pub const LABEL_LIGHT_THEME: Rgb = Rgb(0x1f, 0x23, 0x28);
/// The label colour in the dark theme: near-white.
pub const LABEL_DARK_THEME: Rgb = Rgb(0xf0, 0xf6, 0xfc);
/// The page surface of the light theme.
pub const SURFACE_LIGHT_THEME: Rgb = Rgb(0xff, 0xff, 0xff);
/// The page surface of the dark theme.
pub const SURFACE_DARK_THEME: Rgb = Rgb(0x0d, 0x11, 0x17);
/// How far a Group colour is mixed toward the theme's surface when it is
/// drawn as a fill, so one colour suits both themes.
pub const SURFACE_MIX_PERCENT: u32 = 40;
/// The least contrast ratio a label needs (WCAG AA for normal text).
pub const MIN_CONTRAST: f64 = 4.5;

impl Theme {
    pub const ALL: [Theme; 2] = [Theme::Light, Theme::Dark];

    /// The colour of Group labels in this theme.
    pub fn label(self) -> Rgb {
        match self {
            Theme::Light => LABEL_LIGHT_THEME,
            Theme::Dark => LABEL_DARK_THEME,
        }
    }

    /// The fill a Group colour is drawn with in this theme: the colour mixed
    /// 40% toward the theme's surface (paler in the light theme, deeper in
    /// the dark one). Labels sit on this fill, and contrast is checked
    /// against it.
    pub fn fill(self, c: Rgb) -> Rgb {
        let surface = match self {
            Theme::Light => SURFACE_LIGHT_THEME,
            Theme::Dark => SURFACE_DARK_THEME,
        };
        c.mixed(surface, SURFACE_MIX_PERCENT)
    }

    fn name(self) -> &'static str {
        match self {
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }

    fn code(self) -> &'static str {
        match self {
            Theme::Light => codes::LOW_CONTRAST_LIGHT,
            Theme::Dark => codes::LOW_CONTRAST_DARK,
        }
    }
}

/// The label colour to draw on `fill` in `theme`: the theme's own, unless its
/// contrast is below [`MIN_CONTRAST`], then whichever of the two theme labels
/// reads better.
pub fn label_for(theme: Theme, fill: Rgb) -> Rgb {
    let own = theme.label();
    if contrast(fill, own) >= MIN_CONTRAST {
        return own;
    }
    let (a, b) = (Theme::Light.label(), Theme::Dark.label());
    if contrast(fill, a) >= contrast(fill, b) {
        a
    } else {
        b
    }
}

/// The text colour for the best contrast against `bg`: white or black, the
/// two ends of the grey scale (any grey between them reads worse).
pub fn best_text(bg: Rgb) -> Rgb {
    let (white, black) = (Rgb(255, 255, 255), Rgb(0, 0, 0));
    if contrast(bg, white) >= contrast(bg, black) {
        white
    } else {
        black
    }
}

fn luminance(c: Rgb) -> f64 {
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2)
}

/// WCAG contrast ratio of two colours (1 to 21).
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Whether the label of `theme` is hard to read on Group colour `c` as
/// that theme draws it.
pub fn is_low_contrast(c: Rgb, theme: Theme) -> bool {
    contrast(theme.fill(c), theme.label()) < MIN_CONTRAST
}

fn low_contrast_message(what: &str, c: Rgb, theme: Theme) -> String {
    format!(
        "{what} {c} has too little contrast ({:.1}, at least {MIN_CONTRAST} needed) with its label in the {} theme",
        contrast(theme.fill(c), theme.label()),
        theme.name()
    )
}

/// The validator's sink: `(severity, code, message, toml path, id)`.
pub(crate) type Report<'a> = dyn FnMut(crate::Severity, &'static str, String, &[&str], &str) + 'a;

/// Validate a Group's own colour for Project validation. `report` is the
/// validator's sink: `(severity, code, message, toml path, id)`.
pub(crate) fn check_group(
    color: Option<&str>,
    id: &str,
    toml_path: &mut Vec<&str>,
    report: &mut Report,
) {
    use crate::Severity;
    let Some(color) = color else { return };
    toml_path.push("color");
    match parse(color) {
        Err(msg) => report(
            Severity::Error,
            codes::INVALID_GROUP_COLOR,
            msg,
            toml_path,
            id,
        ),
        Ok(c) => {
            for t in Theme::ALL.into_iter().filter(|t| is_low_contrast(c, *t)) {
                let msg = low_contrast_message(&format!("the colour of Group `{id}`"), c, t);
                report(Severity::Warning, t.code(), msg, toml_path, id);
            }
        }
    }
    toml_path.pop();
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
        if let Some(Err(msg)) = node.text_color.as_deref().map(parse) {
            diags.push(crate::Diagnostic {
                severity: crate::Severity::Warning,
                code: codes::INVALID_LAYOUT_TEXT_COLOR,
                message: format!("Layout text colour of `{id}`: {msg}; it is ignored"),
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
                NodeKind::Object(_) => c.complement(),
            });
        let resolved = explicit.or(inherited);
        if node.kind == NodeKind::Group {
            let override_c = node.color.as_deref().and_then(|c| parse(c).ok());
            let own_c = own.contains_key(id.as_str());
            let parent_c = node
                .parent
                .as_deref()
                .and_then(|p| nodes.get(p))
                .and_then(|p| p.resolved_color);
            for t in Theme::ALL {
                let msg = match (override_c, resolved) {
                    // a Layout override is reported with the Layout; a Group's
                    // own colour with the Project (see `check_group`)
                    (Some(c), _) if is_low_contrast(c, t) => {
                        low_contrast_message(&format!("the Layout colour of Group `{id}`"), c, t)
                    }
                    // an inherited colour is reported where it starts to fail
                    (None, Some(c))
                        if !own_c
                            && is_low_contrast(c, t)
                            && parent_c.is_some_and(|p| !is_low_contrast(p, t)) =>
                    {
                        low_contrast_message(
                            &format!("the colour of Group `{id}`, inherited and lightened,"),
                            c,
                            t,
                        )
                    }
                    _ => continue,
                };
                diags.push(crate::Diagnostic {
                    severity: crate::Severity::Warning,
                    code: t.code(),
                    message: msg,
                    file: layout.map(crate::layout::path_of),
                    line: None,
                    id_path: Some(id.clone()),
                });
            }
        }
        nodes.get_index_mut(i).expect("in range").1.resolved_color = resolved;
    }
    diags
}
