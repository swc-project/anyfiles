//! Character maps, variation sequences and nominal horizontal advances.

use super::{
    ALLOC_OVERHEAD, Budget, Error, FaceSelector, FontCoverage, FontFile, NominalGlyph, Result,
    VariationCoverage,
};
use fontoxide_ttlib::{
    Font, Tag,
    tables::{
        Cmap, Hmtx, Post,
        cmap::{CharMap, DEFAULT_CMAP_PREFERENCES, UvsDict},
    },
};
use std::collections::BTreeMap;
use std::sync::Arc;

/// How to choose a character map when a face contains several.
#[derive(Clone, Copy, Debug, Default, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CmapPolicy {
    /// Use the preferred Unicode cmap.
    #[default]
    Unicode,
    /// Prefer the Windows symbol cmap, as HarfBuzz does.
    Harfbuzz,
    /// Fall back to a Macintosh character map.
    Legacy,
}

pub(super) struct Mapping {
    pub(super) nominal: Arc<CharMap>,
    pub(super) variations: UvsDict,
    pub(super) symbol: bool,
}

impl Mapping {
    pub(super) fn read(font: &mut Font, policy: CmapPolicy) -> Result<Self> {
        let mut nominal = Arc::new(BTreeMap::new());
        let mut variations = UvsDict::new();
        let mut symbol = false;
        if let Some(table) = font.get::<Cmap>()? {
            let preferred = DEFAULT_CMAP_PREFERENCES
                .iter()
                .find_map(|&(p, e)| table.getcmap(p, e));
            let selected = match policy {
                CmapPolicy::Harfbuzz => table.getcmap(3, 0).or(preferred),
                _ => preferred,
            };
            if let Some(sub) = selected {
                nominal = sub.cmap.clone();
                symbol = sub.is_symbol();
            } else if policy == CmapPolicy::Legacy
                && let Some(sub) = table.tables.iter().find(|t| t.platform_id == 1)
            {
                // Macintosh cmap stores the QuickDraw language ID plus one.
                let language = sub.language.unwrap_or(0).saturating_sub(1);
                let encoding = fontoxide_misc::encoding_tools::get_encoding(
                    sub.platform_id,
                    sub.plat_enc_id,
                    u16::try_from(language).unwrap_or(u16::MAX),
                )
                .ok_or_else(|| Error::Unsupported("unknown Macintosh cmap encoding".into()))?;
                if !encoding.starts_with("mac_") || sub.cmap.keys().any(|&key| key > 255) {
                    return Err(Error::Unsupported(
                        "unsupported Macintosh cmap encoding".into(),
                    ));
                }
                let mut converted = BTreeMap::new();
                for (&key, &gid) in sub.cmap.iter() {
                    if let Ok(byte) = u8::try_from(key)
                        && let Ok(text) = fontoxide_encodings::codecs::decode(encoding, &[byte])
                        && let Some(c) = text.chars().next()
                    {
                        converted.insert(c as u32, gid);
                    }
                }
                nominal = Arc::new(converted);
            }
            for sub in table.tables.iter().filter(|s| s.format == 14) {
                if let Some(dict) = &sub.uvs_dict {
                    variations.extend(dict.clone());
                }
            }
        }
        Ok(Self {
            nominal,
            variations,
            symbol,
        })
    }
    pub(super) fn id(&self, cp: u32) -> Option<u32> {
        self.nominal
            .get(&cp)
            .or_else(|| {
                if self.symbol && cp < 256 {
                    self.nominal.get(&(0xf000 + cp))
                } else {
                    None
                }
            })
            .copied()
            .filter(|&id| id != 0)
    }
}

fn ranges(points: impl Iterator<Item = u32>) -> Vec<(u32, u32)> {
    let mut result = Vec::<(u32, u32)>::new();
    for cp in points.filter(|&c| char::from_u32(c).is_some()) {
        if let Some(last) = result.last_mut()
            && last.1 + 1 == cp
        {
            last.1 = cp;
        } else {
            result.push((cp, cp));
        }
    }
    result
}

fn css_ranges(ranges: &[(u32, u32)]) -> Option<String> {
    use std::fmt::Write;
    let mut css = String::new();
    for &(lo, hi) in ranges {
        if !css.is_empty() {
            css.push_str(", ");
        }
        write!(css, "U+{lo:04X}").unwrap();
        if lo != hi {
            write!(css, "-{hi:04X}").unwrap();
        }
    }
    (!css.is_empty()).then_some(css)
}

impl FontFile {
    /// Partition a sample by nominal coverage without building a subset.
    pub fn plan_coverage(
        &self,
        face: Option<&FaceSelector>,
        policy: CmapPolicy,
        text: &str,
    ) -> Result<super::FontCoveragePlan> {
        use std::collections::BTreeSet;
        let mut font = self.load(self.face_index(face)?)?;
        let mapping = Mapping::read(&mut font, policy)?;
        let count = font.glyph_count()?;
        let mut covered = BTreeSet::new();
        let mut missing = BTreeSet::new();
        let mut fallback_text = String::new();
        for ch in text.chars() {
            let cp = u32::from(ch);
            if mapping.id(cp).is_some_and(|id| (id as usize) < count) {
                covered.insert(cp);
            } else {
                missing.insert(cp);
                fallback_text.push(ch);
            }
        }
        let ranges = ranges(covered.into_iter());
        Ok(super::FontCoveragePlan {
            unicode_range: css_ranges(&ranges),
            ranges,
            missing_code_points: missing.into_iter().collect(),
            fallback_text,
        })
    }

    /// Read the inclusive ranges of nominal code points and variation sequences.
    pub fn coverage(
        &self,
        face: Option<&FaceSelector>,
        policy: CmapPolicy,
    ) -> Result<FontCoverage> {
        let mut font = self.load(self.face_index(face)?)?;
        let mapping = Mapping::read(&mut font, policy)?;
        let variations = mapping
            .variations
            .iter()
            .map(|(&selector, entries)| {
                let mut points: Vec<_> = entries
                    .iter()
                    .filter_map(|&(cp, id)| {
                        id.or_else(|| mapping.id(cp))
                            .filter(|&g| g != 0)
                            .map(|_| cp)
                    })
                    .collect();
                points.sort_unstable();
                points.dedup();
                VariationCoverage {
                    selector,
                    ranges: ranges(points.into_iter()),
                }
            })
            .collect();
        Ok(FontCoverage {
            ranges: ranges(
                mapping
                    .nominal
                    .iter()
                    .filter_map(|(&cp, &id)| (id != 0).then_some(cp)),
            ),
            variations,
        })
    }

    /// Read original glyphs in source ID order, or look up a sample in text order.
    pub fn glyphs(
        &self,
        face: Option<&FaceSelector>,
        policy: CmapPolicy,
        text: Option<&str>,
        resolve_variations: bool,
    ) -> Result<Vec<NominalGlyph>> {
        self.glyphs_within(face, policy, text, resolve_variations, super::MAX_OUTPUT)
    }

    /// Like [`Self::glyphs`], but fails with [`Error::Limit`] once the records
    /// retain more than `limit` bytes.
    fn glyphs_within(
        &self,
        face: Option<&FaceSelector>,
        policy: CmapPolicy,
        text: Option<&str>,
        resolve_variations: bool,
        limit: usize,
    ) -> Result<Vec<NominalGlyph>> {
        let mut budget = Budget::new(limit);
        if resolve_variations && text.is_none() {
            return Err(Error::Value("resolveVariations requires text".into()));
        }
        let mut font = self.load(self.face_index(face)?)?;
        let mapping = Mapping::read(&mut font, policy)?;
        let count = font.glyph_count()?;
        let has_names = font.contains(Tag::new(b"CFF "))
            || font.get::<Post>()?.is_some_and(|p| p.format_type != 3.0);
        let order = if has_names {
            Some(font.glyph_order()?)
        } else {
            None
        };
        let metrics = &font.require::<Hmtx>()?.metrics;
        let record = |id: Option<u32>, code_points, variation| {
            let id = id.filter(|&id| (id as usize) < count);
            NominalGlyph {
                id,
                code_points,
                variation,
                name: id.and_then(|i| {
                    order
                        .as_ref()
                        .and_then(|o| o.names().get(i as usize).cloned())
                }),
                advance_width: id.and_then(|i| metrics.get(&i).map(|m| f64::from(m.0))),
            }
        };
        if let Some(text) = text {
            let mut chars = text.chars().map(u32::from).peekable();
            let mut out = Vec::new();
            while let Some(cp) = chars.next() {
                let mut id = mapping.id(cp);
                let mut points = vec![cp];
                let mut variation = None;
                if resolve_variations
                    && !is_selector(cp)
                    && let Some(vs) = chars.next_if(|&vs| is_selector(vs))
                {
                    points.push(vs);
                    let pair = mapping
                        .variations
                        .get(&vs)
                        .and_then(|a| a.iter().find(|(base, _)| *base == cp));
                    variation = Some(
                        match pair {
                            Some((_, Some(other))) => {
                                id = Some(*other);
                                "alternate"
                            }
                            Some((_, None)) if id.is_some() => "default",
                            _ => "unsupported",
                        }
                        .into(),
                    );
                }
                let glyph = record(id, points, variation);
                budget.charge(retained_bytes(&glyph))?;
                out.push(glyph);
            }
            return Ok(out);
        }
        let mut points = vec![Vec::new(); count];
        for (&cp, &id) in mapping.nominal.iter() {
            if id != 0
                && char::from_u32(cp).is_some()
                && let Some(list) = points.get_mut(id as usize)
            {
                list.push(cp);
            }
        }
        // A loop with a known capacity: collecting into `Result<Vec<_>>`
        // starts from a small capacity and reallocates as the list grows.
        let mut out = Vec::with_capacity(points.len());
        for (id, chars) in points.into_iter().enumerate() {
            let glyph = record(Some(id as u32), chars, None);
            budget.charge(retained_bytes(&glyph))?;
            out.push(glyph);
        }
        Ok(out)
    }
}

/// The bytes that a record retains, including its nested allocations.
fn retained_bytes(glyph: &NominalGlyph) -> usize {
    let heap = |len: usize| len.saturating_add(ALLOC_OVERHEAD);
    std::mem::size_of::<NominalGlyph>()
        + heap(glyph.code_points.len() * std::mem::size_of::<u32>())
        + glyph.name.as_ref().map_or(0, |s| heap(s.len()))
        + glyph.variation.as_ref().map_or(0, |s| heap(s.len()))
}

fn is_selector(cp: u32) -> bool {
    matches!(cp,0x180b..=0x180d | 0x180f | 0xfe00..=0xfe0f | 0xe0100..=0xe01ef)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn turkish_macintosh_language_uses_one_based_cmap_id() {
        use fontoxide_ttlib::tables::CmapSubtable;
        let file = FontFile::from_bytes(font_test_data::VAZIRMATN_VAR.into()).unwrap();
        let mut font = file.load(0).unwrap();
        let mut sub = CmapSubtable::new(0);
        sub.platform_id = 1;
        sub.plat_enc_id = 0;
        sub.language = Some(18);
        sub.cmap_mut().insert(0xda, 1);
        font.require::<Cmap>().unwrap().tables = vec![sub];
        assert_eq!(
            Mapping::read(&mut font, CmapPolicy::Legacy)
                .unwrap()
                .id('Ğ' as u32),
            Some(1)
        );
    }

    #[test]
    fn text_glyphs_stop_at_the_retained_byte_limit() {
        let data = include_bytes!("../tests/fixtures/web.ttf");
        let file = FontFile::from_bytes(data.as_slice().into()).unwrap();
        let text = "한한?";
        let glyphs = file
            .glyphs(None, CmapPolicy::Unicode, Some(text), false)
            .unwrap();
        assert_eq!(
            glyphs.iter().map(|g| g.id).collect::<Vec<_>>(),
            [Some(2), Some(2), None]
        );
        let used: usize = glyphs.iter().map(retained_bytes).sum();
        // A record retains more than its inline fields.
        assert!(used > glyphs.len() * std::mem::size_of::<NominalGlyph>());
        let run = |limit| file.glyphs_within(None, CmapPolicy::Unicode, Some(text), false, limit);
        assert_eq!(run(used).unwrap().len(), 3);
        assert!(matches!(run(used - 1), Err(Error::Limit)));
        let all = |limit| file.glyphs_within(None, CmapPolicy::Unicode, None, false, limit);
        assert!(all(crate::MAX_OUTPUT).unwrap().len() > 1);
        assert!(matches!(all(1), Err(Error::Limit)));
    }

    #[test]
    fn variation_glyphs_match_source_mappings() {
        let file = FontFile::from_bytes(font_test_data::CMAP14_FONT1.into()).unwrap();
        let mut font = file.load(0).unwrap();
        let mapping = Mapping::read(&mut font, CmapPolicy::Unicode).unwrap();
        let (selector, entries) = mapping.variations.first_key_value().unwrap();
        let (base, id) = entries.iter().find(|(_, id)| id.is_some()).unwrap();
        let text = [
            char::from_u32(*base).unwrap(),
            char::from_u32(*selector).unwrap(),
        ]
        .iter()
        .collect::<String>();
        let glyphs = file
            .glyphs(None, CmapPolicy::Unicode, Some(&text), true)
            .unwrap();
        assert_eq!(glyphs.len(), 1);
        assert_eq!(glyphs[0].id, *id);
        assert_eq!(glyphs[0].variation.as_deref(), Some("alternate"));
    }
}

#[test]
fn formats_inclusive_css_ranges() {
    assert_eq!(css_ranges(&[]), None);
    assert_eq!(
        css_ranges(&[(0x41, 0x5a), (0x1f600, 0x1f600)]).as_deref(),
        Some("U+0041-005A, U+1F600")
    );
}
