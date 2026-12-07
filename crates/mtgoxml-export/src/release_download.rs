//! Download and verify release assets through the GitHub REST API.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Read, Write};
use std::path::Path;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use mtgoxml::Url;
use serde::{Deserialize, de::DeserializeOwned};
use tempfile::TempDir;
use ureq::config::RedirectAuthHeaders;
use ureq::http::Response;

use super::{Result, digest_file, progress::Progress, read_bounded};

/// Assets needed to compare any published JSON Lines snapshot.
const REQUIRED_DIFF_ASSETS: [&str; 3] = ["SHA256SUMS", "snapshot.json", "card-data.jsonl.gz"];
/// Files that contribute to a patch when available in the published release.
const OPTIONAL_DIFF_ASSETS: [&str; 8] = [
    "card-styles.jsonl.gz",
    "digital-object-image-names.jsonl.gz",
    "MTGO.application",
    "MTGO.exe.manifest",
    "MTGO.exe.config",
    "CardStyle.xml",
    "DigitalObjectImageNames.xml",
    "animated-avatars.json",
];
/// Bound the number of open asset responses and file writers.
const MAX_CONCURRENT_TRANSFERS: usize = 4;

/// Release identity and publication information from the GitHub REST API.
#[derive(Deserialize)]
struct Release {
    /// Numeric ID used to enumerate the complete asset list.
    id: u64,
    /// Public repository tag associated with this release.
    tag_name: String,
    /// Whether the release is still a draft.
    draft: bool,
    /// Publication timestamp in GitHub's UTC ISO 8601 format.
    published_at: Option<String>,
}

/// One asset associated with a published release.
#[derive(Deserialize)]
struct Asset {
    /// GitHub API asset identifier.
    id: u64,
    /// Filename for this particular asset.
    name: String,
    /// Upload state. GitHub can list an unfinished upload as `starter`.
    state: String,
    /// Published byte count of the file.
    size: u64,
    /// Published digest, which some older releases omit.
    digest: Option<String>,
    /// Public download endpoint for unauthenticated requests.
    browser_download_url: String,
}

/// HTTP origins and credentials scoped to the GitHub API origin.
struct Client {
    /// API origin, separated from browser and asset hosts.
    api: Url,
    /// Allowed origin of GitHub's public asset download links.
    browser: Url,
    /// HTTP transport that discards Authorization on redirects.
    agent: ureq::Agent,
    /// Optional GitHub token for private repositories and API rate limits.
    token: Option<String>,
}

impl Client {
    /// Build an API URL using exact path segments rather than interpolated user input.
    fn endpoint(&self, repository: (&str, &str), path: &[&str]) -> Result<Url> {
        let mut url = self.api.clone();
        url.path_segments_mut()
            .map_err(|()| "invalid GitHub API base URL")?
            .pop_if_empty()
            .extend(["repos", repository.0, repository.1])
            .extend(path);
        Ok(url)
    }

    /// Request a GitHub resource, with API headers only on the API origin.
    fn get(&self, url: &Url, accept: &str, api: bool) -> Result<Response<ureq::Body>> {
        let mut request = self.agent.get(url.as_str()).header("accept", accept);
        if api {
            // Keep API headers and credentials on the configured API origin.
            if url.origin() != self.api.origin() {
                return Err("GitHub API request has an unexpected origin".into());
            }
            request = request.header("x-github-api-version", "2022-11-28");
            if let Some(token) = &self.token {
                request = request.header("authorization", format!("Bearer {token}"));
            }
        }
        let response = request.call()?;
        if !response.status().is_success() {
            return Err(format!(
                "GitHub returned HTTP {} for {}",
                response.status().as_u16(),
                url.path()
            )
            .into());
        }
        Ok(response)
    }

    /// Read bounded JSON and report whether GitHub advertises a following page.
    fn json<T: DeserializeOwned>(&self, url: &Url) -> Result<(T, bool)> {
        let mut response = self.get(url, "application/vnd.github+json", true)?;
        let mut next = false;
        for link in response.headers().get_all("link") {
            next |= link.to_str()?.split(',').any(|entry| {
                entry
                    .split(';')
                    .skip(1)
                    .any(|attribute| attribute.trim() == "rel=\"next\"")
            });
        }
        let value = serde_json::from_slice(&read_bounded(response.body_mut().as_reader())?)?;
        Ok((value, next))
    }

    /// Read every page while keeping page URLs on the original API origin.
    fn pages<T: DeserializeOwned>(&self, endpoint: &Url) -> Result<Vec<T>> {
        let mut all = Vec::new();
        let mut page = 1_u32;
        loop {
            // Build each page URL locally to keep pagination on the API origin.
            let mut url = endpoint.clone();
            url.query_pairs_mut()
                .append_pair("per_page", "100")
                .append_pair("page", &page.to_string());
            let (mut entries, next): (Vec<T>, _) = self.json(&url)?;
            all.append(&mut entries);
            if !next {
                return Ok(all);
            }
            page = page
                .checked_add(1)
                .ok_or("GitHub returned too many pages")?;
        }
    }

    /// Resolve a tag, or choose the latest published data snapshot by publication time.
    fn find_release(
        &self,
        repository: (&str, &str),
        tag: &str,
        excluding: Option<&str>,
    ) -> Result<Option<Release>> {
        if tag == "latest" {
            let endpoint = self.endpoint(repository, &["releases"])?;
            return Ok(self
                .pages::<Release>(&endpoint)?
                .into_iter()
                .filter(|release| {
                    !release.draft
                        && release.published_at.is_some()
                        && release.tag_name.starts_with("mtgo-data-")
                        && excluding != Some(release.tag_name.as_str())
                })
                .max_by(|a, b| (&a.published_at, a.id).cmp(&(&b.published_at, b.id))));
        }
        let endpoint = self.endpoint(repository, &["releases", "tags", tag])?;
        let (release, _): (Release, _) = self.json(&endpoint)?;
        if release.draft || release.published_at.is_none() || release.tag_name != tag {
            return Err(format!("GitHub release {tag} is not published").into());
        }
        Ok(Some(release))
    }

    /// Download one asset and verify the length and any published SHA-256 digest.
    fn save_asset(&self, repository: (&str, &str), asset: &Asset, path: &Path) -> Result<()> {
        let authenticated = self.token.is_some();
        let url = if authenticated {
            self.endpoint(repository, &["releases", "assets", &asset.id.to_string()])?
        } else {
            // Accept public asset links only from the configured browser origin.
            let url = Url::parse(&asset.browser_download_url)?;
            if url.origin() != self.browser.origin()
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err("unexpected public download URL".into());
            }
            url
        };
        let mut response = self.get(&url, "application/octet-stream", authenticated)?;
        let maximum = asset
            .size
            .checked_add(1)
            .ok_or("invalid release asset size")?;
        let mut reader = response.body_mut().as_reader().take(maximum);
        let mut writer = BufWriter::new(File::create_new(path)?);
        let written = io::copy(&mut reader, &mut writer)?;
        writer.flush()?;
        drop(writer);
        if written != asset.size {
            return Err(
                format!("size mismatch: expected {}, received {written}", asset.size).into(),
            );
        }
        if let Some(expected) = asset
            .digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
            && !digest_file(path)?.eq_ignore_ascii_case(expected)
        {
            return Err("SHA-256 mismatch".into());
        }
        Ok(())
    }
}

/// Reject ambiguous repository names before constructing network endpoints.
fn validate_repository(repository: &str) -> Result<(&str, &str)> {
    let (owner, name) = repository
        .split_once('/')
        .ok_or("repository must use OWNER/REPO")?;
    if [owner, name].iter().any(|part| {
        matches!(*part, "" | "." | "..")
            || !part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    }) {
        return Err("repository must use OWNER/REPO".into());
    }
    Ok((owner, name))
}

/// Allow only names that identify one ordinary file on all supported platforms.
fn safe_asset_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|port| {
            matches!(
                port,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !reserved
        && !name.chars().any(|character| {
            character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*'
                )
        })
}

/// Validate that the target can be replaced without overwriting existing files.
fn destination_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && fs::read_dir(path)?.next().is_none() => Ok(true),
        Ok(_) => Err("release download directory must be absent or empty".into()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// Publish all staged files once every asset passes validation.
fn publish(staged: TempDir, destination: &Path) -> Result<()> {
    let existing = destination_exists(destination)?;
    // Windows cannot rename a directory over another directory, even when empty.
    let remove_empty = cfg!(windows) && existing;
    if remove_empty {
        fs::remove_dir(destination)?;
    }
    if let Err(error) = fs::rename(staged.path(), destination) {
        if remove_empty && !destination.try_exists()? {
            fs::create_dir(destination)?;
        }
        return Err(error.into());
    }
    let _ = staged.keep();
    Ok(())
}

/// Fill the staging directory with a bounded set of concurrent transfers.
fn download_assets(
    client: &Client,
    repository: (&str, &str),
    assets: &[Asset],
    staging: &Path,
    progress: &mut Progress,
) -> Result<()> {
    let work = Mutex::new((assets.iter(), progress));
    thread::scope(|scope| {
        // Join every worker before the caller can publish the staging directory.
        let workers: Vec<_> = (0..assets.len().min(MAX_CONCURRENT_TRANSFERS))
            .map(|_| {
                scope.spawn(|| -> std::result::Result<(), String> {
                    loop {
                        // A failed transfer clears pending work for every worker.
                        let asset = {
                            // Release the queue lock during the transfer so workers can fetch in parallel.
                            let (pending, progress) =
                                &mut *work.lock().map_err(|_| "release download worker stopped")?;
                            let Some(asset) = pending.next() else {
                                return Ok(());
                            };
                            progress.set_message(&asset.name);
                            asset
                        };
                        let result =
                            client.save_asset(repository, asset, &staging.join(&asset.name));
                        let (pending, progress) =
                            &mut *work.lock().map_err(|_| "release download worker stopped")?;
                        progress.set_message(&asset.name);
                        if let Err(error) = result {
                            // Stop starting new transfers. Other workers finish what they started.
                            *pending = [].iter();
                            return Err(format!("could not download {}: {error}", asset.name));
                        }
                        progress.advance();
                    }
                })
            })
            .collect();
        let mut failure = None;
        for worker in workers {
            let result = worker
                .join()
                .unwrap_or_else(|_| Err("release download worker stopped".into()));
            if let Err(error) = result {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), |error| Err(error.into()))
    })
}

/// Stage all requested assets with no writes to the destination until validation succeeds.
fn download_with(
    client: &Client,
    repository: &str,
    tag: &str,
    excluding: Option<&str>,
    destination: &Path,
    for_diff: bool,
) -> Result<Option<String>> {
    let repository = validate_repository(repository)?;
    let Some(release) = client.find_release(repository, tag, excluding)? else {
        return Ok(None);
    };
    destination_exists(destination)?;
    let endpoint = client.endpoint(repository, &["releases", &release.id.to_string(), "assets"])?;
    let mut assets: Vec<Asset> = client.pages(&endpoint)?;
    assets.retain(|asset| asset.state == "uploaded");
    if assets.is_empty() {
        return Err(format!("release {} has no uploaded assets", release.tag_name).into());
    }
    if for_diff {
        assets.retain(|asset| {
            REQUIRED_DIFF_ASSETS.contains(&asset.name.as_str())
                || OPTIONAL_DIFF_ASSETS.contains(&asset.name.as_str())
        });
        for required in REQUIRED_DIFF_ASSETS {
            if !assets.iter().any(|asset| asset.name == required) {
                return Err(format!("release {} is missing {required}", release.tag_name).into());
            }
        }
    }
    let mut names = BTreeSet::new();
    for asset in &assets {
        if !safe_asset_name(&asset.name) || !names.insert(&asset.name) {
            return Err(
                format!("invalid or duplicate release asset name: {:?}", asset.name).into(),
            );
        }
    }
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let staged = tempfile::Builder::new()
        .prefix(".release-download-")
        .tempdir_in(parent)?;
    let mut progress = Progress::new("Downloading release assets", assets.len());
    download_assets(client, repository, &assets, staged.path(), &mut progress)?;
    publish(staged, destination)?;
    progress.finish();
    Ok(Some(release.tag_name))
}

/// Download the selected published release into a new or empty local directory.
pub(super) fn download(
    repository: &str,
    tag: &str,
    excluding: Option<&str>,
    destination: &Path,
    for_diff: bool,
) -> Result<Option<String>> {
    let token = ["GH_TOKEN", "GITHUB_TOKEN"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|token| !token.is_empty());
    let client = Client {
        api: Url::parse("https://api.github.com")?,
        browser: Url::parse("https://github.com")?,
        agent: ureq::Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            .redirect_auth_headers(RedirectAuthHeaders::Never)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .user_agent("mtgoxml-export")
            .build()
            .new_agent(),
        token,
    };
    download_with(&client, repository, tag, excluding, destination, for_diff)
}

/// Exercise metadata selection, asset authentication, and failed staging through HTTP.
#[cfg(test)]
mod tests {
    use super::*;
    use mockito::{Matcher, Server};
    use serde_json::{Value, json};
    use std::sync::{Arc, Condvar};

    /// Build the production client shape with two mock origins.
    fn client(api: &Server, browser: &Server, token: Option<&str>) -> Result<Client> {
        Ok(Client {
            api: Url::parse(&api.url())?,
            browser: Url::parse(&browser.url())?,
            agent: ureq::Agent::config_builder()
                .proxy(None)
                .http_status_as_error(false)
                .redirect_auth_headers(RedirectAuthHeaders::Never)
                .build()
                .new_agent(),
            token: token.map(str::to_owned),
        })
    }

    /// One published release record with only the fields the downloader consumes.
    fn release(id: u64, tag: &str, published: &str) -> Value {
        json!({"id": id, "tag_name": tag, "draft": false, "published_at": published})
    }

    /// One uploaded asset with a local mock download URL.
    fn asset(id: u64, name: &str, size: u64, browser: &Server) -> Value {
        json!({
            "id": id,
            "name": name,
            "state": "uploaded",
            "size": size,
            "browser_download_url": format!("{}/download/{name}", browser.url()),
        })
    }

    /// Keep both HTTP response bodies open until the transfers overlap.
    #[test]
    fn downloads_assets_concurrently() -> Result<()> {
        let mut browser = Server::new();
        let client = client(&browser, &browser, None)?;
        let assets: [Asset; 2] = [
            serde_json::from_value(asset(1, "first.txt", 5, &browser))?,
            serde_json::from_value(asset(2, "second.txt", 5, &browser))?,
        ];
        let gate = Arc::new((Mutex::new(0), Condvar::new()));
        let downloads: Vec<_> = assets
            .iter()
            .map(|asset| {
                let gate = Arc::clone(&gate);
                browser
                    .mock("GET", format!("/download/{}", asset.name).as_str())
                    .with_chunked_body(move |body| {
                        let (arrivals, ready) = &*gate;
                        let mut count = arrivals
                            .lock()
                            .map_err(|_| io::Error::other("test transfer lock poisoned"))?;
                        *count += 1;
                        ready.notify_all();
                        let (count, _) = ready
                            .wait_timeout_while(count, Duration::from_secs(10), |count| *count < 2)
                            .map_err(|_| io::Error::other("test transfer lock poisoned"))?;
                        if *count < 2 {
                            return Err(io::Error::new(
                                ErrorKind::TimedOut,
                                "transfers did not overlap",
                            ));
                        }
                        drop(count);
                        body.write_all(b"hello")
                    })
                    .create()
            })
            .collect();
        let temporary = tempfile::tempdir()?;
        let mut progress = Progress::new("Downloading test assets", assets.len());
        download_assets(
            &client,
            ("example", "mtgoxml"),
            &assets,
            temporary.path(),
            &mut progress,
        )?;
        progress.finish();
        for asset in assets {
            assert_eq!(fs::read(temporary.path().join(asset.name))?, b"hello");
        }
        for download in downloads {
            download.assert();
        }
        Ok(())
    }

    /// Choose the newest eligible publication across pages and fetch diff inputs only.
    #[test]
    fn latest_uses_publication_time_and_skips_large_assets_for_diff() -> Result<()> {
        let mut api = Server::new();
        let mut browser = Server::new();
        let client = client(&api, &browser, None)?;
        let first = api
            .mock("GET", "/repos/example/mtgoxml/releases")
            .match_query("per_page=100&page=1")
            .with_header("link", "<https://other.example/untrusted>; rel=\"next\"")
            .with_body(
                json!([
                    release(10, "mtgo-data-old", "2026-01-01T12:00:00Z"),
                    release(12, "mtgo-data-excluded", "2026-03-01T12:00:00Z"),
                    release(40, "0.8.0", "2026-04-01T12:00:00Z"),
                ])
                .to_string(),
            )
            .create();
        let second = api
            .mock("GET", "/repos/example/mtgoxml/releases")
            .match_query("per_page=100&page=2")
            .with_body(
                json!([
                    release(9, "mtgo-data-selected", "2026-02-01T12:00:00Z"),
                    {"id": 41, "tag_name": "mtgo-data-draft", "draft": true, "published_at": null},
                ])
                .to_string(),
            )
            .create();
        let listings = api
            .mock("GET", "/repos/example/mtgoxml/releases/9/assets")
            .match_query("per_page=100&page=1")
            .with_body(
                json!([
                    asset(1, "snapshot.json", 5, &browser),
                    asset(2, "card-data.jsonl.gz", 5, &browser),
                    asset(3, "SHA256SUMS", 5, &browser),
                    asset(4, "animated-avatars.tar.gz", 349_000_000, &browser),
                    asset(5, "release-diff.patch", 5, &browser),
                ])
                .to_string(),
            )
            .create();
        let downloads: Vec<_> = REQUIRED_DIFF_ASSETS
            .iter()
            .map(|name| {
                browser
                    .mock("GET", format!("/download/{name}").as_str())
                    .with_body("asset")
                    .create()
            })
            .collect();
        let temporary = tempfile::tempdir()?;
        let destination = temporary.path().join("baseline");
        assert_eq!(
            download_with(
                &client,
                "example/mtgoxml",
                "latest",
                Some("mtgo-data-excluded"),
                &destination,
                true
            )?
            .as_deref(),
            Some("mtgo-data-selected")
        );
        assert_eq!(
            fs::read_dir(&destination)?.count(),
            REQUIRED_DIFF_ASSETS.len()
        );
        first.assert();
        second.assert();
        listings.assert();
        for download in downloads {
            download.assert();
        }
        Ok(())
    }

    /// Download through the authenticated asset endpoint without forwarding credentials.
    #[test]
    fn authorized_asset_redirect_drops_bearer_token() -> Result<()> {
        let mut api = Server::new();
        let mut cdn = Server::new();
        let client = client(&api, &cdn, Some("test-token"))?;
        let release = api
            .mock(
                "GET",
                "/repos/example/mtgoxml/releases/tags/mtgo-data-exact",
            )
            .match_header("authorization", "Bearer test-token")
            .with_body(release(1, "mtgo-data-exact", "2026-01-01T00:00:00Z").to_string())
            .create();
        let mut asset = asset(2, "large-bundle.tar.gz", 5, &cdn);
        asset["digest"] =
            "sha256:2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824".into();
        let listing = api
            .mock("GET", "/repos/example/mtgoxml/releases/1/assets")
            .match_query("per_page=100&page=1")
            .with_body(json!([asset]).to_string())
            .create();
        let redirect = api
            .mock("GET", "/repos/example/mtgoxml/releases/assets/2")
            .match_header("authorization", "Bearer test-token")
            .match_header("accept", "application/octet-stream")
            .with_status(302)
            .with_header("location", format!("{}/signed", cdn.url()).as_str())
            .create();
        let download = cdn
            .mock("GET", "/signed")
            .match_header("authorization", Matcher::Missing)
            .with_body("hello")
            .create();
        let temporary = tempfile::tempdir()?;
        let destination = temporary.path().join("snapshot");
        fs::create_dir(&destination)?;
        assert_eq!(
            download_with(
                &client,
                "example/mtgoxml",
                "mtgo-data-exact",
                None,
                &destination,
                false
            )?
            .as_deref(),
            Some("mtgo-data-exact")
        );
        assert_eq!(fs::read(destination.join("large-bundle.tar.gz"))?, b"hello");
        release.assert();
        listing.assert();
        redirect.assert();
        download.assert();
        Ok(())
    }

    /// Discard partial results and retain an existing empty destination on mismatch.
    #[test]
    fn invalid_asset_preserves_destination() -> Result<()> {
        let mut api = Server::new();
        let mut browser = Server::new();
        let client = client(&api, &browser, None)?;
        let release = api
            .mock(
                "GET",
                "/repos/example/mtgoxml/releases/tags/mtgo-data-exact",
            )
            .with_body(release(1, "mtgo-data-exact", "2026-01-01T00:00:00Z").to_string())
            .create();
        let listing = api
            .mock("GET", "/repos/example/mtgoxml/releases/1/assets")
            .match_query("per_page=100&page=1")
            .with_body(json!([asset(2, "snapshot.json", 4, &browser)]).to_string())
            .create();
        let download = browser
            .mock("GET", "/download/snapshot.json")
            .with_body("hello")
            .create();
        let temporary = tempfile::tempdir()?;
        let destination = temporary.path().join("snapshot");
        fs::create_dir(&destination)?;
        let error = download_with(
            &client,
            "example/mtgoxml",
            "mtgo-data-exact",
            None,
            &destination,
            false,
        )
        .err()
        .ok_or("bad download succeeded")?;
        assert!(error.to_string().contains("size mismatch"));
        assert!(destination.is_dir());
        assert_eq!(fs::read_dir(&destination)?.count(), 0);
        assert_eq!(fs::read_dir(temporary.path())?.count(), 1);
        for unsafe_name in ["../x", "a\\b", "C:stream", "NUL.txt", "a\nb", "x. "] {
            assert!(!safe_asset_name(unsafe_name));
        }
        release.assert();
        listing.assert();
        download.assert();
        Ok(())
    }
}
