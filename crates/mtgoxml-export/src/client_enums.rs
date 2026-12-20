//! Enum names declared by the same MTGO client that supplied the catalog.

use std::collections::BTreeMap;

use cildec::tables::TypeDefRow;
use cildec::{FieldSig, Metadata, PeImage, Rid, TableId, Token, Type};
use mtgoxml::carddata::FriendlyObject;

use crate::Result;

/// Client-specific names for the IDs in a single catalog.
#[derive(Debug, Default)]
pub(super) struct ClientEnums {
    /// `CardFrameStyle` IDs and names.
    pub(super) frame_styles: BTreeMap<i32, String>,
    /// `CardWatermark` IDs and names.
    pub(super) watermarks: BTreeMap<i32, String>,
    /// `CardSecurityStamp` IDs and names.
    pub(super) security_stamps: BTreeMap<i32, String>,
    /// `CardBorderColor` IDs and names.
    pub(super) border_colors: BTreeMap<i32, String>,
    /// `FormFactor` IDs and names.
    pub(super) form_factors: BTreeMap<i32, String>,
    /// `TitleIcon` IDs and names.
    pub(super) title_icons: BTreeMap<i32, String>,
    /// `CardTextPosition` IDs and names.
    pub(super) text_positions: BTreeMap<i32, String>,
    /// `PremiumEffect` IDs and names.
    pub(super) premium_effects: BTreeMap<i32, String>,
}

impl ClientEnums {
    /// Read the verified parser assembly without loading or executing client code.
    ///
    /// # Errors
    /// Returns an error for invalid metadata or missing or ambiguous enum names.
    pub(super) fn extract(bytes: &[u8]) -> Result<Self> {
        let image = PeImage::parse(bytes)?;
        Self::from_metadata(&image.metadata()?)
    }

    /// Name the object's appearance and layout IDs when this client defines them.
    pub(super) fn resolve_names(&self, object: &mut FriendlyObject) {
        if let Some(frame) = &mut object.appearance.frame_style {
            frame.name = self.frame_styles.get(&frame.id).cloned();
        }
        if let Some(watermark) = &mut object.appearance.watermark {
            watermark.name = self.watermarks.get(&watermark.id).cloned();
        }
        if let Some(stamp) = &mut object.appearance.security_stamp {
            stamp.name = self.security_stamps.get(&stamp.id).cloned();
        }
        if let Some(border) = &mut object.appearance.border_color {
            border.name = self.border_colors.get(&border.id).cloned();
        }
        if let Some(effect) = &mut object.appearance.premium_effect {
            // Avatar effect IDs are unsigned, but the client enum uses Int32 constants.
            effect.name = i32::try_from(effect.id)
                .ok()
                .and_then(|id| self.premium_effects.get(&id))
                .cloned();
        }
        if let Some(value) = &mut object.layout.form_factor {
            value.name = self.form_factors.get(&value.id).cloned();
        }
        if let Some(value) = &mut object.layout.title_icon {
            value.name = self.title_icons.get(&value.id).cloned();
        }
        if let Some(value) = &mut object.layout.text_position {
            value.name = self.text_positions.get(&value.id).cloned();
        }
    }

    /// Use the same assembly and version for every enum in the catalog.
    fn from_metadata(metadata: &Metadata<'_>) -> Result<Self> {
        Ok(Self {
            frame_styles: enum_names(metadata, "CardFrameStyle")?,
            watermarks: enum_names(metadata, "CardWatermark")?,
            security_stamps: enum_names(metadata, "CardSecurityStamp")?,
            border_colors: enum_names(metadata, "CardBorderColor")?,
            form_factors: enum_names(metadata, "FormFactor")?,
            title_icons: enum_names(metadata, "TitleIcon")?,
            text_positions: enum_names(metadata, "CardTextPosition")?,
            premium_effects: enum_names(metadata, "PremiumEffect")?,
        })
    }
}

/// Read only the requested enum's own literals. IDs can shift between releases.
fn enum_names(metadata: &Metadata<'_>, enum_name: &str) -> Result<BTreeMap<i32, String>> {
    let tables = metadata.tables();
    let strings = metadata.strings();
    let mut owner = None;
    for (rid, row) in tables.iter::<TypeDefRow>() {
        // Match the named enum, even when a different namespace uses the same short name.
        let row = row?;
        if strings.str(row.type_name)? != enum_name
            || strings.str(row.type_namespace)? != "WotC.MtGO.Client.Model"
        {
            continue;
        }
        if owner.replace(rid).is_some() {
            return Err(format!("duplicate {enum_name} declaration").into());
        }
        if row.extends.table() != Some(TableId::TypeRef) {
            return Err(format!("missing {enum_name} base type reference").into());
        }
        let base = tables.type_ref(row.extends.rid())?;
        if strings.str(base.type_namespace)? != "System" || strings.str(base.type_name)? != "Enum" {
            return Err(format!("{enum_name} is not an enum").into());
        }
    }
    let owner = owner.ok_or_else(|| format!("missing {enum_name} enum"))?;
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
            .ok_or_else(|| format!("missing {enum_name} value for {name}"))?;
        // Each enum member references its declaring type and an Int32 (ELEMENT_TYPE_I4).
        if name.is_empty()
            || !field.is_static()
            || signature.type_ != Type::ValueType(Token::new(TableId::TypeDef, owner))
            || value.element_type() != 0x08
        {
            return Err(format!("invalid {enum_name} literal {name:?}").into());
        }
        let id = i32::from_le_bytes(metadata.blobs().get(value.value)?.try_into()?);
        if let Some(other) = names.insert(id, name.to_owned()) {
            return Err(format!("{enum_name} ID {id} names both {other} and {name}").into());
        }
    }
    if names.is_empty() {
        return Err(format!("empty {enum_name} enum").into());
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a small ECMA-335 metadata root with several enums that share an ID.
    fn fixture(second_id: i32) -> Vec<u8> {
        let mut strings = vec![0];
        let mut name = |text: &str| {
            let index = strings.len() as u16;
            strings.extend_from_slice(text.as_bytes());
            strings.push(0);
            index
        };

        // Each additional enum has one literal with the same test ID as VanguardAvatar.
        let extra = [
            ("CardWatermark", "GuildSelesnya"),
            ("CardSecurityStamp", "TestStamp"),
            ("CardBorderColor", "TestBorder"),
            ("FormFactor", "Transform"),
            ("TitleIcon", "TDFCFront"),
            ("CardTextPosition", "High"),
            ("PremiumEffect", "InvisibleInk"),
        ];
        let count = extra.len() as u32;
        // Field signatures describe Int32 and the first enum type.
        let mut blobs = vec![0, 2, 6, 8, 3, 6, 0x11, 4];
        // The second valuetype signature starts at byte 18, after two constants.
        for id in [11i32, second_id] {
            blobs.push(4);
            blobs.extend_from_slice(&id.to_le_bytes());
        }

        for index in 0..count {
            // A TypeDefOrRef coded index uses two tag bits.
            blobs.extend_from_slice(&[3, 6, 0x11, ((index + 2) << 2) as u8]);
        }

        // TypeRef, TypeDef, Field and Constant use two-byte heap and table indexes.
        let mut tables = vec![0, 0, 0, 0, 2, 0, 0, 1];
        let valid = (1u64 << 1) | (1 << 2) | (1 << 4) | (1 << 11);
        tables.extend_from_slice(&valid.to_le_bytes());
        tables.extend_from_slice(&0u64.to_le_bytes());
        for rows in [1u32, 1 + count, 3 + 2 * count, 2 + count] {
            tables.extend_from_slice(&rows.to_le_bytes());
        }
        let mut row = |columns: &[u16]| {
            for column in columns {
                tables.extend_from_slice(&column.to_le_bytes());
            }
        };
        row(&[0, name("Enum"), name("System")]);
        let model = name("WotC.MtGO.Client.Model");
        row(&[1, 0, name("CardFrameStyle"), model, 5, 1, 1]);
        for (index, (kind, _)) in extra.iter().enumerate() {
            // Each additional type owns a value field and a literal.
            row(&[1, 0, name(kind), model, 5, 4 + 2 * index as u16, 1]);
        }
        row(&[0x606, name("value__"), 1]);
        row(&[0x8056, name("VanguardAvatar"), 4]);
        row(&[0x8056, name("NewTreatment"), 4]);
        for (index, (_, literal)) in extra.iter().enumerate() {
            // Each signature occupies four bytes in the blob heap.
            row(&[0x606, name("value__"), 1]);
            row(&[0x8056, name(literal), 18 + 4 * index as u16]);
        }
        row(&[8, 8, 8]);
        row(&[8, 12, 13]);
        for index in 0..count as u16 {
            // The literal's Field row is the parent of its constant.
            row(&[8, (5 + 2 * index) << 2, 8]);
        }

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
            let names = ClientEnums::from_metadata(&Metadata::parse(&bytes)?)?;
            assert_eq!(names.watermarks[&11], "GuildSelesnya");
            assert_eq!(names.premium_effects[&11], "InvisibleInk");
            assert_eq!(names.security_stamps[&11], "TestStamp");
            assert_eq!(names.border_colors[&11], "TestBorder");
            assert_eq!(names.form_factors[&11], "Transform");
            assert_eq!(names.title_icons[&11], "TDFCFront");
            assert_eq!(names.text_positions[&11], "High");
            assert_eq!(
                names.frame_styles,
                BTreeMap::from([(11, "VanguardAvatar".into()), (id, "NewTreatment".into())])
            );
        }
        Ok(())
    }

    /// A broken declaration must never assign an arbitrary name to an ID.
    #[test]
    fn rejects_ambiguous_names_and_bad_images() -> Result<()> {
        assert!(ClientEnums::extract(b"not a PE file").is_err());
        assert!(ClientEnums::from_metadata(&Metadata::parse(&fixture(11))?).is_err());
        Ok(())
    }
}
