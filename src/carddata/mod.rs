#![doc = include_str!("../../docs/card-data.md")]

mod database;
mod error;
mod friendly;
mod model;
mod parser;
mod relationships;
mod set_metadata;

pub use database::{CardDatabase, CardView, ResolvedObject, ResolvedValue};
pub use error::Error;
pub use friendly::{
    Appearance, BorderColor, CardFace, CardType, Color, Component, FaceAttributes, FormFactor,
    FrameStyle, FriendlyObject, FriendlyValue, Layout, Level, LevelUp, NameToken, PremiumEffect,
    Rarity, Room, SecurityStamp, Supertype, TextPosition, TitleIcon, Watermark,
};
pub use model::{CardDataFile, CardSet, CatalogId, DigitalObject, FieldValue, LookupTable};
pub use relationships::{RelationshipIndex, Relationships};
pub use set_metadata::SetMetadata;

use std::io::Read;

/// Bounds applied while reading and parsing one component document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseOptions {
    /// Maximum encoded input or decoded UTF-8 source size in bytes.
    pub max_input_bytes: usize,
    /// Maximum XML nodes, including text and comments.
    pub max_nodes: u32,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            max_input_bytes: 16 * 1024 * 1024,
            max_nodes: 250_000,
        }
    }
}

impl ParseOptions {
    /// Parse an already decoded component document with these limits.
    ///
    /// # Errors
    /// Returns exceeded limits, XML errors, an unsupported document root, or
    /// invalid or duplicate component metadata. DTD declarations and property
    /// groups nested more than 64 levels deep are rejected.
    pub fn parse(self, xml: &str) -> Result<CardDataFile, Error> {
        self.check_size(xml.len())?;
        parser::parse(xml, self.max_nodes)
    }

    /// Parse UTF-8 component bytes, accepting an optional UTF-8 BOM.
    ///
    /// # Errors
    /// Returns invalid UTF-8, an unsupported encoding declaration, exceeded input
    /// limits, or any error described by [`Self::parse`].
    pub fn from_bytes(self, bytes: &[u8]) -> Result<CardDataFile, Error> {
        self.check_size(bytes.len())?;
        let xml = std::str::from_utf8(bytes)
            .map_err(|error| Error::Encoding(format!("expected UTF-8 input: {error}")))?;
        parser::check_encoding(xml.strip_prefix('\u{feff}').unwrap_or(xml))?;
        self.parse(xml)
    }

    /// Read at most the input limit plus one byte, then parse the component.
    ///
    /// # Errors
    /// Returns read failures or the errors described by [`Self::from_bytes`].
    pub fn from_reader(self, reader: impl Read) -> Result<CardDataFile, Error> {
        let limit = u64::try_from(self.max_input_bytes).unwrap_or(u64::MAX);
        let mut bytes = Vec::new();
        reader
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)?;
        self.from_bytes(&bytes)
    }

    /// Reject an input before constructing its XML tree.
    fn check_size(self, size: usize) -> Result<(), Error> {
        if size > self.max_input_bytes {
            return Err(Error::InputTooLarge {
                limit: self.max_input_bytes,
            });
        }
        Ok(())
    }
}

impl CardDataFile {
    /// Parse an already decoded component using the default limits.
    ///
    /// # Errors
    /// Returns the errors described by [`ParseOptions::parse`].
    pub fn parse(xml: &str) -> Result<Self, Error> {
        ParseOptions::default().parse(xml)
    }

    /// Parse UTF-8 component bytes using the default limits.
    ///
    /// # Errors
    /// Returns the errors described by [`ParseOptions::from_bytes`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        ParseOptions::default().from_bytes(bytes)
    }

    /// Read a bounded UTF-8 component using the default limits.
    ///
    /// # Errors
    /// Returns the errors described by [`ParseOptions::from_reader`].
    pub fn from_reader(reader: impl Read) -> Result<Self, Error> {
        ParseOptions::default().from_reader(reader)
    }

    /// Check that a component's declared set or table matches its resource filename.
    ///
    /// Set fragments must use `client_CODE.xml` or `client_CODE_DO.xml`, while
    /// lookup tables use `NAME.xml`. Matching ignores ASCII case, as the client
    /// does. Resource sizes and digests are not checked by this operation.
    ///
    /// # Errors
    /// Returns [`Error::InvalidData`] if the resource is not a card-data
    /// component or its filename disagrees with the parsed set or table name.
    pub fn validate_resource(&self, resource: &crate::Resource) -> Result<(), Error> {
        if !resource.is_card_data_component() {
            return Err(Error::InvalidData(format!(
                "not a card-data component resource: {}",
                resource.path
            )));
        }
        let filename = resource.path.rsplit('/').next().unwrap_or_default();
        let matches = match self {
            Self::Set(set) => {
                filename.eq_ignore_ascii_case(&format!("client_{}.xml", set.id))
                    || filename.eq_ignore_ascii_case(&format!("client_{}_DO.xml", set.id))
            }
            Self::Lookup(table) => filename.eq_ignore_ascii_case(&format!("{}.xml", table.name)),
        };
        if !matches {
            return Err(Error::InvalidData(format!(
                "component identity does not match {}",
                resource.path
            )));
        }
        Ok(())
    }
}
