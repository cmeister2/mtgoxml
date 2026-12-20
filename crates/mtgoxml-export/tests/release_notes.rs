//! Exercise release-note previews through the exporter CLI.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};
use tempfile::TempDir;

/// Errors from creating fixture files, running a child process, or reading its output.
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Tag of the completed snapshot used by each preview.
const TAG: &str = "mtgo-data-3.4.161.4719";

/// Metadata shared by the preview fixtures.
fn snapshot_metadata() -> Value {
    json!({
        "schema_version": 3,
        "tag": TAG,
        "deployment_url": "https://example.test/MTGO.application",
        "application_manifest_url": "https://example.test/MTGO.exe.manifest",
        "application_version": "3.4.161.4719",
        "application_manifest_sha256": "a".repeat(64),
        "object_count": 2,
    })
}

/// Store just the metadata, as a preview needs no catalog or manifests.
fn snapshot() -> Result<TempDir> {
    let directory = TempDir::new()?;
    fs::write(
        directory.path().join("snapshot.json"),
        snapshot_metadata().to_string(),
    )?;
    Ok(directory)
}

/// Start a preview command with diagnostics enabled regardless of the test environment.
fn preview(directory: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mtgoxml-export"));
    command
        .arg("release-notes")
        .arg(directory)
        .env_remove("RUST_LOG");
    command
}

/// Print a complete example release body from dummy inputs. Use `--nocapture` to see it.
#[test]
fn preview_release_notes() -> Result<()> {
    let directory = TempDir::new()?;
    let mut metadata = snapshot_metadata();
    metadata["object_count"] = json!(120);
    metadata["schema_version"] = json!(4);
    metadata["artwork"] = json!({
        "config_url": "https://example.test/MTGO.exe.config",
        "config_sha256": "b".repeat(64),
        "base_url": "https://example.test/artwork/",
    });
    metadata["client_data"] = json!({
        "schema_version": 1,
        "card_styles": {
            "source_url": "https://example.test/CardStyle.xml",
            "source_sha256": "c".repeat(64),
            "record_count": 5,
        },
        "image_names": {
            "source_url": "https://example.test/DigitalObjectImageNames.xml",
            "source_sha256": "d".repeat(64),
            "record_count": 10,
        },
        "unresolved_style_count": 1,
    });
    metadata["animated_avatars"] = json!({
        "schema_version": 1,
        "definition_count": 4,
        "rendered_count": 2,
        "missing_count": 1,
        "unsupported_count": 1,
        "index_sha256": "e".repeat(64),
        "archive_sha256": "f".repeat(64),
        "renderer_version": "example",
    });
    fs::write(directory.path().join("snapshot.json"), metadata.to_string())?;
    let comparison = directory.path().join("comparison.json");
    fs::write(
        &comparison,
        json!({
            "current_tag": TAG,
            "baseline_tag": "mtgo-data-3.4.160.4718",
            "baseline_schema_version": 3,
            "catalog": {"added": 12, "updated": 5, "removed": 2},
            "card_styles": {"added": 1, "updated": 0, "removed": 0},
            "store_images": {"added": 3, "updated": 1, "removed": 0},
        })
        .to_string(),
    )?;
    let output = preview(directory.path())
        .arg("--comparison")
        .arg(comparison)
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let notes = std::str::from_utf8(&output.stdout)?;
    assert!(notes.contains("catalog changed from schema 3 to schema 4"));
    print!("{notes}");
    Ok(())
}

/// Preview the embedded and edited templates with just metadata and a comparison.
#[test]
fn preview_renders_templates_to_stdout() -> Result<()> {
    let directory = snapshot()?;
    let template = directory.path().join("edited.md.j2");
    fs::write(
        &template,
        "{{ snapshot.application_version }} has {{ snapshot.object_count }} objects.\n\
         {{ comparison.catalog.added }} added since {{ comparison.baseline_tag }}.\n",
    )?;
    let comparison = directory.path().join("comparison.json");
    fs::write(
        &comparison,
        json!({
            "current_tag": TAG,
            "baseline_tag": "mtgo-data-3.4.160.4718",
            "catalog": {"added": 1, "updated": 0, "removed": 0},
            "card_styles": null,
            "store_images": {"added": 0, "updated": 1, "removed": 0},
        })
        .to_string(),
    )?;
    let output = preview(directory.path())
        .arg("--comparison")
        .arg(&comparison)
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let notes = std::str::from_utf8(&output.stdout)?;
    assert!(notes.contains("- 2 card objects (catalog schema 3)"));
    assert!(!notes.contains("catalog changed"));
    assert!(!notes.contains("store image records"));
    assert!(notes.contains("Changes since `mtgo-data-3.4.160.4718`"));
    assert!(notes.contains("| Catalog | 1 | 0 | 0 |"));
    assert!(notes.contains("| Store images | 0 | 1 | 0 |"));
    assert!(!notes.contains("| Card styles |"));
    assert!(notes.contains("`release-diff.patch`"));

    let output = preview(directory.path())
        .arg("--template")
        .arg(template)
        .arg("--comparison")
        .arg(comparison)
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        b"3.4.161.4719 has 2 objects.\n1 added since mtgo-data-3.4.160.4718.\n"
    );
    assert!(!directory.path().join("release-notes.md").exists());
    Ok(())
}

/// Reject a comparison for another build before writing any notes to stdout.
#[test]
fn preview_rejects_a_comparison_for_another_snapshot() -> Result<()> {
    let directory = snapshot()?;
    let comparison = directory.path().join("comparison.json");
    fs::write(&comparison, r#"{"current_tag":"mtgo-data-3.4.160.4718"}"#)?;
    let output = preview(directory.path())
        .arg("--comparison")
        .arg(comparison)
        .output()?;
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = std::str::from_utf8(&output.stderr)?;
    assert!(
        stderr.contains("comparison current_tag does not match the snapshot tag"),
        "{stderr}"
    );
    Ok(())
}
