Parse CardDataSource components and resolve their relationships into digital
objects. Keep the raw records when inspecting unfamiliar properties or loading
only part of a dataset.

## Files and records

MTGO splits this data across `client_*.xml` set fragments and shared lookup
tables. A set may have both a card file and a `_DO.xml` fragment for associated
products. The master XML assembles components using external entities, but the
ClickOnce manifest already lists the individual files.

`CardDataFile` distinguishes `Set` and `Lookup`. Set fragments contain
`DigitalObject` records keyed by numeric catalog ID; lookup tables map opaque
IDs to text. Not every object is a card: tokens, boosters, decks, and containers
share the same namespace.

Properties preserve their XML representation:

| XML | `FieldValue` |
| --- | --- |
| `<CARDNAME_STRING id="name"/>` | `Reference` into the named lookup table |
| `<CARDTEXTURE_NUMBER value="67831"/>` | `Literal`, including an explicitly empty string |
| `<IS_FOIL/>` | A presence `Flag` |
| `<PROTOTYPE_ATTRIBUTES_LIST>...</PROTOTYPE_ATTRIBUTES_LIST>` | Nested `Fields` |

Unknown property names survive parsing. Lookup IDs are matched by table name
and exact ID, never by row position. Text retains MTGO's formatting and mana
syntax after XML decoding; rendering and normalization are left to callers.

## Building a database

Create a database from an application snapshot, then insert parsed components
in any order. Validation is explicit so a partial dataset can be assembled first.

```
use mtgoxml::{Deployment, LIVE_DEPLOYMENT_URL, carddata::CardDataFile};

let application = Deployment::from_bytes(
    LIVE_DEPLOYMENT_URL,
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/live/MTGO.application")),
)?.with_application_bytes(
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/live/MTGO.exe.manifest")),
)?;
let mut database = application.card_database();

database.insert(&application, CardDataFile::parse(r#"
    <CARDNAME_STRING_ITEMS>
      <CARDNAME_STRING_ITEM id="name">Example</CARDNAME_STRING_ITEM>
    </CARDNAME_STRING_ITEMS>"#,
)?)?;
database.insert(&application, CardDataFile::parse(r#"
    <CardSet id="EXAMPLE">
      <DigitalObject DigitalObjectCatalogID="DOC_1">
        <CARDNAME_STRING id="name"/><DIGITAL_OBJECT_TYPE_CODE_STRING value="CARD"/>
      </DigitalObject>
      <DigitalObject DigitalObjectCatalogID="DOC_2">
        <CLONE_ID value="1"/><IS_FOIL/>
      </DigitalObject>
    </CardSet>"#,
)?)?;

database.validate()?;
let card = database.card(2)?;
assert_eq!(card.name(), Some("Example"));
assert!(card.is_foil()?);
# Ok::<(), Box<dyn std::error::Error>>(())
```

For saved files, use `CardDataFile::from_reader(std::fs::File::open(path)?)`.
Insert all needed lookup tables and clone bases before calling `validate()`.
Multiple fragments with the same set ID are allowed; duplicate object IDs or
lookup-table names are rejected without changing existing records.

## Resolved views

`CardDatabase::object(id)` returns any resolved digital object.
`CardDatabase::card(id)` requires MTGO's `CARD` object-type code and returns a
`CardView`. Both expose names, rules text, set codes, mana costs, colors, rarity,
foil status, and arbitrary fields.

Resolution follows `CLONE_ID` ancestry iteratively and joins the effective
lookup references. Missing bases or lookup entries and clone cycles are errors.
Child properties replace inherited properties, including empty strings and
whole nested groups. Groups are not merged field by field.

Nested fields retain structures for flipped faces, split cards, prototype costs,
prepared spells, and dungeon states, with their own references resolved.
`field_ref()` borrows a resolved value; `field()` clones it, including a nested
group. `fields()` exposes all resolved properties. Absence, empty text, presence
flags, and groups stay distinct.

Use `object.raw()` for the original child record, `object.set()` for its declaring
fragment, or `database.raw_object(id)` to skip resolution entirely.

## Friendly views and artwork

[`ResolvedObject::friendly`] creates an owned [`FriendlyObject`] with readable
names such as `name`, `artist`, and `rules_text`. It normalizes recognized art IDs,
mana values, colors, rarities, and flags. The `mtgo` map retains unpromoted
fields and unfamiliar values, including nested groups and numeric-looking text.
The projection makes no network requests.

The optional [`NameToken`] holds the `MA_CTOKEN_*` symbol from `CARDNAME_TOKEN`.
The exporter adds its unsigned ID when the matching client defines the symbol.
Printings with different display names can share a token. Each [`FaceAttributes`]
group uses its own token.

The `object_type` field contains the original MTGO code, such as `CARD` or `TCKT`.
The `types` list contains the enabled [`CardType`] values in declaration order.
For example, an artifact creature token has both `Artifact` and `Creature`.
Objects without recognized type flags have an empty list. The `supertypes` list
uses [`Supertype`] values in the order Basic, Legendary, Snow, and World.
Each list depends only on its own effective flags.

The `subtypes` list contains the nonempty display strings in numeric order within
each family. Artifact and land subtypes precede creature subtypes, except that
Kindred objects list creature subtypes first. Planeswalker, spell, battle, and
generic subtypes follow. Engine identifiers stay in `mtgo`.

Printed statistics (`power_toughness`, `loyalty`, and `defense`) preserve text
such as `*/1+*` and `X`. The fields `printed_set`, `alternate_name`, and
`interchangeable_name` keep the printing details separate from `set` and `name`.

[`LevelUp`] groups the level up cost and three [`Level`] values. The first
stage has no counter threshold or printed range. Empty rules text stays
empty. The level up fields stay in `mtgo` unless the ability is enabled and
the cost and all three stages can be read.

[`Room`] contains a left door and a right door. Each door has its own
[`FaceAttributes`] with no separate catalog ID. Each group's `mtgo` map
keeps its own unrecognized fields and values.

The optional `prototype` uses [`FaceAttributes`] for the alternate mana cost
and characteristics. The printed `power_toughness` comes from the group's
own `POWERTOUGHNESS_STRING`.

The optional `flipped` uses [`FaceAttributes`] for the card's characteristics
after it flips. The group supplies its own name, rules text and type lists.
A flip stays on the same catalog object.

The optional [`Component`] groups the catalog component name and version.
A version such as `001` stays as text. A version without a text name stays
in `mtgo`.

The optional `color_indicator` list records only the printed `COLOR_INDICATOR`.
An explicit colorless indicator gives an empty list. An absent or unrecognized
indicator gives `None`, even when `colors` or `color_identity` is present.

The optional `promo`, `untradable`, and `should_work` flags accept a presence flag
or a signed integer. A presence flag or a positive integer means true.
Zero and negative integers mean false. An absent flag stays absent.
The signed `hand_modifier` and `life_modifier`
fields distinguish an explicit zero from a missing value.

[`Appearance`] groups `frame_style`, `watermark`, `security_stamp`, `border_color`,
and `premium_effect`. [`Layout`] groups `form_factor`, `title_icon`, `text_position`,
`face`, and `modal_hint`. Each field is independent. For example, a title icon
can appear without a form factor. JSON omits each group when it is empty.

For appearance and layout enums, the library supplies the ID. The exporter adds the name
when the matching client defines it.
The same ID can mean different things in different client versions.

The optional [`CardFace`] in `layout.face` serializes as `"front"` or `"back"`.
Exactly one of `IS_FRONT_FACE` and `IS_BACK_FACE` must be enabled. The original
fields stay in `mtgo` when either is malformed or both are enabled or disabled.
Other-face links are independent of these flags.

The optional `layout.modal_hint` preserves `MODAL_FACE_HINTTEXT_STRING` exactly,
including mana symbols, line break markers and empty text. The separate
`IS_MODAL_DOUBLE_FACED_CARD` flag stays in `mtgo`.

`appearance.frame_style` records the original `FRAMESTYLE` ID before the client
applies rendering overrides. An explicit `appearance.watermark` ID of zero
means no watermark. A missing property leaves the field absent.

[`PremiumEffect`] holds the unsigned `PREMIUM_EFFECT` ID used by cards and
avatars. Zero means no effect. The other appearance and layout IDs are signed.
Use `foil` to determine whether a printing is foil.

[`CardDatabase::set_metadata`] collects the source `age` and `kind` once per set
code. It rejects conflicting fragments rather than choosing one silently. A
friendly object's optional `source_set` identifies a different declaring fragment;
use `source_set` when present, otherwise `set`, to look up shared metadata.

With the optional `serde` feature, friendly objects serialize directly to their
JSON representation, independently of HTTP support. See the repository's
[export schema](https://github.com/cmeister2/mtgoxml/blob/main/docs/data-releases.md)
for property mappings and migration details.

[`crate::ArtworkResolver`] reads the artwork CDN root from client configuration.
Its `for_object` method resolves primary artwork URLs from supported objects,
including inherited art IDs and avatar/Vanguard image locations, without
downloading images. Enable `http` to use `Client::load_artwork` to fetch that
configuration separately from card data.

## Links between objects

Build a [`RelationshipIndex`] once per database. For each object, call
[`ResolvedObject::friendly_with_relationships`] to include links in its friendly
view, or [`RelationshipIndex::resolve`] for the links alone. The ordinary
[`ResolvedObject::friendly`] method leaves the links empty.

```rust
use mtgoxml::{CardDatabase, carddata::{Error, RelationshipIndex}};

fn show_faces(database: &CardDatabase) -> Result<(), Error> {
    let index = RelationshipIndex::from_database(database)?;
    for object in database.objects() {
        let card = object?.friendly_with_relationships(&index)?;
        if let Some(other) = card.relationships.other_face {
            println!("{} links to {other}", card.id);
        }
    }
    Ok(())
}
```

All targets in [`Relationships`] are catalog IDs. The `clone_of` field points
to the immediate base named by `CLONE_ID`. The `hidden_child` and `hidden_parent`
links resolve texture numbers independently. A foil can point to a nonfoil
subcard whose parent is also nonfoil.

A partial database must include the clone bases and lookup tables for the
objects it loads. It can omit other link targets. The index skips missing
targets, malformed references, and ambiguous textures. Rebuild the index after
you add more records.

[`ResolvedObject::friendly_with_relationships`] removes `CLONE_ID` from `mtgo`
only when `clone_of` resolves. [`ResolvedObject::friendly`] keeps `CLONE_ID`.
Other source references stay in `mtgo` in both views.

## Parsing limits and provenance

Byte input accepts UTF-8 with an optional BOM. `ParseOptions` defaults to 16 MiB
and 250,000 XML nodes per component; named property groups are limited to 64
levels. The parser rejects duplicate keys, ambiguous properties, unsupported
structure, and DTD declarations. The published DTD is not enforced as a complete
schema, and external entities are never expanded.

A database records its application's manifest URL and identity. Supplying
another application context to `insert` returns `SourceMismatch`. This records
the caller's source context; externally supplied bytes and manifest signatures
or payload hashes are not verified. Cache files with their application snapshot
to avoid mixing versions.

To validate a saved dataset, pass a directory containing component basenames:

```sh
cargo run --locked --example database -- DEPLOYMENT_URL MTGO.application MTGO.exe.manifest CardDataSource 33915
```
