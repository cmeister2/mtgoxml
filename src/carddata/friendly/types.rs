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
