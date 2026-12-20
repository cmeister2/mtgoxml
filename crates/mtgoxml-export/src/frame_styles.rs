//! Frame names declared by the same MTGO client that supplied the catalog.

use std::collections::BTreeMap;

use cildec::tables::TypeDefRow;
use cildec::{FieldSig, Metadata, PeImage, Rid, TableId, Token, Type};

use crate::Result;

/// Read the verified parser assembly without loading or executing client code.
///
/// # Errors
/// Returns an error for invalid metadata or missing or ambiguous frame names.
pub(super) fn extract(bytes: &[u8]) -> Result<BTreeMap<i32, String>> {
    let image = PeImage::parse(bytes)?;
    frame_names(&image.metadata()?)
}

/// Read only the enum's own literals. Other types in this assembly declare
/// thousands of unrelated fields, and the frame IDs can shift between releases.
fn frame_names(metadata: &Metadata<'_>) -> Result<BTreeMap<i32, String>> {
    let tables = metadata.tables();
    let strings = metadata.strings();
    let mut owner = None;
    for (rid, row) in tables.iter::<TypeDefRow>() {
        // Match the named enum, even when a different namespace uses the same short name.
        let row = row?;
        if strings.str(row.type_name)? != "CardFrameStyle"
            || strings.str(row.type_namespace)? != "WotC.MtGO.Client.Model"
        {
            continue;
        }
        if owner.replace(rid).is_some() {
            return Err("duplicate CardFrameStyle declaration".into());
        }
        if row.extends.table() != Some(TableId::TypeRef) {
            return Err("missing CardFrameStyle base type reference".into());
        }
        let base = tables.type_ref(row.extends.rid())?;
        if strings.str(base.type_namespace)? != "System" || strings.str(base.type_name)? != "Enum" {
            return Err("CardFrameStyle is not an enum".into());
        }
    }
    let owner = owner.ok_or("missing CardFrameStyle enum")?;
    let mut names = BTreeMap::new();
    for rid in tables.field_range(Rid::new(owner))? {
        // Resolve each literal through its own metadata token, independent of field order.
        let field = tables.field(rid)?;
        if !field.is_literal() {
            // The compiler generates an instance field called value__.
            continue;
        }
        let name = strings.str(field.name)?;
        let signature = FieldSig::parse(metadata.blobs().get(field.signature)?)?;
        let field_id = tables.resolve_indirection(TableId::Field, rid)?;
        let value = tables
            .constant_of(Token::new(TableId::Field, field_id))?
            .ok_or_else(|| format!("missing CardFrameStyle value for {name}"))?;
        // Each enum member references its declaring type and an Int32 (ELEMENT_TYPE_I4).
        if name.is_empty()
            || !field.is_static()
            || signature.type_ != Type::ValueType(Token::new(TableId::TypeDef, owner))
            || value.element_type() != 0x08
        {
            return Err(format!("invalid CardFrameStyle literal {name:?}").into());
        }
        let id = i32::from_le_bytes(metadata.blobs().get(value.value)?.try_into()?);
        if let Some(other) = names.insert(id, name.to_owned()) {
            return Err(format!("frame ID {id} names both {other} and {name}").into());
        }
    }
    if names.is_empty() {
        return Err("empty CardFrameStyle enum".into());
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a small ECMA-335 metadata root with two named frame literals.
    fn fixture(second_id: i32) -> Vec<u8> {
        let mut strings = vec![0];
        let mut name = |text: &str| {
            let index = strings.len() as u16;
            strings.extend_from_slice(text.as_bytes());
            strings.push(0);
            index
        };

        // The two field signatures are Int32 and valuetype TypeDef 1.
        let mut blobs = vec![0, 2, 6, 8, 3, 6, 0x11, 4];
        for id in [11i32, second_id] {
            blobs.push(4);
            blobs.extend_from_slice(&id.to_le_bytes());
        }

        // TypeRef, TypeDef, Field and Constant use two-byte heap and table indexes.
        let mut tables = vec![0, 0, 0, 0, 2, 0, 0, 1];
        let valid = (1u64 << 1) | (1 << 2) | (1 << 4) | (1 << 11);
        tables.extend_from_slice(&valid.to_le_bytes());
        tables.extend_from_slice(&0u64.to_le_bytes());
        for rows in [1u32, 1, 3, 2] {
            tables.extend_from_slice(&rows.to_le_bytes());
        }
        let mut row = |columns: &[u16]| {
            for column in columns {
                tables.extend_from_slice(&column.to_le_bytes());
            }
        };
        row(&[0, name("Enum"), name("System")]);
        let style = name("CardFrameStyle");
        row(&[1, 0, style, name("WotC.MtGO.Client.Model"), 5, 1, 1]);
        row(&[0x606, name("value__"), 1]);
        row(&[0x8056, name("VanguardAvatar"), 4]);
        row(&[0x8056, name("NewTreatment"), 4]);
        row(&[8, 8, 8]);
        row(&[8, 12, 13]);

        // Metadata root and three stream headers, padded to four bytes.
        let mut root = b"BSJB\x01\0\x01\0\0\0\0\0\x0c\0\0\0v4.0.30319\0\0\0\0\x03\0".to_vec();
        let streams = [
            ("#~\0\0", tables),
            ("#Strings\0\0\0\0", strings),
            ("#Blob\0\0\0", blobs),
        ];
        let mut offset = root.len() + streams.iter().map(|(s, _)| 8 + s.len()).sum::<usize>();
        for (name, data) in &streams {
            root.extend_from_slice(&(offset as u32).to_le_bytes());
            root.extend_from_slice(&(data.len() as u32).to_le_bytes());
            root.extend_from_slice(name.as_bytes());
            offset += data.len();
        }
        for (_, data) in streams {
            root.extend_from_slice(&data);
        }
        root
    }

    /// Match IDs to their literal names even if a newer client moves the IDs.
    #[test]
    fn reads_ids_from_each_client_version() -> Result<()> {
        for id in [262, 267] {
            let bytes = fixture(id);
            let styles = frame_names(&Metadata::parse(&bytes)?)?;
            assert_eq!(
                styles,
                BTreeMap::from([(11, "VanguardAvatar".into()), (id, "NewTreatment".into())])
            );
        }
        Ok(())
    }

    /// A broken declaration must never assign an arbitrary name to an ID.
    #[test]
    fn rejects_ambiguous_names_and_bad_images() -> Result<()> {
        assert!(extract(b"not a PE file").is_err());
        assert!(frame_names(&Metadata::parse(&fixture(11))?).is_err());
        Ok(())
    }
}
