//! Owned, readable projections of resolved MTGO objects without losing other fields.

mod faces;
mod levels;
mod types;

pub use faces::{FaceAttributes, Room};
pub use levels::{Level, LevelUp};
pub use types::{CardType, Supertype};

use std::collections::{BTreeMap, BTreeSet};

use super::{CatalogId, Error, Relationships, ResolvedObject, ResolvedValue};

/// One of Magic's five colors, ordered white, blue, black, red, then green.
///
/// With the `serde` feature, colors serialize as `W`, `U`, `B`, `R`, and `G`.
/// Colorless objects use an empty color list rather than an additional color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Color {
    /// White, represented by `W`.
    #[cfg_attr(feature = "serde", serde(rename = "W"))]
    White,
    /// Blue, represented by `U`.
    #[cfg_attr(feature = "serde", serde(rename = "U"))]
    Blue,
    /// Black, represented by `B`.
    #[cfg_attr(feature = "serde", serde(rename = "B"))]
    Black,
    /// Red, represented by `R`.
    #[cfg_attr(feature = "serde", serde(rename = "R"))]
    Red,
    /// Green, represented by `G`.
    #[cfg_attr(feature = "serde", serde(rename = "G"))]
    Green,
}

impl Color {
    /// Recognize one exact MTGO color token without discarding unfamiliar values.
    fn from_source(value: &str) -> Option<Self> {
        match value {
            "COLOR_WHITE" => Some(Self::White),
            "COLOR_BLUE" => Some(Self::Blue),
            "COLOR_BLACK" => Some(Self::Black),
            "COLOR_RED" => Some(Self::Red),
            "COLOR_GREEN" => Some(Self::Green),
            _ => None,
        }
    }
}

/// A recognized MTGO rarity, including noncard and promotional categories.
///
/// With the `serde` feature, variants serialize as snake_case strings, such as
/// `basic_land` and `play_aid`. Unfamiliar source rarities remain in
/// [`FriendlyObject::mtgo`] rather than being assigned a known rarity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Rarity {
    /// A basic land.
    BasicLand,
    /// A common object.
    Common,
    /// An uncommon object.
    Uncommon,
    /// A rare object.
    Rare,
    /// A mythic rare object.
    Mythic,
    /// A token object.
    Token,
    /// An object in a bonus rarity category.
    Bonus,
    /// An object in a promotional rarity category.
    Promo,
    /// A play aid.
    PlayAid,
}

impl Rarity {
    /// Recognize a complete source rarity token using an explicit mapping.
    fn from_source(value: &str) -> Option<Self> {
        match value {
            "MA_RARITY_BASIC_LAND" => Some(Self::BasicLand),
            "MA_RARITY_COMMON" => Some(Self::Common),
            "MA_RARITY_UNCOMMON" => Some(Self::Uncommon),
            "MA_RARITY_RARE" => Some(Self::Rare),
            "MA_RARITY_MYTHIC" => Some(Self::Mythic),
            "MA_RARITY_TOKEN" => Some(Self::Token),
            "MA_RARITY_BONUS" => Some(Self::Bonus),
            "MA_RARITY_PROMO" => Some(Self::Promo),
            "MA_RARITY_PLAY_AID" => Some(Self::PlayAid),
            _ => None,
        }
    }
}

/// An owned MTGO field that has not been consumed by a recognized friendly alias.
///
/// Strings, including empty strings and numeric-looking identifiers, stay
/// strings. With the `serde` feature, values serialize directly as a JSON
/// string, `true` for a presence flag, or an object for a nested group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FriendlyValue {
    /// Literal or resolved lookup text with MTGO formatting retained.
    Text(String),
    /// A presence-only field, serialized as `true`.
    Flag,
    /// A nested group whose source property names and value forms are preserved.
    Fields(BTreeMap<String, FriendlyValue>),
}

impl FriendlyValue {
    /// Own a resolved value while preserving its representation recursively.
    fn from_resolved(value: &ResolvedValue<'_>) -> Self {
        match value {
            ResolvedValue::Text(value) => Self::Text((*value).to_owned()),
            ResolvedValue::Flag => Self::Flag,
            ResolvedValue::Fields(fields) => Self::Fields(
                fields
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), Self::from_resolved(value)))
                    .collect(),
            ),
        }
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for FriendlyValue {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Self::Text(value) => serde::Serialize::serialize(value, serializer),
            Self::Flag => serializer.serialize_bool(true),
            Self::Fields(fields) => serde::Serialize::serialize(fields, serializer),
        }
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for FriendlyValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        /// Wire values supported by the friendly dataset format.
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Input {
            /// Original text remains text.
            Text(String),
            /// Only true represents a presence flag.
            Flag(bool),
            /// Nested groups retain their source field names.
            Fields(BTreeMap<String, FriendlyValue>),
        }
        match Input::deserialize(deserializer)? {
            Input::Text(value) => Ok(Self::Text(value)),
            Input::Flag(true) => Ok(Self::Flag),
            Input::Flag(false) => Err(serde::de::Error::custom("a presence flag must be true")),
            Input::Fields(value) => Ok(Self::Fields(value)),
        }
    }
}

/// A named component of the MTGO catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Component {
    /// The original `COMPONENT_NAME_STRING`.
    pub name: String,
    /// `COMPONENT_VERSION_STRING` as text, including leading zeros.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub version: Option<String>,
}

/// A card name in MTGO's `MagicCardNameToken` enum, shared across printings.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct NameToken {
    /// The unsigned ID from the matching client version, when available.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub id: Option<u32>,
    /// The original `MA_CTOKEN_*` symbol from `CARDNAME_TOKEN`.
    pub name: String,
}

impl NameToken {
    /// Keep unfamiliar codes and malformed symbols in the source map.
    fn take_from(fields: &mut BTreeMap<String, FriendlyValue>) -> Option<Self> {
        let FriendlyValue::Text(name) = fields.get("CARDNAME_TOKEN")? else {
            return None;
        };
        let suffix = name.strip_prefix("MA_CTOKEN_")?;
        if suffix.is_empty()
            || !suffix
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        {
            return None;
        }
        Some(Self {
            id: None,
            name: take_text(fields, "CARDNAME_TOKEN")?,
        })
    }
}

/// Define distinct Rust types for IDs that belong to different client enums.
macro_rules! client_enum {
    ($(#[$doc:meta])* $name:ident: $id:ty) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
        pub struct $name {
            /// Original enum ID, even when the client has no name for it.
            pub id: $id,
            /// The enum name from the matching client version, when available.
            #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
            pub name: Option<String>,
        }
    };
}

client_enum! {
    /// The catalog's frame style before the client applies rendering overrides.
    FrameStyle: i32
}
client_enum! {
    /// The watermark on a printing, including an explicit ID of zero for no watermark.
    Watermark: i32
}
client_enum! {
    /// The security stamp on a printing (`CardSecurityStamp`).
    SecurityStamp: i32
}
client_enum! {
    /// The border color on a printing (`CardBorderColor`).
    BorderColor: i32
}
client_enum! {
    /// The form factor on a printing (`FormFactor`).
    FormFactor: i32
}
client_enum! {
    /// The title icon on a printing (`TitleIcon`).
    TitleIcon: i32
}
client_enum! {
    /// The text position on a printing (`CardTextPosition`).
    TextPosition: i32
}
client_enum! {
    /// The visual effect assigned to a card or avatar, independent of foil status.
    PremiumEffect: u32
}

/// Visual treatments for a card or avatar, independent of [`FriendlyObject::foil`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Appearance {
    /// `FRAMESTYLE`, with a name only when a caller supplies it.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub frame_style: Option<FrameStyle>,
    /// `WATERMARK`, with a name only when a caller supplies it.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub watermark: Option<Watermark>,
    /// The catalog's `SECURITY_STAMP` ID and optional name.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub security_stamp: Option<SecurityStamp>,
    /// The catalog's `BORDER_COLOR` ID and optional name.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub border_color: Option<BorderColor>,
    /// The `PREMIUM_EFFECT` ID and optional name.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub premium_effect: Option<PremiumEffect>,
}

impl Appearance {
    /// Whether the catalog supplied no recognized visual treatments.
    pub fn is_empty(&self) -> bool {
        self.frame_style.is_none()
            && self.watermark.is_none()
            && self.security_stamp.is_none()
            && self.border_color.is_none()
            && self.premium_effect.is_none()
    }

    /// Preserve unrecognized values in the source map.
    fn take_from(fields: &mut BTreeMap<String, FriendlyValue>) -> Self {
        Self {
            frame_style: take_parsed(fields, "FRAMESTYLE", parse_signed)
                .map(|id| FrameStyle { id, name: None }),
            watermark: take_parsed(fields, "WATERMARK", parse_signed)
                .map(|id| Watermark { id, name: None }),
            security_stamp: take_parsed(fields, "SECURITY_STAMP", parse_signed)
                .map(|id| SecurityStamp { id, name: None }),
            border_color: take_parsed(fields, "BORDER_COLOR", parse_signed)
                .map(|id| BorderColor { id, name: None }),
            // Match the avatar reader's unsigned ID range and accepted text syntax.
            premium_effect: take_parsed(fields, "PREMIUM_EFFECT", |value| {
                value.parse::<u32>().ok()
            })
            .map(|id| PremiumEffect { id, name: None }),
        }
    }
}

/// The side of an object identified by MTGO's explicit face flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum CardFace {
    /// The front face (`IS_FRONT_FACE`).
    Front,
    /// The back face (`IS_BACK_FACE`).
    Back,
}

impl CardFace {
    /// Consume both flags together only when they identify a single face.
    fn take_from(fields: &mut BTreeMap<String, FriendlyValue>) -> Option<Self> {
        let enabled = |name: &str| fields.get(name).map_or(Some(false), integer_flag);
        let face = match (enabled("IS_FRONT_FACE")?, enabled("IS_BACK_FACE")?) {
            (true, false) => Self::Front,
            (false, true) => Self::Back,
            _ => return None,
        };
        fields.remove("IS_FRONT_FACE");
        fields.remove("IS_BACK_FACE");
        Some(face)
    }
}

/// Display settings supplied independently for a single catalog object.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Layout {
    /// The catalog's `FORM_FACTOR` ID and optional name.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub form_factor: Option<FormFactor>,
    /// The catalog's `TITLE_ICON` ID and optional name.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub title_icon: Option<TitleIcon>,
    /// The catalog's `TEXT_POSITION` ID and optional name.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub text_position: Option<TextPosition>,
    /// The side declared by the face flags, independent of links to other objects.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub face: Option<CardFace>,
    /// The hint about the other modal face, with MTGO formatting preserved.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub modal_hint: Option<String>,
}

impl Layout {
    /// Whether all layout properties are absent.
    pub fn is_empty(&self) -> bool {
        self.form_factor.is_none()
            && self.title_icon.is_none()
            && self.text_position.is_none()
            && self.face.is_none()
            && self.modal_hint.is_none()
    }

    /// Move recognized layout fields out of the source map, leaving unfamiliar values intact.
    fn take_from(fields: &mut BTreeMap<String, FriendlyValue>) -> Self {
        Self {
            form_factor: take_parsed(fields, "FORM_FACTOR", parse_signed)
                .map(|id| FormFactor { id, name: None }),
            title_icon: take_parsed(fields, "TITLE_ICON", parse_signed)
                .map(|id| TitleIcon { id, name: None }),
            text_position: take_parsed(fields, "TEXT_POSITION", parse_signed)
                .map(|id| TextPosition { id, name: None }),
            face: CardFace::take_from(fields),
            modal_hint: take_text(fields, "MODAL_FACE_HINTTEXT_STRING"),
        }
    }
}

/// A readable, owned view of a resolved card, token, product, or other object.
///
/// Only explicitly recognized fields are promoted to friendly names. A field
/// with an unfamiliar representation or value stays in [`Self::mtgo`], while
/// its optional friendly field is `None`. Missing text and explicit empty text
/// remain distinct. `serde` serialization omits optional fields that are `None`.
///
/// Printed statistics retain their source text. Separate engine values such as
/// `POWER` and `TOUGHNESS` and unrecognized nested groups stay in `mtgo`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FriendlyObject {
    /// The digital-object catalog ID, including distinct foil and nonfoil objects.
    pub id: CatalogId,
    /// `CARDNAME_STRING`, retaining an explicitly empty display name.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub name: Option<String>,
    /// The internal name shared across printings, independent of the display name.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub name_token: Option<NameToken>,
    /// `ARTIST_NAME_STRING`, retaining the source's spelling and punctuation.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub artist: Option<String>,
    /// `REAL_ORACLETEXT_STRING` with MTGO formatting retained.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub rules_text: Option<String>,
    /// `FLAVORTEXT_STRING` with MTGO formatting retained.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub flavor_text: Option<String>,
    /// `MANA_COST_STRING` in MTGO's original mana notation.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub mana_cost: Option<String>,
    /// An unsigned decimal `ARTID`, independent of catalog and texture IDs.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub art_id: Option<u64>,
    /// The object's `CARDTEXTURE_NUMBER`, used by face and meld references.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub texture_id: Option<u64>,
    /// An optional artwork URL, initially absent until a caller resolves it.
    ///
    /// [`ResolvedObject::friendly`] performs no network requests or artwork discovery.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub art_url: Option<String>,
    /// The resolved set code, falling back to the declaring fragment's ID.
    pub set: String,
    /// The declaring fragment's ID when it differs from the resolved set code.
    ///
    /// Shared metadata from [`crate::CardDatabase::set_metadata`] uses this ID
    /// when present, or [`Self::set`] otherwise. Ordinary matching set codes
    /// leave this absent.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub source_set: Option<String>,
    /// `COLLECTOR_INFO_STRING`, including letters, separators, and empty text.
    ///
    /// This is preserved as text; values such as `8/15` are not reduced to a number.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub collector_number: Option<String>,
    /// An unsigned decimal `CONVERTED_MANA_COST`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub mana_value: Option<u64>,
    /// Recognized `COLOR` tokens in WUBRG order, or an empty list for colorless.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub colors: Option<Vec<Color>>,
    /// Recognized `COLOR_IDENTITY` tokens in WUBRG order.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub color_identity: Option<Vec<Color>>,
    /// Printed `COLOR_INDICATOR` in WUBRG order. Only explicit colorless gives an empty list.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub color_indicator: Option<Vec<Color>>,
    /// The recognized `RARITY_STATUS`, including token and product categories.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub rarity: Option<Rarity>,
    /// The effective foil property, using [`ResolvedObject::is_foil`] semantics.
    pub foil: bool,
    /// `DIGITAL_OBJECT_TYPE_CODE_STRING`, such as `CARD`, `SUBC`, or `TCKT`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub object_type: Option<String>,
    /// Enabled supertypes in display order. Empty lists are omitted from JSON.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub supertypes: Vec<Supertype>,
    /// Enabled Magic types in display order. Empty lists are omitted from JSON.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub types: Vec<CardType>,
    /// Ordered display subtypes, excluding engine identifiers and empty slots.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub subtypes: Vec<String>,
    /// `POWERTOUGHNESS_STRING`, including expressions such as `*/1+*`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub power_toughness: Option<String>,
    /// `LOYALTY_STRING`, including `X` and explicit empty text.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub loyalty: Option<String>,
    /// `DEFENSE_STRING`, preserved as printed text.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub defense: Option<String>,
    /// Cost and stages of a complete level up ability.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub level_up: Option<Box<LevelUp>>,
    /// Both named doors of a Room, with independent characteristics.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub room: Option<Box<Room>>,
    /// Alternate cost and characteristics for the prototype ability.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub prototype: Option<Box<FaceAttributes>>,
    /// Characteristics of the named face on a flipped card.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub flipped: Option<Box<FaceAttributes>>,
    /// `IS_PROMO`, true for a presence flag or a positive integer.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub promo: Option<bool>,
    /// `PROMO_LABEL_STRING` as supplied by the client, independent of `IS_PROMO`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub promo_label: Option<String>,
    /// `PRINTEDCARDSET_STRING`, the set code printed on the card.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub printed_set: Option<String>,
    /// The named catalog component for this printing, when available.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub component: Option<Component>,
    /// `ALT_NAME_STRING`, the alternate display name.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub alternate_name: Option<String>,
    /// `INTERCHANGEABLE_NAME_STRING`, the name of an interchangeable card.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub interchangeable_name: Option<String>,
    /// `UNTRADABLE`, true for a presence flag or a positive integer.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub untradable: Option<bool>,
    /// MTGO's `SHOULDWORK` flag, true for a presence flag or a positive integer.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub should_work: Option<bool>,
    /// `STARTING_HAND_SIZE_CHANGE`, including a change of zero.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub hand_modifier: Option<i32>,
    /// `STARTING_LIFE_TOTAL_CHANGE`, including a change of zero.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub life_modifier: Option<i32>,
    /// Visual treatments. The `foil` field records foil status separately.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Appearance::is_empty")
    )]
    pub appearance: Appearance,
    /// The object's layout settings. An empty layout is omitted from JSON.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Layout::is_empty")
    )]
    pub layout: Layout,
    /// Links added by [`ResolvedObject::friendly_with_relationships`].
    /// A resolved `clone_of` replaces `CLONE_ID`. Other references stay in [`Self::mtgo`].
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Relationships::is_empty")
    )]
    pub relationships: Relationships,
    /// Every effective field not consumed by a recognized friendly alias.
    ///
    /// Source names, numeric-looking strings, empty text, flags, and nested
    /// namespaces are retained. Successfully promoted fields are not duplicated.
    pub mtgo: BTreeMap<String, FriendlyValue>,
}

impl ResolvedObject<'_> {
    /// Build an owned friendly view while retaining all unmapped effective fields.
    ///
    /// See [`FriendlyObject`] for the complete property mapping. A text
    /// `CARDSETNAME_STRING` supplies the set code. If it is absent or has another
    /// representation, the source fragment supplies the set code.
    /// The catalog supplies a symbol for `name_token` and IDs for appearance
    /// and layout enums. The matching client supplies the other half of each pair.
    ///
    /// Successfully promoted fields, including `IS_FOIL`, are removed from the
    /// retained MTGO map. Unfamiliar optional values stay there unchanged.
    /// Color lists are deduplicated into WUBRG order. Artwork URLs remain absent
    /// until resolved separately. For catalog links, use
    /// [`Self::friendly_with_relationships`]. This method performs no network requests.
    ///
    /// # Errors
    /// Returns the invalid-foil errors described by [`Self::is_foil`].
    pub fn friendly(&self) -> Result<FriendlyObject, Error> {
        let foil = self.is_foil()?;
        let mut mtgo: BTreeMap<_, _> = self
            .fields()
            .iter()
            .map(|(name, value)| ((*name).to_owned(), FriendlyValue::from_resolved(value)))
            .collect();

        // Promote only complete, recognized values; every other source field remains owned.
        let name = take_text(&mut mtgo, "CARDNAME_STRING");
        let artist = take_text(&mut mtgo, "ARTIST_NAME_STRING");
        let rules_text = take_text(&mut mtgo, "REAL_ORACLETEXT_STRING");
        let flavor_text = take_text(&mut mtgo, "FLAVORTEXT_STRING");
        let mana_cost = take_text(&mut mtgo, "MANA_COST_STRING");
        let art_id = take_parsed(&mut mtgo, "ARTID", parse_unsigned);
        let texture_id = take_parsed(&mut mtgo, "CARDTEXTURE_NUMBER", parse_unsigned);
        let collector_number = take_text(&mut mtgo, "COLLECTOR_INFO_STRING");
        let mana_value = take_parsed(&mut mtgo, "CONVERTED_MANA_COST", parse_unsigned);
        let colors = take_parsed(&mut mtgo, "COLOR", parse_colors);
        let color_identity = take_parsed(&mut mtgo, "COLOR_IDENTITY", parse_colors);
        let color_indicator = take_parsed(&mut mtgo, "COLOR_INDICATOR", parse_colors);
        let rarity = take_parsed(&mut mtgo, "RARITY_STATUS", Rarity::from_source);
        let object_type = take_text(&mut mtgo, "DIGITAL_OBJECT_TYPE_CODE_STRING");
        let power_toughness = take_text(&mut mtgo, "POWERTOUGHNESS_STRING");
        let loyalty = take_text(&mut mtgo, "LOYALTY_STRING");
        let defense = take_text(&mut mtgo, "DEFENSE_STRING");
        let promo = take_integer_flag(&mut mtgo, "IS_PROMO");
        let promo_label = take_text(&mut mtgo, "PROMO_LABEL_STRING");
        let printed_set = take_text(&mut mtgo, "PRINTEDCARDSET_STRING");
        let component = take_text(&mut mtgo, "COMPONENT_NAME_STRING").map(|name| Component {
            name,
            version: take_text(&mut mtgo, "COMPONENT_VERSION_STRING"),
        });
        let alternate_name = take_text(&mut mtgo, "ALT_NAME_STRING");
        let interchangeable_name = take_text(&mut mtgo, "INTERCHANGEABLE_NAME_STRING");
        let untradable = take_integer_flag(&mut mtgo, "UNTRADABLE");
        let should_work = take_integer_flag(&mut mtgo, "SHOULDWORK");
        let supertypes = types::take_supertypes(&mut mtgo);
        let types = types::take_types(&mut mtgo);
        let subtypes = types::take_subtypes(&mut mtgo, &types);
        let hand_modifier = take_parsed(&mut mtgo, "STARTING_HAND_SIZE_CHANGE", parse_signed);
        let life_modifier = take_parsed(&mut mtgo, "STARTING_LIFE_TOTAL_CHANGE", parse_signed);
        let set = self.set_code().to_owned();
        let source_set = (self.set().id != set).then(|| self.set().id.clone());
        take_text(&mut mtgo, "CARDSETNAME_STRING");
        mtgo.remove("IS_FOIL");

        Ok(FriendlyObject {
            id: self.id(),
            name,
            name_token: NameToken::take_from(&mut mtgo),
            artist,
            rules_text,
            flavor_text,
            mana_cost,
            art_id,
            texture_id,
            art_url: None,
            set,
            source_set,
            collector_number,
            mana_value,
            colors,
            color_identity,
            color_indicator,
            rarity,
            foil,
            object_type,
            supertypes,
            types,
            subtypes,
            power_toughness,
            loyalty,
            defense,
            level_up: LevelUp::take_from(&mut mtgo).map(Box::new),
            room: Room::take_from(&mut mtgo).map(Box::new),
            prototype: FaceAttributes::take_prototype(&mut mtgo).map(Box::new),
            flipped: FaceAttributes::take_flipped(&mut mtgo).map(Box::new),
            promo,
            promo_label,
            printed_set,
            component,
            alternate_name,
            interchangeable_name,
            untradable,
            should_work,
            hand_modifier,
            life_modifier,
            appearance: Appearance::take_from(&mut mtgo),
            layout: Layout::take_from(&mut mtgo),
            relationships: Relationships::default(),
            mtgo,
        })
    }
}

/// Move a text alias out of the map, leaving other representations unchanged.
fn take_text(fields: &mut BTreeMap<String, FriendlyValue>, name: &str) -> Option<String> {
    match fields.remove(name) {
        Some(FriendlyValue::Text(value)) => Some(value),
        Some(value) => {
            fields.insert(name.to_owned(), value);
            None
        }
        None => None,
    }
}

/// Remove a text field only after the complete value has been recognized.
fn take_parsed<T>(
    fields: &mut BTreeMap<String, FriendlyValue>,
    name: &str,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Option<T> {
    let parsed = match fields.get(name) {
        Some(FriendlyValue::Text(value)) => parse(value),
        Some(FriendlyValue::Flag | FriendlyValue::Fields(_)) | None => None,
    };
    if parsed.is_some() {
        fields.remove(name);
    }
    parsed
}

/// Interpret presence-only fields and the client's signed integer flags.
fn integer_flag(value: &FriendlyValue) -> Option<bool> {
    match value {
        FriendlyValue::Flag => Some(true),
        FriendlyValue::Text(value) => Some(parse_signed(value)? >= 1),
        FriendlyValue::Fields(_) => None,
    }
}

/// Remove a flag only after recognizing its value.
fn take_integer_flag(fields: &mut BTreeMap<String, FriendlyValue>, name: &str) -> Option<bool> {
    let enabled = integer_flag(fields.get(name)?)?;
    fields.remove(name);
    Some(enabled)
}

/// Read a signed client integer without substituting a default for invalid text.
fn parse_signed(value: &str) -> Option<i32> {
    value.trim().parse().ok()
}

/// Recognize unsigned ASCII decimal text without trimming or accepting other syntax.
pub(super) fn parse_unsigned(value: &str) -> Option<u64> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

/// Recognize a complete color token list, rejecting mixed colorless or unknown tokens.
fn parse_colors(value: &str) -> Option<Vec<Color>> {
    if value == "COLOR_COLORLESS" {
        return Some(Vec::new());
    }
    let colors: Option<BTreeSet<_>> = value.split('|').map(Color::from_source).collect();
    Some(colors?.into_iter().collect())
}
