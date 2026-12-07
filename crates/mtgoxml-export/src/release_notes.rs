//! Render release notes from snapshot metadata and an optional comparison.

use std::borrow::Cow;
use std::fs;
use std::path::Path;

use minijinja::value::Serde;
use minijinja::{Environment, UndefinedBehavior, context, syntax::SyntaxConfig};
use serde_json::Value;

use super::{Result, Snapshot};

/// Template used by the export and preview commands when no file is supplied.
const DEFAULT_TEMPLATE: &str = include_str!("../../../templates/release-notes.md.j2");

/// Render Markdown with the same inputs for release publication and local preview.
///
/// # Errors
/// Returns an error if the supplied template cannot be read, parsed, or rendered.
pub(super) fn render(
    snapshot: &Snapshot,
    template: Option<&Path>,
    comparison: Option<&Value>,
) -> Result<String> {
    let source = match template {
        Some(path) => Cow::Owned(fs::read_to_string(path).map_err(|error| {
            format!(
                "cannot read release notes template {} ({error})",
                path.display()
            )
        })?),
        None => Cow::Borrowed(DEFAULT_TEMPLATE),
    };
    let name = template.map_or_else(
        || Cow::Borrowed("release-notes.md.j2"),
        Path::to_string_lossy,
    );
    let mut environment = Environment::new();
    environment.set_undefined_behavior(UndefinedBehavior::Strict);
    environment.set_syntax(
        SyntaxConfig::builder()
            .keep_trailing_newline(true)
            .trim_blocks(true)
            .build()?,
    );
    environment.add_template(&name, &source)?;
    Ok(environment.get_template(&name)?.render(context! {
        snapshot => Serde(snapshot),
        comparison => Serde(comparison),
    })?)
}
