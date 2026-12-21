//! Build a complete static card browser without contacting the upstream service.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use flate2::read::MultiGzDecoder;
use mtgoxml::carddata::{RelationshipIndex, Relationships};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{Result, Snapshot, checksum_assets, digest_file, load_snapshot, read_bounded};

/// Verified animated-avatar assets and their standalone public gallery.
mod avatars;
/// All Vanguards in the verified catalog, including static and cosmetic avatars.
mod vanguards;

/// Browser version for detail records that use the schema 4 friendly fields.
const BROWSER_SCHEMA_VERSION: u32 = 2;
/// Maximum size of one decompressed JSONL record, including its line ending.
const MAX_RECORD_BYTES: u64 = 16 * 1024 * 1024;
/// Bound on the decompressed catalog before generating a Pages-sized bundle.
const MAX_CATALOG_BYTES: u64 = 512 * 1024 * 1024;
/// Largest integer ID represented exactly by a JavaScript number.
const MAX_BROWSER_ID: u64 = 9_007_199_254_740_991;
/// Unique suffixes prevent simultaneous builds from sharing a staging directory.
static NEXT_BUILD: AtomicU64 = AtomicU64::new(0);
/// Frontend sources are embedded so the installed executable can build a site.
const WEB_ASSETS: [(&str, &[u8]); 8] = [
    ("app.js", include_bytes!("../../../web/app.js")),
    ("styles.css", include_bytes!("../../../web/styles.css")),
    ("vanguards.js", include_bytes!("../../../web/vanguards.js")),
    (
        "vanguards.css",
        include_bytes!("../../../web/vanguards.css"),
    ),
    ("search.js", include_bytes!("../../../web/search.js")),
    ("format.js", include_bytes!("../../../web/format.js")),
    ("symbols.js", include_bytes!("../../../web/symbols.js")),
    (
        "search-worker.js",
        include_bytes!("../../../web/search-worker.js"),
    ),
];

/// One autocomplete entry: exact name, numeric shard, and object-kind mask.
type IndexEntry = (String, u8, u8);

/// Full original records and browser-only links for one portion of the catalog.
#[derive(Default, Serialize)]
struct Shard {
    /// A name's complete records remain together and preserve every source field.
    objects: BTreeMap<String, Vec<Value>>,
    /// Links use explicit namespaces while original source properties stay intact.
    relations: BTreeMap<String, Relationships<Link>>,
}

/// A resolved target can be loaded without an additional global ID index.
#[derive(Serialize)]
struct Link {
    /// Catalog ID of the target, rather than its card texture number.
    id: u64,
    /// Exact group name used as a key in the target shard.
    name: String,
    /// First SHA-256 byte of the target's UTF-8 exact name.
    shard: u8,
}

/// Stable entry point that pins every browser request to one generated bundle.
#[derive(Serialize)]
struct BrowserManifest<'a> {
    /// Browser representation version, independent of the source JSONL schema.
    schema_version: u32,
    /// Upstream application identity for display and provenance.
    application_version: &'a str,
    /// Durable data-release tag used to rebuild this site.
    tag: &'a str,
    /// Verified number of complete source records in all shards.
    object_count: usize,
    /// Number of exact-name autocomplete entries, including noncard objects.
    name_count: usize,
    /// Digest of the downloaded, compressed JSONL archive.
    source_sha256: &'a str,
    /// Index path relative to the project site's root.
    index: String,
    /// Directory of hexadecimal shard filenames relative to the site root.
    shards: String,
    /// Shared set metadata, retaining the source's opaque values.
    sets: &'a BTreeMap<String, mtgoxml::carddata::SetMetadata>,
}

/// Temporary output is removed on every error before a completed site is installed.
struct StagingDirectory {
    /// Newly created sibling of the requested output directory.
    path: PathBuf,
}

impl StagingDirectory {
    /// Reserve a fresh build directory without altering existing nonempty output.
    fn create(output: &Path) -> Result<Self> {
        let name = output
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("site output must name a directory")?;
        if let Ok(metadata) = fs::symlink_metadata(output) {
            // Only an ordinary empty directory may be replaced by the completed build.
            if !metadata.is_dir() || fs::read_dir(output)?.next().is_some() {
                return Err("site output directory must be absent or empty".into());
            }
        }
        let parent = output
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let path = parent.join(format!(
            ".{name}-building-{}-{}",
            std::process::id(),
            NEXT_BUILD.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path)?;
        Ok(Self { path })
    }

    /// Install a validated site with a single directory rename on the same filesystem.
    fn publish(&self, output: &Path) -> Result<()> {
        if output.exists() {
            // A concurrent writer makes removal fail rather than losing its files.
            fs::remove_dir(output)?;
        }
        fs::rename(&self.path, output)?;
        Ok(())
    }
}

impl Drop for StagingDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Render embedded HTML with escaping and report missing template fields as errors.
fn render_template(name: &str, context: impl Serialize) -> Result<String> {
    let mut environment = minijinja::Environment::new();
    environment.set_undefined_behavior(minijinja::UndefinedBehavior::Strict);
    environment.set_syntax(
        minijinja::syntax::SyntaxConfig::builder()
            .keep_trailing_newline(true)
            .build()?,
    );
    environment.add_template("index.html", include_str!("../../../templates/index.html"))?;
    environment.add_template(
        "avatars.html",
        include_str!("../../../templates/avatars.html"),
    )?;
    environment.add_template(
        "vanguards.html",
        include_str!("../../../templates/vanguards.html"),
    )?;
    Ok(environment
        .get_template(name)?
        .render(minijinja::value::Serde(context))?)
}

/// Verify a completed export and atomically create its offline browser bundle.
///
/// # Errors
///
/// Returns an error for invalid checksums or metadata, unsupported records,
/// duplicate IDs or textures, missing relationship targets, size limits, a
/// nonempty output directory, or filesystem and serialization failures.
pub(super) fn build(input: &Path, output: &Path) -> Result<()> {
    let staging = StagingDirectory::create(output)?;
    let (snapshot, _) = load_snapshot(input)?;
    let checksums = verify_checksums(input, &snapshot)?;
    verify_completion(&snapshot, &checksums)?;
    let previews = avatars::build(input, &staging.path, &snapshot)?;
    let records = read_catalog(input, &snapshot)?;
    vanguards::build(&staging.path, &snapshot, &records, &previews)?;
    let (index, shards) = partition(records)?;
    let data_directory = staging.path.join("data");
    let temporary_bundle = data_directory.join("building");
    fs::create_dir_all(&temporary_bundle)?;
    write_json(&temporary_bundle.join("index.json"), &index)?;
    let mut fingerprint = Sha256::new();
    fingerprint.update(b"mtgoxml-browser\0");
    // Old clients expect the type under mtgo and silently hide schema 4 cards.
    let browser_version = if snapshot.schema_version == 3 {
        1
    } else {
        BROWSER_SCHEMA_VERSION
    };
    fingerprint.update(browser_version.to_le_bytes());
    fingerprint.update(serde_json::to_vec(&snapshot)?);
    fingerprint.update(digest_file(&temporary_bundle.join("index.json"))?);
    for (number, shard) in shards.iter().enumerate() {
        // The complete serialized output, not just the source version, identifies a bundle.
        let filename = format!("{number:02x}.json");
        let path = temporary_bundle.join(&filename);
        write_json(&path, shard)?;
        fingerprint.update(filename.as_bytes());
        fingerprint.update(digest_file(&path)?);
    }
    let mut fingerprint_hex = String::with_capacity(64);
    for byte in fingerprint.finalize() {
        // The SHA-2 output array has no aggregate LowerHex implementation.
        write!(fingerprint_hex, "{byte:02x}")?;
    }
    let bundle = format!(
        "{}-{}",
        snapshot.source.application_version,
        &fingerprint_hex[..16]
    );
    fs::rename(&temporary_bundle, data_directory.join(&bundle))?;
    let manifest = BrowserManifest {
        schema_version: browser_version,
        application_version: &snapshot.source.application_version,
        tag: &snapshot.tag,
        object_count: snapshot.object_count.ok_or("missing object count")?,
        name_count: index.len(),
        source_sha256: &checksums["card-data.jsonl.gz"],
        index: format!("data/{bundle}/index.json"),
        shards: format!("data/{bundle}/"),
        sets: &snapshot.sets,
    };
    write_json(&data_directory.join("current.json"), &manifest)?;
    fs::write(
        staging.path.join("index.html"),
        render_template("index.html", &manifest)?,
    )?;
    for (name, bytes) in WEB_ASSETS {
        // Frontend files belong to the same complete deployment as the data manifest.
        fs::write(staging.path.join(name), bytes)?;
    }
    staging.publish(output)?;
    println!(
        "Built browser for {}: {} objects, {} names",
        snapshot.source.application_version, manifest.object_count, manifest.name_count
    );
    Ok(())
}

/// Validate the required assets and any published diff without accepting arbitrary paths.
pub(super) fn verify_checksums(
    input: &Path,
    snapshot: &Snapshot,
) -> Result<BTreeMap<String, String>> {
    let bytes = read_bounded(File::open(input.join("SHA256SUMS"))?)?;
    let assets: Vec<_> = checksum_assets(snapshot).collect();
    let mut expected = BTreeMap::new();
    for line in std::str::from_utf8(&bytes)?.lines() {
        // Restrict filenames before opening any paths supplied by a checksum line.
        let (digest, name) = line.split_once("  ").ok_or("invalid SHA256SUMS line")?;
        if digest.len() != 64
            || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            || (!assets.contains(&name) && name != super::RELEASE_DIFF_ASSET)
        {
            return Err(format!("invalid SHA256SUMS entry: {name}").into());
        }
        if expected
            .insert(name.to_owned(), digest.to_ascii_lowercase())
            .is_some()
        {
            return Err(format!("duplicate SHA256SUMS entry: {name}").into());
        }
    }
    for name in assets {
        // Missing entries fail instead of weakening verification to a partial asset list.
        if !expected.contains_key(name) {
            return Err(format!("missing SHA256SUMS entry: {name}").into());
        }
    }
    for (name, digest) in &expected {
        if digest_file(&input.join(name))? != *digest {
            return Err(format!("checksum mismatch: {name}").into());
        }
    }
    Ok(expected)
}

/// Require metadata produced only after the source export completed successfully.
pub(super) fn verify_completion(
    snapshot: &Snapshot,
    checksums: &BTreeMap<String, String>,
) -> Result<()> {
    if snapshot.object_count.is_none_or(|count| count == 0) {
        return Err("site requires a completed nonempty export".into());
    }
    let artwork = snapshot
        .artwork
        .as_ref()
        .ok_or("site requires completed artwork provenance")?;
    if artwork.config_sha256 != checksums["MTGO.exe.config"] {
        return Err("artwork provenance does not match MTGO.exe.config".into());
    }
    if let Some(client_data) = &snapshot.client_data {
        // Auxiliary release data is optional, but a declared bundle must be coherent.
        client_data.validate()?;
        for (name, source) in [
            ("CardStyle.xml", &client_data.card_styles),
            ("DigitalObjectImageNames.xml", &client_data.image_names),
        ] {
            // Raw XML provenance must identify the same bytes verified from the release.
            if source.source_sha256 != checksums[name] {
                return Err(format!("client-data provenance does not match {name}").into());
            }
            let url = mtgoxml::Url::parse(&source.source_url)?;
            if !matches!(url.scheme(), "http" | "https")
                || url.host_str().is_none()
                || url.fragment().is_some()
            {
                return Err(format!("invalid client-data source URL for {name}").into());
            }
        }
    }
    if let Some(avatars) = &snapshot.animated_avatars {
        super::verify_animated_metadata(avatars, checksums)?;
    }
    Ok(())
}

/// Stream bounded JSON Lines while retaining every record exactly once by catalog ID.
fn read_catalog(input: &Path, snapshot: &Snapshot) -> Result<BTreeMap<u64, Value>> {
    let gzip = MultiGzDecoder::new(File::open(input.join("card-data.jsonl.gz"))?);
    let mut reader = BufReader::new(gzip);
    let mut records = BTreeMap::new();
    let mut decompressed_bytes = 0;
    loop {
        // Read one bounded record, including EOF so gzip trailers and checksums are checked.
        let mut line = Vec::new();
        let length = reader
            .by_ref()
            .take(MAX_RECORD_BYTES + 1)
            .read_until(b'\n', &mut line)?;
        if length == 0 {
            break;
        }
        decompressed_bytes += length as u64;
        if length as u64 > MAX_RECORD_BYTES || decompressed_bytes > MAX_CATALOG_BYTES {
            return Err("catalog exceeds its record or decompressed-size limit".into());
        }
        let record: Value = serde_json::from_slice(&line)
            .map_err(|error| format!("invalid catalog record {}: {error}", records.len() + 1))?;
        let id = record
            .get("id")
            .and_then(Value::as_u64)
            .filter(|id| *id <= MAX_BROWSER_ID)
            .ok_or("catalog ID must be an unsigned JavaScript-safe integer")?;
        exact_name(&record, id)?;
        if !record.get("mtgo").is_some_and(Value::is_object) {
            return Err(format!("catalog object {id} has no MTGO property map").into());
        }
        if records.insert(id, record).is_some() {
            return Err(format!("duplicate catalog ID: {id}").into());
        }
    }
    if snapshot.object_count != Some(records.len()) {
        return Err(format!(
            "catalog object count mismatch: metadata {:?}, read {}",
            snapshot.object_count,
            records.len()
        )
        .into());
    }
    Ok(records)
}

/// Extract the exact group identity without normalizing names or inventing aliases.
fn exact_name(record: &Value, id: u64) -> Result<&str> {
    record
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("catalog object {id} has no string name").into())
}

/// Select an evenly distributed shard while keeping all exact-name printings together.
fn shard_number(name: &str) -> u8 {
    Sha256::digest(name.as_bytes())[0]
}

/// Separate card, component, token, and other objects without discarding any kind.
fn kind_mask(record: &Value) -> u8 {
    let kind = record["object_type"]
        .as_str()
        .or_else(|| record["mtgo"]["DIGITAL_OBJECT_TYPE_CODE_STRING"].as_str());
    match kind {
        Some("CARD") => 1,
        Some("SUBC") => 2,
        Some("TOKN") => 4,
        _ => 8,
    }
}

/// Resolve relationships before moving original records into their final shards.
fn partition(records: BTreeMap<u64, Value>) -> Result<(Vec<IndexEntry>, Vec<Shard>)> {
    let mut targets = RelationshipIndex::default();
    for (&id, record) in &records {
        // A complete browser bundle requires unambiguous texture numbers.
        let texture = match record.get("texture_id") {
            Some(value) => Some(
                value
                    .as_u64()
                    .ok_or_else(|| format!("object {id} has invalid texture_id"))?,
            ),
            None => reference(record, id, "CARDTEXTURE_NUMBER")?,
        };
        let duplicate = targets.insert(id, texture);
        if let (Some(texture), Some(previous)) = (texture, duplicate) {
            return Err(
                format!("ambiguous texture {texture}: catalog IDs {previous} and {id}").into(),
            );
        }
    }
    let mut relations = BTreeMap::new();
    for (&id, record) in &records {
        // Check exported links against any retained source references.
        let mut resolved = targets.resolve_strict(id, |field| reference(record, id, field))?;
        if let Some(exported) = record.get("relationships")
            && Relationships::deserialize(exported)? != resolved
        {
            return Err(format!("object {id} has inconsistent relationships").into());
        }
        // Same-name clone bases are already in the browser's printing group.
        // Only add a separate link when the clone overrides the name.
        if let Some(base) = resolved.clone_of
            && records[&base]["name"] == record["name"]
        {
            resolved.clone_of = None;
        }
        if !resolved.is_empty() {
            relations.insert(id, resolved.try_map(|target| link(&records, target))?);
        }
    }
    let mut names: BTreeMap<String, u8> = BTreeMap::new();
    let mut shards: Vec<Shard> = (0..256).map(|_| Shard::default()).collect();
    for (id, record) in records {
        // Move records instead of duplicating the catalog's potentially large JSON values.
        let name = exact_name(&record, id)?.to_owned();
        *names.entry(name.clone()).or_default() |= kind_mask(&record);
        let shard = &mut shards[usize::from(shard_number(&name))];
        shard.objects.entry(name).or_default().push(record);
        if let Some(links) = relations.remove(&id) {
            shard.relations.insert(id.to_string(), links);
        }
    }
    let index = names
        .into_iter()
        .map(|(name, mask)| {
            let number = shard_number(&name);
            (name, number, mask)
        })
        .collect();
    Ok((index, shards))
}

/// Recognize a declared decimal reference without coercing unrelated source values.
fn reference(record: &Value, id: u64, field: &str) -> Result<Option<u64>> {
    let Some(value) = record["mtgo"].get(field) else {
        // A resolved clone may have only its catalog ID. Route it through the
        // same strict target lookup as a legacy CLONE_ID.
        if field == "CLONE_ID"
            && let Some(base) = record["relationships"].get("clone_of")
        {
            return base
                .as_u64()
                .map(Some)
                .ok_or_else(|| format!("object {id} has invalid clone_of reference").into());
        }
        return Ok(None);
    };
    let text = value
        .as_str()
        .map(|text| {
            if field == "CLONE_ID" {
                let id = text.strip_prefix("DOC_").unwrap_or(text);
                id.strip_prefix('+').unwrap_or(id)
            } else {
                text
            }
        })
        .filter(|text| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()))
        .ok_or_else(|| format!("object {id} has invalid {field} reference"))?;
    Ok(Some(text.parse().map_err(|_| {
        format!("object {id} has out-of-range {field} reference")
    })?))
}

/// Resolve one catalog-ID reference and include its exact name and target shard.
fn link(records: &BTreeMap<u64, Value>, target: u64) -> Result<Link> {
    let record = records
        .get(&target)
        .ok_or_else(|| format!("missing target catalog ID {target}"))?;
    let name = exact_name(record, target)?.to_owned();
    Ok(Link {
        id: target,
        shard: shard_number(&name),
        name,
    })
}

/// Write compact JSON with buffered I/O and a conventional terminal newline.
fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut writer = BufWriter::new(File::create(path)?);
    serde_json::to_writer(&mut writer, value)?;
    writeln!(writer)?;
    writer.flush()?;
    Ok(())
}

/// Synthetic exports exercise source preservation and data-integrity failures.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::auxiliary::{Metadata, ResourceSource};
    use crate::{ArtworkSource, LIVE_DEPLOYMENT_URL, save_metadata, snapshot, write_release_files};
    use flate2::{Compression, GzBuilder};
    use mtgoxml::Deployment;
    use serde_json::json;
    use std::collections::BTreeSet;

    /// Independent temporary input and output trees for one test.
    struct TestDirectory {
        /// Parent directory removed after each success or failure assertion.
        path: PathBuf,
    }

    impl TestDirectory {
        /// Allocate a path safe for parallel test execution.
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "mtgoxml-site-test-{}-{}",
                std::process::id(),
                NEXT_BUILD.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        /// Write a small completed export with authentic manifest relationships.
        fn capture(&self, records: &[Value]) -> PathBuf {
            let input = self.path.join("snapshot");
            fs::create_dir_all(&input).unwrap();
            let deployment = include_bytes!("../../../fixtures/live/MTGO.application");
            let application = include_bytes!("../../../fixtures/live/MTGO.exe.manifest");
            let config = include_bytes!("../../../fixtures/artwork/download-source.config");
            for (name, bytes) in [
                ("MTGO.application", deployment.as_slice()),
                ("MTGO.exe.manifest", application.as_slice()),
                ("MTGO.exe.config", config.as_slice()),
            ] {
                // Fixture manifests pin the same source identity used by the real exporter.
                fs::write(input.join(name), bytes).unwrap();
            }
            let application = Deployment::from_bytes(LIVE_DEPLOYMENT_URL, deployment)
                .unwrap()
                .with_application_bytes(application)
                .unwrap();
            let mut metadata = snapshot(
                &application,
                include_bytes!("../../../fixtures/live/MTGO.exe.manifest"),
            )
            .unwrap();
            metadata.object_count = Some(records.len());
            metadata.artwork = Some(ArtworkSource {
                config_url: "https://patch.example.test/MTGO.exe.config".into(),
                config_sha256: crate::digest_bytes(config).unwrap(),
                base_url: "https://patch.example.test/art/".into(),
            });
            let mut gzip = GzBuilder::new().mtime(0).write(
                File::create(input.join("card-data.jsonl.gz")).unwrap(),
                Compression::new(6),
            );
            for record in records {
                // Emit the same one-record-per-line representation as a complete export.
                serde_json::to_writer(&mut gzip, record).unwrap();
                writeln!(gzip).unwrap();
            }
            gzip.finish().unwrap();
            save_metadata(&input, &metadata).unwrap();
            write_release_files(&input, &metadata).unwrap();
            input
        }

        /// Extend a legacy capture with small, checksummed auxiliary release assets.
        fn capture_with_client_data(&self, records: &[Value]) -> (PathBuf, Snapshot) {
            let input = self.capture(records);
            let (mut metadata, _) = load_snapshot(&input).unwrap();
            for (name, bytes) in [
                ("CardStyle.xml", br#"<AnimCache><AnimCardStyle Name="Unresolved" CloneFrom="Missing"/></AnimCache>"#.as_slice()),
                ("DigitalObjectImageNames.xml", br#"<DigitalObjectImageNamesData><Match Rule="Equals" MatchPattern="Ticket" ValueFormat="ticket.png"/></DigitalObjectImageNamesData>"#.as_slice()),
            ] {
                // Standalone XML samples keep the test independent of mutable client data.
                fs::write(input.join(name), bytes).unwrap();
            }
            for (name, value) in [
                ("card-styles.jsonl.gz", json!({"name":"Unresolved"})),
                (
                    "digital-object-image-names.jsonl.gz",
                    json!({"rule":"Equals","match_pattern":"Ticket","value_format":"ticket.png"}),
                ),
            ] {
                // Site generation verifies these archive bytes without consuming their records.
                let mut gzip = GzBuilder::new()
                    .mtime(0)
                    .write(File::create(input.join(name)).unwrap(), Compression::new(6));
                serde_json::to_writer(&mut gzip, &value).unwrap();
                writeln!(gzip).unwrap();
                gzip.finish().unwrap();
            }
            metadata.client_data = Some(Metadata {
                schema_version: 1,
                card_styles: ResourceSource {
                    source_url: "https://patch.example.test/CardStyle.xml".into(),
                    source_sha256: digest_file(&input.join("CardStyle.xml")).unwrap(),
                    record_count: 1,
                },
                image_names: ResourceSource {
                    source_url: "https://patch.example.test/DigitalObjectImageNames.xml".into(),
                    source_sha256: digest_file(&input.join("DigitalObjectImageNames.xml")).unwrap(),
                    record_count: 1,
                },
                unresolved_style_count: 1,
                unchecked_store_image_count: None,
            });
            save_capture_checksums(&input, &metadata);
            (input, metadata)
        }

        /// Add a complete avatar sidecar with one rendered, missing, and unsupported definition.
        fn capture_with_avatars(&self) -> (PathBuf, Snapshot) {
            let mut records = vec![record(1, "Card", "CARD", 10)];
            for (id, name) in [
                (10, "Avatar <&> \"test\""),
                (11, "Missing"),
                (12, "Unknown"),
            ] {
                let mut avatar = record(id, name, "CARD", id * 2);
                avatar["mtgo"]["IS_VANGUARD"] = json!("1");
                avatar["mtgo"]["PREMIUM_EFFECT"] = json!("9");
                records.push(avatar);
            }
            let input = self.capture(&records);
            let (mut metadata, _) = load_snapshot(&input).unwrap();
            let webp = avatar_webp();
            write_avatar_index(
                &input,
                &[
                    json!({"id":10,"name":"Avatar <&> \"test\"","status":"rendered","path":"webp/10.webp","size":webp.len(),"sha256":crate::digest_bytes(&webp).unwrap()}),
                    json!({"id":11,"status":"missing","reason":"source texture returned 404"}),
                    json!({"id":12,"status":"unsupported","reason":"unreviewed effect"}),
                ],
            );
            // A long source name exercises the GNU extension emitted by the native exporter.
            let source = format!("decompiled/{}/source.cs", "LongSourceName".repeat(12));
            let index = fs::read(input.join("animated-avatars.json")).unwrap();
            write_avatar_archive(
                &input,
                &[
                    ("animated-avatars.json", &index),
                    ("webp/10.webp", &webp),
                    (&source, b"private source"),
                ],
            );
            metadata.animated_avatars = Some(crate::AnimatedAvatarsMetadata {
                schema_version: 1,
                definition_count: 3,
                rendered_count: 1,
                missing_count: 1,
                unsupported_count: 1,
                index_sha256: digest_file(&input.join("animated-avatars.json")).unwrap(),
                archive_sha256: digest_file(&input.join("animated-avatars.tar.gz")).unwrap(),
                renderer_version: "avatar-renderer-test-1".into(),
            });
            save_capture_checksums(&input, &metadata);
            (input, metadata)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// Minimal source object with unpromoted fields retained in a nested map.
    fn record(id: u64, name: &str, kind: &str, texture: u64) -> Value {
        json!({
            "id":id,"name":name,"set":"TEST","foil":false,
            "mtgo":{"DIGITAL_OBJECT_TYPE_CODE_STRING":kind,"CARDTEXTURE_NUMBER":texture.to_string(),
            "UNKNOWN":{"TEXT":"001 / X / café 🧙","FLAG":true}}
        })
    }

    /// Read JSON output for exact structure and source-value comparisons.
    fn json_file(path: &Path) -> Value {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }

    /// Rewrite checksums after intentional metadata changes to isolate semantic validation.
    fn save_capture_checksums(input: &Path, metadata: &Snapshot) {
        save_metadata(input, metadata).unwrap();
        let mut checksums = String::new();
        for name in checksum_assets(metadata) {
            writeln!(
                checksums,
                "{}  {name}",
                digest_file(&input.join(name)).unwrap()
            )
            .unwrap();
        }
        fs::write(input.join("SHA256SUMS"), checksums).unwrap();
    }

    /// Write the ordinary pretty JSON array consumed by avatar verification and publication.
    fn write_avatar_index(input: &Path, records: &[Value]) {
        let mut file = File::create(input.join("animated-avatars.json")).unwrap();
        serde_json::to_writer_pretty(&mut file, records).unwrap();
        writeln!(file).unwrap();
    }

    /// Encode two tiny real frames so archive tests retain the published file format.
    fn avatar_webp() -> Vec<u8> {
        let mut encoder = webp_animation::Encoder::new((1, 1)).unwrap();
        encoder.add_frame(&[255, 0, 0, 255], 0).unwrap();
        encoder.add_frame(&[0, 255, 0, 255], 100).unwrap();
        encoder.finalize(200).unwrap().to_vec()
    }

    /// Write the same GNU tar and gzip representation as the preserved native bundle.
    fn write_avatar_archive(input: &Path, entries: &[(&str, &[u8])]) {
        let gzip = GzBuilder::new().mtime(0).write(
            File::create(input.join("animated-avatars.tar.gz")).unwrap(),
            Compression::new(6),
        );
        let mut archive = tar::Builder::new(gzip);
        for (path, bytes) in entries {
            // append_data emits bounded GNU long-name metadata for preserved source paths.
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o644);
            header.set_size(bytes.len() as u64);
            header.set_cksum();
            archive.append_data(&mut header, path, *bytes).unwrap();
        }
        archive.into_inner().unwrap().finish().unwrap();
    }

    /// Construct an authenticated but unsafe archive without tar's path-writing safeguards.
    fn write_raw_avatar_archive(input: &Path, path: &str, kind: tar::EntryType, bytes: &[u8]) {
        let gzip = GzBuilder::new().mtime(0).write(
            File::create(input.join("animated-avatars.tar.gz")).unwrap(),
            Compression::new(6),
        );
        let mut archive = tar::Builder::new(gzip);
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o644);
        header.set_size(bytes.len() as u64);
        header.set_entry_type(kind);
        header.as_mut_bytes()[..path.len()].copy_from_slice(path.as_bytes());
        header.set_cksum();
        archive.append(&header, bytes).unwrap();
        archive.into_inner().unwrap().finish().unwrap();
    }

    /// Resolve a name's generated shard using the public manifest paths.
    fn output_shard(output: &Path, manifest: &Value, name: &str) -> Value {
        let filename = format!("{:02x}.json", shard_number(name));
        json_file(
            &output
                .join(manifest["shards"].as_str().unwrap())
                .join(filename),
        )
    }

    /// Generated shards preserve every field and object while grouping printings by name.
    #[test]
    fn round_trip_preserves_records_and_kind_masks_deterministically() {
        let directory = TestDirectory::new();
        let mut foil = record(2, "O’Connor's café", "CARD", 12);
        foil["foil"] = json!(true);
        let records = vec![
            record(1, "O’Connor's café", "CARD", 10),
            foil,
            record(3, "O’Connor's café", "TOKN", 14),
            record(4, "Booster", "BSTR", 16),
        ];
        let input = directory.capture(&records);
        let (metadata, _) = load_snapshot(&input).unwrap();
        assert!(metadata.client_data.is_none());
        assert_eq!(
            verify_checksums(&input, &metadata)
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            vec![
                "MTGO.application",
                "MTGO.exe.config",
                "MTGO.exe.manifest",
                "card-data.jsonl.gz",
                "snapshot.json"
            ]
        );
        let first = directory.path.join("first");
        let second = directory.path.join("second");
        build(&input, &first).unwrap();
        build(&input, &second).unwrap();
        let manifest = json_file(&first.join("data/current.json"));
        assert_eq!(manifest["object_count"], records.len());
        assert_eq!(manifest["schema_version"], BROWSER_SCHEMA_VERSION);
        assert_eq!(manifest, json_file(&second.join("data/current.json")));
        let index = json_file(&first.join(manifest["index"].as_str().unwrap()));
        let entry = index
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry[0] == "O’Connor's café")
            .unwrap();
        assert_eq!(entry[2], 5);
        let mut restored = BTreeMap::new();
        for number in 0..256 {
            // Read every shard, rather than assuming a fixed number of names or records.
            let filename = format!("{number:02x}.json");
            let shard = json_file(
                &first
                    .join(manifest["shards"].as_str().unwrap())
                    .join(filename),
            );
            for objects in shard["objects"].as_object().unwrap().values() {
                // Arrays retain distinct foil IDs and all nested source values.
                for record in objects.as_array().unwrap() {
                    assert!(
                        restored
                            .insert(record["id"].as_u64().unwrap(), record.clone())
                            .is_none()
                    );
                }
            }
        }
        assert_eq!(restored.len(), records.len());
        for record in records {
            assert_eq!(restored[&record["id"].as_u64().unwrap()], record);
        }
        assert_eq!(
            fs::read_to_string(first.join("index.html")).unwrap(),
            include_str!("../../../templates/index.html")
        );
        assert!(first.join("search-worker.js").is_file());
        assert!(!first.join("avatars").exists());
    }

    /// Schema 4 fields drive search and the gallery without changing the detail record.
    #[test]
    fn promoted_vanguard_fields_drive_search_and_gallery() -> Result<()> {
        let directory = TestDirectory::new();
        let avatar = json!({
            "id": 10, "name": "Avatar - Test", "set": "CC", "foil": false,
            "object_type": "CARD", "types": ["Vanguard"], "hand_modifier": 0, "life_modifier": -2,
            "appearance": {
                "frame_style": {"id": 11, "name": "VanguardAvatar"},
                "premium_effect": {"id": 9, "name": "LiquidGold"}
            },
            "mtgo": {}
        });
        let input = directory.capture(std::slice::from_ref(&avatar));
        let output = directory.path.join("site");
        build(&input, &output)?;
        let manifest = json_file(&output.join("data/current.json"));
        assert_eq!(manifest["schema_version"], 2);
        let index = json_file(&output.join(manifest["index"].as_str().unwrap()));
        assert_eq!(index[0][2], 1);
        let shard = output_shard(&output, &manifest, "Avatar - Test");
        assert_eq!(shard["objects"]["Avatar - Test"][0], avatar);
        let page = fs::read_to_string(output.join("vanguards/index.html"))?;
        assert!(page.contains("data-id=\"10\" data-set=\"CC\" data-animated"));
        assert!(page.contains("Starting hand size change:</span> 0"));
        assert!(page.contains("Starting life total change:</span> -2"));
        Ok(())
    }

    /// Schema 3 Vanguards get exact card links, even without an animation archive.
    #[test]
    fn vanguard_gallery_uses_flags_and_external_artwork() -> Result<()> {
        let directory = TestDirectory::new();
        let mut playable = record(20, "Avatar - Éowyn & Co.", "CARD", 40);
        playable["set"] = json!("CC");
        playable["mtgo"]["IS_VANGUARD"] = json!(" 2 ");
        playable["mtgo"]["STARTING_HAND_SIZE_CHANGE"] = json!("1");
        playable["mtgo"]["STARTING_LIFE_TOTAL_CHANGE"] = json!("-2");
        playable["art_url"] = json!("http://mtgo.patch.daybreakgames.com/123_avatar.jpg");
        playable["artist"] = json!("A & B");
        playable["rules_text"] = json!("Draw {U}. \"<img>\"");
        let mut cosmetic = record(10, "Avatar - Cosmetic", "CARD", 20);
        cosmetic["mtgo"]["IS_VANGUARD"] = json!(true);
        cosmetic["mtgo"]["PREMIUM_EFFECT"] = json!("0");
        cosmetic["art_url"] = json!("https://example.test/10c_avatar.jpg");
        cosmetic["rules_text"] = json!(" ");
        let mut no_art = record(30, "No art", "CARD", 60);
        no_art["mtgo"]["IS_VANGUARD"] = json!("1");
        no_art["art_url"] = json!("javascript:alert(1)");
        let mut disabled = record(40, "Avatar - Disabled", "CARD", 80);
        disabled["set"] = json!("VAN");
        disabled["mtgo"]["IS_VANGUARD"] = json!("0");
        let input = directory.capture(&[playable, cosmetic, disabled, no_art]);
        let (mut metadata, _) = load_snapshot(&input)?;
        metadata.schema_version = 3;
        save_capture_checksums(&input, &metadata);
        let output = directory.path.join("site");
        build(&input, &output)?;

        assert_eq!(
            json_file(&output.join("data/current.json"))["schema_version"],
            1
        );
        let page = fs::read_to_string(output.join("vanguards/index.html"))?.replace("&#x2f;", "/");
        assert_eq!(page.matches("data-id=").count(), 3);
        assert!(page.contains("data-id=\"20\" data-set=\"CC\""));
        assert!(!page.contains("Disabled"));
        assert!(page.contains(">Éowyn &amp; Co.</span>"));
        assert!(page.contains("../#name=Avatar%20-%20%C3%89owyn%20%26%20Co.&amp;id=20"));
        assert!(page.contains("data-artist=\"A &amp; B\""));
        assert_eq!(page.matches("data-rules=").count(), 1);
        assert!(page.contains("Draw {U}. &quot;&lt;img&gt;&quot;"));
        assert!(page.contains("Starting hand size change:</span> +1"));
        assert!(page.contains("Starting life total change:</span> -2"));
        assert!(page.contains("src=\"//mtgo.patch.daybreakgames.com/123_avatar.jpg\""));
        assert!(page.contains("src=\"https://example.test/10c_avatar.jpg\""));
        assert!(page.contains("loading=\"lazy\""));
        assert!(page.contains("Artwork unavailable"));
        assert!(!page.contains("javascript:"));
        assert!(!page.contains("data-animated"));
        assert!(!page.contains("../avatars/"));
        assert_eq!(fs::read_dir(output.join("vanguards"))?.count(), 1);
        Ok(())
    }

    /// Optional auxiliary assets are verified while card records and browser schema stay intact.
    #[test]
    fn verifies_client_data_assets_without_changing_browser_records() {
        let directory = TestDirectory::new();
        let original = record(1, "Card", "CARD", 10);
        let (input, metadata) = directory.capture_with_client_data(std::slice::from_ref(&original));
        let checksums = verify_checksums(&input, &metadata).unwrap();
        for name in crate::auxiliary::CHECKSUM_ASSETS {
            assert_eq!(checksums[name], digest_file(&input.join(name)).unwrap());
        }
        let output = directory.path.join("site");
        build(&input, &output).unwrap();
        let manifest = json_file(&output.join("data/current.json"));
        assert_eq!(manifest["schema_version"], BROWSER_SCHEMA_VERSION);
        assert_eq!(
            output_shard(&output, &manifest, "Card")["objects"]["Card"][0],
            original
        );
    }

    /// Verify a published diff when its checksum appears alongside the required assets.
    #[test]
    fn verifies_optional_release_diff() -> Result<()> {
        let directory = TestDirectory::new();
        let input = directory.capture(&[record(1, "Card", "CARD", 10)]);
        let (metadata, _) = load_snapshot(&input)?;
        let name = crate::RELEASE_DIFF_ASSET;
        let patch = input.join(name);
        fs::write(&patch, b"--- a/snapshot.json\n+++ b/snapshot.json\n")?;
        let digest = digest_file(&patch)?;
        let mut checksums = fs::OpenOptions::new()
            .append(true)
            .open(input.join("SHA256SUMS"))?;
        writeln!(checksums, "{digest}  {name}")?;
        assert_eq!(verify_checksums(&input, &metadata)?[name], digest);
        fs::write(&patch, b"unexpected bytes")?;
        assert!(verify_checksums(&input, &metadata).is_err());
        Ok(())
    }

    /// Declared avatar sidecars verify without changing the browser's original card records.
    #[test]
    fn verifies_optional_animated_avatars_and_finalization() {
        let directory = TestDirectory::new();
        let (input, mut metadata) = directory.capture_with_avatars();
        let index = fs::read(input.join("animated-avatars.json")).unwrap();
        assert!(index.starts_with(b"[\n  {"));
        assert!(index.ends_with(b"\n]\n"));
        assert_eq!(
            serde_json::from_slice::<Vec<Value>>(&index).unwrap().len(),
            3
        );
        let avatars = metadata.animated_avatars.take().unwrap();
        // Finalization extends an existing valid legacy release, not its old checksum contract.
        save_capture_checksums(&input, &metadata);
        crate::finalize_avatars(&input, avatars.clone()).unwrap();
        let (metadata, _) = load_snapshot(&input).unwrap();
        let checksums = verify_checksums(&input, &metadata).unwrap();
        for name in crate::ANIMATED_AVATAR_ASSETS {
            assert_eq!(checksums[name], digest_file(&input.join(name)).unwrap());
        }
        assert!(
            fs::read_to_string(input.join("release-notes.md"))
                .unwrap()
                .contains("- 1 rendered animated avatars (of 3 total definitions)")
        );
        let output = directory.path.join("site");
        build(&input, &output).unwrap();
        let manifest = json_file(&output.join("data/current.json"));
        assert_eq!(
            output_shard(&output, &manifest, "Card")["objects"]["Card"][0],
            record(1, "Card", "CARD", 10)
        );
        let public = json_file(&output.join("avatars/index.json"));
        assert_eq!(public["schema_version"], 2);
        assert_eq!(
            public["application_version"],
            metadata.source.application_version
        );
        assert_eq!(public["tag"], metadata.tag);
        assert_eq!(public["definition_count"], 3);
        assert_eq!(public["rendered_count"], 1);
        assert_eq!(public["missing_count"], 1);
        assert_eq!(public["unsupported_count"], 1);
        let rows = public["avatars"].as_array().unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| row["status"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["rendered", "missing", "unsupported"]
        );
        let webp = avatar_webp();
        assert_eq!(rows[0]["path"], "webp/10.webp");
        assert_eq!(rows[0]["sha256"], crate::digest_bytes(&webp).unwrap());
        assert_eq!(rows[0]["size"], webp.len());
        let preview = &rows[0]["preview"];
        let relative = preview["url"].as_str().unwrap();
        let compressed = fs::read(output.join("avatars").join(relative)).unwrap();
        assert_ne!(compressed, webp);
        assert_eq!(preview["sha256"], crate::digest_bytes(&compressed).unwrap());
        assert_eq!(
            relative,
            format!("assets/{}.webp", preview["sha256"].as_str().unwrap())
        );
        assert_eq!(preview["size"], compressed.len());
        assert_eq!(preview["quality"], 90);
        assert_eq!(preview["lossless"], false);
        let decoded: Vec<_> = webp_animation::Decoder::new(&compressed)
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(
            decoded
                .iter()
                .map(|frame| frame.timestamp())
                .collect::<Vec<_>>(),
            [100, 200]
        );
        assert!(decoded.iter().all(|frame| frame.dimensions() == (1, 1)));
        assert_eq!(
            fs::read(input.join("animated-avatars.json")).unwrap(),
            index
        );
        assert_eq!(
            digest_file(&input.join("animated-avatars.tar.gz")).unwrap(),
            metadata.animated_avatars.as_ref().unwrap().archive_sha256
        );
        assert!(rows[1].get("preview").is_none());
        assert_eq!(
            fs::read_dir(output.join("avatars/assets")).unwrap().count(),
            1
        );
        assert!(!output.join("avatars/webp").exists());
        assert!(!output.join("avatars/decompiled").exists());
        let gallery = fs::read_to_string(output.join("avatars/index.html")).unwrap();
        assert!(gallery.contains("Avatar &lt;&amp;&gt; &quot;test&quot;"));
        assert!(gallery.contains("loading=\"lazy\""));
        assert!(gallery.contains("Source texture unavailable"));
        assert!(gallery.contains("Unsupported animation"));
        let vanguards = fs::read_to_string(output.join("vanguards/index.html")).unwrap();
        assert_eq!(vanguards.matches("data-animated").count(), 3);
        assert_eq!(vanguards.matches("data-preview=").count(), 1);
        assert!(vanguards.replace("&#x2f;", "/").contains(&format!(
            "data-id=\"10\" data-set=\"TEST\" data-animated data-preview=\"../avatars/{relative}\""
        )));
        assert!(
            crate::finalize_avatars(&input, avatars)
                .unwrap_err()
                .to_string()
                .contains("already finalized")
        );
    }

    /// Shared source bytes produce one preview, but every archived copy must still verify.
    #[test]
    fn deduplicates_previews_without_skipping_source_verification() {
        for corrupt in [false, true] {
            let directory = TestDirectory::new();
            let (input, mut metadata) = directory.capture_with_avatars();
            let mut rows: Vec<Value> =
                serde_json::from_slice(&fs::read(input.join("animated-avatars.json")).unwrap())
                    .unwrap();
            let mut duplicate = rows[0].clone();
            duplicate["id"] = json!(13);
            duplicate["path"] = json!("webp/13.webp");
            rows.push(duplicate);
            write_avatar_index(&input, &rows);
            let webp = avatar_webp();
            let mut second = webp.clone();
            if corrupt {
                second[20] ^= 1;
            }
            write_avatar_archive(
                &input,
                &[("webp/10.webp", &webp), ("webp/13.webp", &second)],
            );
            let avatars = metadata.animated_avatars.as_mut().unwrap();
            avatars.definition_count += 1;
            avatars.rendered_count += 1;
            avatars.index_sha256 = digest_file(&input.join("animated-avatars.json")).unwrap();
            avatars.archive_sha256 = digest_file(&input.join("animated-avatars.tar.gz")).unwrap();
            save_capture_checksums(&input, &metadata);
            let output = directory.path.join("site");
            if corrupt {
                assert!(build(&input, &output).is_err());
                assert!(!output.exists());
            } else {
                build(&input, &output).unwrap();
                let public = json_file(&output.join("avatars/index.json"));
                assert_eq!(
                    public["avatars"][0]["preview"],
                    public["avatars"][3]["preview"]
                );
                assert_eq!(
                    fs::read_dir(output.join("avatars/assets")).unwrap().count(),
                    1
                );
            }
        }
    }

    /// Rehashed archives still cannot publish missing, duplicate, unsafe, or corrupt content.
    #[test]
    fn rejects_unsafe_or_incoherent_avatar_archives_before_publication() {
        for variant in [
            "missing",
            "duplicate",
            "unindexed",
            "size",
            "digest",
            "traversal",
            "absolute",
            "separator",
            "symlink",
            "hardlink",
            "long name",
            "gzip trailer",
        ] {
            // Refresh outer evidence to exercise extraction rather than checksum rejection.
            let directory = TestDirectory::new();
            let (input, mut metadata) = directory.capture_with_avatars();
            let webp = avatar_webp();
            match variant {
                "missing" => write_avatar_archive(&input, &[]),
                "duplicate" => write_avatar_archive(
                    &input,
                    &[("webp/10.webp", &webp), ("webp/10.webp", &webp)],
                ),
                "unindexed" => write_avatar_archive(
                    &input,
                    &[("webp/10.webp", &webp), ("webp/99.webp", &webp)],
                ),
                "size" => write_avatar_archive(&input, &[("webp/10.webp", b"short")]),
                "digest" => {
                    let mut corrupt = webp.clone();
                    corrupt[20] ^= 1;
                    write_avatar_archive(&input, &[("webp/10.webp", &corrupt)]);
                }
                "traversal" => write_raw_avatar_archive(
                    &input,
                    "../escape.webp",
                    tar::EntryType::Regular,
                    &webp,
                ),
                "absolute" => {
                    write_raw_avatar_archive(&input, "/escape.webp", tar::EntryType::Regular, &webp)
                }
                "separator" => write_raw_avatar_archive(
                    &input,
                    "webp\\10.webp",
                    tar::EntryType::Regular,
                    &webp,
                ),
                "symlink" => {
                    write_raw_avatar_archive(&input, "webp/10.webp", tar::EntryType::Symlink, &[])
                }
                "hardlink" => {
                    write_raw_avatar_archive(&input, "webp/10.webp", tar::EntryType::Link, &[])
                }
                "long name" => write_raw_avatar_archive(
                    &input,
                    "././@LongLink",
                    tar::EntryType::GNULongName,
                    &[b'a'; 4097],
                ),
                _ => {
                    let path = input.join("animated-avatars.tar.gz");
                    let mut bytes = fs::read(&path).unwrap();
                    let trailer = bytes.len() - 8;
                    bytes[trailer] ^= 1;
                    fs::write(path, bytes).unwrap();
                }
            }
            metadata.animated_avatars.as_mut().unwrap().archive_sha256 =
                digest_file(&input.join("animated-avatars.tar.gz")).unwrap();
            save_capture_checksums(&input, &metadata);
            let output = directory.path.join("site");
            assert!(build(&input, &output).is_err(), "{variant}");
            assert!(!output.exists(), "{variant}");
            assert!(!directory.path.join("escape.webp").exists());
        }
    }

    /// Both avatar assets and their exact checksum entries remain mandatory when declared.
    #[test]
    fn rejects_corrupt_missing_or_unlisted_avatar_assets() {
        for name in crate::ANIMATED_AVATAR_ASSETS {
            for variant in ["corrupted", "missing file", "missing checksum"] {
                let directory = TestDirectory::new();
                let (input, _) = directory.capture_with_avatars();
                match variant {
                    "corrupted" => fs::write(input.join(name), b"changed asset").unwrap(),
                    "missing file" => fs::remove_file(input.join(name)).unwrap(),
                    _ => {
                        // Retain every other checksum while omitting this required sidecar.
                        let listing = fs::read_to_string(input.join("SHA256SUMS")).unwrap();
                        let omitted = format!("  {name}");
                        let mut updated = String::new();
                        for line in listing.lines().filter(|line| !line.ends_with(&omitted)) {
                            writeln!(updated, "{line}").unwrap();
                        }
                        fs::write(input.join("SHA256SUMS"), updated).unwrap();
                    }
                }
                let output = directory.path.join("site");
                assert!(build(&input, &output).is_err(), "{name}: {variant}");
                assert!(!output.exists());
            }
        }
        let directory = TestDirectory::new();
        let (input, mut metadata) = directory.capture_with_avatars();
        metadata.animated_avatars = None;
        save_metadata(&input, &metadata).unwrap();
        assert!(
            verify_checksums(&input, &metadata)
                .unwrap_err()
                .to_string()
                .contains("invalid SHA256SUMS entry")
        );
    }

    /// Fresh hashes do not repair incorrect avatar provenance, counters, paths, or JSON syntax.
    #[test]
    fn rejects_incoherent_animated_avatar_metadata_and_records() {
        for variant in [
            "schema",
            "sum",
            "overflow",
            "index digest",
            "archive digest",
            "renderer",
            "count",
            "status",
            "duplicate",
            "render path",
            "render size",
            "render digest",
            "malformed JSON",
            "trailing JSON",
            "concatenated arrays",
            "non-array JSON",
            "empty JSON",
        ] {
            let directory = TestDirectory::new();
            let (input, mut metadata) = directory.capture_with_avatars();
            let avatars = metadata.animated_avatars.as_mut().unwrap();
            match variant {
                "schema" => avatars.schema_version = 2,
                "sum" => avatars.definition_count += 1,
                "overflow" => avatars.rendered_count = usize::MAX,
                "index digest" => avatars.index_sha256 = "0".repeat(64),
                "archive digest" => avatars.archive_sha256 = "0".repeat(64),
                "renderer" => avatars.renderer_version = " ".into(),
                "count" => {
                    avatars.definition_count += 1;
                    avatars.missing_count += 1;
                }
                "malformed JSON"
                | "trailing JSON"
                | "concatenated arrays"
                | "non-array JSON"
                | "empty JSON" => {
                    // Refresh both hashes so the whole-document parser must reject these bytes.
                    let path = input.join("animated-avatars.json");
                    let mut bytes = fs::read(&path).unwrap();
                    match variant {
                        "malformed JSON" => {
                            bytes.truncate(bytes.len() - 2);
                        }
                        "trailing JSON" => bytes.extend_from_slice(b"unexpected trailing data"),
                        "concatenated arrays" => bytes.extend_from_slice(b"[]"),
                        "non-array JSON" => bytes = br#"{"id":10,"status":"missing"}"#.to_vec(),
                        _ => bytes.clear(),
                    }
                    fs::write(path, bytes).unwrap();
                    avatars.index_sha256 =
                        digest_file(&input.join("animated-avatars.json")).unwrap();
                }
                _ => {
                    let mut rendered = json!({"id":10,"status":"rendered","path":"webp/10.webp","size":4,"sha256":"a".repeat(64)});
                    match variant {
                        "status" => rendered["status"] = json!("unknown"),
                        "duplicate" => {
                            rendered["id"] = json!(11);
                            rendered["path"] = json!("webp/11.webp");
                        }
                        "render path" => rendered["path"] = json!("../10.webp"),
                        "render size" => rendered["size"] = json!(0),
                        _ => rendered["sha256"] = json!("invalid"),
                    }
                    write_avatar_index(
                        &input,
                        &[
                            rendered,
                            json!({"id":11,"status":"missing"}),
                            json!({"id":12,"status":"unsupported"}),
                        ],
                    );
                    avatars.index_sha256 =
                        digest_file(&input.join("animated-avatars.json")).unwrap();
                }
            }
            save_capture_checksums(&input, &metadata);
            let output = directory.path.join("site");
            assert!(build(&input, &output).is_err(), "{variant}");
            assert!(!output.exists());
        }
    }

    /// Failed finalization preserves existing completion metadata and original checksums.
    #[test]
    fn avatar_finalization_rejects_corruption_without_changing_completion() {
        for variant in ["original asset", "metadata", "empty archive"] {
            let directory = TestDirectory::new();
            let (input, mut metadata) = directory.capture_with_avatars();
            let mut avatars = metadata.animated_avatars.take().unwrap();
            save_capture_checksums(&input, &metadata);
            let saved = fs::read(input.join("snapshot.json")).unwrap();
            let checksums = fs::read(input.join("SHA256SUMS")).unwrap();
            match variant {
                "original asset" => fs::write(
                    input.join("card-data.jsonl.gz"),
                    b"corrupted original export",
                )
                .unwrap(),
                "metadata" => avatars.definition_count += 1,
                _ => {
                    fs::write(input.join("animated-avatars.tar.gz"), []).unwrap();
                    avatars.archive_sha256 =
                        digest_file(&input.join("animated-avatars.tar.gz")).unwrap();
                }
            }
            assert!(
                crate::finalize_avatars(&input, avatars).is_err(),
                "{variant}"
            );
            assert_eq!(fs::read(input.join("snapshot.json")).unwrap(), saved);
            assert_eq!(fs::read(input.join("SHA256SUMS")).unwrap(), checksums);
        }
    }

    /// Every declared auxiliary asset and checksum entry is required before publication.
    #[test]
    fn rejects_corrupted_missing_or_unlisted_client_data_assets() {
        for name in crate::auxiliary::CHECKSUM_ASSETS {
            // Exercise all four files rather than only the first new checksum entry.
            for variant in ["corrupted", "missing file", "missing checksum"] {
                // Each capture starts complete so one semantic failure is isolated.
                let directory = TestDirectory::new();
                let (input, _) =
                    directory.capture_with_client_data(&[record(1, "Card", "CARD", 10)]);
                match variant {
                    "corrupted" => fs::write(input.join(name), b"changed asset").unwrap(),
                    "missing file" => fs::remove_file(input.join(name)).unwrap(),
                    _ => {
                        // Retain every other valid checksum while omitting this required entry.
                        let listing = fs::read_to_string(input.join("SHA256SUMS")).unwrap();
                        let omitted = format!("  {name}");
                        let mut updated = String::new();
                        for line in listing.lines().filter(|line| !line.ends_with(&omitted)) {
                            writeln!(updated, "{line}").unwrap();
                        }
                        fs::write(input.join("SHA256SUMS"), updated).unwrap();
                    }
                }
                let output = directory.path.join("site");
                assert!(build(&input, &output).is_err(), "{name}: {variant}");
                assert!(!output.exists());
            }
        }
        let directory = TestDirectory::new();
        let (input, metadata) =
            directory.capture_with_client_data(&[record(1, "Card", "CARD", 10)]);
        let mut listing = fs::read_to_string(input.join("SHA256SUMS")).unwrap();
        listing.push_str(&format!("{}  unknown-client-data.xml\n", "0".repeat(64)));
        fs::write(input.join("SHA256SUMS"), listing).unwrap();
        assert!(
            verify_checksums(&input, &metadata)
                .unwrap_err()
                .to_string()
                .contains("invalid SHA256SUMS entry")
        );
    }

    /// Auxiliary checksum entries cannot silently extend a legacy export's asset contract.
    #[test]
    fn rejects_auxiliary_checksums_without_declared_client_data() {
        let directory = TestDirectory::new();
        let (input, mut metadata) =
            directory.capture_with_client_data(&[record(1, "Card", "CARD", 10)]);
        metadata.client_data = None;
        save_metadata(&input, &metadata).unwrap();
        let listing = fs::read_to_string(input.join("SHA256SUMS")).unwrap();
        let listing = listing
            .lines()
            .map(|line| {
                if line.ends_with("  snapshot.json") {
                    format!(
                        "{}  snapshot.json\n",
                        digest_file(&input.join("snapshot.json")).unwrap()
                    )
                } else {
                    format!("{line}\n")
                }
            })
            .collect::<String>();
        fs::write(input.join("SHA256SUMS"), listing).unwrap();
        let output = directory.path.join("site");
        assert!(
            build(&input, &output)
                .unwrap_err()
                .to_string()
                .contains("invalid SHA256SUMS entry")
        );
        assert!(!output.exists());
    }

    /// Correct checksums do not repair unsupported metadata or mismatched raw XML provenance.
    #[test]
    fn rejects_invalid_client_data_metadata_and_provenance() {
        for variant in [
            "schema",
            "count",
            "unchecked images",
            "style source",
            "image source",
            "source URL",
            "fragment",
        ] {
            // Rehash the edited metadata to reach semantic validation after file verification.
            let directory = TestDirectory::new();
            let (input, mut metadata) =
                directory.capture_with_client_data(&[record(1, "Card", "CARD", 10)]);
            let client_data = metadata.client_data.as_mut().unwrap();
            match variant {
                "schema" => client_data.schema_version = 2,
                "count" => {
                    client_data.unresolved_style_count = client_data.card_styles.record_count + 1
                }
                "unchecked images" => {
                    client_data.unchecked_store_image_count =
                        Some(client_data.image_names.record_count + 1)
                }
                "style source" => client_data.card_styles.source_sha256 = "0".repeat(64),
                "image source" => client_data.image_names.source_sha256 = "0".repeat(64),
                "source URL" => {
                    client_data.card_styles.source_url =
                        "ftp://patch.example.test/CardStyle.xml".into()
                }
                _ => client_data.image_names.source_url.push_str("#fragment"),
            }
            save_capture_checksums(&input, &metadata);
            let output = directory.path.join("site");
            assert!(build(&input, &output).is_err(), "{variant}");
            assert!(!output.exists());
        }
    }

    /// Texture references must not accidentally resolve to equal-valued catalog IDs.
    #[test]
    fn relationships_use_their_declared_namespaces() {
        let directory = TestDirectory::new();
        let mut front = record(1, "Front", "CARD", 10);
        front["mtgo"]["OTHER_FACE"] = json!("20");
        let mut back = record(2, "Back", "CARD", 20);
        back["mtgo"]
            .as_object_mut()
            .unwrap()
            .remove("CARDTEXTURE_NUMBER");
        back["texture_id"] = json!(20);
        back["mtgo"]["OTHER_FACE"] = json!("10");
        let mut parent = record(3, "Fire // Ice", "CARD", 30);
        parent["mtgo"]["SPLITCARD0"] = json!("4");
        parent["mtgo"]["SPLITCARD0_1"] = json!("5");
        let mut half = record(4, "Fire", "SUBC", 40);
        half["mtgo"]["SPLITCARD_PARENTCARD"] = json!("3");
        half["mtgo"]["SPLITCARD_OTHERCARD"] = json!("5");
        let mut renamed = record(6, "Renamed", "CARD", 70);
        renamed["mtgo"]["CLONE_ID"] = json!("DOC_1");
        let records = [
            renamed,
            front,
            back,
            parent,
            half,
            record(5, "Ice", "SUBC", 50),
            record(20, "Wrong", "CARD", 60),
        ];
        let input = directory.capture(&records);
        let output = directory.path.join("site");
        build(&input, &output).unwrap();
        let manifest = json_file(&output.join("data/current.json"));
        let renamed = output_shard(&output, &manifest, "Renamed");
        assert_eq!(renamed["relations"]["6"]["clone_of"]["id"], 1);
        let front = output_shard(&output, &manifest, "Front");
        assert_eq!(front["relations"]["1"]["other_face"]["id"], 2);
        assert_eq!(front["relations"]["1"]["other_face"]["name"], "Back");
        assert_eq!(
            front["relations"]["1"]["other_face"]["shard"],
            shard_number("Back")
        );
        let back = output_shard(&output, &manifest, "Back");
        assert_eq!(back["relations"]["2"]["other_face"]["id"], 1);
        let parent = output_shard(&output, &manifest, "Fire // Ice");
        assert_eq!(parent["relations"]["3"]["split_faces"][0]["id"], 4);
        assert_eq!(parent["relations"]["3"]["split_faces"][1]["id"], 5);
        let half = output_shard(&output, &manifest, "Fire");
        assert_eq!(half["relations"]["4"]["parent"]["id"], 3);
        assert_eq!(half["relations"]["4"]["other_half"]["id"], 5);
    }

    /// A clone with a different name needs a link even without the source field.
    #[test]
    fn clone_of_alone_resolves_the_catalog_target() {
        let base = record(1, "Base", "CARD", 10);
        let mut clone = record(2, "Renamed", "CARD", 1);
        clone["relationships"] = json!({"clone_of":1});
        let (_, shards) = partition(BTreeMap::from([(1, base), (2, clone)])).unwrap();
        let shard = &shards[usize::from(shard_number("Renamed"))];
        assert_eq!(shard.relations["2"].clone_of.as_ref().unwrap().id, 1);
    }

    /// A clone link must resolve and agree with any retained source property.
    #[test]
    fn rejects_missing_or_inconsistent_clone_targets() {
        for (target, raw, error) in [
            (json!(10), None, "missing CLONE_ID catalog ID 10"),
            (json!("1"), None, "invalid clone_of"),
            (json!(1), Some("DOC_2"), "inconsistent relationships"),
            (json!(1), Some("invalid"), "invalid CLONE_ID"),
        ] {
            // A texture equal to a missing ID cannot satisfy a catalog link.
            let mut clone = record(3, "Clone", "CARD", 30);
            clone["relationships"] = json!({"clone_of":target});
            if let Some(raw) = raw {
                clone["mtgo"]["CLONE_ID"] = json!(raw);
            }
            let records = BTreeMap::from([
                (1, record(1, "Base", "CARD", 10)),
                (2, record(2, "Other", "CARD", 20)),
                (3, clone),
            ]);
            let Err(message) = partition(records) else {
                panic!("expected {error}");
            };
            assert!(message.to_string().contains(error), "{message}");
        }
    }

    /// Resolve both legacy texture properties and precomputed hidden subcard links.
    #[test]
    fn hidden_subcards_link_to_their_declared_printings() {
        let mut parent = record(78096, "Ardenvale Tactician", "CARD", 156192);
        parent["mtgo"]["HIDDEN_SUBCARD_CHILD_CTN"] = json!("156196");
        let mut child = record(78098, "Dizzying Swoop", "SUBC", 156196);
        child["mtgo"]["HIDDEN_SUBCARD_PARENT_CTN"] = json!("156192");
        child["relationships"] = json!({"hidden_parent":78096});
        let (_, shards) = partition(BTreeMap::from([(78096, parent), (78098, child)])).unwrap();
        let parent = &shards[usize::from(shard_number("Ardenvale Tactician"))];
        let child = &shards[usize::from(shard_number("Dizzying Swoop"))];
        assert_eq!(
            parent.relations["78096"].hidden_child.as_ref().unwrap().id,
            78098
        );
        assert_eq!(
            child.relations["78098"].hidden_parent.as_ref().unwrap().id,
            78096
        );
    }

    /// Brisela's three meld textures identify ordinary printings even on her foil record.
    #[test]
    fn meld_links_agree_with_exported_ids_and_legacy_source_properties() {
        let directory = TestDirectory::new();
        let records = [
            (61096, "Brisela", 122192),
            (61097, "Brisela", 122195),
            (61098, "Bruna", 122196),
            (61100, "Gisela", 122200),
        ]
        .map(|(id, name, texture)| {
            let mut card = record(id, name, "CARD", texture);
            card["mtgo"]["MELDED_SIDE"] = json!("122192");
            card["mtgo"]["MELD_A_SIDE"] = json!("122200");
            card["mtgo"]["MELD_B_SIDE"] = json!("122196");
            if id == 61097 {
                card["foil"] = json!(true);
                card["mtgo"]["CLONE_ID"] = json!("61096");
                card["relationships"] =
                    json!({"clone_of":61096,"meld_result":61096,"meld_a":61100,"meld_b":61098});
            }
            card
        });
        let input = directory.capture(&records);
        let output = directory.path.join("site");
        build(&input, &output).unwrap();
        let manifest = json_file(&output.join("data/current.json"));
        for card in records {
            // The browser adds shard addresses without changing any original references.
            let name = card["name"].as_str().unwrap();
            let shard = output_shard(&output, &manifest, name);
            let links = &shard["relations"][card["id"].to_string()];
            assert!(links.get("clone_of").is_none());
            assert_eq!(links["meld_result"]["id"], 61096);
            assert_eq!(links["meld_a"]["id"], 61100);
            assert_eq!(links["meld_b"]["id"], 61098);
            assert!(shard["objects"][name].as_array().unwrap().contains(&card));
        }
    }

    /// A precomputed link must not override a different or malformed source reference.
    #[test]
    fn rejects_inconsistent_or_invalid_relationships() {
        for (source, error) in [
            (json!("20"), "inconsistent relationships"),
            (json!("+20"), "invalid OTHER_FACE"),
            (json!(20), "invalid OTHER_FACE"),
        ] {
            // Keep both IDs present so a disagreement cannot hide behind a missing target.
            let mut front = record(1, "Front", "CARD", 10);
            front["mtgo"]["OTHER_FACE"] = source;
            front["relationships"] = json!({"other_face":1});
            let directory = TestDirectory::new();
            let input = directory.capture(&[front, record(2, "Back", "CARD", 20)]);
            let message = build(&input, &directory.path.join("site"))
                .unwrap_err()
                .to_string();
            assert!(message.contains(error), "{message}");
        }
    }

    /// Checksum failures happen before publishing even when a completed output is requested.
    #[test]
    fn rejects_corrupted_or_unlisted_assets() {
        let directory = TestDirectory::new();
        let input = directory.capture(&[record(1, "Card", "CARD", 10)]);
        let output = directory.path.join("site");
        fs::write(input.join("MTGO.exe.config"), b"changed").unwrap();
        assert!(
            build(&input, &output)
                .unwrap_err()
                .to_string()
                .contains("checksum mismatch")
        );
        assert!(!output.exists());
        let line = format!("{}  ../unlisted\n", "0".repeat(64));
        fs::write(input.join("SHA256SUMS"), line).unwrap();
        assert!(
            build(&input, &output)
                .unwrap_err()
                .to_string()
                .contains("invalid SHA256SUMS entry")
        );
        assert!(!output.exists());
    }

    /// Counts and identity ambiguity fail closed instead of silently removing records.
    #[test]
    fn rejects_duplicate_ids_textures_and_incorrect_counts() {
        for variant in ["id", "texture", "count"] {
            // Each invalid export has valid checksums, isolating semantic validation.
            let directory = TestDirectory::new();
            let records = [
                record(1, "First", "CARD", 10),
                record(
                    if variant == "id" { 1 } else { 2 },
                    "Second",
                    "CARD",
                    if variant == "texture" { 10 } else { 20 },
                ),
            ];
            let input = directory.capture(&records);
            if variant == "count" {
                let (mut metadata, _) = load_snapshot(&input).unwrap();
                metadata.object_count = Some(records.len() + 1);
                save_metadata(&input, &metadata).unwrap();
                write_release_files(&input, &metadata).unwrap();
            }
            let output = directory.path.join("site");
            let error = build(&input, &output).unwrap_err().to_string();
            assert!(
                error.contains(match variant {
                    "id" => "duplicate catalog ID",
                    "texture" => "ambiguous texture",
                    _ => "count mismatch",
                }),
                "{error}"
            );
            assert!(!output.exists());
        }
    }

    /// Missing known targets prevent installing incomplete navigation links.
    #[test]
    fn rejects_missing_relationship_targets_and_preserves_existing_output() {
        let directory = TestDirectory::new();
        let mut missing = record(1, "Front", "CARD", 10);
        missing["mtgo"]["OTHER_FACE"] = json!("99");
        let input = directory.capture(&[missing]);
        let output = directory.path.join("site");
        assert!(
            build(&input, &output)
                .unwrap_err()
                .to_string()
                .contains("missing OTHER_FACE")
        );
        assert!(!output.exists());
        fs::create_dir(&output).unwrap();
        fs::write(output.join("index.html"), "previous site").unwrap();
        assert!(
            build(&input, &output)
                .unwrap_err()
                .to_string()
                .contains("absent or empty")
        );
        assert_eq!(
            fs::read_to_string(output.join("index.html")).unwrap(),
            "previous site"
        );
        let leftovers: BTreeSet<_> = fs::read_dir(&directory.path)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(leftovers.len(), 2);
    }
}
