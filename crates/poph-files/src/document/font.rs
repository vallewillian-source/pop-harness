use std::collections::BTreeMap;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use subsetter::GlyphRemapper;
use ttf_parser::{Face, GlyphId};

const FONT_BYTES: &[u8] = include_bytes!("../../assets/IBMPlexSans-Regular.ttf");
const SUBSET_NAME: &str = "POPVAR+IBMPlexSans";
pub(crate) const FONT_RESOURCE_NAME: &str = "PopF";

pub(crate) struct FontFace {
    face: Face<'static>,
    units_per_em: f32,
}

impl FontFace {
    pub(crate) fn load() -> Result<Self, ()> {
        let face = Face::parse(FONT_BYTES, 0).map_err(|_| ())?;
        let units_per_em = f32::from(face.units_per_em().max(1));
        Ok(Self { face, units_per_em })
    }

    pub(crate) fn resolve_char(&self, character: char) -> Option<(char, GlyphId)> {
        if let Some(glyph) = self.face.glyph_index(character) {
            return Some((character, glyph));
        }
        if character == '?' {
            return None;
        }
        self.face.glyph_index('?').map(|glyph| ('?', glyph))
    }

    pub(crate) fn resolve_text(&self, text: &str) -> String {
        text.chars()
            .filter_map(|character| self.resolve_char(character).map(|(resolved, _)| resolved))
            .collect()
    }

    pub(crate) fn measure(&self, text: &str, size: f32) -> f32 {
        let units: f32 = text
            .chars()
            .map(|character| match self.resolve_char(character) {
                Some((_, glyph)) => f32::from(self.face.glyph_hor_advance(glyph).unwrap_or(500)),
                None => 500.0,
            })
            .sum();
        units * size / self.units_per_em
    }

    pub(crate) fn ascender(&self, size: f32) -> f32 {
        f32::from(self.face.ascender()) * size / self.units_per_em
    }

    fn metrics(&self) -> FontMetrics {
        let scale = 1000.0 / self.units_per_em;
        let bounds = self.face.global_bounding_box();
        FontMetrics {
            ascent: (f32::from(self.face.ascender()) * scale).round() as i64,
            descent: (f32::from(self.face.descender()) * scale).round() as i64,
            cap_height: (f32::from(
                self.face
                    .capital_height()
                    .unwrap_or_else(|| self.face.ascender()),
            ) * scale)
                .round() as i64,
            bbox: [
                (f32::from(bounds.x_min) * scale).floor() as i64,
                (f32::from(bounds.y_min) * scale).floor() as i64,
                (f32::from(bounds.x_max) * scale).ceil() as i64,
                (f32::from(bounds.y_max) * scale).ceil() as i64,
            ],
            scale,
        }
    }
}

struct FontMetrics {
    ascent: i64,
    descent: i64,
    cap_height: i64,
    bbox: [i64; 4],
    scale: f32,
}

pub(crate) struct FontEncoder {
    remapper: GlyphRemapper,
    characters: BTreeMap<u16, char>,
}

impl FontEncoder {
    pub(crate) fn new() -> Self {
        Self {
            remapper: GlyphRemapper::new(),
            characters: BTreeMap::new(),
        }
    }

    pub(crate) fn register(&mut self, face: &FontFace, text: &str) {
        for character in text.chars() {
            if let Some((resolved, glyph)) = face.resolve_char(character) {
                let new_id = self.remapper.remap(glyph.0);
                self.characters.entry(new_id).or_insert(resolved);
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.characters.is_empty()
    }

    pub(crate) fn encode(&self, face: &FontFace, text: &str) -> String {
        text.chars()
            .filter_map(|character| {
                face.resolve_char(character)
                    .and_then(|(_, glyph)| self.remapper.get(glyph.0))
            })
            .map(|glyph| format!("{glyph:04X}"))
            .collect()
    }

    pub(crate) fn add_font(
        &self,
        document: &mut Document,
        face: &FontFace,
    ) -> Result<ObjectId, ()> {
        let subset = subsetter::subset(FONT_BYTES, 0, &self.remapper).map_err(|_| ())?;
        let metrics = face.metrics();
        let font_file = document.add_object(
            Stream::new(dictionary! { "Length1" => subset.len() as i64 }, subset)
                .with_compression(false),
        );
        let descriptor = document.add_object(dictionary! {
            "Type" => "FontDescriptor",
            "FontName" => SUBSET_NAME,
            "Flags" => 4,
            "ItalicAngle" => 0,
            "StemV" => 80,
            "Ascent" => metrics.ascent,
            "Descent" => metrics.descent,
            "CapHeight" => metrics.cap_height,
            "FontBBox" => Object::Array(metrics.bbox.into_iter().map(Object::Integer).collect()),
            "FontFile2" => Object::Reference(font_file),
        });
        let old_ids: Vec<u16> = self.remapper.remapped_gids().collect();
        let mut widths: Vec<Object> = Vec::with_capacity(old_ids.len() * 2);
        for (new_id, old_id) in old_ids.into_iter().enumerate() {
            let advance = f32::from(face.face.glyph_hor_advance(GlyphId(old_id)).unwrap_or(0));
            let width = (advance * metrics.scale).round() as i64;
            widths.push(Object::Integer(new_id as i64));
            widths.push(Object::Array(vec![Object::Integer(width)]));
        }
        let cid_font = document.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "CIDFontType2",
            "BaseFont" => SUBSET_NAME,
            "CIDSystemInfo" => dictionary! {
                "Registry" => Object::string_literal("Adobe"),
                "Ordering" => Object::string_literal("Identity"),
                "Supplement" => 0,
            },
            "FontDescriptor" => Object::Reference(descriptor),
            "CIDToGIDMap" => "Identity",
            "W" => Object::Array(widths),
        });
        let to_unicode = document.add_object(Stream::new(
            Dictionary::new(),
            self.to_unicode_cmap().into_bytes(),
        ));
        Ok(document.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type0",
            "BaseFont" => SUBSET_NAME,
            "Encoding" => "Identity-H",
            "DescendantFonts" => Object::Array(vec![Object::Reference(cid_font)]),
            "ToUnicode" => Object::Reference(to_unicode),
        }))
    }

    fn to_unicode_cmap(&self) -> String {
        let mut cmap = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let entries: Vec<(&u16, &char)> = self.characters.iter().collect();
        for chunk in entries.chunks(100) {
            cmap.push_str(&format!("{} beginbfchar\n", chunk.len()));
            for (glyph, character) in chunk {
                let mut buffer = [0u16; 2];
                let encoded = character.encode_utf16(&mut buffer);
                let hex: String = encoded.iter().map(|unit| format!("{unit:04X}")).collect();
                cmap.push_str(&format!("<{glyph:04X}> <{hex}>\n"));
            }
            cmap.push_str("endbfchar\n");
        }
        cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        cmap
    }
}
