//! Opening a Project: parse, locate, type-check. A Project is one manifest
//! file or, when Group directories exist, split storage (see `split`).

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use toml_edit::ImDocument;

use crate::diagnostic::{code, Diagnostic, Severity};
use crate::model::Manifest;
use crate::validate::{self, Owner};

pub const MANIFEST_FILE: &str = "kpdb.toml";
/// The newest Format version this build can read.
pub const CURRENT_FORMAT_VERSION: u32 = 1;

#[derive(Debug)]
pub struct Project {
    pub manifest: Manifest,
    /// Manifest file name, relative to the Project folder.
    pub file: String,
}

/// Result of opening: a Project when the files could be read into the model
/// (even if validation found errors), plus every Diagnostic found.
#[derive(Debug)]
pub struct Opened {
    pub project: Option<Project>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Opened {
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(Diagnostic::is_error)
    }

    pub(crate) fn failed(d: Diagnostic) -> Self {
        Opened {
            project: None,
            diagnostics: vec![d],
        }
    }
}

/// One parsed file of a Project, kept to map TOML paths to line numbers.
struct LocFile {
    name: String,
    src: String,
    doc: ImDocument<String>,
}

/// Maps TOML key paths to (file, line). A single-file Project has one file;
/// a split Project has the manifest plus one file per Group, and a path in
/// the merged model is resolved to the file that holds it.
pub(crate) struct Locator {
    files: Vec<LocFile>,
    split: bool,
    object_file: HashMap<(&'static str, String), usize>,
    group_file: HashMap<Vec<String>, usize>,
}

fn line_in(src: &str, offset: usize) -> u32 {
    let end = offset.min(src.len());
    src.as_bytes()[..end]
        .iter()
        .filter(|&&b| b == b'\n')
        .count() as u32
        + 1
}

fn syntax_diag(file: &str, src: &str, e: &toml_edit::TomlError) -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        code: code::SYNTAX,
        message: format!("invalid TOML: {}", e.message().trim().replace('\n', "; ")),
        file: Some(file.into()),
        line: e.span().map(|s| line_in(src, s.start)),
        id_path: None,
    }
}

pub(crate) fn shape_diag(file: &str, src: &str, e: &toml_edit::de::Error) -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        code: code::SHAPE,
        message: e.message().to_string(),
        file: Some(file.into()),
        line: e.span().map(|s| line_in(src, s.start)),
        id_path: None,
    }
}

impl Locator {
    /// A Locator holding the manifest as its first file.
    pub fn new(file: &str, src: &str, split: bool) -> Result<Locator, Diagnostic> {
        let mut loc = Locator {
            files: Vec::new(),
            split,
            object_file: HashMap::new(),
            group_file: HashMap::new(),
        };
        loc.add_file(file, src)?;
        Ok(loc)
    }

    /// Add another file; returns its index.
    pub fn add_file(&mut self, name: &str, src: &str) -> Result<usize, Diagnostic> {
        let doc = ImDocument::parse(src.to_string()).map_err(|e| syntax_diag(name, src, &e))?;
        self.files.push(LocFile {
            name: name.into(),
            src: src.into(),
            doc,
        });
        Ok(self.files.len() - 1)
    }

    pub fn register_object(&mut self, section: &'static str, id: &str, file: usize) {
        self.object_file.insert((section, id.to_string()), file);
    }

    pub fn register_group(&mut self, path: Vec<String>, file: usize) {
        self.group_file.insert(path, file);
    }

    pub fn manifest_name(&self) -> &str {
        &self.files[0].name
    }

    pub fn manifest_doc(&self) -> &ImDocument<String> {
        &self.files[0].doc
    }

    /// Line of the deepest existing item along `path` within one file.
    fn line_in_file(&self, idx: usize, path: &[&str]) -> Option<u32> {
        let f = &self.files[idx];
        let mut item = f.doc.as_item();
        let mut span = item.span();
        for seg in path {
            match item.get(seg) {
                Some(next) => {
                    item = next;
                    if let Some(s) = item.span() {
                        span = Some(s);
                    }
                }
                None => break,
            }
        }
        span.map(|s| line_in(&f.src, s.start))
    }

    /// The file holding a path of the merged model, and the path inside it.
    fn resolve<'p>(&self, path: &[&'p str]) -> (usize, Vec<&'p str>) {
        if !self.split || path.is_empty() {
            return (0, path.to_vec());
        }
        if path[0] == "groups" {
            let mut chain: Vec<String> = Vec::new();
            let mut i = 1;
            while i < path.len() {
                chain.push(path[i].to_string());
                i += 1;
                if i + 1 < path.len() && path[i] == "groups" {
                    i += 1;
                } else {
                    break;
                }
            }
            return match self.group_file.get(&chain) {
                Some(&idx) => (idx, path[i..].to_vec()),
                None => (0, path.to_vec()),
            };
        }
        if path.len() >= 2 {
            if let Some((_, &idx)) = self
                .object_file
                .iter()
                .find(|((s, id), _)| *s == path[0] && id == path[1])
            {
                return (idx, path.to_vec());
            }
        }
        (0, path.to_vec())
    }

    pub fn diag(
        &self,
        severity: Severity,
        code: &'static str,
        message: String,
        toml_path: &[&str],
        id_path: Option<String>,
    ) -> Diagnostic {
        let (idx, path) = self.resolve(toml_path);
        self.diag_in(idx, severity, code, message, &path, id_path)
    }

    /// A Diagnostic located in a known file by a path inside that file.
    pub fn diag_in(
        &self,
        idx: usize,
        severity: Severity,
        code: &'static str,
        message: String,
        path: &[&str],
        id_path: Option<String>,
    ) -> Diagnostic {
        Diagnostic {
            severity,
            code,
            message,
            file: Some(self.files[idx].name.clone()),
            line: self.line_in_file(idx, path),
            id_path,
        }
    }
}

/// Open the Project at `path`: a folder holding `kpdb.toml`, or the file itself.
pub fn open(path: &Path) -> Opened {
    let (dir, file_path) = if path.is_dir() {
        (path.to_path_buf(), path.join(MANIFEST_FILE))
    } else {
        (
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .to_path_buf(),
            path.to_path_buf(),
        )
    };
    let file = file_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| MANIFEST_FILE.into());
    let src = match fs::read_to_string(&file_path) {
        Ok(s) => s,
        Err(e) => {
            return Opened::failed(Diagnostic {
                severity: Severity::Error,
                code: code::NO_PROJECT,
                message: format!("cannot read Project manifest {}: {e}", file_path.display()),
                file: None,
                line: None,
                id_path: None,
            })
        }
    };
    if crate::split::is_split(&dir) {
        crate::split::open_split(&dir, &file, &src)
    } else {
        open_source(&file, &src)
    }
}

/// Check `format_version` in the manifest; it gates everything else.
pub(crate) fn check_format_version(loc: &Locator) -> Option<Diagnostic> {
    let d = |message: String| {
        Some(loc.diag_in(
            0,
            Severity::Error,
            code::FORMAT_VERSION,
            message,
            &["format_version"],
            None,
        ))
    };
    match loc
        .manifest_doc()
        .get("format_version")
        .and_then(|v| v.as_integer())
    {
        None => d("missing integer `format_version` in the manifest".into()),
        Some(v) if v > CURRENT_FORMAT_VERSION as i64 => d(format!(
            "format_version {v} is newer than the supported version {CURRENT_FORMAT_VERSION}; upgrade kpdb"
        )),
        Some(v) if v < 1 => d(format!(
            "format_version {v} is not valid; versions start at 1"
        )),
        Some(_) => None,
    }
}

pub fn open_source(file: &str, src: &str) -> Opened {
    open_source_tagged(file, src).0
}

/// Diagnostics with the check that produced each (see [`Owner`]).
pub(crate) type Tagged = Vec<(Owner, Diagnostic)>;

pub(crate) fn open_source_tagged(file: &str, src: &str) -> (Opened, Tagged) {
    let loc = match Locator::new(file, src, false) {
        Ok(l) => l,
        Err(d) => return (Opened::failed(d), Vec::new()),
    };
    if let Some(d) = check_format_version(&loc) {
        return (Opened::failed(d), Vec::new());
    }
    match toml_edit::de::from_str::<Manifest>(src) {
        Ok(manifest) => finish_tagged(manifest, loc, Vec::new()),
        Err(e) => (Opened::failed(shape_diag(file, src, &e)), Vec::new()),
    }
}

/// Validate a loaded manifest and wrap it as an [`Opened`], with each
/// Diagnostic tagged by the check that produced it.
pub(crate) fn finish_tagged(
    manifest: Manifest,
    loc: Locator,
    mut diagnostics: Vec<Diagnostic>,
) -> (Opened, Tagged) {
    let mut tagged: Tagged = diagnostics
        .iter()
        .map(|d| (Owner::Loader, d.clone()))
        .collect();
    let validated = validate::validate_tagged(&manifest, &loc);
    diagnostics.extend(validated.iter().map(|(_, d)| d.clone()));
    tagged.extend(validated);
    (
        Opened {
            project: Some(Project {
                manifest,
                file: loc.manifest_name().to_string(),
            }),
            diagnostics,
        },
        tagged,
    )
}
