//! The one rule for names that become file names or Ids: Source names,
//! connection names, section names and Layout names.

/// A slug: lowercase letters, digits, `_` and `-`, non-empty.
pub fn is_slug(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// A slug that also starts with a letter or digit (Layout names).
pub fn is_slug_strict(name: &str) -> bool {
    is_slug(name) && !name.starts_with(['-', '_'])
}

/// `name` as one safe file-name component: a slug is kept as it is,
/// anything else is percent-encoded byte by byte, behind a leading `%`
/// (which no slug has, so distinct names stay distinct). The result never
/// contains a separator, never starts with `.` and never names a parent
/// folder.
pub fn file_component(name: &str) -> String {
    if is_slug(name) {
        return name.to_string();
    }
    let mut out = String::from("%");
    for b in name.bytes() {
        if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A relative path that stays below the folder it is joined to: non-empty,
/// no `..`, no root or drive prefix, no backslash, no NUL. Generated or
/// manifest-derived paths must pass this before they are written.
pub fn is_contained(rel: &str) -> bool {
    let drive = |seg: &str| seg.as_bytes().get(1) == Some(&b':');
    !rel.is_empty()
        && !rel.contains(['\\', '\0'])
        && !rel.starts_with('/')
        && !rel.split('/').any(|seg| seg == ".." || drive(seg))
}

/// `root` joined with `rel`, or `None` when `rel` is not [`is_contained`].
pub fn join_contained(root: &std::path::Path, rel: &str) -> Option<std::path::PathBuf> {
    is_contained(rel).then(|| root.join(rel))
}
