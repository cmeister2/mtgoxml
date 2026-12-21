//! Friendly projection contracts using small, controlled component documents.

use std::collections::BTreeMap;

use mtgoxml::Deployment;
use mtgoxml::carddata::{
    CardDataFile, CardDatabase, CardFace, CardType, Color, Error, FrameStyle, FriendlyObject,
    FriendlyValue, NameToken, PremiumEffect, Rarity, Supertype, Watermark,
};

/// Build a database bound to a synthetic application without fetching any resources.
fn database(objects: &str) -> CardDatabase {
    let application = Deployment::from_bytes(
        "https://patch.example.test/MTGO.application",
        include_bytes!("../fixtures/synthetic/mapped.application"),
    )
    .unwrap()
    .with_application_bytes(include_bytes!(
        "../fixtures/synthetic/resources.exe.manifest"
    ))
    .unwrap();
    let mut database = application.card_database();
    let set = CardDataFile::parse(&format!(
        r#"<CardSet id="SOURCE" age="7" cardsetType="PAPER">{objects}</CardSet>"#
    ))
    .unwrap();
    database.insert(&application, set).unwrap();
    database
}

/// Project one object and return its owned representation after the database is dropped.
fn project(fields: &str) -> Result<FriendlyObject, Error> {
    let database = database(&format!(
        r#"<DigitalObject DigitalObjectCatalogID="DOC_1">{fields}</DigitalObject>"#
    ));
    database.object(1)?.friendly()
}

/// The explicit aliases normalize known values and preserve empty text and MTGO notation.
#[test]
fn promotes_recognized_fields_without_duplicate_source_keys() {
    let object = project(
        r##"<CARDNAME_STRING value="Mystical Tutor"/>
        <ARTIST_NAME_STRING value="David O’Connor"/>
        <REAL_ORACLETEXT_STRING value="rules&#10;text"/>
        <FLAVORTEXT_STRING value=""/><MANA_COST_STRING value="#2b-"/>
        <ARTID value="1982"/><CARDSETNAME_STRING value="V09"/>
        <COLLECTOR_INFO_STRING value="8/15"/><CONVERTED_MANA_COST value="1"/>
        <COLOR value="COLOR_BLUE"/><COLOR_IDENTITY value="COLOR_BLUE"/>
        <RARITY_STATUS value="MA_RARITY_MYTHIC"/><IS_FOIL/>
        <CARDNAME_TOKEN value="MA_CTOKEN_MYSTICAL_TUTOR"/>"##,
    )
    .unwrap();
    assert_eq!(object.id, 1);
    assert_eq!(object.name.as_deref(), Some("Mystical Tutor"));
    assert_eq!(object.artist.as_deref(), Some("David O’Connor"));
    assert_eq!(object.rules_text.as_deref(), Some("rules\ntext"));
    assert_eq!(object.flavor_text.as_deref(), Some(""));
    assert_eq!(object.mana_cost.as_deref(), Some("#2b-"));
    assert_eq!(object.art_id, Some(1982));
    assert!(object.art_url.is_none());
    assert_eq!(object.set, "V09");
    assert_eq!(object.source_set.as_deref(), Some("SOURCE"));
    assert_eq!(object.collector_number.as_deref(), Some("8/15"));
    assert_eq!(object.mana_value, Some(1));
    assert_eq!(object.colors, Some(vec![Color::Blue]));
    assert_eq!(object.color_identity, Some(vec![Color::Blue]));
    assert_eq!(object.rarity, Some(Rarity::Mythic));
    assert!(object.foil);
    assert_eq!(
        object.name_token,
        Some(NameToken {
            id: None,
            name: "MA_CTOKEN_MYSTICAL_TUTOR".into(),
        })
    );
    assert!(object.mtgo.is_empty());
}

/// Only symbolic card names move out of the original property map.
#[test]
fn unfamiliar_name_tokens_keep_their_source_form() {
    for field in [
        "<CARDNAME_TOKEN/>",
        "<CARDNAME_TOKEN><NESTED/></CARDNAME_TOKEN>",
        r#"<CARDNAME_TOKEN value=""/>"#,
        r#"<CARDNAME_TOKEN value="001"/>"#,
        r#"<CARDNAME_TOKEN value="MA_CTOKEN_"/>"#,
        r#"<CARDNAME_TOKEN value="MA_CTOKEN_BAD NAME"/>"#,
    ] {
        // Preserve every unrecognized value for callers that use the raw properties.
        let object = project(field).unwrap();
        assert!(object.name_token.is_none());
        assert!(object.mtgo.contains_key("CARDNAME_TOKEN"));
    }
}

/// A flipped face carries its own name token even when the parent has none.
#[cfg(feature = "serde")]
#[test]
fn name_tokens_round_trip_without_the_client_assembly() {
    let object = project(
        r#"<FLIP_CARD/><FLIPPED_ATTRIBUTES_LIST>
        <CARDNAME_STRING value="Kenzo the Hardhearted"/>
        <CARDNAME_TOKEN value="MA_CTOKEN_KENZO_THE_HARDHEARTED"/>
        </FLIPPED_ATTRIBUTES_LIST>"#,
    )
    .unwrap();
    let json = serde_json::to_value(&object).unwrap();
    assert!(json.get("name_token").is_none());
    assert_eq!(
        json["flipped"]["name_token"],
        serde_json::json!({"name":"MA_CTOKEN_KENZO_THE_HARDHEARTED"})
    );
    assert_eq!(json["flipped"]["mtgo"], serde_json::json!({}));
    assert_eq!(
        serde_json::from_value::<FriendlyObject>(json).unwrap(),
        object
    );
}

/// Unknown optional forms and values remain recoverable instead of partially normalizing.
#[test]
fn unfamiliar_alias_values_and_forms_remain_in_mtgo() {
    let object = project(
        r#"<CARDNAME_STRING/><ARTIST_NAME_STRING><CHILD value="artist"/></ARTIST_NAME_STRING>
        <ARTID value="18446744073709551616"/><CARDSETNAME_STRING/>
        <COLLECTOR_INFO_STRING><FUTURE value="collector"/></COLLECTOR_INFO_STRING>
        <CONVERTED_MANA_COST value="1.5"/>
        <COLOR value="COLOR_BLUE|COLOR_FUTURE"/><COLOR_IDENTITY/>
        <RARITY_STATUS value="MA_RARITY_FUTURE"/>"#,
    )
    .unwrap();
    assert!(object.name.is_none());
    assert!(object.artist.is_none());
    assert!(object.art_id.is_none());
    assert!(object.collector_number.is_none());
    assert!(object.mana_value.is_none());
    assert!(object.colors.is_none());
    assert!(object.color_identity.is_none());
    assert!(object.rarity.is_none());
    assert_eq!(object.set, "SOURCE");
    assert!(object.source_set.is_none());
    assert!(!object.foil);
    assert_eq!(object.mtgo.len(), 9);
    assert_eq!(object.mtgo["CARDNAME_STRING"], FriendlyValue::Flag);
    assert_eq!(object.mtgo["CARDSETNAME_STRING"], FriendlyValue::Flag);
    assert_eq!(object.mtgo["COLOR_IDENTITY"], FriendlyValue::Flag);
    assert_eq!(
        object.mtgo["ARTIST_NAME_STRING"],
        FriendlyValue::Fields(BTreeMap::from([(
            "CHILD".into(),
            FriendlyValue::Text("artist".into())
        )]))
    );
    assert_eq!(
        object.mtgo["COLOR"],
        FriendlyValue::Text("COLOR_BLUE|COLOR_FUTURE".into())
    );
    assert_eq!(
        object.mtgo["RARITY_STATUS"],
        FriendlyValue::Text("MA_RARITY_FUTURE".into())
    );
}

/// Number aliases accept only unsigned decimal values and leave other source text untouched.
#[test]
fn numeric_aliases_reject_other_syntax_without_coercing_unmapped_fields() {
    for value in ["", "+1", "-1", "1.5", " 1", "18446744073709551616"] {
        let object = project(&format!(
            r#"<ARTID value="{value}"/><CARDTEXTURE_NUMBER value="{value}"/>
            <CONVERTED_MANA_COST value="{value}"/>"#
        ))
        .unwrap();
        assert!(object.art_id.is_none(), "{value}");
        assert!(object.texture_id.is_none(), "{value}");
        assert!(object.mana_value.is_none(), "{value}");
        for name in ["ARTID", "CARDTEXTURE_NUMBER", "CONVERTED_MANA_COST"] {
            assert_eq!(object.mtgo[name], FriendlyValue::Text(value.into()));
        }
    }
    let object = project(
        r#"<ARTID value="18446744073709551615"/><CONVERTED_MANA_COST value="0"/>
        <COMPONENT_VERSION_STRING value="001"/><LOYALTY_STRING value="X"/>
        <POWER value="1"/><POWERTOUGHNESS_STRING value="1+*/1+*"/>"#,
    )
    .unwrap();
    assert_eq!(object.art_id, Some(u64::MAX));
    assert_eq!(object.mana_value, Some(0));
    assert_eq!(
        object.mtgo["COMPONENT_VERSION_STRING"],
        FriendlyValue::Text("001".into())
    );
    assert_eq!(object.loyalty.as_deref(), Some("X"));
    assert_eq!(object.power_toughness.as_deref(), Some("1+*/1+*"));
    assert_eq!(object.mtgo["POWER"], FriendlyValue::Text("1".into()));
    assert_eq!(object.mtgo.len(), 2);
}

/// Aliases preserve names, printed text, and the original frame ID.
#[test]
fn promotes_catalog_and_printed_fields_without_guessing_frame_names() {
    let object = project(
        r#"<DIGITAL_OBJECT_TYPE_CODE_STRING value="CARD"/>
        <ALT_NAME_STRING value="Alternate"/><INTERCHANGEABLE_NAME_STRING value="Other"/>
        <PRINTEDCARDSET_STRING value="SLD"/><DEFENSE_STRING value="4"/>
        <LOYALTY_STRING value=""/><FRAMESTYLE value="9999"/>
        <IS_PROMO/><UNTRADABLE value="1"/><IS_VANGUARD value="0"/>"#,
    )
    .unwrap();
    assert_eq!(object.object_type.as_deref(), Some("CARD"));
    assert_eq!(object.alternate_name.as_deref(), Some("Alternate"));
    assert_eq!(object.interchangeable_name.as_deref(), Some("Other"));
    assert_eq!(object.printed_set.as_deref(), Some("SLD"));
    assert_eq!(object.defense.as_deref(), Some("4"));
    assert_eq!(object.loyalty.as_deref(), Some(""));
    assert_eq!(
        object.appearance.frame_style,
        Some(FrameStyle {
            id: 9999,
            name: None
        })
    );
    assert_eq!(object.promo, Some(true));
    assert_eq!(object.untradable, Some(true));
    assert!(object.types.is_empty());
    assert_eq!(object.life_modifier, None);
    assert!(object.mtgo.is_empty());
}

/// A version cannot stand alone, and malformed properties stay available in MTGO data.
#[test]
fn component_requires_a_text_name() {
    for name in ["", "<COMPONENT_NAME_STRING/>"] {
        let object = project(&format!(r#"{name}<COMPONENT_VERSION_STRING value="001"/>"#)).unwrap();
        assert!(object.component.is_none());
        assert_eq!(
            object.mtgo["COMPONENT_VERSION_STRING"],
            FriendlyValue::Text("001".into())
        );
        assert_eq!(
            object.mtgo.contains_key("COMPONENT_NAME_STRING"),
            !name.is_empty()
        );
    }
    let object =
        project(r#"<COMPONENT_NAME_STRING value="Main Set"/><COMPONENT_VERSION_STRING/>"#).unwrap();
    let component = object.component.unwrap();
    assert_eq!(component.name, "Main Set");
    assert!(component.version.is_none());
    assert_eq!(object.mtgo["COMPONENT_VERSION_STRING"], FriendlyValue::Flag);
}

/// Pooling Venom keeps its leading zeros. Nethroi has a component name alone.
#[cfg(feature = "serde")]
#[test]
fn serializes_component_version_as_optional_text() {
    let venom = project(
        r#"<COMPONENT_NAME_STRING value="Main Set"/><COMPONENT_VERSION_STRING value="001"/>"#,
    )
    .unwrap();
    let json = serde_json::to_value(&venom).unwrap();
    assert_eq!(
        json["component"],
        serde_json::json!({"name":"Main Set","version":"001"})
    );
    assert!(venom.mtgo.is_empty());
    assert_eq!(
        serde_json::from_value::<FriendlyObject>(json).unwrap(),
        venom
    );
    let nethroi = project(r#"<COMPONENT_NAME_STRING value="IKO Promo Cards"/>"#).unwrap();
    assert_eq!(
        serde_json::to_value(nethroi).unwrap()["component"],
        serde_json::json!({"name":"IKO Promo Cards"})
    );
    assert!(
        serde_json::to_value(project("").unwrap())
            .unwrap()
            .get("component")
            .is_none()
    );
}

/// Invalid aliases preserve the entire source value for later inspection.
#[test]
fn keeps_unrecognized_flags_modifiers_and_frame_values() {
    let object = project(
        r#"<IS_PROMO><NESTED/></IS_PROMO><UNTRADABLE value="unknown"/>
        <IS_VANGUARD value="true"/><FRAMESTYLE value="2147483648"/>
        <STARTING_HAND_SIZE_CHANGE/><STARTING_LIFE_TOTAL_CHANGE value="-1.5"/>"#,
    )
    .unwrap();
    assert_eq!(object.promo, None);
    assert_eq!(object.untradable, None);
    assert!(object.types.is_empty());
    assert_eq!(
        object.mtgo["IS_VANGUARD"],
        FriendlyValue::Text("true".into())
    );
    assert_eq!(object.appearance.frame_style, None);
    assert_eq!(object.hand_modifier, None);
    assert_eq!(object.life_modifier, None);
    assert_eq!(object.mtgo.len(), 6);
    assert_eq!(
        object.mtgo["FRAMESTYLE"],
        FriendlyValue::Text("2147483648".into())
    );
    assert_eq!(
        object.mtgo["STARTING_HAND_SIZE_CHANGE"],
        FriendlyValue::Flag
    );
}

/// A missing client flag differs from a disabled one. Invalid flags stay in the source.
#[test]
fn should_work_uses_the_client_integer_flag_rules() {
    for (source, expected) in [
        ("", None),
        ("<SHOULDWORK/>", Some(true)),
        (r#"<SHOULDWORK value="1"/>"#, Some(true)),
        (r#"<SHOULDWORK value=" +2 "/>"#, Some(true)),
        (r#"<SHOULDWORK value="0"/>"#, Some(false)),
        (r#"<SHOULDWORK value="-1"/>"#, Some(false)),
    ] {
        // A recognized value appears only on the friendly field.
        let object = project(source).unwrap();
        assert_eq!(object.should_work, expected);
        assert!(object.mtgo.is_empty());
    }
    for source in [
        r#"<SHOULDWORK value="true"/>"#,
        r#"<SHOULDWORK value="2147483648"/>"#,
        "<SHOULDWORK><NESTED/></SHOULDWORK>",
    ] {
        // A malformed value cannot silently disable the flag.
        let object = project(source).unwrap();
        assert_eq!(object.should_work, None);
        assert!(object.mtgo.contains_key("SHOULDWORK"));
    }
}

/// Color sets are canonical and deduplicated, while unknown or mixed-colorless values survive.
#[test]
fn colors_are_canonical_and_colorless_differs_from_missing() {
    let object = project(
        r#"<COLOR value="COLOR_GREEN|COLOR_RED|COLOR_WHITE|COLOR_BLACK|COLOR_BLUE|COLOR_BLUE"/>
        <COLOR_IDENTITY value="COLOR_COLORLESS"/>"#,
    )
    .unwrap();
    assert_eq!(
        object.colors,
        Some(vec![
            Color::White,
            Color::Blue,
            Color::Black,
            Color::Red,
            Color::Green
        ])
    );
    assert_eq!(object.color_identity, Some(vec![]));
    assert!(project("").unwrap().colors.is_none());
    for value in ["", "COLOR_COLORLESS|COLOR_BLUE", "COLOR_BLUE|", "BLUE"] {
        let object = project(&format!(r#"<COLOR value="{value}"/>"#)).unwrap();
        assert!(object.colors.is_none(), "{value}");
        assert_eq!(object.mtgo["COLOR"], FriendlyValue::Text(value.into()));
    }
}

/// The rarity projection includes every known nonstandard category without conflating them.
#[test]
fn all_known_rarities_have_distinct_friendly_variants() {
    for (source, expected) in [
        ("BASIC_LAND", Rarity::BasicLand),
        ("COMMON", Rarity::Common),
        ("UNCOMMON", Rarity::Uncommon),
        ("RARE", Rarity::Rare),
        ("MYTHIC", Rarity::Mythic),
        ("TOKEN", Rarity::Token),
        ("BONUS", Rarity::Bonus),
        ("PROMO", Rarity::Promo),
        ("PLAY_AID", Rarity::PlayAid),
    ] {
        let object = project(&format!(r#"<RARITY_STATUS value="MA_RARITY_{source}"/>"#)).unwrap();
        assert_eq!(object.rarity, Some(expected));
        assert!(!object.mtgo.contains_key("RARITY_STATUS"));
    }
}

/// A complete ability with an explicit empty stage and an unrelated property.
const LEVELS: &str = r#"<LEVEL_UP value="1"/><LEVEL_UP_COST_STRING value="1B"/>
    <LEVEL1_TEXT_STRING value="Level up {1B}"/><LEVEL1_POWER value="0"/><LEVEL1_TOUGHNESS value="1"/>
    <LEVEL2_COUNTERS_NEEDED value="2"/><LEVEL2_RANGE_STRING value="2-3"/>
    <LEVEL2_TEXT_STRING value=""/><LEVEL2_POWER value="2"/><LEVEL2_TOUGHNESS value="2"/>
    <LEVEL3_COUNTERS_NEEDED value="4"/><LEVEL3_RANGE_STRING value="4+"/>
    <LEVEL3_TEXT_STRING value="Flying"/><LEVEL3_POWER value="4"/><LEVEL3_TOUGHNESS value="4"/>
    <LEVEL3_UNKNOWN value="001"/>"#;

/// Stages retain their order, text and explicit zero statistics.
#[test]
fn level_up_consumes_only_the_recognized_properties() {
    let object = project(LEVELS).unwrap();
    let ability = object.level_up.unwrap();
    assert_eq!(ability.cost, "1B");
    let [base, middle, last] = ability.levels;
    assert_eq!((base.power, base.toughness), (0, 1));
    assert_eq!(base.counters_needed, None);
    assert_eq!(base.range, None);
    assert_eq!(middle.counters_needed, Some(2));
    assert_eq!(middle.range.as_deref(), Some("2-3"));
    assert_eq!(middle.rules_text, "");
    assert_eq!(last.range.as_deref(), Some("4+"));
    assert_eq!(last.rules_text, "Flying");
    assert_eq!(object.mtgo.len(), 1);
    assert_eq!(
        object.mtgo["LEVEL3_UNKNOWN"],
        FriendlyValue::Text("001".into())
    );
}

/// Reject malformed or incomplete abilities without consuming any part of them.
#[test]
fn level_up_preserves_unrecognized_groups() {
    for xml in [
        LEVELS.replace("LEVEL_UP value=\"1\"", "LEVEL_UP value=\"0\""),
        LEVELS.replace("LEVEL_UP_COST_STRING", "UNKNOWN_COST"),
        LEVELS.replace(
            "LEVEL2_COUNTERS_NEEDED value=\"2\"",
            "LEVEL2_COUNTERS_NEEDED value=\"-1\"",
        ),
        LEVELS.replace("LEVEL3_TOUGHNESS value=\"4\"", "LEVEL3_TOUGHNESS"),
    ] {
        let object = project(&xml).unwrap();
        assert!(object.level_up.is_none());
        assert_eq!(object.mtgo.len(), 16);
    }
}

/// The base stage omits its absent values and later stages preserve empty text.
#[cfg(feature = "serde")]
#[test]
fn level_up_json_round_trips() {
    let object = project(LEVELS).unwrap();
    let json = serde_json::to_value(&object).unwrap();
    assert_eq!(
        json["level_up"]["levels"][0],
        serde_json::json!({
            "power":0,"toughness":1,"rules_text":"Level up {1B}"
        })
    );
    assert_eq!(json["level_up"]["levels"][1]["rules_text"], "");
    assert_eq!(
        serde_json::from_value::<FriendlyObject>(json).unwrap(),
        object
    );
    assert!(
        serde_json::to_value(project("").unwrap())
            .unwrap()
            .get("level_up")
            .is_none()
    );
}

/// The two doors keep separate names, costs and source properties.
#[test]
fn room_does_not_merge_the_doors_or_inherit_parent_fields() {
    let object = project(
        r#"<IS_ROOM value="1"/><MANA_COST_STRING value="3WW"/>
        <LEFT_HALF_ATTRIBUTES_LIST><CARDNAME_STRING value="Grand Entryway"/>
          <MANA_COST_STRING value="1W"/><CONVERTED_MANA_COST value="2"/>
          <COLOR value="COLOR_WHITE"/><CARDNAME_TOKEN value="001"/>
        </LEFT_HALF_ATTRIBUTES_LIST>
        <RIGHT_HALF_ATTRIBUTES_LIST><CARDNAME_STRING value="Elegant Rotunda"/>
          <REAL_ORACLETEXT_STRING value=""/><CONVERTED_MANA_COST value="X"/>
          <CARDNAME_TOKEN value="002"/><UNKNOWN><FLAG/></UNKNOWN>
        </RIGHT_HALF_ATTRIBUTES_LIST>"#,
    )
    .unwrap();
    let room = object.room.unwrap();
    assert_eq!(object.mana_cost.as_deref(), Some("3WW"));
    assert_eq!(room.left.name.as_deref(), Some("Grand Entryway"));
    assert_eq!(room.left.mana_cost.as_deref(), Some("1W"));
    assert_eq!(room.left.mana_value, Some(2));
    assert_eq!(room.left.colors, Some(vec![Color::White]));
    assert_eq!(
        room.left.mtgo["CARDNAME_TOKEN"],
        FriendlyValue::Text("001".into())
    );
    assert_eq!(room.right.name.as_deref(), Some("Elegant Rotunda"));
    assert!(room.right.mana_cost.is_none());
    assert_eq!(room.right.rules_text.as_deref(), Some(""));
    assert!(room.right.mana_value.is_none());
    assert_eq!(
        room.right.mtgo["CONVERTED_MANA_COST"],
        FriendlyValue::Text("X".into())
    );
    assert_eq!(
        room.right.mtgo["CARDNAME_TOKEN"],
        FriendlyValue::Text("002".into())
    );
    assert!(matches!(
        room.right.mtgo["UNKNOWN"],
        FriendlyValue::Fields(_)
    ));
    assert!(object.mtgo.is_empty());
}

/// A missing or malformed second door leaves the entire source representation intact.
#[test]
fn room_requires_two_named_groups() {
    for right in [
        "",
        "<RIGHT_HALF_ATTRIBUTES_LIST/>",
        "<RIGHT_HALF_ATTRIBUTES_LIST><CARDNAME_STRING/></RIGHT_HALF_ATTRIBUTES_LIST>",
    ] {
        let object = project(&format!(
            r#"<IS_ROOM/><LEFT_HALF_ATTRIBUTES_LIST>
            <CARDNAME_STRING value="Left"/></LEFT_HALF_ATTRIBUTES_LIST>{right}"#
        ))
        .unwrap();
        assert!(object.room.is_none());
        assert!(object.mtgo.contains_key("IS_ROOM"));
        assert!(object.mtgo.contains_key("LEFT_HALF_ATTRIBUTES_LIST"));
        assert_eq!(
            object.mtgo.contains_key("RIGHT_HALF_ATTRIBUTES_LIST"),
            !right.is_empty()
        );
    }
}

/// JSON uses two independent objects without synthetic catalog IDs.
#[cfg(feature = "serde")]
#[test]
fn room_json_round_trips() {
    let object = project(
        r#"<IS_ROOM/>
        <LEFT_HALF_ATTRIBUTES_LIST><CARDNAME_STRING value="Left"/></LEFT_HALF_ATTRIBUTES_LIST>
        <RIGHT_HALF_ATTRIBUTES_LIST><CARDNAME_STRING value="Right"/></RIGHT_HALF_ATTRIBUTES_LIST>"#,
    )
    .unwrap();
    let json = serde_json::to_value(&object).unwrap();
    assert_eq!(
        json["room"],
        serde_json::json!({
            "left":{"name":"Left","mtgo":{}}, "right":{"name":"Right","mtgo":{}}
        })
    );
    assert_eq!(
        serde_json::from_value::<FriendlyObject>(json).unwrap(),
        object
    );
}

/// Prototype costs and statistics come from their own group.
#[test]
fn prototype_preserves_local_engine_fields() {
    let object = project(
        r#"<PROTOTYPE value="1"/><MANA_COST_STRING value="8"/>
        <POWERTOUGHNESS_STRING value="8/8"/><PROTOTYPE_ATTRIBUTES_LIST>
          <MANA_COST_STRING value="2GG"/><CONVERTED_MANA_COST value="4"/>
          <COLOR value="COLOR_GREEN"/><POWERTOUGHNESS_STRING value="3/3"/>
          <POWER value="3"/><TOUGHNESS value="3"/>
        </PROTOTYPE_ATTRIBUTES_LIST>"#,
    )
    .unwrap();
    assert_eq!(object.mana_cost.as_deref(), Some("8"));
    assert_eq!(object.power_toughness.as_deref(), Some("8/8"));
    let prototype = object.prototype.unwrap();
    assert_eq!(prototype.mana_cost.as_deref(), Some("2GG"));
    assert_eq!(prototype.mana_value, Some(4));
    assert_eq!(prototype.colors, Some(vec![Color::Green]));
    assert_eq!(prototype.power_toughness.as_deref(), Some("3/3"));
    assert_eq!(prototype.mtgo["POWER"], FriendlyValue::Text("3".into()));
    assert_eq!(prototype.mtgo["TOUGHNESS"], FriendlyValue::Text("3".into()));
    assert!(object.mtgo.is_empty());
}

/// Incomplete groups and disabled flags remain recoverable.
#[test]
fn prototype_requires_an_enabled_flag_and_text_cost() {
    for fields in [
        r#"<PROTOTYPE/><PROTOTYPE_ATTRIBUTES_LIST value="invalid"/>"#,
        r#"<PROTOTYPE/><PROTOTYPE_ATTRIBUTES_LIST><MANA_COST_STRING/></PROTOTYPE_ATTRIBUTES_LIST>"#,
        r#"<PROTOTYPE value="0"/><PROTOTYPE_ATTRIBUTES_LIST><MANA_COST_STRING value="1"/></PROTOTYPE_ATTRIBUTES_LIST>"#,
    ] {
        let object = project(fields).unwrap();
        assert!(object.prototype.is_none());
        assert_eq!(object.mtgo.len(), 2);
    }
}

/// A prototype has no invented name or object ID.
#[cfg(feature = "serde")]
#[test]
fn prototype_json_round_trips() {
    let object = project(
        r#"<PROTOTYPE/><PROTOTYPE_ATTRIBUTES_LIST>
        <MANA_COST_STRING value="2GG"/><POWERTOUGHNESS_STRING value="3/3"/>
        <POWER value="3"/></PROTOTYPE_ATTRIBUTES_LIST>"#,
    )
    .unwrap();
    let json = serde_json::to_value(&object).unwrap();
    assert_eq!(
        json["prototype"],
        serde_json::json!({
            "mana_cost":"2GG", "power_toughness":"3/3", "mtgo":{"POWER":"3"}
        })
    );
    assert_eq!(
        serde_json::from_value::<FriendlyObject>(json).unwrap(),
        object
    );
}

/// Flipped characteristics use the group's own types and retain engine properties.
#[test]
fn flipped_types_and_text_are_independent() {
    let object = project(
        r#"<CARDNAME_STRING value="Bushi Tenderfoot"/>
        <FLIP_CARD value="1"/><IS_CREATURE/><POWERTOUGHNESS_STRING value="1/1"/>
        <FLIPPED_ATTRIBUTES_LIST>
          <CARDNAME_STRING value="Kenzo the Hardhearted"/><IS_LEGENDARY value="1"/>
          <IS_ARTIFACT value="0"/><IS_CREATURE value="1"/>
          <CREATURE_TYPE_STRING0_1 value="Samurai"/><CREATURE_TYPE_STRING0 value="Human"/>
          <REAL_ORACLETEXT_STRING value="Double strike"/><POWER value="3"/>
          <TOUGHNESS value="4"/><DOUBLE_STRIKE value="1"/>
        </FLIPPED_ATTRIBUTES_LIST>"#,
    )
    .unwrap();
    assert_eq!(object.name.as_deref(), Some("Bushi Tenderfoot"));
    assert_eq!(object.types, [CardType::Creature]);
    assert!(object.mtgo.is_empty());
    let face = object.flipped.unwrap();
    assert_eq!(face.name.as_deref(), Some("Kenzo the Hardhearted"));
    assert_eq!(face.supertypes, [Supertype::Legendary]);
    assert_eq!(face.types, [CardType::Creature]);
    assert_eq!(face.subtypes, ["Human", "Samurai"]);
    assert_eq!(face.rules_text.as_deref(), Some("Double strike"));
    assert!(face.power_toughness.is_none());
    assert_eq!(face.mtgo["POWER"], FriendlyValue::Text("3".into()));
    assert_eq!(face.mtgo["TOUGHNESS"], FriendlyValue::Text("4".into()));
    assert_eq!(face.mtgo["DOUBLE_STRIKE"], FriendlyValue::Text("1".into()));
}

/// The flag and group must both describe a named flipped face.
#[test]
fn invalid_flip_metadata_is_preserved() {
    for fields in [
        r#"<FLIP_CARD/><FLIPPED_ATTRIBUTES_LIST><CARDNAME_STRING/></FLIPPED_ATTRIBUTES_LIST>"#,
        r#"<FLIP_CARD value="0"/><FLIPPED_ATTRIBUTES_LIST><CARDNAME_STRING value="X"/></FLIPPED_ATTRIBUTES_LIST>"#,
    ] {
        let object = project(fields).unwrap();
        assert!(object.flipped.is_none());
        assert_eq!(object.mtgo.len(), 2);
    }
}

/// Empty type lists and absent printed statistics stay absent from JSON.
#[cfg(feature = "serde")]
#[test]
fn flipped_json_round_trips() {
    let object = project(
        r#"<FLIP_CARD/><FLIPPED_ATTRIBUTES_LIST>
        <CARDNAME_STRING value="Essence"/><IS_ENCHANTMENT/><IS_CREATURE value="0"/>
        </FLIPPED_ATTRIBUTES_LIST>"#,
    )
    .unwrap();
    let json = serde_json::to_value(&object).unwrap();
    assert_eq!(
        json["flipped"],
        serde_json::json!({
            "name":"Essence", "types":["Enchantment"], "mtgo":{}
        })
    );
    assert_eq!(
        serde_json::from_value::<FriendlyObject>(json).unwrap(),
        object
    );
}

/// The owned view retains clone overrides and every unpromoted nested value form.
#[test]
fn clone_inheritance_and_nested_source_fields_are_preserved() {
    let database = database(
        r#"<DigitalObject DigitalObjectCatalogID="DOC_1">
          <CARDNAME_STRING value="Base"/><ARTIST_NAME_STRING value="Artist"/><SHOULDWORK value="0"/>
          <GROUP><EMPTY value=""/><FLAG/><NUMERIC value="001"/>
            <NESTED><CARDNAME_STRING value="Nested name"/></NESTED></GROUP>
        </DigitalObject>
        <DigitalObject DigitalObjectCatalogID="DOC_2">
          <CLONE_ID value="1"/><CARDNAME_STRING value=""/><IS_FOIL/>
        </DigitalObject>"#,
    );
    let original = database.object(2).unwrap();
    let object = original.friendly().unwrap();
    assert_eq!(object.name.as_deref(), Some(""));
    assert_eq!(object.artist.as_deref(), Some("Artist"));
    assert_eq!(object.should_work, Some(false));
    assert!(!object.mtgo.contains_key("SHOULDWORK"));
    assert!(object.foil);
    assert_eq!(object.mtgo["CLONE_ID"], FriendlyValue::Text("1".into()));
    assert_eq!(
        object.mtgo["GROUP"],
        FriendlyValue::Fields(BTreeMap::from([
            ("EMPTY".into(), FriendlyValue::Text("".into())),
            ("FLAG".into(), FriendlyValue::Flag),
            ("NUMERIC".into(), FriendlyValue::Text("001".into())),
            (
                "NESTED".into(),
                FriendlyValue::Fields(BTreeMap::from([(
                    "CARDNAME_STRING".into(),
                    FriendlyValue::Text("Nested name".into())
                )]))
            ),
        ]))
    );
    assert!(original.fields().contains_key("CARDNAME_STRING"));
}

/// Foil handling follows the existing strict contract instead of suppressing invalid values.
#[test]
fn foil_normalizes_valid_values_and_propagates_invalid_values() {
    for (source, expected) in [
        ("", false),
        (r#"<IS_FOIL/>"#, true),
        (r#"<IS_FOIL value="1"/>"#, true),
        (r#"<IS_FOIL value="TrUe"/>"#, true),
        (r#"<IS_FOIL value="0"/>"#, false),
        (r#"<IS_FOIL value="FALSE"/>"#, false),
    ] {
        let object = project(source).unwrap();
        assert_eq!(object.foil, expected);
        assert!(!object.mtgo.contains_key("IS_FOIL"));
    }
    for source in [
        r#"<IS_FOIL value="perhaps"/>"#,
        r#"<IS_FOIL><CHILD/></IS_FOIL>"#,
    ] {
        assert!(matches!(
            project(source),
            Err(Error::InvalidValue { field, .. }) if field == "IS_FOIL"
        ));
    }
}

/// Serialization emits friendly names and direct source values while omitting missing aliases.
#[cfg(feature = "serde")]
#[test]
fn serialization_preserves_option_and_source_value_forms() {
    let object = project(
        r#"<CARDNAME_STRING value=""/><ARTID value="1982"/>
        <CONVERTED_MANA_COST value="1"/><COLOR value="COLOR_BLUE"/>
        <COLOR_IDENTITY value="COLOR_COLORLESS"/>
        <RARITY_STATUS value="MA_RARITY_PLAY_AID"/><SHOULDWORK value="0"/>
        <UNKNOWN/><GROUP><EMPTY value=""/><NUMERIC value="001"/></GROUP>"#,
    )
    .unwrap();
    let json = serde_json::to_value(object).unwrap();
    assert_eq!(json["name"], "");
    assert!(json.get("artist").is_none());
    assert!(json.get("art_url").is_none());
    assert_eq!(json["art_id"], 1982);
    assert_eq!(json["mana_value"], 1);
    assert_eq!(json["colors"], serde_json::json!(["U"]));
    assert_eq!(json["color_identity"], serde_json::json!([]));
    assert_eq!(json["rarity"], "play_aid");
    assert_eq!(json["set"], "SOURCE");
    assert!(json.get("source_set").is_none());
    assert_eq!(json["foil"], false);
    assert_eq!(json["should_work"], false);
    assert!(json["mtgo"].get("SHOULDWORK").is_none());
    assert!(
        serde_json::to_value(project("").unwrap())
            .unwrap()
            .get("should_work")
            .is_none()
    );
    assert_eq!(json["mtgo"]["UNKNOWN"], true);
    assert_eq!(json["mtgo"]["GROUP"]["EMPTY"], "");
    assert_eq!(json["mtgo"]["GROUP"]["NUMERIC"], "001");
    assert!(json["mtgo"].get("CARDNAME_STRING").is_none());
}

/// A zero adjustment and an absent adjustment have distinct JSON encodings.
#[cfg(feature = "serde")]
#[test]
fn serializes_vanguard_as_a_card_type_with_optional_frame_name() {
    let mut object = project(
        r#"<IS_VANGUARD value=" 2 "/><FRAMESTYLE value="11"/>
        <STARTING_HAND_SIZE_CHANGE value="-1"/><STARTING_LIFE_TOTAL_CHANGE value="0"/>"#,
    )
    .unwrap();
    let json = serde_json::to_value(&object).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "id": 1, "set": "SOURCE", "foil": false, "mtgo": {},
            "types": ["Vanguard"], "hand_modifier": -1, "life_modifier": 0,
            "appearance": {"frame_style": {"id": 11}}
        })
    );
    object.appearance.frame_style.as_mut().unwrap().name = Some("VanguardAvatar".into());
    let json = serde_json::to_value(&object).unwrap();
    assert_eq!(json["appearance"]["frame_style"]["name"], "VanguardAvatar");
    assert_eq!(
        serde_json::from_value::<FriendlyObject>(json).unwrap(),
        object
    );
}

/// MTGO's token flag and object code are independent of Magic types.
#[test]
fn card_types_use_effective_flags_in_display_order() {
    let wall = project(r#"<IS_CREATURE value="1"/><IS_TOKEN/><IS_ARTIFACT/>"#).unwrap();
    assert_eq!(wall.types, [CardType::Artifact, CardType::Creature]);
    assert_eq!(
        wall.mtgo,
        BTreeMap::from([("IS_TOKEN".into(), FriendlyValue::Flag)])
    );
    assert_eq!(project("<INSTANT/>").unwrap().types, [CardType::Instant]);
    assert_eq!(
        project("<SORCERY/><IS_KINDRED/>").unwrap().types,
        [CardType::Kindred, CardType::Sorcery]
    );
    let product = project(
        r#"<DIGITAL_OBJECT_TYPE_CODE_STRING value="BSTR"/>
        <IS_CREATURE value="0"/><IS_LAND value="unknown"/><IS_FUTURE/>"#,
    )
    .unwrap();
    assert!(product.types.is_empty());
    assert!(!product.mtgo.contains_key("IS_CREATURE"));
    assert_eq!(
        product.mtgo["IS_LAND"],
        FriendlyValue::Text("unknown".into())
    );
    assert_eq!(product.mtgo["IS_FUTURE"], FriendlyValue::Flag);
}

/// Older snapshots and untyped products need no types array.
#[cfg(feature = "serde")]
#[test]
fn serializes_magic_types_only_when_present() {
    let wall = project("<IS_CREATURE/><IS_ARTIFACT/>").unwrap();
    assert_eq!(
        serde_json::to_value(wall).unwrap()["types"],
        serde_json::json!(["Artifact", "Creature"])
    );
    let json = serde_json::to_value(project("<IS_BOOSTER/>").unwrap()).unwrap();
    assert!(json.get("types").is_none());
    assert!(
        serde_json::from_value::<FriendlyObject>(json)
            .unwrap()
            .types
            .is_empty()
    );
}

/// Snow-Covered Forest and Dark Depths share a card type but only one supertype.
#[test]
fn supertypes_follow_effective_flags_independently_of_types() {
    let db = database(
        r#"
        <DigitalObject DigitalObjectCatalogID="DOC_5927">
          <HAS_SNOW_TYPE value="1"/><IS_LAND/><IS_BASICLAND/>
        </DigitalObject>
        <DigitalObject DigitalObjectCatalogID="DOC_24583">
          <HAS_SNOW_TYPE/><IS_LEGENDARY/><IS_LAND/>
        </DigitalObject>
        <DigitalObject DigitalObjectCatalogID="DOC_5928">
          <CLONE_ID value="5927"/><IS_BASICLAND value="0"/><IS_LEGENDARY value="maybe"/>
        </DigitalObject>"#,
    );
    let forest = db.object(5927).unwrap().friendly().unwrap();
    let depths = db.object(24583).unwrap().friendly().unwrap();
    assert_eq!(forest.types, [CardType::Land]);
    assert_eq!(forest.types, depths.types);
    assert_eq!(forest.supertypes, [Supertype::Basic, Supertype::Snow]);
    assert_eq!(depths.supertypes, [Supertype::Legendary, Supertype::Snow]);
    assert!(forest.mtgo.is_empty());
    let clone = db.object(5928).unwrap().friendly().unwrap();
    assert_eq!(clone.supertypes, [Supertype::Snow]);
    assert_eq!(
        clone.mtgo["IS_LEGENDARY"],
        FriendlyValue::Text("maybe".into())
    );
    assert!(!clone.mtgo.contains_key("IS_BASICLAND"));
    assert!(project("<IS_LAND/>").unwrap().supertypes.is_empty());
    assert_eq!(
        project("<IS_ENCHANT_WORLD/>").unwrap().supertypes,
        [Supertype::World]
    );
}

/// The JSON array uses printed names, with no placeholder for missing flags.
#[cfg(feature = "serde")]
#[test]
fn serializes_only_enabled_supertypes() {
    let depths = project("<HAS_SNOW_TYPE/><IS_LEGENDARY/>").unwrap();
    assert_eq!(
        serde_json::to_value(depths).unwrap()["supertypes"],
        serde_json::json!(["Legendary", "Snow"])
    );
    assert!(
        serde_json::to_value(project("").unwrap())
            .unwrap()
            .get("supertypes")
            .is_none()
    );
}

/// Prodigal Sorcerer and Mistform Ultimus have different numbers of names and IDs.
#[test]
fn subtypes_use_only_display_strings() {
    let db = database(
        r#"
        <DigitalObject DigitalObjectCatalogID="DOC_703">
          <CREATURE_TYPE_STRING0_2 value="Sorcerer"/><CREATURE_TYPE_STRING0 value="Human"/>
          <CREATURE_TYPE_STRING0_1 value="Wizard"/>
        </DigitalObject>
        <DigitalObject DigitalObjectCatalogID="DOC_18627">
          <CREATURE_TYPE_STRING0 value="Illusion"/><CREATURE_TYPEID0 value="CREATURETYPE_ILLUSION"/>
          <CREATURE_TYPEID0_1 value="MA_GROUPMATCH_WILDCARD"/>
        </DigitalObject>"#,
    );
    let sorcerer = db.object(703).unwrap().friendly().unwrap();
    assert_eq!(sorcerer.subtypes, ["Human", "Wizard", "Sorcerer"]);
    assert!(sorcerer.mtgo.is_empty());
    let ultimus = db.object(18627).unwrap().friendly().unwrap();
    assert_eq!(ultimus.subtypes, ["Illusion"]);
    assert_eq!(ultimus.mtgo.len(), 2);
    assert_eq!(
        ultimus.mtgo["CREATURE_TYPEID0_1"],
        FriendlyValue::Text("MA_GROUPMATCH_WILDCARD".into())
    );
}

/// Sort sparse slots numerically and retain noncanonical keys and malformed values.
#[test]
fn subtype_families_and_numeric_slots_have_stable_order() {
    let object = project(
        r#"<CREATURE_TYPE_STRING0_10 value="Wizard"/>
        <CREATURE_TYPE_STRING0_2 value="Human"/><CREATURE_TYPE_STRING0_1 value=""/>
        <LAND_TYPE_STRING0 value="Forest"/><ARTIFACT_TYPE_STRING0 value="Food"/>
        <SUBTYPE_STRING0 value="Ravnica"/><SPELL_TYPE_STRING0 value="Arcane"/>
        <BATTLE_TYPE_STRING0 value="Siege"/><PLANESWALKER_TYPE_STRING0 value="Nissa"/>
        <FUTURE_TYPE_STRING0 value="Future"/><SUBTYPE_STRING0_01 value="unknown"/>
        <LAND_TYPE_STRING0_1/><CREATURE_TYPE_STRING0_3><ITEM/></CREATURE_TYPE_STRING0_3>"#,
    )
    .unwrap();
    assert_eq!(
        object.subtypes,
        [
            "Food", "Forest", "Human", "Wizard", "Nissa", "Arcane", "Siege", "Ravnica"
        ]
    );
    assert_eq!(object.mtgo.len(), 5);
    assert!(object.mtgo.contains_key("FUTURE_TYPE_STRING0"));
    let cloak = project(
        r#"<IS_KINDRED/><ARTIFACT_TYPE_STRING0 value="Equipment"/>
        <CREATURE_TYPE_STRING0 value="Rogue"/>"#,
    )
    .unwrap();
    assert_eq!(cloak.subtypes, ["Rogue", "Equipment"]);
}

/// A generic display string needs no corresponding type flag or engine ID.
#[cfg(feature = "serde")]
#[test]
fn serializes_generic_subtypes_without_fabricating_names() {
    let plane = project(r#"<SUBTYPE_STRING0 value="Ravnica"/>"#).unwrap();
    assert_eq!(
        serde_json::to_value(plane).unwrap()["subtypes"],
        serde_json::json!(["Ravnica"])
    );
    let unknown = project(r#"<CREATURE_TYPEID0 value="MA_GROUPMATCH_WILDCARD"/>"#).unwrap();
    assert!(
        serde_json::to_value(unknown)
            .unwrap()
            .get("subtypes")
            .is_none()
    );
}

/// Only the indicator property supplies the printed colors, even on colorless cards.
#[test]
fn color_indicator_is_independent_of_colors_and_identity() {
    let land = project(r#"<COLOR_INDICATOR value="COLOR_GREEN"/>"#).unwrap();
    assert_eq!(land.color_indicator, Some(vec![Color::Green]));
    assert!(land.colors.is_none());
    assert!(land.color_identity.is_none());
    let absent =
        project(r#"<COLOR value="COLOR_GREEN"/><COLOR_IDENTITY value="COLOR_BLUE"/>"#).unwrap();
    assert!(absent.color_indicator.is_none());
    let unknown = project(r#"<COLOR_INDICATOR value="COLOR_GREEN|COLOR_FUTURE"/>"#).unwrap();
    assert!(unknown.color_indicator.is_none());
    assert_eq!(
        unknown.mtgo["COLOR_INDICATOR"],
        FriendlyValue::Text("COLOR_GREEN|COLOR_FUTURE".into())
    );
    let courier = project(r#"<COLOR_INDICATOR value="COLOR_BLUE|COLOR_RED|COLOR_WHITE|COLOR_BLUE|COLOR_GREEN|COLOR_BLACK"/>"#).unwrap();
    assert_eq!(
        courier.color_indicator,
        Some(vec![
            Color::White,
            Color::Blue,
            Color::Black,
            Color::Red,
            Color::Green
        ])
    );
    assert!(courier.mtgo.is_empty());
}

/// An explicit colorless indicator serializes to an empty array, unlike absence.
#[cfg(feature = "serde")]
#[test]
fn serializes_colorless_and_absent_indicators_distinctly() {
    let object = project(r#"<COLOR_INDICATOR value="COLOR_COLORLESS"/>"#).unwrap();
    assert_eq!(
        serde_json::to_value(object).unwrap()["color_indicator"],
        serde_json::json!([])
    );
    assert!(
        serde_json::to_value(project("").unwrap())
            .unwrap()
            .get("color_indicator")
            .is_none()
    );
}

/// Captured by the Consulate carries a story label without an IS_PROMO flag.
#[cfg(feature = "serde")]
#[test]
fn promo_labels_preserve_text_independently_of_promo_status() {
    let card = project(r#"<PROMO_LABEL_STRING value="Story Spotlight 2/5"/>"#).unwrap();
    assert!(card.promo.is_none());
    assert!(card.mtgo.is_empty());
    assert_eq!(
        serde_json::to_value(card).unwrap()["promo_label"],
        "Story Spotlight 2/5"
    );

    let empty = project(r#"<IS_PROMO/><PROMO_LABEL_STRING value=""/>"#).unwrap();
    assert_eq!(empty.promo, Some(true));
    assert_eq!(empty.promo_label.as_deref(), Some(""));
    let missing = serde_json::to_value(project("").unwrap()).unwrap();
    assert!(missing.get("promo_label").is_none());

    let malformed = project("<PROMO_LABEL_STRING/>").unwrap();
    assert!(malformed.promo_label.is_none());
    assert_eq!(malformed.mtgo["PROMO_LABEL_STRING"], FriendlyValue::Flag);
}

/// Explicit zero and unknown IDs survive, while invalid watermarks retain their source forms.
#[test]
fn watermark_accepts_only_signed_integer_ids() {
    assert!(project("").unwrap().appearance.watermark.is_none());
    for id in [0, 14, 9999] {
        let object = project(&format!(r#"<WATERMARK value="{id}"/>"#)).unwrap();
        assert_eq!(
            object.appearance.watermark,
            Some(Watermark { id, name: None })
        );
        assert!(object.mtgo.is_empty());
    }
    for field in ["<WATERMARK/>", r#"<WATERMARK value="2147483648"/>"#] {
        let object = project(field).unwrap();
        assert!(object.appearance.watermark.is_none());
        assert!(object.mtgo.contains_key("WATERMARK"));
    }
}

/// Preserve explicit zero and unknown IDs without inferring foil status.
#[test]
fn stamp_and_border_preserve_their_own_ids() {
    let card = project(r#"<SECURITY_STAMP value="0"/><BORDER_COLOR value="9999"/>"#).unwrap();
    assert_eq!(card.appearance.security_stamp.unwrap().id, 0);
    assert_eq!(card.appearance.border_color.unwrap().id, 9999);
    assert!(card.mtgo.is_empty());
    assert!(!card.foil);

    let bad = project(r#"<SECURITY_STAMP/><BORDER_COLOR value="invalid"/>"#).unwrap();
    assert!(bad.appearance.security_stamp.is_none());
    assert!(bad.appearance.border_color.is_none());
    assert_eq!(bad.mtgo.len(), 2);
}

/// Keep layout fields independent of one another and of face relationships.
#[test]
fn layout_preserves_zero_unknown_and_malformed_values() {
    let card =
        project(r#"<FORM_FACTOR value="0"/><TITLE_ICON value="9999"/><TEXT_POSITION value="-1"/>"#)
            .unwrap();
    assert_eq!(card.layout.form_factor.unwrap().id, 0);
    assert_eq!(card.layout.title_icon.unwrap().id, 9999);
    assert_eq!(card.layout.text_position.unwrap().id, -1);
    assert!(card.mtgo.is_empty());

    let bad = project(r#"<FORM_FACTOR/><TITLE_ICON value="front"/><TEXT_POSITION value="3.5"/>"#)
        .unwrap();
    assert!(bad.layout.is_empty());
    assert_eq!(bad.mtgo.len(), 3);
}

/// A single enabled flag selects the face independently of any other-face reference.
#[test]
fn layout_face_requires_one_unambiguous_side() {
    for (source, expected) in [
        ("<IS_FRONT_FACE/>", CardFace::Front),
        ("<IS_BACK_FACE/>", CardFace::Back),
        (
            r#"<IS_FRONT_FACE value="0"/><IS_BACK_FACE value=" 2 "/>"#,
            CardFace::Back,
        ),
    ] {
        let object = project(source).unwrap();
        assert_eq!(object.layout.face, Some(expected));
        assert!(object.mtgo.is_empty());
    }

    for source in [
        r#"<IS_FRONT_FACE value="0"/>"#,
        r#"<IS_BACK_FACE value="-1"/>"#,
        "<IS_FRONT_FACE/><IS_BACK_FACE/>",
        r#"<IS_FRONT_FACE value="invalid"/><IS_BACK_FACE/>"#,
        "<IS_FRONT_FACE/><IS_BACK_FACE><FLAG/></IS_BACK_FACE>",
    ] {
        let object = project(source).unwrap();
        assert!(object.layout.is_empty());
        for name in ["IS_FRONT_FACE", "IS_BACK_FACE"] {
            assert_eq!(object.mtgo.contains_key(name), source.contains(name));
        }
    }
}

/// An explicit side can be the only layout field. Other-face references keep their own namespace.
#[cfg(feature = "serde")]
#[test]
fn serializes_face_without_consuming_relationships() {
    let card = project(r#"<IS_FRONT_FACE/><OTHER_FACE value="0050"/>"#).unwrap();
    let json = serde_json::to_value(&card).unwrap();
    assert_eq!(json["layout"], serde_json::json!({"face":"front"}));
    assert_eq!(json["mtgo"], serde_json::json!({"OTHER_FACE":"0050"}));
    assert_eq!(
        serde_json::from_value::<FriendlyObject>(json).unwrap(),
        card
    );
    let back = serde_json::to_value(project("<IS_BACK_FACE/>").unwrap()).unwrap();
    assert_eq!(back["layout"]["face"], "back");
}

/// Modal hints retain literal MTGO markup independently of the modal flag and face ID.
#[test]
fn modal_hint_preserves_text_and_keeps_the_modal_flag() {
    let card = project(
        r#"<IS_MODAL_DOUBLE_FACED_CARD value="1"/><MODAL_FACE_HINTTEXT_STRING value="Land\n{T}: Add {W}."/>"#,
    ).unwrap();
    assert_eq!(
        card.layout.modal_hint.as_deref(),
        Some(r"Land\n{T}: Add {W}.")
    );
    assert!(card.layout.form_factor.is_none());
    assert!(card.layout.face.is_none());
    assert_eq!(
        card.mtgo["IS_MODAL_DOUBLE_FACED_CARD"],
        FriendlyValue::Text("1".into())
    );
    assert!(!card.mtgo.contains_key("MODAL_FACE_HINTTEXT_STRING"));

    let empty = project(r#"<MODAL_FACE_HINTTEXT_STRING value=""/>"#).unwrap();
    assert_eq!(empty.layout.modal_hint.as_deref(), Some(""));
    let invalid = project("<MODAL_FACE_HINTTEXT_STRING/>").unwrap();
    assert!(invalid.layout.is_empty());
    assert_eq!(
        invalid.mtgo["MODAL_FACE_HINTTEXT_STRING"],
        FriendlyValue::Flag
    );
}

/// A hint can populate a layout on its own.
#[cfg(feature = "serde")]
#[test]
fn serializes_modal_hint_without_inferring_a_face() {
    let card = project(r#"<MODAL_FACE_HINTTEXT_STRING value="Sorcery\n{4}{W}{W}{W}"/>"#).unwrap();
    let json = serde_json::to_value(&card).unwrap();
    assert_eq!(
        json["layout"],
        serde_json::json!({"modal_hint":r"Sorcery\n{4}{W}{W}{W}"})
    );
    assert_eq!(
        serde_json::from_value::<FriendlyObject>(json).unwrap(),
        card
    );
}

/// Each layout member is optional and older records have no layout.
#[cfg(feature = "serde")]
#[test]
fn layout_omits_missing_members_and_empty_objects() {
    let empty = serde_json::to_value(project("").unwrap()).unwrap();
    assert!(empty.get("layout").is_none());
    let older: FriendlyObject = serde_json::from_value(empty).unwrap();
    assert!(older.layout.is_empty());

    let card = project(r#"<TITLE_ICON value="3"/><FORM_FACTOR value="invalid"/>"#).unwrap();
    let json = serde_json::to_value(&card).unwrap();
    assert_eq!(json["layout"], serde_json::json!({"title_icon":{"id":3}}));
    assert_eq!(json["mtgo"], serde_json::json!({"FORM_FACTOR":"invalid"}));
    assert_eq!(
        serde_json::from_value::<FriendlyObject>(json).unwrap(),
        card
    );
}

/// Premium effects retain the full avatar ID range independently of foil status.
#[test]
fn premium_effect_accepts_only_unsigned_effect_ids() {
    assert!(project("").unwrap().appearance.premium_effect.is_none());
    for id in [0, 1, 999, u32::MAX] {
        let object = project(&format!(r#"<PREMIUM_EFFECT value="{id}"/>"#)).unwrap();
        assert_eq!(
            object.appearance.premium_effect,
            Some(PremiumEffect { id, name: None })
        );
        assert!(object.mtgo.is_empty());
        assert!(!object.foil);
    }
    for field in [
        "<PREMIUM_EFFECT/>",
        r#"<PREMIUM_EFFECT value="-1"/>"#,
        r#"<PREMIUM_EFFECT value=" 9 "/>"#,
        r#"<PREMIUM_EFFECT value="4294967296"/>"#,
    ] {
        let object = project(field).unwrap();
        assert!(object.appearance.premium_effect.is_none());
        assert!(object.mtgo.contains_key("PREMIUM_EFFECT"));
    }
}

/// Omit empty appearance objects and preserve unknown source properties on partial records.
#[cfg(feature = "serde")]
#[test]
fn serializes_only_recognized_visual_treatments() {
    let empty = serde_json::to_value(project("").unwrap()).unwrap();
    assert!(empty.get("appearance").is_none());
    let older: FriendlyObject = serde_json::from_value(empty).unwrap();
    assert!(older.appearance.is_empty());

    let card = project(r#"<PREMIUM_EFFECT value="0"/><WATERMARK value="unknown"/>"#).unwrap();
    let json = serde_json::to_value(&card).unwrap();
    assert_eq!(
        json["appearance"],
        serde_json::json!({"premium_effect":{"id":0}})
    );
    assert_eq!(json["mtgo"], serde_json::json!({"WATERMARK":"unknown"}));
    assert_eq!(
        serde_json::from_value::<FriendlyObject>(json).unwrap(),
        card
    );
}
