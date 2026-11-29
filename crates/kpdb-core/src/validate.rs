//! Semantic validation of a parsed Manifest.

use crate::diagnostic::Diagnostic;
use crate::model::Manifest;
use crate::project::Locator;

pub(crate) fn validate(_m: &Manifest, _loc: &Locator) -> Vec<Diagnostic> {
    Vec::new()
}
