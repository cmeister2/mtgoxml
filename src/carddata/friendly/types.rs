//! Magic types from effective properties on a single catalog object.

use super::{BTreeMap, FriendlyValue, take_integer_flag};

/// A Magic card type in catalog display order, independent of the MTGO object code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CardType {
    /// `IS_KINDRED`.
    Kindred,
    /// `IS_ARTIFACT`.
    Artifact,
    /// `IS_ENCHANTMENT`.
    Enchantment,
    /// `IS_LAND`.
    Land,
    /// `IS_CREATURE`.
    Creature,
    /// `IS_PLANESWALKER`.
    Planeswalker,
    /// `IS_BATTLE`.
    Battle,
    /// `INSTANT`.
    Instant,
    /// `SORCERY`.
    Sorcery,
    /// `IS_CONSPIRACY`.
    Conspiracy,
    /// `IS_DUNGEON`.
    Dungeon,
    /// `IS_PLANE`.
    Plane,
    /// `IS_PHENOMENON`.
    Phenomenon,
    /// `IS_VANGUARD`, including cosmetic avatars.
    Vanguard,
}

/// A supertype independent of the object's Magic card types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Supertype {
    /// `IS_BASICLAND`.
    Basic,
    /// `IS_LEGENDARY`.
    Legendary,
    /// `HAS_SNOW_TYPE`.
    Snow,
    /// `IS_ENCHANT_WORLD`.
    World,
}

/// Consume known flags, preserving the order of the supplied mapping.
fn enabled<T>(
    fields: &mut BTreeMap<String, FriendlyValue>,
    mapping: impl IntoIterator<Item = (&'static str, T)>,
) -> impl Iterator<Item = T> {
    mapping
        .into_iter()
        .filter_map(|(key, kind)| (take_integer_flag(fields, key) == Some(true)).then_some(kind))
}

/// Collect enabled supertypes without inferring a type such as Land.
pub(super) fn take_supertypes(fields: &mut BTreeMap<String, FriendlyValue>) -> Vec<Supertype> {
    enabled(
        fields,
        [
            ("IS_BASICLAND", Supertype::Basic),
            ("IS_LEGENDARY", Supertype::Legendary),
            ("HAS_SNOW_TYPE", Supertype::Snow),
            ("IS_ENCHANT_WORLD", Supertype::World),
        ],
    )
    .collect()
}

/// Collect enabled card types in display order.
pub(super) fn take_types(fields: &mut BTreeMap<String, FriendlyValue>) -> Vec<CardType> {
    use CardType::*;
    enabled(
        fields,
        [
            ("IS_KINDRED", Kindred),
            ("IS_ARTIFACT", Artifact),
            ("IS_ENCHANTMENT", Enchantment),
            ("IS_LAND", Land),
            ("IS_CREATURE", Creature),
            ("IS_PLANESWALKER", Planeswalker),
            ("IS_BATTLE", Battle),
            ("INSTANT", Instant),
            ("SORCERY", Sorcery),
            ("IS_CONSPIRACY", Conspiracy),
            ("IS_DUNGEON", Dungeon),
            ("IS_PLANE", Plane),
            ("IS_PHENOMENON", Phenomenon),
            ("IS_VANGUARD", Vanguard),
        ],
    )
    .collect()
}

/// Recognize only the first display slot and its numbered continuations.
fn subtype_slot(name: &str, kindred: bool) -> Option<(u8, u64)> {
    let (family, slot) = match name.rsplit_once('_') {
        Some((family, suffix)) if family.ends_with("TYPE_STRING0") => {
            if suffix.starts_with('0') {
                return None;
            }
            (family, super::parse_unsigned(suffix)?)
        }
        _ => (name, 0),
    };
    let order = match family {
        "CREATURE_TYPE_STRING0" if kindred => 0,
        "ARTIFACT_TYPE_STRING0" => 1,
        "LAND_TYPE_STRING0" => 2,
        "CREATURE_TYPE_STRING0" => 3,
        "PLANESWALKER_TYPE_STRING0" => 4,
        "SPELL_TYPE_STRING0" => 5,
        "BATTLE_TYPE_STRING0" => 6,
        "SUBTYPE_STRING0" => 7,
        _ => return None,
    };
    Some((order, slot))
}

/// Move display strings in numeric order without filling gaps from engine IDs.
pub(super) fn take_subtypes(
    fields: &mut BTreeMap<String, FriendlyValue>,
    types: &[CardType],
) -> Vec<String> {
    let kindred = types.contains(&CardType::Kindred);
    let mut slots: Vec<_> = fields
        .iter()
        .filter(|(_, value)| matches!(value, FriendlyValue::Text(text) if !text.trim().is_empty()))
        .filter_map(|(key, _)| Some((subtype_slot(key, kindred)?, key.clone())))
        .collect();
    slots.sort_unstable_by_key(|(slot, _)| *slot);
    slots
        .into_iter()
        .filter_map(|(_, name)| super::take_text(fields, &name))
        .collect()
}
