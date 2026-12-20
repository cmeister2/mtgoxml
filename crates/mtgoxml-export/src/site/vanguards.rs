//! Render a browsable gallery from the catalog without downloading artwork.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use mtgoxml::{FriendlyObject, Url, avatar::Avatar};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Result, Snapshot, exact_name, render_template};

/// Only the fields needed to browse an entry without fetching its detail shard.
#[derive(Serialize)]
struct Vanguard<'a> {
    /// Catalog identity, also used to join the optional animation index.
    id: u64,
    /// Exact name for the card browser's fragment link.
    name: &'a str,
    /// Caption without the repeated MTGO avatar prefix.
    title: &'a str,
    /// Source set, including Vanguards published outside VAN.
    set: String,
    /// Artwork attribution when supplied by the catalog.
    artist: Option<String>,
    /// External still image, never a copy in the Pages bundle.
    art_url: Option<String>,
    /// Original MTGO formatting for the browser's rules text renderer.
    rules: Option<String>,
    /// Signed starting hand size adjustment, if present.
    hand: Option<i32>,
    /// Signed starting life total adjustment, if present.
    life: Option<i32>,
    /// An effect can exist even when the preview is unavailable.
    animated: bool,
    /// Existing public WebP path relative to the animated avatar gallery.
    preview: Option<&'a str>,
}

/// Only emit network images. HTTP catalog URLs inherit HTTPS on GitHub Pages
/// and keep working on the local HTTP preview server. Never downgrade HTTPS.
fn image_source(value: &str) -> Option<String> {
    let url = Url::parse(value).ok()?;
    if url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    match url.scheme() {
        "https" => Some(url.into()),
        "http" => url.as_str().strip_prefix("http:").map(str::to_owned),
        _ => None,
    }
}

/// Write the complete, progressively enhanced gallery in catalog ID order.
pub(super) fn build(
    output: &Path,
    snapshot: &Snapshot,
    records: &BTreeMap<u64, Value>,
    previews: &BTreeMap<u64, String>,
) -> Result<()> {
    let mut vanguards = Vec::new();
    for (&id, record) in records {
        // Only deserialize Vanguard records and candidates with a raw MTGO flag.
        let fields = &record["mtgo"];
        let vanguard = record["types"]
            .as_array()
            .is_some_and(|types| types.iter().any(|kind| kind == "Vanguard"));
        if !vanguard && fields.get("IS_VANGUARD").is_none() {
            continue;
        }
        let card = FriendlyObject::deserialize(record)?;
        let Some(avatar) = Avatar::from_friendly(&card)? else {
            continue;
        };
        let name = exact_name(record, id)?;
        let legacy_change = |field: &str| fields[field].as_str()?.trim().parse().ok();
        vanguards.push(Vanguard {
            id,
            name,
            title: name.strip_prefix("Avatar - ").unwrap_or(name),
            set: card.set,
            artist: card.artist,
            art_url: card.art_url.as_deref().and_then(image_source),
            rules: card.rules_text.filter(|text| !text.trim().is_empty()),
            hand: card
                .hand_modifier
                .or_else(|| legacy_change("STARTING_HAND_SIZE_CHANGE")),
            life: card
                .life_modifier
                .or_else(|| legacy_change("STARTING_LIFE_TOTAL_CHANGE")),
            animated: avatar.premium_effect() != 0,
            preview: previews.get(&id).map(String::as_str),
        });
    }
    let directory = output.join("vanguards");
    fs::create_dir(&directory)?;
    let context = minijinja::context! {
        application_version => &snapshot.source.application_version,
        has_avatars => snapshot.animated_avatars.is_some(),
        vanguards => minijinja::value::Serde(&vanguards),
    };
    fs::write(
        directory.join("index.html"),
        render_template("vanguards.html", context)?,
    )?;
    Ok(())
}
