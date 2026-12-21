//! Level up costs and the three printed stages of a creature.

use super::{BTreeMap, FriendlyValue, integer_flag, parse_signed, parse_unsigned, take_text};

/// The level up ability and its three stages, in catalog order.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LevelUp {
    /// `LEVEL_UP_COST_STRING` in the client's original mana notation.
    pub cost: String,
    /// The base stage followed by `LEVEL2` and `LEVEL3`.
    pub levels: [Level; 3],
}

/// One set of characteristics on a creature with level up.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Level {
    /// Minimum number of level counters, absent for the base stage.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub counters_needed: Option<u64>,
    /// Printed range such as `2-3` or `4+`, absent for the base stage.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub range: Option<String>,
    /// Power at this stage.
    pub power: i32,
    /// Toughness at this stage.
    pub toughness: i32,
    /// The stage's original text, including an explicit empty string.
    pub rules_text: String,
}

impl LevelUp {
    /// Read all three stages before removing any fields from the source map.
    pub(super) fn take_from(fields: &mut BTreeMap<String, FriendlyValue>) -> Option<Self> {
        if !integer_flag(fields.get("LEVEL_UP")?)? {
            return None;
        }
        let mut consumed = Vec::new();
        let mut stage = |number: u8| {
            // The base stage lacks the threshold and range on later stages.
            let mut text = |suffix: &str| {
                // Remember each key but leave it in the map until all stages parse.
                let key = format!("LEVEL{number}_{suffix}");
                let FriendlyValue::Text(value) = fields.get(&key)? else {
                    return None;
                };
                consumed.push(key);
                Some(value.as_str())
            };
            let (counters_needed, range) = if number == 1 {
                (None, None)
            } else {
                (
                    Some(parse_unsigned(text("COUNTERS_NEEDED")?)?),
                    Some(text("RANGE_STRING")?.to_owned()),
                )
            };
            Some(Level {
                counters_needed,
                range,
                power: parse_signed(text("POWER")?)?,
                toughness: parse_signed(text("TOUGHNESS")?)?,
                rules_text: text("TEXT_STRING")?.to_owned(),
            })
        };
        let levels = [stage(1)?, stage(2)?, stage(3)?];
        let cost = take_text(fields, "LEVEL_UP_COST_STRING")?;
        fields.remove("LEVEL_UP");
        for key in consumed {
            // Keep unknown properties, even when they share the LEVEL prefix.
            fields.remove(&key);
        }
        Some(Self { cost, levels })
    }
}
