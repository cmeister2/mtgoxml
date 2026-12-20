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

/// Collect enabled card types in display order.
pub(super) fn take_types(fields: &mut BTreeMap<String, FriendlyValue>) -> Vec<CardType> {
    use CardType::*;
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
    ]
    .into_iter()
    .filter_map(|(key, kind)| (take_integer_flag(fields, key) == Some(true)).then_some(kind))
    .collect()
}
