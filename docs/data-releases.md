# MTGO data releases

The **MTGO card data** workflow checks the live ClickOnce deployment every six
hours, at 00:17, 06:17, 12:17, and 18:17 UTC. It can also be started from the
Actions tab on `main`. GitHub schedules can be delayed; public repositories must
have activity within 60 days for their schedules to remain enabled.

Each check downloads the deployment and application manifests. Each application
version has one data release, tagged `mtgo-data-<application-version>`, for example
`mtgo-data-3.4.159.4708`. If that version already has a published release, the
workflow skips the large CardDataSource download. Manifest hashes are retained
in the export metadata and checksums for provenance and integrity verification.

The workflow uses `cardinalby/git-get-release-action` to look for a published
release with that exact tag before downloading the catalog.

Data releases appear alongside crate releases, with distinct tags. They do not
replace the repository's latest crate release. New snapshots contain:

| Asset | Contents |
| --- | --- |
| `card-data.jsonl.gz` | Gzip-compressed JSON Lines, one resolved digital object per line |
| `card-styles.jsonl.gz` | Named styles with resolved inheritance or an explicit resolution error |
| `digital-object-image-names.jsonl.gz` | Store image filenames and available URLs keyed by catalog ID |
| `animated-avatars.json` | Pretty-printed JSON array of effect-bearing avatar definitions, render status, and WebP provenance |
| `animated-avatars.tar.gz` | Lossless WebP previews, captured textures, client assemblies, decompiled rendering code, and provenance |
| `snapshot.json` | Source provenance, schema version, object count, shared set metadata, and artwork configuration |
| `MTGO.application` | Original deployment-manifest bytes |
| `MTGO.exe.manifest` | Original application-manifest bytes |
| `MTGO.exe.config` | Original client configuration used for artwork URLs |
| `CardStyle.xml` | Original layout declarations used for the style export |
| `DigitalObjectImageNames.xml` | Original ordered rules used for store-image filenames |
| `release-diff.patch` | Unified patch from the previous published data release, when one exists |
| `SHA256SUMS` | SHA-256 checksums for the other assets |

The exporter captures the current deployment and application manifests once per
run and uses those same manifests throughout the export. It checks
declared resource sizes and supported content digests for components, artwork
configuration, auxiliary XML files, and client assemblies, parses the
components, and resolves every object before producing the export. Failed downloads,
integrity checks, parsing, or resolution prevent publication. The workflow uses
`softprops/action-gh-release` to stage assets in a draft and publish after every
upload completes. An interrupted draft is retried on the next run. Published
snapshots are retained without replacement.

## JSON Lines schema version 4

Each [JSON Lines](https://jsonlines.org/) record is one complete JSON object,
including cards, tokens, and products, in ascending numeric ID order.
Records use UTF-8 without a byte-order mark and
end with LF. Newlines inside strings are escaped, so each record stays on one
physical line:

```jsonl
{"id":33914,"name":"Mystical Tutor","name_token":{"id":538254948,"name":"MA_CTOKEN_MYSTICAL_TUTOR"},"artist":"David O’Connor","set":"V09","art_id":1982,"mana_value":1,"colors":["U"],"rarity":"mythic","foil":false,"object_type":"CARD","types":["Instant"],"should_work":true,"appearance":{"frame_style":{"id":3,"name":"Modern"},"watermark":{"id":0,"name":"None"},"premium_effect":{"id":1,"name":"TraditionalFoil"}},"mtgo":{}}
{"id":33915,"name":"Mystical Tutor","name_token":{"id":538254948,"name":"MA_CTOKEN_MYSTICAL_TUTOR"},"artist":"David O’Connor","set":"V09","art_id":1982,"mana_value":1,"colors":["U"],"rarity":"mythic","foil":true,"object_type":"CARD","types":["Instant"],"should_work":true,"appearance":{"frame_style":{"id":3,"name":"Modern"},"watermark":{"id":0,"name":"None"},"premium_effect":{"id":1,"name":"TraditionalFoil"}},"relationships":{"clone_of":33914},"mtgo":{}}
```

The illustrated records are abbreviated. Lookup references and clone inheritance
are resolved before the library's friendly projection assigns these aliases:

| Source property | JSON field | Value |
| --- | --- | --- |
| `CARDNAME_STRING` | `name` | Display name |
| `CARDNAME_TOKEN` | `name_token` | `MagicCardNameToken` symbol and optional unsigned ID |
| `ARTIST_NAME_STRING` | `artist` | Artist text |
| `ARTID` | `art_id` | Unsigned integer |
| `CARDTEXTURE_NUMBER` | `texture_id` | Unsigned integer that identifies this object for texture references |
| `REAL_ORACLETEXT_STRING` | `rules_text` | Original MTGO text |
| `FLAVORTEXT_STRING` | `flavor_text` | Original MTGO text |
| `MANA_COST_STRING` | `mana_cost` | Original MTGO mana notation |
| `CONVERTED_MANA_COST` | `mana_value` | Unsigned integer |
| `CARDSETNAME_STRING` | `set` | Set code, falling back to the source fragment |
| `COLLECTOR_INFO_STRING` | `collector_number` | Text, including values such as `8/15` |
| `COLOR`, `COLOR_IDENTITY` | `colors`, `color_identity` | Arrays of `W`, `U`, `B`, `R`, `G`; `[]` for colorless |
| `RARITY_STATUS` | `rarity` | `basic_land`, `common`, `uncommon`, `rare`, `mythic`, `token`, `bonus`, `promo`, or `play_aid` |
| `IS_FOIL` | `foil` | Boolean; absent means false |
| `DIGITAL_OBJECT_TYPE_CODE_STRING` | `object_type` | MTGO code such as `CARD`, `SUBC`, `TOKN`, or `TCKT` |
| `POWERTOUGHNESS_STRING` | `power_toughness` | Printed text such as `*/1+*` |
| `LOYALTY_STRING` | `loyalty` | Printed text such as `X` |
| `DEFENSE_STRING` | `defense` | Printed text such as `4` |
| `LEVEL_UP`, `LEVEL_UP_COST_STRING`, `LEVEL1_*` through `LEVEL3_*` | `level_up` | Cost and three stages in catalog order |
| `IS_ROOM`, `LEFT_HALF_ATTRIBUTES_LIST`, `RIGHT_HALF_ATTRIBUTES_LIST` | `room` | Left and right doors |
| `PROTOTYPE`, `PROTOTYPE_ATTRIBUTES_LIST` | `prototype` | Alternate cost and characteristics |
| `FLIP_CARD`, `FLIPPED_ATTRIBUTES_LIST` | `flipped` | Characteristics after the card flips |
| `IS_PROMO` | `promo` | Optional boolean |
| `PROMO_LABEL_STRING` | `promo_label` | Original label text, including an explicit empty string |
| `PRINTEDCARDSET_STRING` | `printed_set` | Printed set code, independent of `set` and `source_set` |
| `COMPONENT_NAME_STRING`, `COMPONENT_VERSION_STRING` | `component` | Object with string `name` and optional string `version` |
| `ALT_NAME_STRING` | `alternate_name` | Alternate display name |
| `INTERCHANGEABLE_NAME_STRING` | `interchangeable_name` | Name of an interchangeable card |
| `UNTRADABLE` | `untradable` | Optional boolean |
| `SHOULDWORK` | `should_work` | Optional boolean |
| `STARTING_HAND_SIZE_CHANGE` | `hand_modifier` | Signed integer |
| `STARTING_LIFE_TOTAL_CHANGE` | `life_modifier` | Signed integer |
| `IS_BASICLAND`, `IS_LEGENDARY`, `HAS_SNOW_TYPE`, `IS_ENCHANT_WORLD` | `supertypes` | Basic, Legendary, Snow, World in that order |
| Card type flags | `types` | Ordered array of Magic card types |
| Numbered subtype strings | `subtypes` | Ordered array of display names |
| `COLOR_INDICATOR` | `color_indicator` | Printed colors in WUBRG order |
| `FRAMESTYLE` | `appearance.frame_style` | `CardFrameStyle` ID and optional name |
| `WATERMARK` | `appearance.watermark` | `CardWatermark` ID and optional name |
| `SECURITY_STAMP` | `appearance.security_stamp` | `CardSecurityStamp` ID and optional name |
| `BORDER_COLOR` | `appearance.border_color` | `CardBorderColor` ID and optional name |
| `PREMIUM_EFFECT` | `appearance.premium_effect` | Unsigned `PremiumEffect` ID and optional name |
| `FORM_FACTOR` | `layout.form_factor` | `FormFactor` ID and optional name |
| `TITLE_ICON` | `layout.title_icon` | `TitleIcon` ID and optional name |
| `TEXT_POSITION` | `layout.text_position` | `CardTextPosition` ID and optional name |
| `IS_FRONT_FACE`, `IS_BACK_FACE` | `layout.face` | `"front"` or `"back"` |
| `MODAL_FACE_HINTTEXT_STRING` | `layout.modal_hint` | Text describing the other modal face |
| Clone, face, hidden subcard, split, and meld references | `relationships` | Object with [related catalog IDs](#links-between-objects) |

The exporter omits absent optional fields. Explicit empty text stays empty. A field
with an unfamiliar value or representation remains in `mtgo`, without an invented
normalized value. Every other effective property also stays in `mtgo`, using its
original name. This includes numeric-looking codes such as `"001"`, the separate
engine values `POWER` and `TOUGHNESS`, and unrecognized nested groups. Raw
values remain strings, presence flags serialize as `true`, and groups as objects.
Mana and rules text retain MTGO's formatting; they are not converted to Scryfall
notation or plain Oracle text.

The `name_token.name` field holds MTGO's internal `MA_CTOKEN_*` symbol.
The exporter looks up `name_token.id` in the matching client's
`MagicCardNameToken` enum. If the manifest omits the assembly or the enum
lacks the symbol, only `name_token.name` appears. Printings with different
display names can share a token. Room doors, prototypes, and flipped faces
use their own symbols.

The `types` array lists enabled types in the order Kindred, Artifact,
Enchantment, Land, Creature, Planeswalker, Battle, Instant, Sorcery, Conspiracy,
Dungeon, Plane, Phenomenon, and Vanguard. Each name maps to `IS_` plus the uppercase
name, except for `INSTANT` and `SORCERY`. A presence flag or a positive integer
enables a type. Wall (115) has `"types":["Artifact","Creature"]`. Its token flag
stays in `mtgo`. Products and other objects without enabled types omit `types`.

The same flag rules apply to `supertypes`. Snow-Covered Forest (5927) has
`["Basic","Snow"]` and Dark Depths (24583) has `["Legendary","Snow"]`. Both
have `"types":["Land"]`. The exporter omits empty `supertypes` arrays.

The `subtypes` array reads the `ARTIFACT_TYPE_STRING`, `LAND_TYPE_STRING`,
`CREATURE_TYPE_STRING`, `PLANESWALKER_TYPE_STRING`, `SPELL_TYPE_STRING`,
`BATTLE_TYPE_STRING`, and `SUBTYPE_STRING` families in that order. Kindred objects
put the creature family first. For example, Cloak and Dagger (29022) has
`["Rogue","Equipment"]`. Within each family the exporter reads suffix `0` first,
then `0_1`, `0_2` and so on in numeric order. It skips gaps and omits the array
if no names exist. Empty text, unfamiliar groups and identifiers such as
`CREATURE_TYPEID0_1` stay in `mtgo`.

The printed `color_indicator` comes only from `COLOR_INDICATOR`. It is independent
of the object's `colors` and its `color_identity` for deck construction. Transguild
Courier (24177) has `["W","U","B","R","G"]`. Only `COLOR_COLORLESS` produces
`[]`. A missing or unrecognized indicator omits the field.

The `level_up` object contains the original `cost` string and a `levels` array.
Each stage has integer `power` and `toughness` and the original `rules_text`.
The second and third stages also have an unsigned `counters_needed` value
and a printed `range`. For example, Guul Draz Assassin (36344) costs `1B` to
level up. The second stage has `"counters_needed":2` and `"range":"2-3"`.
If the flag is disabled or the data is incomplete or malformed, the exporter
keeps the original properties in `mtgo`.

For a Room, `room.left` and `room.right` each contain a `name` and their own
`mtgo` map. They can also have `mana_cost`, `mana_value`, `colors` and
`rules_text`. Grand Entryway // Elegant Rotunda (129941) has
`"mana_cost":"1W"` on the left and `"mana_cost":"2W"` on the right.
The exporter leaves the original properties in `mtgo` unless `IS_ROOM` is
enabled and both groups have a text name.

The `prototype` object requires an enabled `PROTOTYPE` flag and a text mana
cost in `PROTOTYPE_ATTRIBUTES_LIST`. Woodcaller Automaton (104554) has
`"mana_cost":"2GG"`, `"mana_value":4`, `"colors":["G"]` and
`"power_toughness":"3/3"` in `prototype`. The engine values `POWER` and
`TOUGHNESS` stay in `prototype.mtgo`.

The `flipped` object requires an enabled `FLIP_CARD` flag and a text name
in `FLIPPED_ATTRIBUTES_LIST`. For example, Bushi Tenderfoot (21205) has
`"name":"Kenzo the Hardhearted"`, `"supertypes":["Legendary"]`,
`"types":["Creature"]` and `"subtypes":["Human","Samurai"]` in `flipped`.
The group has its own `rules_text`. The exporter leaves `POWER` and
`TOUGHNESS` in `flipped.mtgo` and omits `power_toughness` when the group
lacks a printed value.

For `promo`, `untradable`, and `should_work`, a presence flag or a positive integer
means true. Zero and negative integers mean false. The `should_work` field
reports MTGO's own flag. It does not establish format legality or playability.

Both starting modifiers preserve an explicit zero. For example,
Avatar - Grinning Demon has
`"types":["Vanguard"]`, `"hand_modifier":-1`, and `"life_modifier":-2`.

The `promo_label` field is independent of `promo`. For example, Captured by the
Consulate (61629) has `"promo_label":"Story Spotlight 2/5"` and no `promo` flag.

Pooling Venom (26586) has `"component":{"name":"Main Set","version":"001"}`.
The exporter preserves leading zeros and omits `version` when absent.
If the name is missing or is not text, both source fields stay in `mtgo`
when present.

The exporter omits `appearance` or `layout` when that group is empty.
The enum fields in these groups have an integer `id` and an optional string `name`.
The exporter reads the names from the manifest-verified
`Mtgo.Shared.Parser.Attributes.dll` for this client version.
The same ID can have a different name in another client version.
If the enum lacks an ID or the manifest omits the assembly, the object contains
only `id`. The separate `CardStyle.xml` catalog describes layouts and does not
supply these names.

`appearance.frame_style` describes the catalog value before the client applies
rendering overrides. Life from the Loam (23377) has `appearance.watermark`
set to `{"id":14,"name":"GuildGolgari"}`. An explicit watermark of
`{"id":0,"name":"None"}` differs from an absent field.

Karn, the Great Creator (133898) has all five appearance fields.

```json
{
  "appearance": {
    "frame_style": {"id": 34, "name": "PostM15Planeswalker3"},
    "watermark": {"id": 0, "name": "None"},
    "security_stamp": {"id": 1, "name": "OvalFoil"},
    "border_color": {"id": 2, "name": "White"},
    "premium_effect": {"id": 1, "name": "TraditionalFoil"}
  }
}
```

The stamp describes the printed mark. `appearance.premium_effect` describes
the visual effect assigned to a card or avatar. Zero means no effect.
Use `foil` to determine foil status. Both Mystical Tutor printings above
have the `TraditionalFoil` effect, but only 33915 is foil.

Invasion of Ravnica (109794) has three layout fields.

```json
{
  "layout": {
    "form_factor": {"id": 1, "name": "Transform"},
    "title_icon": {"id": 11, "name": "TDFCFront"},
    "face": "front"
  }
}
```

Nethroi, Apex of Death (80905) has only
`"layout":{"text_position":{"id":3,"name":"High"}}`.

The exporter sets `layout.face` when exactly one face flag is enabled. A presence
flag or a positive integer enables a side. Missing flags, zero and negative
integers leave a side disabled. When either flag is malformed or both sides
have the same state, the original fields stay in `mtgo`. Use `relationships`
for links to other faces.

The `layout.modal_hint` field retains MTGO's text about the opposite face.
Emeria's Call (82959) has `"modal_hint":"Land\\n{T}: Add {W}."`.
Its back face, Emeria, Shattered Skyclave (82961), has
`"modal_hint":"Sorcery\\n{4}{W}{W}{W}"`. The browser formats these line breaks
and symbols. The catalog keeps `IS_MODAL_DOUBLE_FACED_CARD` in `mtgo` and
uses `layout.form_factor` for the client's form factor.

`art_url` follows the client's primary artwork selection using the inherited art ID,
effective frame style, and card properties. Some styles provide an artwork crop;
others include a frame. Avatars and playable Vanguard cards use the configured
avatar directory with an `_avatar.jpg` suffix. Missing or zero avatar art IDs
fall back to the object's catalog ID and `c_avatar.jpg`. Texture IDs remain
separate from art IDs. For example, both Mystical Tutor printings above use
art ID 1982. Their texture IDs are 67828 and 67831.
Tokens, play aids, products, and artless styles have no
generated URL.
Constructing a URL does not request the image or guarantee its availability.

`snapshot.json` records `schema_version: 4`, source URLs and digests, the release
tag, object count, and `sets`, a dictionary of source set codes to their `age` and
`kind`. These values retain exact spelling, empty strings, and nulls; `age` is an
opaque source value rather than a calendar year. Records reference shared metadata
by `set`, or by the optional `source_set` when the declaring fragment differs from
the resolved set code. The `artwork` object records `config_url`, `config_sha256`,
and the resolved image `base_url`. Release tags still use only the MTGO version.

New exports also contain an optional `client_data` object describing the auxiliary
JSONL format version, source URLs, raw XML SHA-256 digests, record counts, and
unresolved style count. Older schema-3 snapshots remain valid without these assets.

The optional `animated_avatars` object records its independent `schema_version: 1`,
`definition_count`, `rendered_count`, `missing_count`, `unsupported_count`,
`index_sha256`, `archive_sha256`, and `renderer_version`. Its counters cover the
complete avatar index; the digests bind the JSON index and compressed archive to
the snapshot.
New exports generate both sidecars in the same `export` command before completing
the release files. Older snapshots remain readable without this object.

The format supports streaming through tools such as `jq` without reading a
single enclosing array. For example, `gzip -dc card-data.jsonl.gz | head -n 1`
prints the first object.

### Links between objects

Each `relationships` value identifies a target by its catalog ID. A resolved
`clone_of` replaces `mtgo.CLONE_ID`. Other source references stay in `mtgo`.
The exporter omits individual links with missing or ambiguous targets or
malformed values. It omits `relationships` if no link resolves.

| Field | Source property | How to find the target |
| --- | --- | --- |
| `clone_of` | `CLONE_ID` | Use the immediate base catalog ID, removing an optional `DOC_` prefix |
| `other_face` | `OTHER_FACE` | Match the target’s `texture_id` |
| `hidden_child` | `HIDDEN_SUBCARD_CHILD_CTN` | Match the hidden subcard’s `texture_id` |
| `hidden_parent` | `HIDDEN_SUBCARD_PARENT_CTN` | Match the source card’s `texture_id` |
| `split_faces` | `SPLITCARD0`, `SPLITCARD0_1` | Collect catalog IDs in source order |
| `parent` | `SPLITCARD_PARENTCARD` | Use the catalog ID |
| `other_half` | `SPLITCARD_OTHERCARD` | Use the catalog ID |
| `meld_result` | `MELDED_SIDE` | Match the target’s `texture_id` |
| `meld_a` | `MELD_A_SIDE` | Match the target’s `texture_id` |
| `meld_b` | `MELD_B_SIDE` | Match the target’s `texture_id` |

The foil Mystical Tutor (33915) inherits from 33914. Its `clone_of` is 33914.
For a chain of clones, each link points to the immediate base.

Both Ardenvale Tactician printings (78096 and 78097) reference texture 156196.
Their `hidden_child` is Dizzying Swoop (78098). Its `hidden_parent` is 78096,
even when you follow the link from the foil printing (78097).

Ludevic's Test Subject (42336) references texture 84668, so its
`other_face` is 42334. Stand // Deliver (15023) has `"split_faces":[14947,14949]`.
Brisela (61096), Gisela (61100), and Bruna (61098) each declare the same group.

```json
{"meld_result":61096,"meld_a":61100,"meld_b":61098}
```

These links follow the source even when a foil refers to a nonfoil or a member
of a meld group refers to itself. The browser hides links to the current record.

## Client data JSON Lines schema version 1

These two additional gzip files follow the same UTF-8, LF-terminated JSONL
conventions. Their schema version is `snapshot.json`'s
`client_data.schema_version`, independently of the card catalog's schema 4.
All source and generated assets appear in `SHA256SUMS`.

`card-styles.jsonl.gz` contains every style in exact-name order. A resolved row
has `name`, `status: "resolved"`, and `properties` from the inherited style.
Properties preserve opaque asset/font/color names, explicit empty values, and
the geometry described by [CardStyles](card-styles.md). For example, with
properties abbreviated:

```jsonl
{"name":"Base","status":"resolved","properties":{"frame":"CardFrame Default"}}
{"name":"Child","status":"unresolved","declaration":{"name":"Child","clone_from":"Missing","properties":{}},"error":{"kind":"missing_reference","target_kind":"style","key":"Missing"}}
```

Missing bases and cycles produce unresolved rows with the original declaration
and a typed error. Cycle errors use `kind: "reference_cycle"` and a `chain` array.
They remain visible in the export and its unresolved count. Other parsing or
export failures prevent publication.

`digital-object-image-names.jsonl.gz` contains one row per store-image object,
in numeric catalog-ID order:

```jsonl
{"id":71606,"image_name":"ravnica_remix_booster_a.png","image_url":"https://mtgo.patch.daybreakgames.com/patch/mtg/live/Graphics/Store2/ravnica_remix_booster_a.png"}
```

The client selects this pipeline by the presence of `IS_DIGITALOBJECT`, including
an explicit zero value. Join rows to `card-data.jsonl.gz` by `id`. Filenames use
the object's declaring set, inherited display name, and the ordered rules in
[DigitalObjectImageNames](image-names.md). `image_name: null` means no rule
matched; `""` means the winning rule deliberately produced an empty name. These
values remain distinct.

The exporter builds store image URLs from `store2ArtSubPath` in the verified `MTGO.exe.config`.
It preserves the case of the generated filename and uses HTTPS for the official MTGO artwork host.
It normally sends one HEAD request per distinct filename and writes the final URL to `image_url`.

If the certificate for `mtgo.patch.daybreakgames.com` expires, the exporter warns once and stops sending store image requests for that export.
It keeps earlier results and uses the configured HTTPS URLs for the remaining filenames.
These links can point to unavailable images.
`snapshot.json` reports the number of affected rows in `client_data.unchecked_store_image_count`.
The exporter omits this field when no rows need this fallback.
Each new export tries HTTPS again.

`image_url: null` means that the exporter finds no available image.
This occurs for absent or empty filenames, unconfigured store directories, or HTTP 404 or 410 responses.
Other HTTP errors, certificate errors and network failures stop the export.
Responses without image content also stop the export.
An available URL identifies the image at export time. The CDN can change afterward.
The release contains the URLs, but it does not contain the image bytes.

`image_url` is an optional addition to client data schema version 1.
Older exports omit this field. Consumers must accept its absence and ignore unknown fields.

## Animated avatars schema version 1

`animated-avatars.json` is an ordinary, uncompressed JSON array with one record
per effect-bearing avatar in numeric catalog-ID order. An export without these
avatars contains `[]`. Join records to `card-data.jsonl.gz` by `id`. The index
keeps the numeric `premium_effect` field. The catalog supplies the same ID at
`appearance.premium_effect.id` and the static artwork URL in `art_url`.
Completion metadata and digests remain in `snapshot.json` and
the preserved avatar archive includes the same `animated-avatars.json` file.

The archive's `avatars.json` contains the matching rows from `card-data.jsonl.gz`
as a JSON array in numeric ID order. Each row uses the catalog's schema, even
when you attach previews to a saved schema 3 catalog. For schema 4, read the
effect ID from `appearance.premium_effect.id`. The renderer derives texture paths
from the catalog row. The archive lists captured and missing textures in
`assets.json`.

Each index record has one of these statuses:

| Status | Meaning |
| --- | --- |
| `rendered` | A completed WebP is available at `path` inside the archive, with its `size` and `sha256` |
| `missing` | A required CDN texture returned HTTP 404 or 410 |
| `unsupported` | The client's shader bindings or animation behavior use an unsupported extraction pattern |

Rendered paths use `webp/<catalog-id>.webp`. The archive also preserves captured
regular and mini textures, additional shader textures, original client DLLs,
decompiled C#, extracted pixel-shader bytecode and shared assets, generated SPIR-V
and GLSL, and source/digest provenance. Missing textures and
unsupported definitions remain represented in the index and summary counts.
Network failures other than explicit missing assets, integrity errors, rendering
failures, and codec verification failures prevent publication.

During export, `vkd3d-compiler` translates the captured Direct3D bytecode into
SPIR-V and `spirv-cross` generates desktop GLSL. The source repository contains
no generated client shader files. The archive retains both generated forms,
their input and output hashes, translation commands, and tool versions and
executable hashes. Tool failures prevent publication just like render failures.

Previews use a 256 × 210 canvas sampled at 10 frames per second, with transparency
composited onto opaque black. Lossless animated WebP preserves these rendered RGB
pixels; the encoder's output is decoded to verify every playback interval against
the sampled source frames. Identical frames may be coalesced while retaining their
duration. Original captured textures retain their alpha channels.

Each render records its timing. Effects that start mouse animation use a
deterministic 12-second virtual-pointer loop. Other animation tracks use timings
extracted from the captured client IL, with deterministic zero random phases and
delays. One-shot tracks hold their final value and retrigger when the preview
repeats. These are derived previews of the captured shaders. The original
textures, code, and timing provenance support
re-rendering independently of the preview format.

The [published avatar gallery](https://cmeister2.github.io/mtgoxml/avatars/)
serves smaller quality-90 copies of the lossless release WebPs. Its
[`avatars/index.json`](https://cmeister2.github.io/mtgoxml/avatars/index.json)
retains each release row and adds a `preview` object with the website copy's
content-hashed URL, checksum, size and encoding settings. See
[browser delivery](browser-delivery.md) for the URL contract. Each data release
also retains the complete avatar index and archive so its previews remain
available independently of later site deployments.

The exporter verifies resources against this run's application manifest before
extraction. Structured .NET metadata and IL provide the effect classes, texture
bindings, default constants, and supported animation patterns. Shader and texture
hashes record provenance. Unsupported behavior is preserved with an extraction
diagnostic. Original DLLs and their digests remain in the
archive as provenance. CDN graphics
are mutable and have no version binding in the ClickOnce manifest, so their
recorded SHA-256 digests describe the bytes observed during that export.

## Earlier snapshots

For schema 3 files, use `mtgo.CARDTEXTURE_NUMBER` for `texture_id` and the
[source mapping](#links-between-objects) to resolve links from `mtgo`. The
browser does this automatically. It requires unique textures and a complete
set of targets. If a record includes `relationships`, the browser compares
the exported links with any retained source references. Older records with
both `mtgo.CLONE_ID` and `relationships.clone_of` must identify the same base.

Schema 3 keeps `CARDNAME_TOKEN` in `mtgo`. It also keeps the properties from
`DIGITAL_OBJECT_TYPE_CODE_STRING` through `MODAL_FACE_HINTTEXT_STRING` in
the table above under their original names in `mtgo`.
Schema 4 moves recognized values out of `mtgo` without duplicating them.
For example, read `appearance.frame_style.id` instead of parsing `mtgo.FRAMESTYLE`.
The browser and avatar commands accept both schemas. A fresh export from a
schema 3 capture writes schema 4. The first comparison across this change can
report updates to every catalog record even if the source data stays the same.

Schema version 2 used the same JSONL filename, with records containing `id`, a
repeated source `set` object, and the original property map in `fields`. Schema
version 1 used a single JSON document with an `objects` array in `card-data.json.gz`.
Already published releases retain their original schemas; the scheduled workflow
skips versions that are already published. A schema 1 download can be converted
to the schema 2 record layout locally:

```sh
jq -c '.objects[]' card-data.json > card-data.jsonl
```

## Run the exporter locally

Build the exporter from the repository root.

```sh
cargo build --locked --release -p mtgoxml-export --target-dir target
```

Complete avatar export requires Linux x86-64, a C compiler, headless EGL/OpenGL
3.3, vkd3d 2.1, and SPIRV-Cross. Follow the
[avatar rendering setup](development.md#avatar-rendering) before running `export`.

```sh
target/release/mtgoxml-export probe /tmp/mtgo-snapshot
target/release/mtgoxml-export export /tmp/mtgo-snapshot
gzip -dc /tmp/mtgo-snapshot/card-data.jsonl.gz > /tmp/card-data.jsonl
```

The `probe` command downloads manifests; `export` downloads the full CardDataSource
dataset, which exceeds 100 MiB, and the avatar resources. It also downloads a
digest-pinned native Linux x86-64 ILSpy helper for C# and resource extraction.
The Rust exporter handles capture, rendering, and WebP encoding; it requires no
Python or .NET runtime and does not execute MTGO. Local export does not publish a
release. The executable writes checksums and release notes for the release
action. The Actions workflow uses the repository's `GITHUB_TOKEN` with
`contents: write`; no additional secret is needed.

To generate the three compressed JSON Lines files without avatar assets, use `export-jsonl` after `probe`:

```sh
target/release/mtgoxml-export probe /tmp/mtgo-snapshot
target/release/mtgoxml-export export-jsonl /tmp/mtgo-snapshot
```

This command retains source manifests, configuration, auxiliary XML, completion metadata, and checksums.
It needs no avatar rendering tools and publishes no release.

## Preview release notes

Edit [the release notes template](../templates/release-notes.md.j2) with Jinja2 syntax.
Preview it with `snapshot.json` from a completed export in `target/current`.

```sh
target/release/mtgoxml-export release-notes target/current \
  --template templates/release-notes.md.j2
```

The command prints Markdown. It reads the template from disk each time.
Without `--template`, the command uses the template built into the exporter.
The template receives the export metadata as `snapshot`.

Print an example from dummy data with this test.

```sh
cargo test --locked -p mtgoxml-export --test release_notes preview_release_notes -- --nocapture
```

## Download a published release

Pass the GitHub release tag and a destination directory to `download`.
Use a new directory or an empty one.
The exporter downloads comparison files in parallel over HTTP and prints the release tag.

```sh
target/release/mtgoxml-export download mtgo-data-3.4.161.4719 target/published
```

Use `latest` in place of a tag to select the most recently published data release.
Use `--repo OWNER/REPO` to select another GitHub repository.
Use `--all-assets` to download the full release, including the avatar archive.
For a private repository, set `GITHUB_TOKEN` to a token with read access.

## Compare a release with a local export

Download the files below from the release tag you want to compare.
Use `target/current` for the directory from `export` or `export-jsonl`.
Run these commands from the repository root.

```sh
target/release/mtgoxml-export download mtgo-data-3.4.160.4718 target/baseline
target/release/mtgoxml-export diff target/baseline target/current \
  target/release-diff.patch > target/diff-summary.json
target/release/mtgoxml-export release-notes target/current \
  --template templates/release-notes.md.j2 --comparison target/diff-summary.json
```

Open `target/release-diff.patch` in a text editor or diff viewer.
The `diff` command writes the patch to the specified file and prints counts as JSON.
The template receives that summary as `comparison` when you pass `--comparison`.

The patch compares catalog and store image records by ID and card styles by name.
It uses the decompressed JSON Lines files for catalog schemas 2, 3, and 4.
If a schema changes, the diff can report updates due to the new layout.
The patch also covers snapshot metadata and available UTF-8 source files.
To apply it, decompress the JSON Lines files in a copy of the baseline first.
Use `patch --binary -p1` from that directory, or pass `--unidiff-zero` to `git apply`.

For a new release, the workflow uses the most recently published `mtgo-data-*` release as its baseline.
It adds the summary to the release notes and attaches `release-diff.patch`.

The JSONL artifacts job also compares the current export with the previous published release.
It applies the patch to the baseline and compares the JSON Lines files and `snapshot.json` byte for byte.
The CI artifact includes the patch and notes when the job finds a baseline.

## Add avatar assets locally

To add avatar assets to an older completed local export, use its saved manifest
and catalog through the native attachment command:

```sh
target/release/mtgoxml-export avatars /tmp/mtgo-snapshot
```

This updates the local export's avatar metadata and checksums. Already published
releases retain their original assets.
