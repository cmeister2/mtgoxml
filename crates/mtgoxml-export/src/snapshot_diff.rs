//! Compare completed exports and write a unified patch of their text assets.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, ErrorKind, Read, Seek, Write};
use std::path::{Path, PathBuf};

use flate2::read::MultiGzDecoder;
use serde::Serialize;
use serde_json::Value;
use similar::TextDiff;
use tempfile::NamedTempFile;

use super::{MAX_INPUT_BYTES, RELEASE_DIFF_ASSET, Result, Snapshot, digest_reader, read_bounded};

/// Raw text release assets that can accompany the three JSON Lines files.
const TEXT_ASSETS: [&str; 7] = [
    "snapshot.json",
    "MTGO.application",
    "MTGO.exe.manifest",
    "MTGO.exe.config",
    "CardStyle.xml",
    "DigitalObjectImageNames.xml",
    "animated-avatars.json",
];
/// Flush a run of changes once it grows beyond this many bytes.
const HUNK_TARGET_BYTES: usize = 1024 * 1024;

/// Counts for one dataset in a snapshot comparison.
#[derive(Default, Serialize)]
struct Counts {
    /// Records found only in the current snapshot.
    added: usize,
    /// Records with the same key and different JSON values.
    updated: usize,
    /// Records found only in the baseline snapshot.
    removed: usize,
}

/// Semantic record counts for use in release notes.
#[derive(Serialize)]
pub(super) struct Summary {
    /// Version of the machine-readable summary format.
    schema_version: u32,
    /// Release tag recorded in the baseline snapshot.
    baseline_tag: String,
    /// Release tag recorded in the current snapshot.
    current_tag: String,
    /// Schema of the baseline catalog records.
    baseline_schema_version: u32,
    /// Schema of the current catalog records.
    current_schema_version: u32,
    /// Counts for the mandatory catalog.
    catalog: Counts,
    /// Counts for card styles, if either export declares them.
    card_styles: Option<Counts>,
    /// Counts for store images, if either export declares them.
    store_images: Option<Counts>,
}

/// Completed snapshot metadata and an optional checksum manifest.
struct SnapshotInput<'a> {
    /// Directory containing the exported files.
    directory: &'a Path,
    /// Parsed metadata used to select and validate datasets.
    snapshot: Snapshot,
    /// Published digests, including for assets not needed on disk.
    checksums: Option<BTreeMap<String, String>>,
}

impl<'a> SnapshotInput<'a> {
    /// Read metadata without loading manifests or an avatar archive.
    fn open(directory: &'a Path) -> Result<Self> {
        let checksums = read_checksums(directory)?;
        let bytes = read_bounded(open_asset(directory, "snapshot.json", checksums.as_ref())?)?;
        let snapshot: Snapshot = serde_json::from_slice(&bytes)?;
        if !(2..=super::SCHEMA_VERSION).contains(&snapshot.schema_version) {
            return Err(format!(
                "diff requires a JSON Lines snapshot (schema 2, 3 or 4): {} has schema {}",
                directory.display(),
                snapshot.schema_version,
            )
            .into());
        }
        if snapshot.object_count.is_none_or(|count| count == 0) {
            return Err(format!("{} needs a completed export", directory.display()).into());
        }
        Ok(Self {
            directory,
            snapshot,
            checksums,
        })
    }

    /// Open a declared dataset or provide an empty stream for a historical omission.
    fn records(&self, name: &str, count: Option<usize>) -> Result<Records> {
        let rows = count
            .map(|_| open_asset(self.directory, name, self.checksums.as_ref()))
            .transpose()?
            .map(|file| BufReader::new(MultiGzDecoder::new(file)));
        Ok(Records {
            path: self.directory.join(name),
            rows,
            count: 0,
            expected: count.unwrap_or_default(),
            previous: None,
        })
    }

    /// Read an available text asset suitable for a byte-exact unified patch.
    fn text(&self, name: &str) -> Result<Option<String>> {
        if !self.directory.join(name).try_exists()? {
            return Ok(None);
        }
        let file = open_asset(self.directory, name, self.checksums.as_ref())?;
        if file.metadata()?.len() > MAX_INPUT_BYTES as u64 {
            log::debug!(
                "Skipping oversized text asset {name} in {}",
                self.directory.display()
            );
            return Ok(None);
        }
        let bytes = read_bounded(file)?;
        Ok(String::from_utf8(bytes)
            .ok()
            .filter(|text| !text.contains('\0')))
    }

    /// Tell whether a missing local asset did not exist in the original export.
    fn asset_absent(&self, name: &str) -> Result<bool> {
        if self.directory.join(name).try_exists()? {
            return Ok(false);
        }
        if let Some(checksums) = &self.checksums {
            return Ok(!checksums.contains_key(name));
        }
        if name == "MTGO.exe.config" {
            return Ok(self.snapshot.artwork.is_none());
        }
        Ok(!super::checksum_assets(&self.snapshot).any(|asset| asset == name))
    }

    /// Reject an output path that would replace a release asset or input metadata.
    fn protect_input(&self, parent: &Path, filename: &OsStr) -> Result<()> {
        if self.directory.canonicalize()? == parent
            && filename.to_str().is_some_and(|name| {
                // Reserve input asset names while allowing the release patch to be replaced.
                let known_asset = ["SHA256SUMS", "release-notes.md", "card-data.json.gz"]
                    .into_iter()
                    .chain(TEXT_ASSETS)
                    .chain(super::checksum_assets(&self.snapshot))
                    .any(|asset| name.eq_ignore_ascii_case(asset));
                let listed_asset = self.checksums.as_ref().is_some_and(|checksums| {
                    checksums
                        .keys()
                        .any(|asset| name.eq_ignore_ascii_case(asset))
                });
                !name.eq_ignore_ascii_case(RELEASE_DIFF_ASSET) && (known_asset || listed_asset)
            })
        {
            return Err("diff output would replace an input asset".into());
        }
        Ok(())
    }
}

/// Read a checksum manifest without opening the assets that it names.
fn read_checksums(directory: &Path) -> Result<Option<BTreeMap<String, String>>> {
    let path = directory.join("SHA256SUMS");
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let bytes = read_bounded(file)?;
    let mut checksums = BTreeMap::new();
    for line in std::str::from_utf8(&bytes)?.lines() {
        let (digest, name) = line.split_once("  ").ok_or("invalid SHA256SUMS line")?;
        if digest.len() != 64
            || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            || Path::new(name).file_name() != Some(OsStr::new(name))
            || checksums
                .insert(name.to_owned(), digest.to_ascii_lowercase())
                .is_some()
        {
            return Err(format!("invalid or duplicate SHA256SUMS entry for {name}").into());
        }
    }
    Ok(Some(checksums))
}

/// Open an input and make sure its bytes match the supplied checksum, if any.
fn open_asset(
    directory: &Path,
    name: &str,
    checksums: Option<&BTreeMap<String, String>>,
) -> Result<File> {
    let path = directory.join(name);
    let mut file = File::open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    if let Some(checksums) = checksums {
        // Compare the checksum using the same handle the caller will read.
        let expected = checksums
            .get(name)
            .ok_or_else(|| format!("{} has no checksum entry for {name}", directory.display()))?;
        if digest_reader(&mut file)? != *expected {
            return Err(format!("checksum mismatch: {}", path.display()).into());
        }
        file.rewind()?;
    }
    Ok(file)
}

/// Identity of one catalog, image, or style record.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    /// Numeric ID of a catalog or store image record.
    Id(u64),
    /// Exact declared style name.
    Name(String),
}

/// Which record property identifies a dataset's rows.
#[derive(Clone, Copy)]
enum KeyField {
    /// Use the unsigned `id` property.
    Id,
    /// Use the string `name` property.
    Name,
}

/// One original JSON Lines record and its parsed contents.
struct Record {
    /// ID or style name used to compare corresponding records.
    key: Key,
    /// Original bytes, including any line terminator.
    line: Vec<u8>,
    /// JSON value used to count substantive changes.
    value: Value,
}

/// A strictly increasing sequence of records with a known length.
struct Records {
    /// Input path for error messages.
    path: PathBuf,
    /// Gzip reader, absent when a sidecar was omitted.
    rows: Option<BufReader<MultiGzDecoder<File>>>,
    /// Number of records already read.
    count: usize,
    /// Number of records in the completion metadata.
    expected: usize,
    /// Last key, used to reject duplicates and out-of-order input.
    previous: Option<Key>,
}

impl Records {
    /// Read a bounded row and verify ordering and counts.
    fn next(&mut self, field: KeyField) -> Result<Option<Record>> {
        let mut line = Vec::new();
        if let Some(reader) = &mut self.rows {
            reader
                .by_ref()
                .take(MAX_INPUT_BYTES as u64 + 1)
                .read_until(b'\n', &mut line)?;
        }
        if line.len() > MAX_INPUT_BYTES {
            return Err(format!("record exceeds 16 MiB: {}", self.path.display()).into());
        }
        if line.is_empty() {
            if self.count != self.expected {
                return Err(format!(
                    "{} record count mismatch: expected {}, read {}",
                    self.path.display(),
                    self.expected,
                    self.count,
                )
                .into());
            }
            return Ok(None);
        }
        self.count += 1;
        if self.count > self.expected {
            return Err(format!(
                "{} contains more records than its metadata",
                self.path.display()
            )
            .into());
        }
        let value: Value = serde_json::from_slice(&line)
            .map_err(|error| format!("{} record {}: {error}", self.path.display(), self.count))?;
        let key = match field {
            KeyField::Id => value.get("id").and_then(Value::as_u64).map(Key::Id),
            KeyField::Name => value
                .get("name")
                .and_then(Value::as_str)
                .map(|name| Key::Name(name.to_owned())),
        }
        .ok_or_else(|| {
            format!(
                "{} record {} has an invalid key",
                self.path.display(),
                self.count
            )
        })?;
        if self
            .previous
            .as_ref()
            .is_some_and(|previous| previous >= &key)
        {
            return Err(
                format!("{} has duplicate or out-of-order keys", self.path.display()).into(),
            );
        }
        self.previous = Some(key.clone());
        Ok(Some(Record { key, value, line }))
    }
}

/// A contiguous run of edits to a JSON Lines file.
#[derive(Default)]
struct Hunk {
    /// First changed position on each side, in zero-based coordinates.
    offsets: [usize; 2],
    /// Number of changed lines on each side.
    counts: [usize; 2],
    /// Lines with their patch prefixes, retained in old-then-new order.
    lines: [Vec<u8>; 2],
}

impl Hunk {
    /// Buffer an edit so contiguous deletes and inserts share one hunk header.
    fn add(&mut self, offsets: [usize; 2], records: [Option<&Record>; 2]) {
        if self.counts == [0, 0] {
            self.offsets = offsets;
        }
        for (side, record) in records.into_iter().enumerate() {
            if let Some(record) = record {
                // Mark unterminated records so applying the patch preserves their bytes.
                let buffer = &mut self.lines[side];
                buffer.push(b"-+"[side]);
                buffer.extend_from_slice(&record.line);
                if !record.line.ends_with(b"\n") {
                    buffer.extend_from_slice(b"\n\\ No newline at end of file\n");
                }
                self.counts[side] += 1;
            }
        }
    }

    /// Avoid retaining an entire dataset when many adjacent records change.
    fn is_full(&self) -> bool {
        self.lines.iter().map(Vec::len).sum::<usize>() >= HUNK_TARGET_BYTES
    }

    /// Write a zero-context unified hunk and reuse the buffers for the next edits.
    fn flush(&mut self, writer: &mut impl Write, headers: &mut Option<[String; 2]>) -> Result<()> {
        if self.counts == [0, 0] {
            return Ok(());
        }
        if let Some([before, after]) = headers.take() {
            writeln!(writer, "--- {before}\n+++ {after}")?;
        }
        let [old_count, new_count] = self.counts;
        let old_start = self.offsets[0] + usize::from(old_count > 0);
        let new_start = self.offsets[1] + usize::from(new_count > 0);
        writeln!(
            writer,
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@"
        )?;
        for lines in &mut self.lines {
            writer.write_all(lines)?;
            lines.clear();
        }
        self.counts = [0, 0];
        Ok(())
    }
}

/// Choose the dataset name on each side or mark an absent file as added or removed.
fn labels(name: &str, before: bool, after: bool) -> [String; 2] {
    [
        if before {
            format!("a/{name}")
        } else {
            "/dev/null".into()
        },
        if after {
            format!("b/{name}")
        } else {
            "/dev/null".into()
        },
    ]
}

/// Record an empty file's presence change when there are no lines for a hunk.
fn write_empty_file_change(writer: &mut impl Write, name: &str, added: bool) -> Result<()> {
    let (mode, range) = if added {
        ("new file mode", "0000000..e69de29")
    } else {
        ("deleted file mode", "e69de29..0000000")
    };
    writeln!(
        writer,
        "diff --git a/{name} b/{name}\n{mode} 100644\nindex {range}"
    )?;
    Ok(())
}

/// Merge the sorted records and keep input line numbers independent of catalog IDs.
fn compare_records(
    writer: &mut impl Write,
    name: &str,
    field: KeyField,
    mut baseline: Records,
    mut current: Records,
) -> Result<Counts> {
    let mut headers = Some(labels(
        name,
        baseline.rows.is_some(),
        current.rows.is_some(),
    ));
    let mut hunk = Hunk::default();
    let mut counts = Counts::default();
    let mut offsets = [0, 0];
    let mut before = baseline.next(field)?;
    let mut after = current.next(field)?;
    loop {
        // Pair equal keys and advance only the consumed rows to keep hunk offsets accurate.
        let order = match (&before, &after) {
            (Some(old), Some(new)) => old.key.cmp(&new.key),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => break,
        };
        let old = if order != Ordering::Greater {
            before.take()
        } else {
            None
        };
        let new = if order != Ordering::Less {
            after.take()
        } else {
            None
        };
        match (&old, &new) {
            (None, Some(_)) => counts.added += 1,
            (Some(_), None) => counts.removed += 1,
            (Some(old), Some(new)) if old.value != new.value => counts.updated += 1,
            _ => {}
        }
        if let (Some(old), Some(new)) = (&old, &new)
            && old.line == new.line
        {
            hunk.flush(writer, &mut headers)?;
        } else {
            hunk.add(offsets, [old.as_ref(), new.as_ref()]);
            if hunk.is_full() {
                hunk.flush(writer, &mut headers)?;
            }
        }
        if old.is_some() {
            offsets[0] += 1;
            before = baseline.next(field)?;
        }
        if new.is_some() {
            offsets[1] += 1;
            after = current.next(field)?;
        }
    }
    hunk.flush(writer, &mut headers)?;
    if offsets == [0, 0] && baseline.rows.is_some() != current.rows.is_some() {
        write_empty_file_change(writer, name, current.rows.is_some())?;
    }
    Ok(counts)
}

/// Compare one auxiliary dataset when at least one snapshot contains it.
fn compare_optional(
    writer: &mut impl Write,
    name: &str,
    field: KeyField,
    baseline: (&SnapshotInput<'_>, Option<usize>),
    current: (&SnapshotInput<'_>, Option<usize>),
) -> Result<Option<Counts>> {
    if baseline.1.is_none() && current.1.is_none() {
        return Ok(None);
    }
    Ok(Some(compare_records(
        writer,
        name.trim_end_matches(".gz"),
        field,
        baseline.0.records(name, baseline.1)?,
        current.0.records(name, current.1)?,
    )?))
}

/// Add contextual changes for small text files supplied in the snapshot directories.
fn compare_text(
    writer: &mut impl Write,
    baseline: &SnapshotInput,
    current: &SnapshotInput,
) -> Result<()> {
    for name in TEXT_ASSETS {
        // Track file presence so the patch can create or remove empty files.
        let before = baseline.text(name)?;
        let after = current.text(name)?;
        // Omit a declared file when either side lacks suitable text bytes.
        if (before.is_none() && !baseline.asset_absent(name)?)
            || (after.is_none() && !current.asset_absent(name)?)
        {
            continue;
        }
        if before.as_deref().unwrap_or_default().is_empty()
            && after.as_deref().unwrap_or_default().is_empty()
            && before.is_some() != after.is_some()
        {
            write_empty_file_change(writer, name, after.is_some())?;
            continue;
        }
        let [from, to] = labels(name, before.is_some(), after.is_some());
        TextDiff::from_lines(
            before.as_deref().unwrap_or_default(),
            after.as_deref().unwrap_or_default(),
        )
        .unified_diff()
        .context_radius(3)
        .header(&from, &to)
        .to_writer(&mut *writer)?;
    }
    Ok(())
}

/// Write the patch atomically and return the semantic summary for release notes.
pub(super) fn write_diff(baseline: &Path, current: &Path, output: &Path) -> Result<Summary> {
    let baseline = SnapshotInput::open(baseline)?;
    let current = SnapshotInput::open(current)?;
    let filename = output.file_name().ok_or("diff output must name a file")?;
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    baseline.protect_input(&parent, filename)?;
    current.protect_input(&parent, filename)?;
    let mut temporary = NamedTempFile::new_in(&parent)?;
    let mut patch = BufWriter::new(temporary.as_file_mut());
    let previous = &baseline.snapshot;
    let next = &current.snapshot;
    let catalog = compare_records(
        &mut patch,
        "card-data.jsonl",
        KeyField::Id,
        baseline.records("card-data.jsonl.gz", previous.object_count)?,
        current.records("card-data.jsonl.gz", next.object_count)?,
    )?;
    let old_client = previous.client_data.as_ref();
    let new_client = next.client_data.as_ref();
    let card_styles = compare_optional(
        &mut patch,
        "card-styles.jsonl.gz",
        KeyField::Name,
        (
            &baseline,
            old_client.map(|data| data.card_styles.record_count),
        ),
        (
            &current,
            new_client.map(|data| data.card_styles.record_count),
        ),
    )?;
    let store_images = compare_optional(
        &mut patch,
        "digital-object-image-names.jsonl.gz",
        KeyField::Id,
        (
            &baseline,
            old_client.map(|data| data.image_names.record_count),
        ),
        (
            &current,
            new_client.map(|data| data.image_names.record_count),
        ),
    )?;
    compare_text(&mut patch, &baseline, &current)?;
    patch.flush()?;
    drop(patch);
    temporary.persist(parent.join(filename))?;
    Ok(Summary {
        schema_version: 1,
        baseline_tag: previous.tag.clone(),
        current_tag: next.tag.clone(),
        baseline_schema_version: previous.schema_version,
        current_schema_version: next.schema_version,
        catalog,
        card_styles,
        store_images,
    })
}

/// Regressions for patch line numbers, scoped sidecars, and atomic output.
#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use serde_json::json;
    use std::fs;

    /// Write a gzip fixture while retaining the supplied line endings.
    fn gzip(path: &Path, text: &str) -> Result<()> {
        let mut writer = GzEncoder::new(File::create(path)?, Compression::fast());
        writer.write_all(text.as_bytes())?;
        writer.finish()?;
        Ok(())
    }

    /// Build the minimum local inputs for a comparison.
    fn fixture(
        directory: &Path,
        tag: &str,
        count: usize,
        catalog: &str,
        sidecars: bool,
    ) -> Result<()> {
        fs::create_dir(directory)?;
        let mut metadata = json!({
            "schema_version": 3,
            "deployment_url": "https://example.test/MTGO.application",
            "application_manifest_url": "https://example.test/MTGO.exe.manifest",
            "application_manifest_sha256": "0".repeat(64),
            "application_version": "3.4.1.2",
            "tag": tag,
            "object_count": count,
        });
        if sidecars {
            let source = json!({
                "source_url": "https://example.test/auxiliary.xml",
                "source_sha256": "0".repeat(64),
                "record_count": 1,
            });
            metadata["client_data"] = json!({
                "schema_version": 1,
                "card_styles": source,
                "image_names": source,
                "unresolved_style_count": 0,
            });
            gzip(
                &directory.join("card-styles.jsonl.gz"),
                "{\"name\":\"example\"}\n",
            )?;
            gzip(
                &directory.join("digital-object-image-names.jsonl.gz"),
                "{\"id\":3}\n",
            )?;
        }
        serde_json::to_writer_pretty(File::create(directory.join("snapshot.json"))?, &metadata)?;
        gzip(&directory.join("card-data.jsonl.gz"), catalog)?;
        Ok(())
    }

    /// Emit actual file lines and count changes by key rather than by formatting.
    #[test]
    fn writes_unified_hunks_and_semantic_counts() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let baseline = directory.path().join("baseline");
        let current = directory.path().join("current");
        fixture(
            &baseline,
            "before",
            5,
            concat!(
                "{\"id\":1,\"name\":\"before\"}\n",
                "{\"id\":2}\n",
                "{\"id\":4}\n",
                "{\"id\":5,\"flag\":true}\n",
                "{\"id\":9}",
            ),
            false,
        )?;
        fixture(
            &current,
            "after",
            5,
            concat!(
                "{\"id\":1,\"name\":\"after\"}\n",
                "{\"id\":2}\n",
                "{\"id\":3}\n",
                "{\"flag\":true,\"id\":5}\n",
                "{\"id\":9}\n",
            ),
            true,
        )?;
        fs::write(current.join("CardStyle.xml"), [])?;
        fs::write(current.join("DigitalObjectImageNames.xml"), [0xff, 0xfe])?;
        let output = directory.path().join("release-diff.patch");
        let summary = write_diff(&baseline, &current, &output)?;
        assert_eq!(
            (
                summary.catalog.added,
                summary.catalog.updated,
                summary.catalog.removed
            ),
            (1, 1, 1)
        );
        assert_eq!(summary.card_styles.map(|counts| counts.added), Some(1));
        assert_eq!(summary.store_images.map(|counts| counts.added), Some(1));
        let patch = fs::read_to_string(&output)?;
        assert!(patch.starts_with(concat!(
            "--- a/card-data.jsonl\n+++ b/card-data.jsonl\n",
            "@@ -1,1 +1,1 @@\n",
            "-{\"id\":1,\"name\":\"before\"}\n",
            "+{\"id\":1,\"name\":\"after\"}\n",
            "@@ -3,3 +3,3 @@\n",
            "-{\"id\":4}\n",
            "-{\"id\":5,\"flag\":true}\n",
            "-{\"id\":9}\n\\ No newline at end of file\n",
            "+{\"id\":3}\n",
            "+{\"flag\":true,\"id\":5}\n",
            "+{\"id\":9}\n",
            "--- /dev/null\n+++ b/card-styles.jsonl\n",
            "@@ -0,0 +1,1 @@\n",
            "+{\"name\":\"example\"}\n",
        )));
        assert!(patch.contains("--- a/snapshot.json\n+++ b/snapshot.json\n"));
        assert!(patch.contains(concat!(
            "diff --git a/CardStyle.xml b/CardStyle.xml\n",
            "new file mode 100644\nindex 0000000..e69de29\n",
        )));
        assert!(!patch.contains("DigitalObjectImageNames.xml"));
        Ok(())
    }

    /// Leave an existing patch intact when a late input fails and reject output aliases.
    #[test]
    fn failures_preserve_output_and_inputs() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let baseline = directory.path().join("baseline");
        let current = directory.path().join("current");
        fixture(&baseline, "before", 1, "{\"id\":1}\n", false)?;
        fixture(&current, "after", 2, "{\"id\":2}\n", false)?;
        let output = directory.path().join("release-diff.patch");
        fs::write(&output, "previous patch")?;
        assert!(write_diff(&baseline, &current, &output).is_err());
        assert_eq!(fs::read_to_string(&output)?, "previous patch");
        let input = baseline.join("card-data.jsonl.gz");
        let expected = fs::read(&input)?;
        let error = write_diff(&baseline, &baseline, &input)
            .err()
            .ok_or("alias accepted")?;
        assert!(error.to_string().contains("replace an input asset"));
        assert_eq!(fs::read(&input)?, expected);
        Ok(())
    }
}
