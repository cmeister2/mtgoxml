//! Catalog links derived from the distinct MTGO texture and catalog ID spaces.

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;

use super::friendly::parse_unsigned;
use super::{CardDatabase, CatalogId, Error, FriendlyObject, ResolvedObject};

/// Known relationships for one object, expressed as catalog IDs by default.
///
/// Links follow the exact source references, including foil objects pointing to
/// nonfoil objects. The three meld fields describe the same group on each member,
/// so one target may be the object itself. No reverse links are synthesized.
/// A resolved `clone_of` replaces `CLONE_ID` in the friendly view. Other source
/// references remain in [`FriendlyObject::mtgo`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Relationships<T = CatalogId> {
    /// Immediate catalog object inherited through `CLONE_ID`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub clone_of: Option<T>,
    /// Opposite face, resolved through the `OTHER_FACE` texture number.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub other_face: Option<T>,
    /// Hidden subcard targeted by `HIDDEN_SUBCARD_CHILD_CTN` (a texture number).
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub hidden_child: Option<T>,
    /// Source card targeted by `HIDDEN_SUBCARD_PARENT_CTN` (a texture number).
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub hidden_parent: Option<T>,
    /// Available split components in source order (`SPLITCARD0`, `SPLITCARD0_1`).
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub split_faces: Vec<T>,
    /// Whole split card referenced by `SPLITCARD_PARENTCARD`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub parent: Option<T>,
    /// Companion split component referenced by `SPLITCARD_OTHERCARD`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub other_half: Option<T>,
    /// Melded object, resolved through the `MELDED_SIDE` texture number.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub meld_result: Option<T>,
    /// First meld component, resolved through the `MELD_A_SIDE` texture number.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub meld_a: Option<T>,
    /// Second meld component, resolved through the `MELD_B_SIDE` texture number.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub meld_b: Option<T>,
}

impl<T> Relationships<T> {
    /// Whether there are no resolved targets of any kind.
    pub fn is_empty(&self) -> bool {
        self.clone_of.is_none()
            && self.other_face.is_none()
            && self.hidden_child.is_none()
            && self.hidden_parent.is_none()
            && self.split_faces.is_empty()
            && self.parent.is_none()
            && self.other_half.is_none()
            && self.meld_result.is_none()
            && self.meld_a.is_none()
            && self.meld_b.is_none()
    }

    /// Attach metadata to each target while preserving its role and order.
    ///
    /// # Errors
    /// Returns the first error from the target conversion.
    pub fn try_map<U, E>(
        self,
        mut f: impl FnMut(T) -> Result<U, E>,
    ) -> Result<Relationships<U>, E> {
        Ok(Relationships {
            clone_of: self.clone_of.map(&mut f).transpose()?,
            other_face: self.other_face.map(&mut f).transpose()?,
            hidden_child: self.hidden_child.map(&mut f).transpose()?,
            hidden_parent: self.hidden_parent.map(&mut f).transpose()?,
            split_faces: self
                .split_faces
                .into_iter()
                .map(&mut f)
                .collect::<Result<_, _>>()?,
            parent: self.parent.map(&mut f).transpose()?,
            other_half: self.other_half.map(&mut f).transpose()?,
            meld_result: self.meld_result.map(&mut f).transpose()?,
            meld_a: self.meld_a.map(&mut f).transpose()?,
            meld_b: self.meld_b.map(f).transpose()?,
        })
    }
}

/// The identifier space used by a relationship property.
#[derive(Clone, Copy)]
enum Namespace {
    /// A direct digital-object catalog ID.
    Catalog,
    /// A number assigned by `CARDTEXTURE_NUMBER`.
    Texture,
}

impl Relationships {
    /// Assign each source property its namespace once for both resolution modes.
    fn read<E>(
        mut target: impl FnMut(&'static str, Namespace) -> Result<Option<CatalogId>, E>,
    ) -> Result<Self, E> {
        use Namespace::{Catalog, Texture};
        Ok(Self {
            clone_of: target("CLONE_ID", Catalog)?,
            other_face: target("OTHER_FACE", Texture)?,
            hidden_child: target("HIDDEN_SUBCARD_CHILD_CTN", Texture)?,
            hidden_parent: target("HIDDEN_SUBCARD_PARENT_CTN", Texture)?,
            split_faces: [
                target("SPLITCARD0", Catalog)?,
                target("SPLITCARD0_1", Catalog)?,
            ]
            .into_iter()
            .flatten()
            .collect(),
            parent: target("SPLITCARD_PARENTCARD", Catalog)?,
            other_half: target("SPLITCARD_OTHERCARD", Catalog)?,
            meld_result: target("MELDED_SIDE", Texture)?,
            meld_a: target("MELD_A_SIDE", Texture)?,
            meld_b: target("MELD_B_SIDE", Texture)?,
        })
    }
}

/// Catalog IDs and texture ownership for one complete or partial snapshot.
///
/// Build once with [`Self::from_database`] or register each catalog record with
/// [`Self::insert`] before resolving links. Rebuild after changing the database.
#[derive(Debug, Default)]
pub struct RelationshipIndex {
    /// Digital objects available for direct references.
    ids: BTreeSet<CatalogId>,
    /// First owner of each declared texture number.
    textures: BTreeMap<u64, CatalogId>,
    /// Textures claimed by multiple objects cannot identify a unique target.
    ambiguous: BTreeSet<u64>,
}

impl RelationshipIndex {
    /// Index the loaded objects, including inherited texture properties.
    ///
    /// Objects with absent or malformed textures are still catalog targets.
    /// Missing relationship targets and shared textures are allowed.
    ///
    /// # Errors
    /// Returns [`CardDatabase::object`] errors for unresolved clone ancestry or
    /// lookup tables in the loaded objects.
    pub fn from_database(database: &CardDatabase) -> Result<Self, Error> {
        let mut index = Self::default();
        for object in database.objects() {
            // Use the effective texture after any clone overrides.
            let object = object?;
            let texture = object.text("CARDTEXTURE_NUMBER").and_then(parse_unsigned);
            index.insert(object.id(), texture);
        }
        Ok(index)
    }

    /// Register one catalog ID with its optional `CARDTEXTURE_NUMBER`.
    ///
    /// If another ID already owns this texture, return its ID and mark the
    /// texture ambiguous. Both IDs remain usable for direct catalog references.
    pub fn insert(&mut self, id: CatalogId, texture: Option<u64>) -> Option<CatalogId> {
        self.ids.insert(id);
        let texture = texture?;
        let first = *self.textures.entry(texture).or_insert(id);
        if first == id {
            return None;
        }
        self.ambiguous.insert(texture);
        Some(first)
    }

    /// Resolve available links without guessing missing or ambiguous targets.
    ///
    /// Malformed values and unavailable targets only affect their own links.
    /// All original properties remain accessible through [`ResolvedObject::fields`].
    pub fn resolve(&self, object: &ResolvedObject<'_>) -> Relationships {
        let Ok(links) = Relationships::read(|field, namespace| {
            Ok::<_, Infallible>(
                object
                    .text(field)
                    .and_then(|text| match field {
                        // Match the clone ancestry parser, including DOC_ prefixes.
                        "CLONE_ID" => text.strip_prefix("DOC_").unwrap_or(text).parse().ok(),
                        _ => parse_unsigned(text),
                    })
                    .and_then(|value| self.lookup(namespace, value)),
            )
        });
        links
    }

    /// Resolve a complete record using a reader for its numeric MTGO fields.
    ///
    /// The reader receives property names and returns `Ok(None)` for absent
    /// properties. Use this for consumers that require every supplied reference
    /// to resolve, such as a browser built from a complete JSONL snapshot.
    ///
    /// # Errors
    /// Propagates reader errors. Returns a diagnostic converted to `E` for the
    /// first missing or ambiguous target, identifying its source object and field.
    pub fn resolve_strict<E: From<String>>(
        &self,
        id: CatalogId,
        mut reference: impl FnMut(&'static str) -> Result<Option<u64>, E>,
    ) -> Result<Relationships, E> {
        Relationships::read(|field, namespace| {
            let Some(value) = reference(field)? else {
                return Ok(None);
            };
            self.lookup(namespace, value).map(Some).ok_or_else(|| {
                let (reason, kind) = match namespace {
                    Namespace::Catalog => ("missing", "catalog ID"),
                    Namespace::Texture if self.ambiguous.contains(&value) => {
                        ("ambiguous", "texture")
                    }
                    Namespace::Texture => ("missing", "texture"),
                };
                format!("object {id} has {reason} {field} {kind} {value}").into()
            })
        })
    }

    /// Never fall back to a coincidentally equal number in another namespace.
    fn lookup(&self, namespace: Namespace, value: u64) -> Option<CatalogId> {
        match namespace {
            Namespace::Catalog => self.ids.contains(&value).then_some(value),
            Namespace::Texture if self.ambiguous.contains(&value) => None,
            Namespace::Texture => self.textures.get(&value).copied(),
        }
    }
}

impl ResolvedObject<'_> {
    /// Build a [`Self::friendly`] projection with links into the same snapshot.
    ///
    /// # Errors
    /// Returns the invalid-foil errors described by [`Self::is_foil`].
    pub fn friendly_with_relationships(
        &self,
        index: &RelationshipIndex,
    ) -> Result<FriendlyObject, Error> {
        let mut object = self.friendly()?;
        object.relationships = index.resolve(self);
        if object.relationships.clone_of.is_some() {
            object.mtgo.remove("CLONE_ID");
        }
        Ok(object)
    }
}
