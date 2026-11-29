//! Opening a single-file Project: parse, locate, type-check.

use std::fs;
use std::path::Path;

use toml_edit::ImDocument;

use crate::diagnostic::{code, Diagnostic, Severity};
use crate::model::Manifest;
use crate::validate;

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

    fn failed(d: Diagnostic) -> Self {
        Opened {
            project: None,
            diagnostics: vec![d],
        }
    }
}

/// Maps TOML key paths to line numbers.
pub(crate) struct Locator<'a> {
    src: &'a str,
    doc: ImDocument<&'a str>,
    pub file: String,
}

impl<'a> Locator<'a> {
    pub fn line_at(&self, offset: usize) -> u32 {
        let end = offset.min(self.src.len());
        self.src.as_bytes()[..end]
            .iter()
            .filter(|&&b| b == b'\n')
            .count() as u32
            + 1
    }

    /// Line of the deepest existing item along `path`.
    pub fn line_of(&self, path: &[&str]) -> Option<u32> {
        let mut item = self.doc.as_item();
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
        span.map(|s| self.line_at(s.start))
    }

    pub fn diag(
        &self,
        severity: Severity,
        code: &'static str,
        message: String,
        toml_path: &[&str],
        id_path: Option<String>,
    ) -> Diagnostic {
        Diagnostic {
            severity,
            code,
            message,
            file: Some(self.file.clone()),
            line: self.line_of(toml_path),
            id_path,
        }
    }
}

/// Open the Project at `path`: a folder holding `kpdb.toml`, or the file itself.
pub fn open(path: &Path) -> Opened {
    let file_path = if path.is_dir() {
        path.join(MANIFEST_FILE)
    } else {
        path.to_path_buf()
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
    open_source(&file, &src)
}

pub fn open_source(file: &str, src: &str) -> Opened {
    let doc = match ImDocument::parse(src) {
        Ok(d) => d,
        Err(e) => {
            let line = e.span().map(|s| line_of_offset(src, s.start));
            return Opened::failed(Diagnostic {
                severity: Severity::Error,
                code: code::SYNTAX,
                message: format!("invalid TOML: {}", e.message().trim().replace('\n', "; ")),
                file: Some(file.into()),
                line,
                id_path: None,
            });
        }
    };
    let loc = Locator {
        src,
        doc,
        file: file.to_string(),
    };

    // The format version gates everything else: refuse before typing the rest.
    match loc.doc.get("format_version").and_then(|v| v.as_integer()) {
        None => {
            return Opened::failed(loc.diag(
                Severity::Error,
                code::FORMAT_VERSION,
                "missing integer `format_version` in the manifest".into(),
                &["format_version"],
                None,
            ))
        }
        Some(v) if v > CURRENT_FORMAT_VERSION as i64 => {
            return Opened::failed(loc.diag(
                Severity::Error,
                code::FORMAT_VERSION,
                format!(
                    "format_version {v} is newer than the supported version {CURRENT_FORMAT_VERSION}; upgrade kpdb"
                ),
                &["format_version"],
                None,
            ))
        }
        Some(v) if v < 1 => {
            return Opened::failed(loc.diag(
                Severity::Error,
                code::FORMAT_VERSION,
                format!("format_version {v} is not valid; versions start at 1"),
                &["format_version"],
                None,
            ))
        }
        Some(_) => {}
    }

    let manifest: Manifest = match toml_edit::de::from_str(src) {
        Ok(m) => m,
        Err(e) => {
            let line = e.span().map(|s| line_of_offset(src, s.start));
            return Opened::failed(Diagnostic {
                severity: Severity::Error,
                code: code::SHAPE,
                message: e.message().to_string(),
                file: Some(file.into()),
                line,
                id_path: None,
            });
        }
    };

    let diagnostics = validate::validate(&manifest, &loc);
    Opened {
        project: Some(Project {
            manifest,
            file: file.into(),
        }),
        diagnostics,
    }
}

fn line_of_offset(src: &str, offset: usize) -> u32 {
    let end = offset.min(src.len());
    src.as_bytes()[..end]
        .iter()
        .filter(|&&b| b == b'\n')
        .count() as u32
        + 1
}
