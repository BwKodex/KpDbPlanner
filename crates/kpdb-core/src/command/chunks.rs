//! Chunks: a large Project file is edited in pieces.
//!
//! Parsing, editing and rendering a 5 MB manifest for every command would
//! cost far more than a command should, so the Session cuts big files into
//! chunks of roughly [`CHUNK_BYTES`] at Object boundaries. A chunk is a
//! byte range of the file that parses as TOML by itself; commands edit only
//! the chunk that holds the Object they touch, and the file is the
//! concatenation of its chunks, byte for byte. A file is only cut when every
//! Object (and every non-Object section such as `groups`) occupies one
//! contiguous run of headers; otherwise it stays one chunk and is edited
//! whole, as before.

use std::collections::BTreeMap;

use toml_edit::{ImDocument, Item, Table};

use crate::model::ObjectKind;

/// Chunk size to aim for when cutting a file.
pub const CHUNK_BYTES: usize = 8 * 1024;

/// What a chunk holds, derived from its text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ChunkMeta {
    /// Top-level keys of the chunk (`groups`, `tables`, `format_version`, ...).
    pub tops: Vec<String>,
    /// The Objects defined in the chunk, in file order.
    pub objs: Vec<(ObjectKind, String)>,
}

pub(crate) fn section_kind(key: &str) -> Option<ObjectKind> {
    ObjectKind::ALL.into_iter().find(|k| k.section() == key)
}

impl ChunkMeta {
    pub fn of_table(root: &Table) -> ChunkMeta {
        let mut meta = ChunkMeta::default();
        for (k, item) in root.iter() {
            meta.tops.push(k.to_string());
            if let (Some(kind), Some(t)) = (section_kind(k), item.as_table_like()) {
                for (id, _) in t.iter() {
                    meta.objs.push((kind, id.to_string()));
                }
            }
        }
        meta
    }

    /// `None` when the text is not valid TOML.
    pub fn of_text(text: &str) -> Option<ChunkMeta> {
        let doc = ImDocument::parse(text.to_string()).ok()?;
        Some(ChunkMeta::of_table(doc.as_table()))
    }

    pub fn has_object(&self, section: &str, id: &str) -> bool {
        self.objs
            .iter()
            .any(|(k, i)| k.section() == section && i == id)
    }
}

/// How one file is cut: chunk lengths in bytes, in order, and what each
/// chunk holds. A single-chunk file has no metadata (it is derived on
/// demand).
#[derive(Debug, Clone)]
pub(crate) struct FileChunks {
    pub lens: Vec<usize>,
    pub meta: Vec<Option<ChunkMeta>>,
}

#[derive(Debug)]
struct Run {
    /// Top-level key, plus the Id for Object sections.
    class: (String, String),
    first_start: usize,
    last_end: usize,
}

/// Whether `path` is a Project data file (the manifest or a `group.toml`),
/// the only files that are cut into chunks and read into the model. Layouts,
/// Baselines and the like are always edited whole.
pub(crate) fn is_project_file(path: &str) -> bool {
    !path.contains('/') || path.ends_with(&format!("/{}", crate::split::GROUP_FILE))
}

impl FileChunks {
    /// One chunk holding the whole of a file that is not a Project data file;
    /// nothing is derived from its text.
    pub fn opaque(len: usize) -> FileChunks {
        FileChunks {
            lens: vec![len],
            meta: vec![None],
        }
    }

    /// The chunks of the file at `path` holding `text`.
    pub fn for_file(path: &str, text: &str, target: usize) -> FileChunks {
        if is_project_file(path) {
            FileChunks::build(text, target)
        } else {
            FileChunks::opaque(text.len())
        }
    }

    /// One chunk holding the whole of `text`.
    pub fn single(text: &str) -> FileChunks {
        FileChunks {
            lens: vec![text.len()],
            meta: vec![ChunkMeta::of_text(text)],
        }
    }

    /// A layout recorded earlier; the metadata is derived from the text.
    pub fn from_lens(text: &str, lens: Vec<usize>) -> FileChunks {
        let mut meta = Vec::new();
        let mut at = 0;
        for &len in &lens {
            let piece = &text[at..at + len];
            at += len;
            meta.push(ChunkMeta::of_text(piece));
        }
        FileChunks { lens, meta }
    }

    pub fn count(&self) -> usize {
        self.lens.len()
    }

    pub fn range(&self, chunk: usize) -> std::ops::Range<usize> {
        let start: usize = self.lens[..chunk].iter().sum();
        start..start + self.lens[chunk]
    }

    /// Cut `text` into chunks of about `target` bytes. Small or oddly
    /// shaped files stay whole.
    pub fn build(text: &str, target: usize) -> FileChunks {
        Self::try_build(text, target).unwrap_or_else(|| FileChunks::single(text))
    }

    fn try_build(text: &str, target: usize) -> Option<FileChunks> {
        if text.len() < target.saturating_mul(2) {
            return None;
        }
        let doc = ImDocument::parse(text.to_string()).ok()?;
        // Every explicit table with its span, in document order.
        let mut tables: Vec<(usize, Vec<String>, usize, usize)> = Vec::new();
        fn walk(
            t: &Table,
            path: &mut Vec<String>,
            out: &mut Vec<(usize, Vec<String>, usize, usize)>,
        ) {
            for (k, item) in t.iter() {
                if let Item::Table(sub) = item {
                    path.push(k.to_string());
                    if let (Some(pos), Some(span)) = (sub.position(), sub.span()) {
                        out.push((pos, path.clone(), span.start, span.end));
                    }
                    walk(sub, path, out);
                    path.pop();
                }
            }
        }
        walk(doc.as_table(), &mut Vec::new(), &mut tables);
        tables.sort_by_key(|t| t.0);

        let mut runs: Vec<Run> = Vec::new();
        for (_, path, start, end) in &tables {
            let class = match section_kind(&path[0]) {
                Some(_) if path.len() < 2 => return None,
                Some(_) => (path[0].clone(), path[1].clone()),
                None => (path[0].clone(), String::new()),
            };
            match runs.last_mut() {
                Some(r) if r.class == class => r.last_end = r.last_end.max(*end),
                _ => runs.push(Run {
                    class,
                    first_start: *start,
                    last_end: *end,
                }),
            }
        }
        // Every class must be one run, or cutting would split it.
        let mut seen = std::collections::HashSet::new();
        if !runs.iter().all(|r| seen.insert(r.class.clone())) {
            return None;
        }
        // A cut before run `i` goes after the line the previous run ends on:
        // what follows (blank lines, comments) belongs to the next header.
        let boundary = |i: usize| -> Option<usize> {
            let end = runs[i - 1].last_end;
            let b = text[end..].find('\n').map_or(text.len(), |n| end + n + 1);
            (b <= runs[i].first_start).then_some(b)
        };
        let mut cuts: Vec<usize> = vec![0];
        let mut cut_runs: Vec<usize> = vec![0];
        for i in 1..runs.len() {
            let b = boundary(i)?;
            if b - cuts[cuts.len() - 1] >= target {
                cuts.push(b);
                cut_runs.push(i);
            }
        }
        if cuts.len() < 2 {
            return None;
        }
        let mut lens = Vec::new();
        let mut meta = Vec::new();
        for (n, &c) in cuts.iter().enumerate() {
            let end = cuts.get(n + 1).copied().unwrap_or(text.len());
            lens.push(end - c);
            let run_end = cut_runs.get(n + 1).copied().unwrap_or(runs.len());
            let mut m = ChunkMeta::default();
            if n == 0 {
                // the first chunk also holds the root-level keys
                m = ChunkMeta::of_text(&text[c..end])?;
            } else {
                for r in &runs[cut_runs[n]..run_end] {
                    let (k0, id) = &r.class;
                    if !m.tops.contains(k0) {
                        m.tops.push(k0.clone());
                    }
                    if let Some(kind) = section_kind(k0) {
                        m.objs.push((kind, id.clone()));
                    }
                }
            }
            meta.push(Some(m));
        }
        Some(FileChunks { lens, meta })
    }
}

/// The chunk layout of every Project file the Session holds.
pub(crate) type Chunking = BTreeMap<String, FileChunks>;
