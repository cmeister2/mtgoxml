//! Capture a manifest snapshot and produce its verified JSON Lines release assets.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{Parser, Subcommand};
use clickonce::{Hash, Manifest, verify};
use flate2::{Compression, GzBuilder};
use mtgoxml::carddata::{CardDataFile, RelationshipIndex, SetMetadata};
use mtgoxml::{
    Application, ArtworkResolver, CardDatabase, Deployment, LIVE_DEPLOYMENT_URL, ResourceKind, Url,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ureq::ResponseExt;

use self::client_enums::ClientEnums;
use self::progress::Progress;

/// Verified style and product-image projections released alongside the card catalog.
mod auxiliary;
/// Captured avatar sources and native lossless animated WebP generation.
mod avatar_assets;
/// Enum IDs and names from the captured client assembly.
mod client_enums;
/// Stderr progress bars and periodic plain-text updates for CI logs.
mod progress;
/// HTTP downloads of published GitHub release assets.
mod release_download;
/// Markdown release bodies rendered from snapshot metadata.
mod release_notes;
/// Offline browser-bundle generation from a completed data release.
mod site;
/// Record and asset changes between two exports.
mod snapshot_diff;
/// Store artwork URLs and availability checks for the captured client configuration.
mod store_images;

/// Version of the published JSON representation.
const SCHEMA_VERSION: u32 = 4;
/// Bound for a raw manifest or card-data component before parsing.
const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;
/// Bound the complete ordinary JSON avatar index before whole-document parsing.
const MAX_AVATAR_INDEX_BYTES: usize = 64 * 1024 * 1024;
/// Assets hashed in the published checksum file, in their stable listing order.
const CHECKSUM_ASSETS: [&str; 5] = [
    "card-data.jsonl.gz",
    "snapshot.json",
    "MTGO.application",
    "MTGO.exe.manifest",
    "MTGO.exe.config",
];
/// Optional rendered-avatar index and preserved source/rendering bundle.
const ANIMATED_AVATAR_ASSETS: [&str; 2] = ["animated-avatars.json", "animated-avatars.tar.gz"];
/// Optional comparison asset attached to published releases with a baseline.
const RELEASE_DIFF_ASSET: &str = "release-diff.patch";
/// Errors from networking, parsing, verification, serialization, or file writes.
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Capture and export MTGO data.
#[derive(Parser)]
struct Cli {
    /// Export operation to run.
    #[command(subcommand)]
    command: Command,
}

/// Operations available from the exporter command line.
#[derive(Subcommand)]
enum Command {
    /// Capture the MTGO deployment and application manifests.
    Probe {
        /// Directory for the captured manifests.
        #[arg(value_name = "DIR")]
        directory: PathBuf,
        /// Deployment manifest URL.
        #[arg(default_value = LIVE_DEPLOYMENT_URL)]
        deployment_url: String,
    },
    /// Export the captured data and animated avatars.
    Export {
        /// Directory containing the captured manifests.
        #[arg(value_name = "DIR")]
        directory: PathBuf,
    },
    /// Export the captured data as JSON Lines.
    ExportJsonl {
        /// Directory containing the captured manifests.
        #[arg(value_name = "DIR")]
        directory: PathBuf,
    },
    /// Add animated avatars to a completed snapshot.
    Avatars {
        /// Directory containing the completed snapshot.
        #[arg(value_name = "DIR")]
        directory: PathBuf,
    },
    /// Build the offline card browser from a completed snapshot.
    Site {
        /// Directory containing the completed snapshot.
        snapshot_dir: PathBuf,
        /// Directory for the generated site.
        output_dir: PathBuf,
    },
    /// Download a published GitHub data release.
    Download {
        /// Release tag, or `latest` for the most recent published data release.
        tag: String,
        /// Directory for the downloaded release files.
        #[arg(value_name = "DIR")]
        directory: PathBuf,
        /// GitHub repository that publishes the data releases.
        #[arg(
            long = "repo",
            value_name = "OWNER/REPO",
            default_value = "cmeister2/mtgoxml"
        )]
        repository: String,
        /// Download all release assets, including the avatar archive.
        #[arg(long)]
        all_assets: bool,
        /// Skip this tag when selecting the latest release.
        #[arg(long, value_name = "TAG")]
        exclude: Option<String>,
    },
    /// Write a unified patch between two snapshots and print a JSON summary.
    Diff {
        /// Directory containing the baseline snapshot.
        baseline_dir: PathBuf,
        /// Directory containing the current snapshot.
        current_dir: PathBuf,
        /// Path for the generated patch.
        output: PathBuf,
    },
    /// Print Markdown release notes for a completed snapshot.
    ReleaseNotes {
        /// Directory containing the completed snapshot.
        snapshot_dir: PathBuf,
        /// Jinja2 template to render.
        #[arg(long, value_name = "FILE")]
        template: Option<PathBuf>,
        /// JSON summary produced by the diff command.
        #[arg(long, value_name = "FILE")]
        comparison: Option<PathBuf>,
    },
}

/// Select the data-only CI export or the complete release with avatar assets.
#[derive(Clone, Copy)]
enum ExportScope {
    /// Export the JSON Lines datasets and their source and completion metadata.
    JsonLines,
    /// Also capture and render avatar assets for a complete release.
    WithAvatars,
}

/// Provenance captured before any component downloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Source {
    /// Final deployment response URL, used to resolve its application reference.
    deployment_url: String,
    /// Final application response URL, used to resolve all component resources.
    application_manifest_url: String,
    /// Four-part application identity version.
    application_version: String,
    /// SHA-256 of the original, undecoded application-manifest bytes.
    application_manifest_sha256: String,
}

/// Verified configuration used to construct the client's primary artwork URLs.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ArtworkSource {
    /// Final URL from which the declared client configuration was fetched.
    config_url: String,
    /// SHA-256 of the original configuration bytes included in this release.
    config_sha256: String,
    /// Configured artwork directory, including a trailing slash.
    base_url: String,
}

/// Independently versioned completion evidence for the optional animated avatars.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct AnimatedAvatarsMetadata {
    /// Version of the avatar index and bundle contract.
    schema_version: u32,
    /// Number of effect-bearing avatar definitions represented by the index.
    definition_count: usize,
    /// Definitions with a completed WebP render.
    rendered_count: usize,
    /// Definitions whose required source texture was unavailable.
    missing_count: usize,
    /// Definitions whose effect has no supported rendering implementation.
    unsupported_count: usize,
    /// SHA-256 of the complete ordinary JSON avatar index.
    index_sha256: String,
    /// SHA-256 of the compressed source, renderer, and WebP archive.
    archive_sha256: String,
    /// Renderer version, independent of the upstream client version.
    renderer_version: String,
}

/// Saved input to the export and release phases.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Snapshot {
    /// Output schema version recorded in the export metadata.
    schema_version: u32,
    /// Source fields are flat so release automation can inspect them directly.
    #[serde(flatten)]
    source: Source,
    /// Non-SemVer tag, independent of semantic-release's crate tags.
    tag: String,
    /// Present only after every catalog object has been exported successfully.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    object_count: Option<usize>,
    /// Set metadata deduplicated by the source set code after a complete export.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sets: BTreeMap<String, SetMetadata>,
    /// Configuration provenance, present after successful artwork discovery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    artwork: Option<ArtworkSource>,
    /// Optional, independently versioned layout and product-image projections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_data: Option<auxiliary::Metadata>,
    /// Optional source-preserving avatar animations generated after the native export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    animated_avatars: Option<AnimatedAvatarsMetadata>,
}

/// Initialize logging and dispatch the requested exporter command.
fn main() -> Result<()> {
    let cli = Cli::parse();
    progress::init_logging()?;
    if let Err(error) = run(cli.command) {
        log::error!("{error}");
        std::process::exit(1);
    }
    Ok(())
}

/// Run the selected export operation.
fn run(command: Command) -> Result<()> {
    match command {
        Command::Probe {
            directory,
            deployment_url,
        } => probe(&directory, &deployment_url),
        Command::Export { directory } => export(&directory, ExportScope::WithAvatars),
        Command::ExportJsonl { directory } => export(&directory, ExportScope::JsonLines),
        Command::Avatars { directory } => export_avatars(&directory),
        Command::Site {
            snapshot_dir,
            output_dir,
        } => site::build(&snapshot_dir, &output_dir),
        Command::Download {
            tag,
            directory,
            repository,
            all_assets,
            exclude,
        } => {
            // Validate the release selector before making any HTTP requests.
            if exclude.is_some() && tag != "latest" {
                return Err("--exclude requires the latest release selector".into());
            }
            if let Some(downloaded) = release_download::download(
                &repository,
                &tag,
                exclude.as_deref(),
                &directory,
                !all_assets,
            )? {
                println!("{downloaded}");
            }
            Ok(())
        }
        Command::Diff {
            baseline_dir,
            current_dir,
            output,
        } => {
            // Report the comparison only after the patch is complete.
            let summary = snapshot_diff::write_diff(&baseline_dir, &current_dir, &output)?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
            Ok(())
        }
        Command::ReleaseNotes {
            snapshot_dir,
            template,
            comparison,
        } => print_release_notes(&snapshot_dir, template.as_deref(), comparison.as_deref()),
    }
}

/// Print release notes without modifying the export or requiring its large assets.
fn print_release_notes(
    directory: &Path,
    template: Option<&Path>,
    comparison_path: Option<&Path>,
) -> Result<()> {
    let snapshot = load_metadata(directory)?;
    require_completed_export(&snapshot)?;
    let comparison = if let Some(path) = comparison_path {
        // Make sure that the comparison describes the snapshot being rendered.
        let comparison: serde_json::Value =
            serde_json::from_slice(&read_bounded(File::open(path)?)?)?;
        if comparison
            .get("current_tag")
            .and_then(serde_json::Value::as_str)
            != Some(snapshot.tag.as_str())
        {
            return Err("comparison current_tag does not match the snapshot tag".into());
        }
        Some(comparison)
    } else {
        None
    };
    print!(
        "{}",
        release_notes::render(&snapshot, template, comparison.as_ref())?
    );
    Ok(())
}

/// Fetch both manifests once, validate their relationship, and save their exact bytes.
fn probe(directory: &Path, deployment_url: &str) -> Result<()> {
    let agent = agent();
    let mut progress = Progress::new("Downloading manifests", 2);
    progress.set_message("MTGO.application");
    let (deployment_url, deployment_bytes) = fetch(&agent, &Url::parse(deployment_url)?)?;
    let deployment = Deployment::from_bytes(deployment_url.as_str(), &deployment_bytes)?;
    progress.advance();
    progress.set_message("MTGO.exe.manifest");
    let (application_url, application_bytes) =
        fetch(&agent, deployment.application_manifest_url())?;
    verify_application(&deployment, &application_bytes)?;
    let application =
        deployment.with_application(application_url, Manifest::from_bytes(&application_bytes)?)?;
    let snapshot = snapshot(&application, &application_bytes)?;
    progress.advance();
    progress.finish();
    log::info!(
        "Captured MTGO {}: {} resources",
        snapshot.source.application_version,
        application.resources().len()
    );

    // Persist the verified source before publishing metadata that refers to it.
    fs::create_dir_all(directory)?;
    fs::write(directory.join("MTGO.application"), deployment_bytes)?;
    fs::write(directory.join("MTGO.exe.manifest"), application_bytes)?;
    save_metadata(directory, &snapshot)?;
    if let Some(output) = std::env::var_os("GITHUB_OUTPUT") {
        append_action_outputs(Path::new(&output), &snapshot)?;
    }
    println!("{}", snapshot.tag);
    Ok(())
}

/// Download the pinned components and publish the local gzip only after full validation.
fn export(directory: &Path, scope: ExportScope) -> Result<()> {
    log::info!("Preparing export in {}", directory.display());
    for name in [
        "card-data.jsonl.gz",
        "SHA256SUMS",
        "release-notes.md",
        RELEASE_DIFF_ASSET,
    ]
    .into_iter()
    .chain(auxiliary::CHECKSUM_ASSETS)
    .chain(ANIMATED_AVATAR_ASSETS)
    {
        // Clear all completed outputs so a failed retry cannot retain stale release files.
        match fs::remove_file(directory.join(name)) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    // Invalidate prior completion before manifest validation or networking can fail.
    let mut snapshot = load_metadata(directory)?;
    snapshot.object_count = None;
    snapshot.sets.clear();
    snapshot.artwork = None;
    snapshot.client_data = None;
    snapshot.animated_avatars = None;
    save_metadata(directory, &snapshot)?;
    let (mut snapshot, application) = load_snapshot(directory)?;
    log::info!("Exporting MTGO {}", snapshot.source.application_version);
    let agent = agent();
    // A re-export replaces the catalog even when the original probe used schema 3.
    snapshot.schema_version = SCHEMA_VERSION;
    let mut assemblies = avatar_assets::Assemblies::new(&application, &agent);
    let names = assemblies.client_enums(scope)?;
    let (artwork, config_bytes, artwork_source) = load_artwork(&application, &agent)?;
    let database = load_database(&application, |resource| Ok(fetch(&agent, &resource.url)?.1))?;
    let sets = database.set_metadata()?;
    let mut store_images = store_images::StoreImages::new(&artwork, &agent);
    let client_data = auxiliary::export(
        directory,
        &application,
        &database,
        &mut store_images,
        |resource| fetch(&agent, &resource.url),
    )?;
    // An interrupted export leaves only a temporary gzip, never a completed asset.
    let temporary = directory.join("card-data.jsonl.gz.tmp");
    write_database(File::create(&temporary)?, &database, &artwork, &names)?;
    fs::rename(temporary, directory.join("card-data.jsonl.gz"))?;
    fs::write(directory.join("MTGO.exe.config"), config_bytes)?;
    snapshot.object_count = Some(database.len());
    snapshot.sets = sets;
    snapshot.artwork = Some(artwork_source);
    snapshot.client_data = Some(client_data);
    if matches!(scope, ExportScope::WithAvatars) {
        snapshot.animated_avatars = Some(avatar_assets::generate(
            directory, assemblies, &snapshot, &artwork,
        )?);
    }
    log::info!("Writing snapshot metadata and checksums");
    save_metadata(directory, &snapshot)?;
    write_release_files(directory, &snapshot)?;
    log::info!(
        "Export complete: {} objects in {}",
        database.len(),
        directory.display()
    );
    println!("Exported {} objects", database.len());
    Ok(())
}

/// Attach native avatar assets to an older completed local export without republishing it.
fn export_avatars(directory: &Path) -> Result<()> {
    let (snapshot, application) = load_snapshot(directory)?;
    if snapshot.animated_avatars.is_some() {
        return Err(
            "animated avatars are already finalized; rerun export before regenerating them".into(),
        );
    }
    let checksums = site::verify_checksums(directory, &snapshot)?;
    site::verify_completion(&snapshot, &checksums)?;
    let config_url = &snapshot
        .artwork
        .as_ref()
        .ok_or("missing artwork provenance")?
        .config_url;
    let artwork = ArtworkResolver::from_config(
        Url::parse(config_url)?,
        &read_bounded(File::open(directory.join("MTGO.exe.config"))?)?,
    )?;
    let agent = agent();
    let assemblies = avatar_assets::Assemblies::new(&application, &agent);
    let metadata = avatar_assets::generate(directory, assemblies, &snapshot, &artwork)?;
    finalize_avatars(directory, metadata)?;
    println!(
        "Exported animated avatars for {}",
        snapshot.source.application_version
    );
    Ok(())
}

/// Create the bounded HTTP agent used by discovery and component loading.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .new_agent()
}

/// Download raw bytes while retaining the final URL and enforcing HTTP status and size.
fn fetch(agent: &ureq::Agent, url: &Url) -> Result<(Url, Vec<u8>)> {
    check_url(url)?;
    log::debug!("GET {url}");
    let mut response = agent.get(url.as_str()).call()?;
    if !response.status().is_success() {
        return Err(format!("HTTP {} for {url}", response.status()).into());
    }
    let final_url = Url::parse(&response.get_uri().to_string())?;
    check_url(&final_url)?;
    let bytes = read_bounded(response.body_mut().as_reader())?;
    log::debug!("Downloaded {final_url}: {} bytes", bytes.len());
    Ok((final_url, bytes))
}

/// Require HTTP or HTTPS for all manifest and resource requests.
fn check_url(url: &Url) -> Result<()> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(format!("unsupported URL scheme: {}", url.scheme()).into());
    }
    Ok(())
}

/// Read at most one byte beyond the input limit so oversized sources fail closed.
fn read_bounded(reader: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_INPUT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_INPUT_BYTES {
        return Err("input exceeds the 16 MiB limit".into());
    }
    Ok(bytes)
}

/// Read snapshot metadata without opening the associated manifest files.
fn load_metadata(directory: &Path) -> Result<Snapshot> {
    Ok(serde_json::from_slice(&read_bounded(File::open(
        directory.join("snapshot.json"),
    )?)?)?)
}

/// Reconstruct the captured application, rejecting edited metadata or manifest bytes.
fn load_snapshot(directory: &Path) -> Result<(Snapshot, Application)> {
    let saved = load_metadata(directory)?;
    let deployment_bytes = read_bounded(File::open(directory.join("MTGO.application"))?)?;
    let application_bytes = read_bounded(File::open(directory.join("MTGO.exe.manifest"))?)?;
    let deployment = Deployment::from_bytes(&saved.source.deployment_url, &deployment_bytes)?;
    verify_application(&deployment, &application_bytes)?;
    let application = deployment.with_application(
        Url::parse(&saved.source.application_manifest_url)?,
        Manifest::from_bytes(&application_bytes)?,
    )?;
    let expected = snapshot(&application, &application_bytes)?;
    if !matches!(saved.schema_version, 3 | SCHEMA_VERSION)
        || saved.tag != expected.tag
        || saved.source != expected.source
    {
        return Err("snapshot metadata does not match its captured manifests".into());
    }
    Ok((saved, application))
}

/// Record manifest provenance and derive the release tag from the upstream version.
fn snapshot(application: &Application, bytes: &[u8]) -> Result<Snapshot> {
    let hash = digest_bytes(bytes)?;
    let version = application
        .version()
        .ok_or("application has no version")?
        .to_string();
    Ok(Snapshot {
        schema_version: SCHEMA_VERSION,
        source: Source {
            deployment_url: application.deployment().url().to_string(),
            application_manifest_url: application.url().to_string(),
            application_version: version.clone(),
            application_manifest_sha256: hash.clone(),
        },
        tag: format!("mtgo-data-{version}"),
        object_count: None,
        sets: BTreeMap::new(),
        artwork: None,
        client_data: None,
        animated_avatars: None,
    })
}

/// Check the raw application bytes against the deployment's selected application reference.
fn verify_application(deployment: &Deployment, bytes: &[u8]) -> Result<()> {
    let reference = deployment.application_reference();
    verify_bytes(
        "application manifest",
        bytes,
        reference.size,
        &reference.hashes,
    )
}

/// Include the resource path in any ClickOnce integrity error.
fn verify_bytes(label: &str, bytes: &[u8], size: Option<u64>, hashes: &[Hash]) -> Result<()> {
    verify::verify_bytes(bytes, size, hashes).map_err(|error| format!("{error} for {label}").into())
}

/// Load, verify, and identify each component before resolving the complete database.
fn load_database(
    application: &Application,
    mut read: impl FnMut(&mtgoxml::Resource) -> Result<Vec<u8>>,
) -> Result<CardDatabase> {
    let mut database = application.card_database();
    let resources: Vec<_> = application
        .card_data_resources()
        .filter(|resource| resource.is_card_data_component())
        .collect();
    let mut progress = Progress::new("Downloading card data", resources.len());
    for resource in resources {
        // Verify bytes before interpreting XML or accepting a source identity.
        progress.set_message(&resource.path);
        let bytes = read(resource)?;
        verify_bytes(&resource.path, &bytes, resource.size, &resource.hashes)?;
        let file = CardDataFile::from_bytes(&bytes)?;
        file.validate_resource(resource)?;
        database.insert(application, file)?;
        progress.advance();
    }
    progress.finish();
    if database.is_empty() {
        return Err("snapshot contains no digital objects".into());
    }
    log::info!(
        "Resolving references for {} catalog objects",
        database.len()
    );
    database.validate()?;
    log::info!("Resolved {} catalog objects", database.len());
    Ok(database)
}

/// Verify the declared client configuration before resolving its artwork directory.
fn load_artwork(
    application: &Application,
    agent: &ureq::Agent,
) -> Result<(ArtworkResolver, Vec<u8>, ArtworkSource)> {
    let resource = application
        .resource("MTGO.exe.config")
        .filter(|resource| resource.kind == ResourceKind::File)
        .ok_or("application has no MTGO.exe.config resource")?;
    log::info!("Downloading artwork configuration: {}", resource.path);
    let (url, bytes) = fetch(agent, &resource.url)?;
    verify_bytes(&resource.path, &bytes, resource.size, &resource.hashes)?;
    let artwork = ArtworkResolver::from_config(url.clone(), &bytes)?;
    let provenance = ArtworkSource {
        config_url: url.to_string(),
        config_sha256: digest_bytes(&bytes)?,
        base_url: artwork.base_url().to_string(),
    };
    Ok((artwork, bytes, provenance))
}

/// Stream friendly objects with artwork URLs into deterministic, LF-terminated JSONL.
fn write_database(
    writer: impl Write,
    database: &CardDatabase,
    artwork: &ArtworkResolver,
    names: &ClientEnums,
) -> Result<()> {
    let mut gzip = GzBuilder::new()
        .mtime(0)
        .operating_system(255)
        .write(writer, Compression::new(6));
    let relationships = RelationshipIndex::from_database(database)?;
    let mut progress = Progress::new("Writing card-data.jsonl.gz", database.len());
    for object in database.objects() {
        // Resolve and serialize one object at a time in stable numeric ID order.
        let object = object?;
        progress.set_message(object.name().unwrap_or("(unnamed object)"));
        let mut friendly = object.friendly_with_relationships(&relationships)?;
        names.resolve_names(&mut friendly);
        friendly.art_url = artwork.for_object(&object).map(|url| url.to_string());
        serde_json::to_writer(&mut gzip, &friendly)?;
        writeln!(gzip)?;
        progress.advance();
    }
    gzip.finish()?.flush()?;
    progress.finish();
    Ok(())
}

/// Format a raw byte digest without interpreting its text encoding.
fn digest_bytes(bytes: &[u8]) -> Result<String> {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(hex, "{byte:02x}")?;
    }
    Ok(hex)
}

/// Write human-readable metadata only after the preceding operation succeeded.
fn save_metadata(directory: &Path, snapshot: &Snapshot) -> Result<()> {
    let mut file = File::create(directory.join("snapshot.json"))?;
    serde_json::to_writer_pretty(&mut file, snapshot)?;
    writeln!(file)?;
    Ok(())
}

/// Append derived single-line manifest outputs for subsequent GitHub Actions steps.
fn append_action_outputs(path: &Path, snapshot: &Snapshot) -> Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "tag={}", snapshot.tag)?;
    writeln!(
        file,
        "application_version={}",
        snapshot.source.application_version
    )?;
    Ok(())
}

/// Stream a file into SHA-256 without retaining the compressed catalog in memory.
fn digest_file(path: &Path) -> Result<String> {
    digest_reader(File::open(path)?)
}

/// Compute the SHA-256 of an open input from its current position.
fn digest_reader(mut reader: impl Read) -> Result<String> {
    let mut digest = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        // Feed each bounded read into the digest until the file reaches EOF.
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    let mut hex = String::with_capacity(64);
    for byte in digest.finalize() {
        write!(hex, "{byte:02x}")?;
    }
    Ok(hex)
}

/// Validate avatar summary counters and bind its provenance to the release checksums.
fn verify_animated_metadata(
    metadata: &AnimatedAvatarsMetadata,
    checksums: &BTreeMap<String, String>,
) -> Result<()> {
    let total = metadata
        .rendered_count
        .checked_add(metadata.missing_count)
        .and_then(|count| count.checked_add(metadata.unsupported_count));
    if metadata.schema_version != 1
        || total != Some(metadata.definition_count)
        || metadata.renderer_version.trim().is_empty()
    {
        return Err("invalid animated-avatar schema, counters, or renderer version".into());
    }
    for (name, expected) in [
        (ANIMATED_AVATAR_ASSETS[0], &metadata.index_sha256),
        (ANIMATED_AVATAR_ASSETS[1], &metadata.archive_sha256),
    ] {
        // Require canonical hex so metadata cannot disagree with the checksum representation.
        if expected.len() != 64
            || !expected
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || checksums.get(name) != Some(expected)
        {
            return Err(format!("animated-avatar provenance does not match {name}").into());
        }
    }
    Ok(())
}

/// Parse one bounded JSON array and check every avatar record without loading the tar archive.
fn verify_animated_index(
    directory: &Path,
    metadata: &AnimatedAvatarsMetadata,
) -> Result<Vec<serde_json::Value>> {
    let mut bytes = Vec::new();
    File::open(directory.join(ANIMATED_AVATAR_ASSETS[0]))?
        .take(MAX_AVATAR_INDEX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_AVATAR_INDEX_BYTES {
        return Err("animated-avatar index exceeds its document-size limit".into());
    }
    let records: Vec<serde_json::Value> = serde_json::from_slice(&bytes)?;
    let mut ids = std::collections::BTreeSet::new();
    let mut counts = [0_usize; 3];
    for record in &records {
        // Whole-document parsing rejects trailing data; semantic checks still cover every row.
        let id = record
            .get("id")
            .and_then(serde_json::Value::as_u64)
            .filter(|id| *id > 0)
            .ok_or("animated-avatar ID must be a positive integer")?;
        if !ids.insert(id) {
            return Err(format!("duplicate animated-avatar ID: {id}").into());
        }
        let status = record
            .get("status")
            .and_then(serde_json::Value::as_str)
            .ok_or("animated-avatar record is missing its status")?;
        let index = match status {
            "rendered" => {
                // Every render is addressed inside the preserved archive by its own catalog ID.
                let path = format!("webp/{id}.webp");
                let digest = record
                    .get("sha256")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("rendered animated-avatar record is missing its SHA-256")?;
                if record.get("path").and_then(serde_json::Value::as_str) != Some(path.as_str())
                    || record
                        .get("size")
                        .and_then(serde_json::Value::as_u64)
                        .is_none_or(|size| size == 0)
                    || digest.len() != 64
                    || !digest
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                {
                    return Err(format!("invalid rendered animated-avatar record: {id}").into());
                }
                0
            }
            "missing" => 1,
            "unsupported" => 2,
            _ => return Err(format!("unknown animated-avatar status: {status}").into()),
        };
        counts[index] += 1;
    }
    if ids.len() != metadata.definition_count
        || counts
            != [
                metadata.rendered_count,
                metadata.missing_count,
                metadata.unsupported_count,
            ]
    {
        return Err("animated-avatar index records do not match metadata counters".into());
    }
    Ok(records)
}

/// Install avatar completion metadata only after the existing release and new assets verify.
fn finalize_avatars(directory: &Path, metadata: AnimatedAvatarsMetadata) -> Result<()> {
    let (mut snapshot, _) = load_snapshot(directory)?;
    if snapshot.animated_avatars.is_some() {
        return Err(
            "animated avatars are already finalized; rerun export before regenerating them".into(),
        );
    }
    let mut checksums = site::verify_checksums(directory, &snapshot)?;
    site::verify_completion(&snapshot, &checksums)?;
    for name in ANIMATED_AVATAR_ASSETS {
        // Bind newly generated sidecar bytes to their typed completion metadata.
        let path = directory.join(name);
        if !path.is_file() || path.metadata()?.len() == 0 {
            return Err(format!("export asset {name} is missing or empty").into());
        }
        checksums.insert(name.to_owned(), digest_file(&path)?);
    }
    verify_animated_metadata(&metadata, &checksums)?;
    verify_animated_index(directory, &metadata)?;
    snapshot.animated_avatars = Some(metadata);
    save_metadata(directory, &snapshot)?;
    write_release_files(directory, &snapshot)?;
    Ok(())
}

/// Select the complete asset contract without changing older published snapshots.
fn checksum_assets(snapshot: &Snapshot) -> impl Iterator<Item = &'static str> {
    let extras: &'static [&'static str] = if snapshot.client_data.is_some() {
        &auxiliary::CHECKSUM_ASSETS
    } else {
        &[]
    };
    let avatars: &'static [&'static str] = if snapshot.animated_avatars.is_some() {
        &ANIMATED_AVATAR_ASSETS
    } else {
        &[]
    };
    CHECKSUM_ASSETS
        .into_iter()
        .chain(extras.iter().copied())
        .chain(avatars.iter().copied())
}

/// Require a completed catalog before rendering its release notes.
fn require_completed_export(snapshot: &Snapshot) -> Result<()> {
    if snapshot.object_count.is_none_or(|count| count == 0) {
        return Err("complete a nonempty export before generating release files".into());
    }
    Ok(())
}

/// Generate publication metadata only after all complete export assets exist.
fn write_release_files(directory: &Path, snapshot: &Snapshot) -> Result<()> {
    require_completed_export(snapshot)?;
    let mut checksums = String::new();
    let mut digests = BTreeMap::new();
    for name in checksum_assets(snapshot) {
        // Reject missing or empty assets before installing either release metadata file.
        let path = directory.join(name);
        if !path.is_file() || path.metadata()?.len() == 0 {
            return Err(format!("export asset {name} is missing or empty").into());
        }
        let digest = digest_file(&path)?;
        writeln!(checksums, "{digest}  {name}")?;
        digests.insert(name.to_owned(), digest);
    }
    if let Some(client_data) = &snapshot.client_data {
        client_data.validate()?;
    }
    if let Some(avatars) = &snapshot.animated_avatars {
        // Verify optional avatar completion before publishing its counts and release checksums.
        verify_animated_metadata(avatars, &digests)?;
        verify_animated_index(directory, avatars)?;
    }
    let notes = release_notes::render(snapshot, None, None)?;
    fs::write(directory.join("SHA256SUMS.tmp"), checksums)?;
    fs::write(directory.join("release-notes.md.tmp"), notes)?;
    fs::rename(
        directory.join("SHA256SUMS.tmp"),
        directory.join("SHA256SUMS"),
    )?;
    fs::rename(
        directory.join("release-notes.md.tmp"),
        directory.join("release-notes.md"),
    )?;
    Ok(())
}

/// Export regressions use captured manifests and small synthetic card-data records.
#[cfg(test)]
mod tests {
    use super::*;
    use clickonce::{DigestAlgorithm, HashTransform};
    use flate2::read::MultiGzDecoder;
    use serde_json::Value;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// Unique suffixes for temporary test directories within one process.
    static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

    /// A temporary capture removed when its test finishes.
    struct Capture {
        /// Directory holding the two captured manifests and their metadata.
        path: PathBuf,
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// Create a replayable local snapshot from the checked-in publisher manifests.
    fn capture() -> Capture {
        let capture = Capture {
            path: std::env::temp_dir().join(format!(
                "mtgoxml-export-{}-{}",
                std::process::id(),
                NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
            )),
        };
        fs::create_dir_all(&capture.path).unwrap();
        let deployment_bytes = include_bytes!("../../../fixtures/live/MTGO.application");
        let application_bytes = include_bytes!("../../../fixtures/live/MTGO.exe.manifest");
        fs::write(capture.path.join("MTGO.application"), deployment_bytes).unwrap();
        fs::write(capture.path.join("MTGO.exe.manifest"), application_bytes).unwrap();
        fs::write(
            capture.path.join("MTGO.exe.config"),
            include_bytes!("../../../fixtures/artwork/download-source.config"),
        )
        .unwrap();
        let application = Deployment::from_bytes(LIVE_DEPLOYMENT_URL, deployment_bytes)
            .unwrap()
            .with_application_bytes(application_bytes)
            .unwrap();
        save_metadata(
            &capture.path,
            &snapshot(&application, application_bytes).unwrap(),
        )
        .unwrap();
        capture
    }

    /// Tags follow the upstream version while provenance retains raw manifest changes.
    #[test]
    fn release_tags_follow_the_application_version() {
        let capture = capture();
        let (original, application) = load_snapshot(&capture.path).unwrap();
        assert_eq!(
            original.source.application_manifest_sha256,
            "32a32d35627ba060223ddc9ebef9eff7a4c70768bb6117f404e4aeb7e44acf7f"
        );
        let changed = snapshot(&application, b"same identity, different raw bytes").unwrap();
        assert_eq!(
            changed.source.application_version,
            original.source.application_version
        );
        assert_eq!(changed.tag, original.tag);
        assert_ne!(
            changed.source.application_manifest_sha256,
            original.source.application_manifest_sha256
        );
        assert_eq!(original.schema_version, 4);
        assert_eq!(original.tag, "mtgo-data-3.4.159.4708");
        assert!(original.object_count.is_none());
        assert!(original.animated_avatars.is_none());
        assert!(
            serde_json::to_value(&original)
                .unwrap()
                .get("animated_avatars")
                .is_none()
        );
    }

    /// A site can still use a schema 3 catalog, but other layouts are incompatible.
    #[test]
    fn accepts_legacy_friendly_snapshots_only() -> Result<()> {
        let capture = capture();
        let (mut metadata, _) = load_snapshot(&capture.path)?;
        for version in [2, 3, 4, 5] {
            metadata.schema_version = version;
            save_metadata(&capture.path, &metadata)?;
            assert_eq!(
                load_snapshot(&capture.path).is_ok(),
                matches!(version, 3 | 4)
            );
        }
        Ok(())
    }

    /// Saved metadata cannot redirect the release tag away from the captured bytes.
    #[test]
    fn rejects_edited_metadata_and_application_bytes() {
        let capture = capture();
        let (mut metadata, _) = load_snapshot(&capture.path).unwrap();
        metadata.tag.push_str("-edited");
        save_metadata(&capture.path, &metadata).unwrap();
        assert!(
            load_snapshot(&capture.path)
                .unwrap_err()
                .to_string()
                .contains("metadata")
        );

        let capture = self::capture();
        let mut bytes = fs::read(capture.path.join("MTGO.exe.manifest")).unwrap();
        bytes[100] ^= 1;
        fs::write(capture.path.join("MTGO.exe.manifest"), bytes).unwrap();
        assert!(
            load_snapshot(&capture.path)
                .unwrap_err()
                .to_string()
                .contains("digest mismatch")
        );
    }

    /// A failed native retry removes prior avatar completion before validating source manifests.
    #[test]
    fn failed_export_invalidates_previous_animated_avatar_outputs() {
        let capture = capture();
        let (mut metadata, _) = load_snapshot(&capture.path).unwrap();
        metadata.object_count = Some(1);
        metadata.animated_avatars = Some(AnimatedAvatarsMetadata {
            schema_version: 1,
            definition_count: 1,
            rendered_count: 1,
            missing_count: 0,
            unsupported_count: 0,
            index_sha256: "a".repeat(64),
            archive_sha256: "b".repeat(64),
            renderer_version: "test-renderer-1".into(),
        });
        save_metadata(&capture.path, &metadata).unwrap();
        for name in ANIMATED_AVATAR_ASSETS {
            fs::write(capture.path.join(name), b"previous completed avatar asset").unwrap();
        }
        // Source corruption stops the retry before it can request any network resources.
        fs::write(capture.path.join("MTGO.exe.manifest"), b"invalid manifest").unwrap();
        assert!(export(&capture.path, ExportScope::WithAvatars).is_err());
        let saved: Snapshot =
            serde_json::from_slice(&fs::read(capture.path.join("snapshot.json")).unwrap()).unwrap();
        assert!(saved.animated_avatars.is_none());
        assert!(saved.object_count.is_none());
        for name in ANIMATED_AVATAR_ASSETS {
            assert!(!capture.path.join(name).exists());
        }
    }

    /// The default export completes both avatar sidecars even when the catalog has no avatars.
    #[test]
    fn default_export_generates_zero_definition_avatar_sidecars() {
        assert_export_scope(ExportScope::WithAvatars);
    }

    /// Data-only exports complete all JSONL files without avatar metadata or sidecars.
    #[test]
    fn jsonl_export_omits_avatar_sidecars() {
        assert_export_scope(ExportScope::JsonLines);
    }

    /// Capture and export one verified catalog through the same path as each CLI mode.
    fn assert_export_scope(scope: ExportScope) {
        /// Exact small payloads and independently computed base64 SHA-256 digests.
        const RESOURCES: [(&str, &str, &str); 4] = [
            (
                "MTGO.exe.config",
                r#"<configuration><downloadSource><artRoot value="https://unused.invalid/Graphics"/><cardArtSubPath value="Cards/Pics"/></downloadSource></configuration>"#,
                "YdSMJsOXZSIHS5IogJvNfA50Y6lCSZ/pm51ZYRfaywE=",
            ),
            (
                "CardDataSource/client_TEST.xml",
                r#"<CardSet id="TEST"><DigitalObject DigitalObjectCatalogID="DOC_1"><CARDNAME_STRING value="Ordinary card"/><DIGITAL_OBJECT_TYPE_CODE_STRING value="CARD"/><ARTID value="1"/></DigitalObject></CardSet>"#,
                "mZalGcE8LZjfbH6oE4Kvylnu6ZIMlu8BS+zp6jXjqIQ=",
            ),
            (
                "CardStyle.xml",
                "<AnimCache/>",
                "Exymom4ikDLtB9kH7iuusFannPhopJhLFFScT+Oi6pk=",
            ),
            (
                "DigitalObjectImageNames.xml",
                "<DigitalObjectImageNamesData/>",
                "DzZegCC9M4BXXW7MJB8W7tZhSH/u9JEyhLdSFSGsTmA=",
            ),
        ];
        let capture = capture();
        let mut server = mockito::Server::new();
        let source = format!("{}/MTGO.application", server.url());
        let mut application = String::from(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" xmlns:ds="http://www.w3.org/2000/09/xmldsig#" manifestVersion="1.0"><assemblyIdentity name="MTGO.exe" version="1.2.3.4"/><application/>"#,
        );
        for (name, bytes, digest) in RESOURCES {
            // Each downloaded source is covered by the same manifest verification as production.
            write!(application, r#"<file name="{name}" size="{}"><hash><ds:DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"/><ds:DigestValue>{digest}</ds:DigestValue></hash></file>"#, bytes.len()).unwrap();
        }
        application.push_str("</assembly>");
        let deployment = format!(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" xmlns:ds="http://www.w3.org/2000/09/xmldsig#" manifestVersion="1.0"><assemblyIdentity name="MTGO.application" version="1.2.3.4"/><deployment install="true" mapFileExtensions="false"/><dependency><dependentAssembly dependencyType="install" codebase="MTGO.exe.manifest" size="{}"><assemblyIdentity name="MTGO.exe" version="1.2.3.4"/><hash><ds:DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"/><ds:DigestValue>+1yzLYNjLyoENp1ROoWR9ccSxRzpPLwMvwjlM9PGONE=</ds:DigestValue></hash></dependentAssembly></dependency></assembly>"#,
            application.len()
        );
        let pinned = Deployment::from_bytes(&source, deployment.as_bytes())
            .unwrap()
            .with_application_bytes(application.as_bytes())
            .unwrap();
        fs::write(capture.path.join("MTGO.application"), deployment).unwrap();
        fs::write(capture.path.join("MTGO.exe.manifest"), &application).unwrap();
        let mut probe = snapshot(&pinned, application.as_bytes()).unwrap();
        probe.schema_version = 3;
        save_metadata(&capture.path, &probe).unwrap();
        let requests: Vec<_> = RESOURCES
            .iter()
            .map(|(name, body, _)| {
                server
                    .mock("GET", format!("/{name}").as_str())
                    .with_status(200)
                    .with_body(*body)
                    .expect(1)
                    .create()
            })
            .collect();
        export(&capture.path, scope).unwrap();
        for request in requests {
            request.assert();
        }
        let (metadata, _) = load_snapshot(&capture.path).unwrap();
        assert_eq!(metadata.schema_version, 4);
        assert_eq!(metadata.object_count, Some(1));
        let checksums = site::verify_checksums(&capture.path, &metadata).unwrap();
        site::verify_completion(&metadata, &checksums).unwrap();
        if matches!(scope, ExportScope::JsonLines) {
            assert!(metadata.animated_avatars.is_none());
            assert_eq!(metadata.client_data.as_ref().unwrap().schema_version, 1);
            for name in ANIMATED_AVATAR_ASSETS {
                assert!(!capture.path.join(name).exists());
                assert!(!checksums.contains_key(name));
            }
            site::build(&capture.path, &capture.path.join("site")).unwrap();
            return;
        }
        let avatars = metadata.animated_avatars.as_ref().unwrap();
        assert_eq!(
            (
                avatars.definition_count,
                avatars.rendered_count,
                avatars.missing_count,
                avatars.unsupported_count
            ),
            (0, 0, 0, 0)
        );
        for name in ANIMATED_AVATAR_ASSETS {
            assert_eq!(
                checksums[name],
                digest_file(&capture.path.join(name)).unwrap()
            );
        }
        let index = fs::read(capture.path.join(ANIMATED_AVATAR_ASSETS[0])).unwrap();
        assert_eq!(index, b"[]\n");
        assert_eq!(
            serde_json::from_slice::<Value>(&index).unwrap(),
            serde_json::json!([])
        );
        let mut archive = tar::Archive::new(MultiGzDecoder::new(
            File::open(capture.path.join(ANIMATED_AVATAR_ASSETS[1])).unwrap(),
        ));
        let mut provenance = BTreeMap::new();
        for entry in archive.entries().unwrap() {
            // Inspect provenance rather than extracting any archive-controlled paths.
            let mut entry = entry.unwrap();
            let path = entry.path().unwrap().into_owned();
            if path == Path::new(ANIMATED_AVATAR_ASSETS[0]) {
                // The archive retains the exact ordinary JSON sidecar, including its formatting.
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes).unwrap();
                assert_eq!(bytes, index);
                provenance.insert(path, serde_json::from_slice::<Value>(&bytes).unwrap());
            } else if path == Path::new("bundle.json") || path == Path::new("sources.json") {
                // Decode only the provenance records needed to establish this capture's source.
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes).unwrap();
                provenance.insert(path, serde_json::from_slice::<Value>(&bytes).unwrap());
            }
        }
        let bundle = &provenance[Path::new("bundle.json")];
        assert_eq!(
            bundle["application_manifest_sha256"],
            metadata.source.application_manifest_sha256
        );
        assert_eq!(bundle["catalog_sha256"], checksums["card-data.jsonl.gz"]);
        assert!(bundle["driver"].is_null());
        assert_eq!(
            provenance[Path::new(ANIMATED_AVATAR_ASSETS[0])],
            serde_json::json!([])
        );
        assert_eq!(provenance[Path::new("sources.json")], serde_json::json!([]));
        site::build(&capture.path, &capture.path.join("site")).unwrap();
    }

    /// Reject oversized ordinary JSON before parsing, independently of release checksum checks.
    #[test]
    fn avatar_index_rejects_oversized_documents_before_parsing() {
        let capture = capture();
        let metadata = AnimatedAvatarsMetadata {
            schema_version: 1,
            definition_count: 0,
            rendered_count: 0,
            missing_count: 0,
            unsupported_count: 0,
            index_sha256: "0".repeat(64),
            archive_sha256: "0".repeat(64),
            renderer_version: "test".into(),
        };
        File::create(capture.path.join(ANIMATED_AVATAR_ASSETS[0]))
            .unwrap()
            .set_len(MAX_AVATAR_INDEX_BYTES as u64 + 1)
            .unwrap();
        assert!(
            verify_animated_index(&capture.path, &metadata)
                .unwrap_err()
                .to_string()
                .contains("document-size limit")
        );
    }

    /// Byte verification rejects corruption and unknown algorithms rather than skipping checks.
    #[test]
    fn digest_verification_fails_closed() {
        let hash = Hash {
            transforms: vec![HashTransform::Identity],
            digest_method: DigestAlgorithm::Sha1,
            digest_value: "qZk+NkcGgWq6PiVxeFDCbJzQ2J0=".parse().unwrap(),
        };
        verify_bytes("test", b"abc", Some(3), std::slice::from_ref(&hash)).unwrap();
        let error =
            verify_bytes("cards.xml", b"abd", Some(3), std::slice::from_ref(&hash)).unwrap_err();
        assert_eq!(error.to_string(), "digest mismatch for cards.xml");
        assert!(verify_bytes("test", b"abc", Some(4), std::slice::from_ref(&hash)).is_err());
        assert!(verify_bytes("test", b"abc", None, &[]).is_err());
        let mut unknown = hash.clone();
        unknown.digest_method = DigestAlgorithm::Other("urn:future".into());
        assert!(verify_bytes("test", b"abc", None, &[unknown]).is_err());
        let mut transformed = hash;
        transformed.transforms = vec![HashTransform::Other("urn:future".into())];
        assert!(verify_bytes("test", b"abc", None, &[transformed]).is_err());
    }

    /// Each independent JSON line preserves resolved fields and escaped text reproducibly.
    #[test]
    fn resolved_json_lines_preserve_property_forms_and_all_object_types() {
        let capture = capture();
        let (_, application) = load_snapshot(&capture.path).unwrap();
        let artwork = ArtworkResolver::from_config(
            Url::parse("https://patch.example.test/MTGO.exe.config").unwrap(),
            include_bytes!("../../../fixtures/artwork/download-source.config"),
        )
        .unwrap();
        let mut database = application.card_database();
        database
            .insert(
                &application,
                CardDataFile::parse(
                    r#"<NAME_ITEMS><NAME_ITEM id="N">Name&#10;line&#13;&quot;quoted&quot; café 🧙</NAME_ITEM></NAME_ITEMS>"#,
                )
                .unwrap(),
            )
            .unwrap();
        database.insert(&application, CardDataFile::parse(r#"<CardSet id="TEST" age="7" cardsetType="future">
          <DigitalObject DigitalObjectCatalogID="DOC_2"><CLONE_ID value="1"/><IS_FOIL/><EMPTY value=""/></DigitalObject>
          <DigitalObject DigitalObjectCatalogID="DOC_1"><NAME id="N"/><CARDNAME_TOKEN value="MA_CTOKEN_TEST"/><DIGITAL_OBJECT_TYPE_CODE_STRING value="BSTR"/><NESTED><UNKNOWN value="quoted &amp; decoded"/></NESTED></DigitalObject>
          <DigitalObject DigitalObjectCatalogID="DOC_3"><CARDNAME_STRING value="Art card"/><DIGITAL_OBJECT_TYPE_CODE_STRING value="CARD"/><ARTID value="1982"/><FRAMESTYLE value="3"/><WATERMARK value="14"/>
            <SECURITY_STAMP value="1"/><BORDER_COLOR value="2"/><PREMIUM_EFFECT value="1"/>
            <FORM_FACTOR value="1"/><TITLE_ICON value="11"/><TEXT_POSITION value="3"/></DigitalObject>
          <DigitalObject DigitalObjectCatalogID="DOC_4"><FRAMESTYLE value="263"/><WATERMARK value="0"/><OTHER_FACE value="50"/>
            <IS_ROOM/>
            <LEFT_HALF_ATTRIBUTES_LIST><CARDNAME_STRING value="Left"/><CARDNAME_TOKEN value="MA_CTOKEN_TEST"/></LEFT_HALF_ATTRIBUTES_LIST>
            <RIGHT_HALF_ATTRIBUTES_LIST><CARDNAME_STRING value="Right"/><CARDNAME_TOKEN value="MA_CTOKEN_UNKNOWN"/></RIGHT_HALF_ATTRIBUTES_LIST>
          </DigitalObject>
          <DigitalObject DigitalObjectCatalogID="DOC_5"><FRAMESTYLE value="9999"/><WATERMARK value="9999"/><PREMIUM_EFFECT value="4294967295"/><CARDTEXTURE_NUMBER value="50"/></DigitalObject>
        </CardSet>"#).unwrap()).unwrap();
        database.validate().unwrap();
        let mut first = Vec::new();
        let mut second = Vec::new();
        let names = ClientEnums {
            name_tokens: BTreeMap::from([("MA_CTOKEN_TEST".to_owned(), 538254948)]),
            frame_styles: BTreeMap::from([
                (3, "Modern".to_owned()),
                (263, "TRKLCARSShowcase".to_owned()),
            ]),
            watermarks: BTreeMap::from([(0, "None".to_owned()), (14, "GuildGolgari".to_owned())]),
            security_stamps: BTreeMap::from([(1, "OvalFoil".to_owned())]),
            border_colors: BTreeMap::from([(2, "White".to_owned())]),
            form_factors: BTreeMap::from([(1, "Transform".to_owned())]),
            title_icons: BTreeMap::from([(11, "TDFCFront".to_owned())]),
            text_positions: BTreeMap::from([(3, "High".to_owned())]),
            premium_effects: BTreeMap::from([(1, "TraditionalFoil".to_owned())]),
        };
        write_database(&mut first, &database, &artwork, &names).unwrap();
        write_database(&mut second, &database, &artwork, &names).unwrap();
        assert_eq!(first, second);
        let mut decoded = String::new();
        flate2::read::GzDecoder::new(first.as_slice())
            .read_to_string(&mut decoded)
            .unwrap();
        assert!(!decoded.starts_with('\u{feff}'));
        assert!(decoded.ends_with('\n'));
        assert!(!decoded.contains('\r'));
        let lines: Vec<_> = decoded.split_terminator('\n').collect();
        assert_eq!(lines.len(), database.len());
        assert!(lines.iter().all(|line| !line.is_empty()));
        let objects: Vec<Value> = lines
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(objects[0]["id"], 1);
        assert_eq!(objects[1]["id"], 2);
        assert_eq!(objects[2]["id"], 3);
        assert_eq!(objects[1]["set"], "TEST");
        assert_eq!(objects[1]["mtgo"]["NAME"], "Name\nline\r\"quoted\" café 🧙");
        assert!(objects[0].get("source").is_none());
        assert!(objects[0].get("schema_version").is_none());
        assert_eq!(objects[1]["foil"], true);
        let token = serde_json::json!({"id":538254948,"name":"MA_CTOKEN_TEST"});
        for object in &objects[..2] {
            assert_eq!(object["name_token"], token);
            assert!(object["mtgo"].get("CARDNAME_TOKEN").is_none());
        }
        assert!(objects[2].get("name_token").is_none());
        assert_eq!(objects[3]["room"]["left"]["name_token"], token);
        assert_eq!(
            objects[3]["room"]["right"]["name_token"],
            serde_json::json!({"name":"MA_CTOKEN_UNKNOWN"})
        );
        assert_eq!(
            objects[1]["relationships"],
            serde_json::json!({"clone_of":1})
        );
        assert!(objects[1]["mtgo"].get("CLONE_ID").is_none());
        assert_eq!(objects[1]["mtgo"]["EMPTY"], "");
        assert_eq!(objects[1]["mtgo"]["NESTED"]["UNKNOWN"], "quoted & decoded");
        assert_eq!(objects[0]["object_type"], "BSTR");
        assert!(
            objects[0]["mtgo"]
                .get("DIGITAL_OBJECT_TYPE_CODE_STRING")
                .is_none()
        );
        assert!(objects[0].get("appearance").is_none());
        assert_eq!(objects[2]["foil"], false);
        assert_eq!(
            objects[2]["appearance"],
            serde_json::json!({
                "frame_style":{"id":3,"name":"Modern"},
                "watermark":{"id":14,"name":"GuildGolgari"},
                "security_stamp":{"id":1,"name":"OvalFoil"},
                "border_color":{"id":2,"name":"White"},
                "premium_effect":{"id":1,"name":"TraditionalFoil"}
            })
        );
        assert_eq!(objects[2]["mtgo"], serde_json::json!({}));
        assert_eq!(
            objects[3]["appearance"],
            serde_json::json!({
                "frame_style":{"id":263,"name":"TRKLCARSShowcase"},
                "watermark":{"id":0,"name":"None"}
            })
        );
        assert_eq!(
            objects[4]["appearance"],
            serde_json::json!({
                "frame_style":{"id":9999},
                "watermark":{"id":9999},
                "premium_effect":{"id":u32::MAX}
            })
        );
        assert!(objects[0].get("layout").is_none());
        assert_eq!(
            objects[2]["layout"],
            serde_json::json!({
                "form_factor":{"id":1,"name":"Transform"},
                "title_icon":{"id":11,"name":"TDFCFront"},
                "text_position":{"id":3,"name":"High"}
            })
        );
        assert_eq!(
            objects[3]["relationships"],
            serde_json::json!({"other_face":5})
        );
        assert_eq!(objects[3]["mtgo"]["OTHER_FACE"], "50");
        assert!(objects[4].get("relationships").is_none());
        assert_eq!(objects[4]["texture_id"], 50);
        assert!(objects[4]["mtgo"].get("CARDTEXTURE_NUMBER").is_none());
        assert!(objects[3].get("texture_id").is_none());
        assert_eq!(objects[2]["name"], "Art card");
        assert_eq!(objects[2]["art_id"], 1982);
        assert_eq!(
            objects[2]["art_url"],
            "http://mtgo.patch.daybreakgames.com/patch/mtg/live/Graphics/Cards/Pics/01982_typ_reg_sty_010.jpg"
        );
    }

    /// The reader enforces its limit before an XML parser can allocate for oversized input.
    #[test]
    fn rejects_oversized_input() {
        assert!(read_bounded(std::io::repeat(0).take(MAX_INPUT_BYTES as u64 + 1)).is_err());
    }

    /// Action outputs preserve prior entries and expose the exact derived tag and version.
    #[test]
    fn action_outputs_append_without_changing_existing_entries() {
        let capture = capture();
        let (metadata, _) = load_snapshot(&capture.path).unwrap();
        let path = capture.path.join("action-output");
        fs::write(&path, "prior=preserved\n").unwrap();
        append_action_outputs(&path, &metadata).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "prior=preserved\ntag=mtgo-data-3.4.159.4708\napplication_version=3.4.159.4708\n"
        );
    }

    /// Release notes and checksums remain absent until a complete, nonempty export exists.
    #[test]
    fn release_files_require_completed_export() {
        let capture = capture();
        let (mut metadata, _) = load_snapshot(&capture.path).unwrap();
        assert!(write_release_files(&capture.path, &metadata).is_err());
        metadata.object_count = Some(1);
        assert!(write_release_files(&capture.path, &metadata).is_err());
        assert!(!capture.path.join("SHA256SUMS").exists());
        assert!(!capture.path.join("release-notes.md").exists());
        fs::write(capture.path.join("card-data.jsonl.gz"), []).unwrap();
        assert!(write_release_files(&capture.path, &metadata).is_err());
        assert!(!capture.path.join("SHA256SUMS").exists());
        assert!(!capture.path.join("release-notes.md").exists());
    }

    /// Declared auxiliary data makes every new source and projection mandatory for publication.
    #[test]
    fn release_files_require_and_hash_declared_client_data() {
        let capture = capture();
        let (mut metadata, _) = load_snapshot(&capture.path).unwrap();
        metadata.object_count = Some(1);
        let source = auxiliary::ResourceSource {
            source_url: "https://patch.example.test/CardStyle.xml".into(),
            source_sha256: "a".repeat(64),
            record_count: 2,
        };
        metadata.client_data = Some(auxiliary::Metadata {
            schema_version: 1,
            card_styles: source.clone(),
            image_names: source,
            unresolved_style_count: 1,
            unchecked_store_image_count: Some(2),
        });
        save_metadata(&capture.path, &metadata).unwrap();
        fs::write(capture.path.join("card-data.jsonl.gz"), b"card projection").unwrap();
        assert!(write_release_files(&capture.path, &metadata).is_err());
        assert!(!capture.path.join("SHA256SUMS").exists());
        assert!(!capture.path.join("release-notes.md").exists());
        for name in auxiliary::CHECKSUM_ASSETS {
            fs::write(capture.path.join(name), name.as_bytes()).unwrap();
        }
        write_release_files(&capture.path, &metadata).unwrap();
        let checksums = fs::read_to_string(capture.path.join("SHA256SUMS")).unwrap();
        for name in checksum_assets(&metadata) {
            let expected = format!("{}  {name}", digest_file(&capture.path.join(name)).unwrap());
            assert!(checksums.lines().any(|line| line == expected));
        }
        let notes = fs::read_to_string(capture.path.join("release-notes.md")).unwrap();
        assert!(notes.contains("- 2 card styles"));
        assert!(notes.contains("- 2 store image records"));
        assert!(notes.contains("Records with unchecked image URLs: 2"));
    }

    /// Checksums cover all published source and data assets, including completed metadata.
    #[test]
    fn release_files_record_asset_digests_and_exported_count() {
        let capture = capture();
        let (mut metadata, _) = load_snapshot(&capture.path).unwrap();
        metadata.object_count = Some(2);
        save_metadata(&capture.path, &metadata).unwrap();
        fs::write(capture.path.join("card-data.jsonl.gz"), b"abc").unwrap();
        write_release_files(&capture.path, &metadata).unwrap();
        let checksums = fs::read_to_string(capture.path.join("SHA256SUMS")).unwrap();
        let lines: Vec<_> = checksums.lines().collect();
        assert_eq!(lines.len(), 5);
        assert_eq!(
            lines[0],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  card-data.jsonl.gz"
        );
        assert!(lines[1].ends_with("  snapshot.json"));
        assert_eq!(
            lines[2],
            "1e88dd53cbf6357c1a89623e961386b7a03bf7f531c3615fa1568a574df8cbc2  MTGO.application"
        );
        assert_eq!(
            lines[3],
            "32a32d35627ba060223ddc9ebef9eff7a4c70768bb6117f404e4aeb7e44acf7f  MTGO.exe.manifest"
        );
        assert!(lines[4].ends_with("  MTGO.exe.config"));
        let notes = fs::read_to_string(capture.path.join("release-notes.md")).unwrap();
        assert!(notes.contains("- 2 card objects"));
        assert!(!capture.path.join("SHA256SUMS.tmp").exists());
        assert!(!capture.path.join("release-notes.md.tmp").exists());
    }
}
