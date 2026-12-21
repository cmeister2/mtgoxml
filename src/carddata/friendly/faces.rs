//! Characteristics scoped to a nested group within a catalog object.

use super::{
    BTreeMap, CardType, Color, FriendlyValue, NameToken, Supertype, integer_flag, parse_colors,
    parse_unsigned, take_parsed, take_text, types,
};

/// Characteristics stored on a card without a separate catalog ID.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FaceAttributes {
    /// The group's own `CARDNAME_STRING`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub name: Option<String>,
    /// The group's own `CARDNAME_TOKEN`, independent of the parent object.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub name_token: Option<NameToken>,
    /// Original `MANA_COST_STRING` with MTGO formatting.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub mana_cost: Option<String>,
    /// Unsigned `CONVERTED_MANA_COST`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub mana_value: Option<u64>,
    /// Colors in WUBRG order. An empty list means explicitly colorless.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub colors: Option<Vec<Color>>,
    /// Supertypes enabled within this group.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub supertypes: Vec<Supertype>,
    /// Magic types enabled within this group.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub types: Vec<CardType>,
    /// Display subtypes in the same order as on a catalog object.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub subtypes: Vec<String>,
    /// Original `REAL_ORACLETEXT_STRING`, including empty text.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub rules_text: Option<String>,
    /// Printed `POWERTOUGHNESS_STRING`, independent of the engine values.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub power_toughness: Option<String>,
    /// Unrecognized values and properties local to this group.
    pub mtgo: BTreeMap<String, FriendlyValue>,
}

impl FaceAttributes {
    /// Promote a prototype only when its group supplies a mana cost.
    pub(super) fn take_prototype(fields: &mut BTreeMap<String, FriendlyValue>) -> Option<Self> {
        Self::take_group(
            fields,
            "PROTOTYPE",
            "PROTOTYPE_ATTRIBUTES_LIST",
            "MANA_COST_STRING",
        )
    }

    /// Promote a flipped face only when its group supplies a name.
    pub(super) fn take_flipped(fields: &mut BTreeMap<String, FriendlyValue>) -> Option<Self> {
        Self::take_group(
            fields,
            "FLIP_CARD",
            "FLIPPED_ATTRIBUTES_LIST",
            "CARDNAME_STRING",
        )
    }

    /// Consume the flag and its group only after both are recognized.
    fn take_group(
        fields: &mut BTreeMap<String, FriendlyValue>,
        flag: &str,
        key: &str,
        required: &str,
    ) -> Option<Self> {
        if !integer_flag(fields.get(flag)?)? {
            return None;
        }
        let face = Self::read(fields, key, required)?;
        fields.remove(flag);
        fields.remove(key);
        Some(face)
    }

    /// Read a group only when its identifying property is text.
    fn read(fields: &BTreeMap<String, FriendlyValue>, key: &str, required: &str) -> Option<Self> {
        let FriendlyValue::Fields(group) = fields.get(key)? else {
            return None;
        };
        if !matches!(group.get(required), Some(FriendlyValue::Text(_))) {
            return None;
        }
        // Leave the source intact until every required group is available.
        let mut mtgo = group.clone();
        let types = types::take_types(&mut mtgo);
        let subtypes = types::take_subtypes(&mut mtgo, &types);
        Some(Self {
            name: take_text(&mut mtgo, "CARDNAME_STRING"),
            name_token: NameToken::take_from(&mut mtgo),
            mana_cost: take_text(&mut mtgo, "MANA_COST_STRING"),
            mana_value: take_parsed(&mut mtgo, "CONVERTED_MANA_COST", parse_unsigned),
            colors: take_parsed(&mut mtgo, "COLOR", parse_colors),
            supertypes: types::take_supertypes(&mut mtgo),
            types,
            subtypes,
            rules_text: take_text(&mut mtgo, "REAL_ORACLETEXT_STRING"),
            power_toughness: take_text(&mut mtgo, "POWERTOUGHNESS_STRING"),
            mtgo,
        })
    }
}

/// The two doors of a Room in printed order.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Room {
    /// The door in `LEFT_HALF_ATTRIBUTES_LIST`.
    pub left: FaceAttributes,
    /// The door in `RIGHT_HALF_ATTRIBUTES_LIST`.
    pub right: FaceAttributes,
}

impl Room {
    /// Move both named doors together so an incomplete Room stays in the source map.
    pub(super) fn take_from(fields: &mut BTreeMap<String, FriendlyValue>) -> Option<Self> {
        if !integer_flag(fields.get("IS_ROOM")?)? {
            return None;
        }
        let left = FaceAttributes::read(fields, "LEFT_HALF_ATTRIBUTES_LIST", "CARDNAME_STRING")?;
        let right = FaceAttributes::read(fields, "RIGHT_HALF_ATTRIBUTES_LIST", "CARDNAME_STRING")?;
        fields.remove("IS_ROOM");
        fields.remove("LEFT_HALF_ATTRIBUTES_LIST");
        fields.remove("RIGHT_HALF_ATTRIBUTES_LIST");
        Some(Self { left, right })
    }
}
