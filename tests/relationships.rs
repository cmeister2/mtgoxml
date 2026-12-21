//! Relationship namespaces, variant targets and partial catalog behavior.

use std::fmt::Write;

use mtgoxml::Deployment;
use mtgoxml::carddata::{
    CardDataFile, CardDatabase, FriendlyValue, RelationshipIndex, Relationships,
};

/// Load small sets of source fields into a synthetic snapshot without network I/O.
fn database(objects: &[(u64, &str)]) -> CardDatabase {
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
    let mut xml = String::from(r#"<CardSet id="TEST">"#);
    for (id, fields) in objects {
        write!(
            xml,
            r#"<DigitalObject DigitalObjectCatalogID="DOC_{id}">{fields}</DigitalObject>"#
        )
        .unwrap();
    }
    xml.push_str("</CardSet>");
    let set = CardDataFile::parse(&xml).unwrap();
    database.insert(&application, set).unwrap();
    database
}

/// Clone links point to the immediate base, even through a chain of overrides.
#[test]
fn clone_links_replace_only_resolved_source_references() {
    let db = database(&[
        (1, ""),
        (2, r#"<CLONE_ID value="1"/>"#),
        (
            3,
            r#"<CLONE_ID value="DOC_2"/><CARDTEXTURE_NUMBER value="2"/>"#,
        ),
    ]);
    let index = RelationshipIndex::from_database(&db).unwrap();
    assert!(index.resolve(&db.object(1).unwrap()).is_empty());
    let source = db.object(3).unwrap();
    let card = source.friendly_with_relationships(&index).unwrap();
    assert_eq!(card.relationships.clone_of, Some(2));
    assert!(!card.mtgo.contains_key("CLONE_ID"));

    let plain = source.friendly().unwrap();
    assert_eq!(plain.mtgo["CLONE_ID"], FriendlyValue::Text("DOC_2".into()));
    let partial = RelationshipIndex::default();
    assert_eq!(source.friendly_with_relationships(&partial).unwrap(), plain);
}

/// Both foil printings inherit references to the nonfoil card or subcard.
#[test]
fn hidden_subcards_follow_texture_numbers_in_each_direction() {
    let db = database(&[
        (
            78096,
            r#"<CARDTEXTURE_NUMBER value="156192"/><HIDDEN_SUBCARD_CHILD_CTN value="156196"/>"#,
        ),
        (
            78097,
            r#"<CLONE_ID value="78096"/><IS_FOIL/><CARDTEXTURE_NUMBER value="156195"/>"#,
        ),
        (
            78098,
            r#"<CARDTEXTURE_NUMBER value="156196"/><HIDDEN_SUBCARD_PARENT_CTN value="156192"/>"#,
        ),
        (
            78099,
            r#"<CLONE_ID value="78098"/><IS_FOIL/><CARDTEXTURE_NUMBER value="156199"/>"#,
        ),
        (156196, ""),
    ]);
    let index = RelationshipIndex::from_database(&db).unwrap();
    for (id, child, parent) in [
        (78096, Some(78098), None),
        (78097, Some(78098), None),
        (78098, None, Some(78096)),
        (78099, None, Some(78096)),
    ] {
        // Check both links so a reverse reference cannot appear on the wrong printing.
        let object = db.object(id).unwrap();
        let card = object.friendly_with_relationships(&index).unwrap();
        assert_eq!(card.relationships.hidden_child, child);
        assert_eq!(card.relationships.hidden_parent, parent);
        let mut expected = object.friendly().unwrap().mtgo;
        expected.remove("CLONE_ID");
        assert_eq!(card.mtgo, expected);
    }
}

/// Ludevic's faces point to textures, including the nonfoil target of a foil clone.
#[test]
fn resolves_reciprocal_faces_by_texture_even_when_catalog_ids_collide() {
    let db = database(&[
        (
            42334,
            r#"<CARDTEXTURE_NUMBER value="84668"/><OTHER_FACE value="84672"/>"#,
        ),
        (
            42336,
            r#"<CARDTEXTURE_NUMBER value="84672"/><OTHER_FACE value="84668"/>"#,
        ),
        (
            42337,
            r#"<CLONE_ID value="42336"/><IS_FOIL/><CARDTEXTURE_NUMBER value="84675"/>"#,
        ),
        (84668, ""),
    ]);
    let index = RelationshipIndex::from_database(&db).unwrap();
    assert_eq!(
        index.resolve(&db.object(42334).unwrap()).other_face,
        Some(42336)
    );
    assert_eq!(
        index.resolve(&db.object(42336).unwrap()).other_face,
        Some(42334)
    );
    let foil = db
        .object(42337)
        .unwrap()
        .friendly_with_relationships(&index)
        .unwrap();
    assert!(foil.foil);
    assert_eq!(foil.relationships.other_face, Some(42334));
    assert_eq!(foil.mtgo["OTHER_FACE"], FriendlyValue::Text("84668".into()));
}

/// Stand // Deliver has ordered catalog references in both directions.
#[test]
fn split_components_point_to_the_parent_and_one_another() {
    let db = database(&[
        (
            15023,
            r#"<SPLITCARD0 value="14947"/><SPLITCARD0_1 value="14949"/>"#,
        ),
        (
            14947,
            r#"<SPLITCARD_PARENTCARD value="15023"/><SPLITCARD_OTHERCARD value="14949"/>"#,
        ),
        (
            14949,
            r#"<SPLITCARD_PARENTCARD value="15023"/><SPLITCARD_OTHERCARD value="14947"/>"#,
        ),
        (42, r#"<CARDTEXTURE_NUMBER value="14947"/>"#),
    ]);
    let index = RelationshipIndex::from_database(&db).unwrap();
    assert_eq!(
        index.resolve(&db.object(15023).unwrap()).split_faces,
        [14947, 14949]
    );
    for (id, other) in [(14947, 14949), (14949, 14947)] {
        // Both component records carry their own explicit reverse references.
        let links = index.resolve(&db.object(id).unwrap());
        assert_eq!(links.parent, Some(15023));
        assert_eq!(links.other_half, Some(other));
    }
}

/// Every member declares Brisela as the result and Gisela and Bruna as A and B.
#[test]
fn meld_roles_follow_the_source_on_all_three_members_and_foils() {
    let group = r#"<MELDED_SIDE value="122192"/><MELD_A_SIDE value="122200"/><MELD_B_SIDE value="122196"/>"#;
    let db = database(&[
        (
            61096,
            &format!(r#"<CARDTEXTURE_NUMBER value="122192"/>{group}"#),
        ),
        (
            61098,
            &format!(r#"<CARDTEXTURE_NUMBER value="122196"/>{group}"#),
        ),
        (
            61100,
            &format!(r#"<CARDTEXTURE_NUMBER value="122200"/>{group}"#),
        ),
        (
            61097,
            r#"<CLONE_ID value="61096"/><IS_FOIL/><CARDTEXTURE_NUMBER value="122195"/>"#,
        ),
    ]);
    let index = RelationshipIndex::from_database(&db).unwrap();
    let expected = Relationships {
        meld_result: Some(61096),
        meld_a: Some(61100),
        meld_b: Some(61098),
        ..Relationships::default()
    };
    for object in db.objects() {
        let object = object.unwrap();
        let mut links = index.resolve(&object);
        assert_eq!(
            links.clone_of.take(),
            (object.id() == 61097).then_some(61096)
        );
        assert_eq!(links, expected);
    }
}

/// Missing, malformed and ambiguous references cannot suppress independent links.
#[test]
fn partial_catalog_preserves_unresolved_properties_without_guessing() {
    let db = database(&[
        (
            1,
            r#"<OTHER_FACE value="22"/><SPLITCARD0 value="99"/><SPLITCARD0_1 value="2"/>
            <HIDDEN_SUBCARD_CHILD_CTN value="22"/><HIDDEN_SUBCARD_PARENT_CTN value="404"/>
            <MELDED_SIDE value="404"/><MELD_A_SIDE value="+22"/><MELD_B_SIDE/>"#,
        ),
        (2, r#"<CARDTEXTURE_NUMBER value="22"/>"#),
        (3, r#"<CARDTEXTURE_NUMBER value="22"/>"#),
        (404, r#"<CARDTEXTURE_NUMBER value="99"/>"#),
    ]);
    let index = RelationshipIndex::from_database(&db).unwrap();
    let source = db.object(1).unwrap();
    let projected = source.friendly_with_relationships(&index).unwrap();
    assert_eq!(
        projected.relationships,
        Relationships {
            split_faces: vec![2],
            ..Relationships::default()
        }
    );
    assert_eq!(projected.mtgo, source.friendly().unwrap().mtgo);
    assert_eq!(projected.mtgo.len(), 8);
    assert!(index.resolve(&db.object(2).unwrap()).is_empty());
}

/// A complete consumer gets field-specific diagnostics and can attach navigation metadata.
#[test]
fn strict_resolution_reports_missing_and_ambiguous_targets() {
    let mut index = RelationshipIndex::default();
    assert_eq!(index.insert(2, Some(22)), None);
    assert_eq!(index.insert(3, Some(22)), Some(2));
    assert_eq!(index.insert(4, Some(44)), None);
    let resolve = |field: &str, value| {
        index.resolve_strict(1, |key| Ok::<_, String>((key == field).then_some(value)))
    };
    assert!(
        resolve("OTHER_FACE", 22)
            .unwrap_err()
            .contains("ambiguous OTHER_FACE texture 22")
    );
    assert!(
        resolve("SPLITCARD_PARENTCARD", 44)
            .unwrap_err()
            .contains("missing SPLITCARD_PARENTCARD catalog ID 44")
    );
    let links = resolve("MELD_B_SIDE", 44).unwrap();
    let mapped = links
        .try_map(|id| Ok::<_, String>(format!("DOC_{id}")))
        .unwrap();
    assert_eq!(mapped.meld_b.as_deref(), Some("DOC_4"));
}

/// JSONL omits unpopulated fields and accepts records predating the relationship index.
#[cfg(feature = "serde")]
#[test]
fn sparse_jsonl_round_trips_and_older_records_default_to_no_links() {
    use mtgoxml::FriendlyObject;
    use serde_json::json;
    let db = database(&[
        (1, r#"<OTHER_FACE value="22"/>"#),
        (2, r#"<CARDTEXTURE_NUMBER value="22"/>"#),
    ]);
    let index = RelationshipIndex::from_database(&db).unwrap();
    let record = db
        .object(1)
        .unwrap()
        .friendly_with_relationships(&index)
        .unwrap();
    let mut wire = serde_json::to_value(&record).unwrap();
    assert_eq!(wire["relationships"], json!({"other_face":2}));
    assert_eq!(wire["mtgo"]["OTHER_FACE"], "22");
    assert_eq!(
        serde_json::from_value::<FriendlyObject>(wire.clone()).unwrap(),
        record
    );
    wire.as_object_mut().unwrap().remove("relationships");
    let older: FriendlyObject = serde_json::from_value(wire.clone()).unwrap();
    assert!(older.relationships.is_empty());
    assert_eq!(serde_json::to_value(older).unwrap(), wire);
}
