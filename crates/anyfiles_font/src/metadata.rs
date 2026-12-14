//! Face identification, localized names and design-unit metrics.

use super::*;
use fontoxide_ttlib::tables::{Cpal, Fvar, Head, Hhea, Meta, Os2, Post, meta::MetaValue};
use read_fonts::{
    FontRead,
    tables::name::{Name as RawName, language_id_to_bcp47},
};

/// Options for localized names, layout feature selection and palette inspection.
#[derive(Default, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FontInfoOptions {
    /// Collection index or exact PostScript name.
    pub face: Option<FaceSelector>,
    /// BCP 47 language for display names.
    pub language: Option<String>,
    /// OpenType script tag for the feature summary.
    pub feature_script: Option<String>,
    /// OpenType language-system tag for the feature summary.
    pub feature_language: Option<String>,
    #[serde(default)]
    /// Include CPAL palettes and colors in the result.
    pub include_palettes: bool,
}

fn name_records(font: &mut Font, budget: &mut Budget) -> Result<Vec<NameRecord>> {
    if !font.contains(Tag::new(b"name")) {
        return Ok(Vec::new());
    }
    let data = font.table_data(Tag::new(b"name"))?;
    let raw = RawName::read(data.as_slice().into()).map_err(|e| Error::Parse(e.to_string()))?;
    let tags = raw.lang_tag_record().unwrap_or_default();
    let string_bytes: u64 = raw
        .name_record()
        .iter()
        .map(|r| u64::from(r.length()))
        .sum();
    budget.charge(usize::try_from(string_bytes.saturating_mul(4)).map_err(|_| Error::Limit)?)?;
    let names = &font.require::<Name>()?.names;
    budget.charge(
        names
            .len()
            .saturating_mul(std::mem::size_of::<NameRecord>()),
    )?;
    // A loop with a known capacity: collecting into `Result<Vec<_>>` starts
    // from a small capacity and reallocates as the list grows.
    let mut records = Vec::with_capacity(names.len());
    for r in names {
        let language = if r.lang_id >= 0x8000 {
            tags.get((r.lang_id - 0x8000) as usize)
                .and_then(|tag| tag.lang_tag(raw.string_data()).ok())
                .map(|s| s.to_string())
        } else {
            language_id_to_bcp47(r.platform_id, r.lang_id).map(str::to_owned)
        };
        if let Some(language) = &language {
            budget.charge_heap(language.len())?;
        }
        records.push(NameRecord {
            name_id: r.name_id,
            platform_id: r.platform_id,
            encoding_id: r.plat_enc_id,
            language_id: r.lang_id,
            language,
            value: fontoxide_misc::encoding_tools::get_encoding(
                r.platform_id,
                r.plat_enc_id,
                r.lang_id,
            )
            .and_then(|_| r.to_unicode().ok()),
        });
    }
    Ok(records)
}

fn localized(records: &[NameRecord], id: u16, language: &str) -> Option<String> {
    // RFC 4647 lookup progressively removes trailing subtags.
    let mut requested = Some(language);
    let find = |prefix: &str| {
        records.iter().find(|r| {
            r.name_id == id
                && r.value.is_some()
                && r.language.as_ref().is_some_and(|lang| {
                    lang.eq_ignore_ascii_case(prefix)
                        || lang
                            .get(..prefix.len())
                            .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
                            && lang.as_bytes().get(prefix.len()) == Some(&b'-')
                })
        })
    };
    while let Some(range) = requested {
        if let Some(record) = find(range) {
            return record.value.clone();
        }
        requested = range.rsplit_once('-').map(|(parent, _)| parent);
        if requested.is_some_and(|r| r.rsplit('-').next().is_some_and(|s| s.len() == 1)) {
            requested = requested.and_then(|r| r.rsplit_once('-').map(|(parent, _)| parent));
        }
    }
    find("en")
        .or_else(|| {
            records
                .iter()
                .find(|r| r.name_id == id && r.value.is_some())
        })
        .and_then(|r| r.value.clone())
}

fn face_names(records: &[NameRecord], index: usize, language: &str) -> FontFace {
    let name = |id| localized(records, id, language);
    let legacy_family_name = name(1);
    let legacy_subfamily_name = name(2);
    FontFace {
        index,
        postscript_name: name(6),
        family_name: name(16).or_else(|| legacy_family_name.clone()),
        subfamily_name: name(17).or_else(|| legacy_subfamily_name.clone()),
        legacy_family_name,
        legacy_subfamily_name,
    }
}

fn palettes(font: &mut Font, budget: &mut Budget) -> Result<Vec<FontPalette>> {
    if !font.contains(Tag::new(b"CPAL")) {
        return Ok(Vec::new());
    }
    let data = font.table_data(Tag::new(b"CPAL"))?;
    let counts = data
        .get(2..6)
        .ok_or_else(|| Error::Parse("truncated CPAL header".into()))?;
    let entries = u64::from(u16::from_be_bytes([counts[0], counts[1]]));
    let palettes = u64::from(u16::from_be_bytes([counts[2], counts[3]]));
    // Each entry keeps a packed color and an optional label.
    let size = entries * palettes * 8;
    budget.charge(usize::try_from(size).map_err(|_| Error::Limit)?)?;
    let Some(cpal) = font.get::<Cpal>()? else {
        return Ok(Vec::new());
    };
    let label = |id: &u16| (*id != u16::MAX).then_some(*id);
    Ok(cpal
        .palettes
        .iter()
        .enumerate()
        .map(|(index, colors)| FontPalette {
            index,
            flags: cpal.palette_types.get(index).copied().unwrap_or(0),
            name_id: cpal.palette_labels.get(index).and_then(label),
            entry_name_ids: (0..colors.len())
                .map(|i| cpal.palette_entry_labels.get(i).and_then(label))
                .collect(),
            colors: colors
                .iter()
                .map(|c| u32::from_be_bytes([c.red, c.green, c.blue, c.alpha]))
                .collect(),
        })
        .collect())
}

/// Split a comma-separated language list, charging each retained label to `budget`.
fn language_list(text: &str, budget: &mut Budget) -> Result<Vec<String>> {
    let mut languages = Vec::new();
    for language in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        budget.charge(std::mem::size_of::<String>())?;
        budget.charge_heap(language.len())?;
        languages.push(language.to_owned());
    }
    Ok(languages)
}

impl FontFile {
    /// List the collection members in source order.
    pub fn faces(&self, language: Option<&str>) -> Result<Vec<FontFace>> {
        (0..self.count)
            .map(|i| {
                Ok(face_names(
                    &name_records(&mut self.load(i)?, &mut Budget::new(MAX_OUTPUT))?,
                    i,
                    language.unwrap_or("en"),
                ))
            })
            .collect()
    }

    /// Read the selected member's identification, metrics and OpenType metadata.
    pub fn info(&self, options: &FontInfoOptions) -> Result<FontInfo> {
        for tag in options
            .feature_language
            .iter()
            .chain(&options.feature_script)
        {
            if tag.len() != 4 || !tag.bytes().all(|b| (32..=126).contains(&b)) {
                return Err(Error::Value(format!("invalid OpenType tag: {tag:?}")));
            }
        }
        let index = self.face_index(options.face.as_ref())?;
        let mut font = self.load(index)?;
        let language = options.language.as_deref().unwrap_or("en");
        let mut budget = Budget::new(MAX_OUTPUT);
        let names = name_records(&mut font, &mut budget)?;
        let name = |id| localized(&names, id, language);
        let face = face_names(&names, index, language);
        let catalog = font.get::<Name>()?;
        let best_family_name = catalog.as_ref().and_then(|t| t.best_family_name());
        let best_subfamily_name = catalog.as_ref().and_then(|t| t.best_sub_family_name());
        let best_full_name = catalog.as_ref().and_then(|t| t.best_full_name());
        let data = font.table_data(Tag::new(b"head"))?;
        let timestamp = |start: usize| {
            data.get(start..start + 8)
                .and_then(|s| s.try_into().ok())
                .map(i64::from_be_bytes)
                .ok_or_else(|| Error::Parse("truncated timestamp".into()))
        };
        let created = timestamp(20)?;
        let modified = timestamp(28)?;
        let head = font.require::<Head>()?.clone();
        let hhea = font.require::<Hhea>()?.clone();
        let os2 = font.get::<Os2>()?.cloned();
        let os2 = os2.as_ref();
        let post = font.get::<Post>()?.cloned();
        let post = post.as_ref();
        let typo = os2.filter(|o| o.fs_selection & 128 != 0);
        let mut axes = Vec::new();
        let mut instances = Vec::new();
        if let Some(fvar) = font.get::<Fvar>()? {
            axes.extend(fvar.axes.iter().map(|a| FontAxis {
                tag: Tag::new(&a.axis_tag).to_string(),
                name_id: a.axis_name_id,
                name: name(a.axis_name_id),
                min: a.min_value,
                max: a.max_value,
                default: a.default_value,
                hidden: a.flags & 1 != 0,
            }));
            instances.extend(fvar.instances.iter().map(|i| {
                FontInstance {
                    name_id: i.subfamily_name_id,
                    name: name(i.subfamily_name_id),
                    postscript_name: name(i.postscript_name_id),
                    coordinates: i
                        .coordinates
                        .iter()
                        .map(|(t, v)| (t.to_string(), *v))
                        .collect(),
                }
            }));
        }
        let meta = font.get::<Meta>()?;
        let languages = |tag, budget: &mut Budget| match meta.as_ref().and_then(|m| m.data.get(tag))
        {
            Some(MetaValue::Text(s)) => language_list(s, budget),
            _ => Ok(Vec::new()),
        };
        let design_languages = languages("dlng", &mut budget)?;
        let supported_languages = languages("slng", &mut budget)?;
        let (layout, features) = super::layout::features(&mut font, options)?;
        let stat = super::layout::stat(&mut font)?;
        let outline = if font.contains(Tag::new(b"glyf")) {
            Some("glyf".into())
        } else if font.contains(Tag::new(b"CFF ")) {
            Some("cff".into())
        } else if font.contains(Tag::new(b"CFF2")) {
            Some("cff2".into())
        } else {
            None
        };
        let mut tables: Vec<_> = font.tags().iter().map(ToString::to_string).collect();
        tables.sort_unstable();
        Ok(FontInfo {
            face,
            format: self.format.to_string(),
            outline,
            best_family_name,
            best_subfamily_name,
            best_full_name,
            full_name: name(4),
            version: name(5),
            copyright: name(0),
            names,
            units_per_em: head.units_per_em,
            num_glyphs: font.glyph_count()? as u32,
            bbox: [head.x_min, head.y_min, head.x_max, head.y_max],
            font_revision: head.font_revision,
            created,
            modified,
            ascent: hhea.ascent,
            descent: hhea.descent,
            line_gap: hhea.line_gap,
            effective_ascent: i32::from(typo.map_or(hhea.ascent, |o| o.s_typo_ascender)).abs(),
            effective_descent: -i32::from(typo.map_or(hhea.descent, |o| o.s_typo_descender)).abs(),
            effective_line_gap: i32::from(typo.map_or(hhea.line_gap, |o| o.s_typo_line_gap)),
            typo_ascent: os2.map(|o| o.s_typo_ascender),
            typo_descent: os2.map(|o| o.s_typo_descender),
            typo_line_gap: os2.map(|o| o.s_typo_line_gap),
            win_ascent: os2.map(|o| o.us_win_ascent),
            win_descent: os2.map(|o| o.us_win_descent),
            fs_selection: os2.map(|o| o.fs_selection),
            use_typo_metrics: os2.map(|_| typo.is_some()),
            family_class: os2.map(|o| o.s_family_class),
            panose: os2.map(|o| o.base.panose.to_vec()),
            weight_class: os2.map(|o| o.us_weight_class),
            width_class: os2.map(|o| o.us_width_class),
            embedding_flags: os2.map(|o| o.fs_type),
            italic: os2.map_or(head.mac_style & 2 != 0, |o| o.fs_selection & 1 != 0),
            cap_height: os2.filter(|o| o.version >= 2).map(|o| o.s_cap_height),
            x_height: os2.filter(|o| o.version >= 2).map(|o| o.sx_height),
            underline_position: post.map(|p| p.underline_position),
            underline_thickness: post.map(|p| p.underline_thickness),
            italic_angle: post.map(|p| p.italic_angle),
            fixed_pitch: post.map(|p| p.is_fixed_pitch != 0),
            axes,
            instances,
            features,
            layout,
            stat,
            design_languages,
            supported_languages,
            palettes: if options.include_palettes {
                palettes(&mut font, &mut budget)?
            } else {
                vec![]
            },
            tables,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use font_test_data::{VAZIRMATN_VAR, ttc::TTC};

    #[test]
    fn inspect_bitmap_only_font() {
        let data = include_bytes!("../tests/fixtures/bitmap-only.ttf");
        let font = FontFile::from_bytes(data.as_slice().into()).unwrap();
        let info = font.info(&FontInfoOptions::default()).unwrap();
        assert_eq!(info.outline, None);
        assert_eq!(info.units_per_em, 1000);
        assert_eq!(info.num_glyphs, 3);
        assert_eq!(info.created, 3_800_000_000);
        assert!(info.tables.iter().any(|tag| tag == "sbix"));
    }

    #[test]
    fn inspect_variable_font() {
        let file = FontFile::from_bytes(VAZIRMATN_VAR.into()).unwrap();
        let info = file.info(&FontInfoOptions::default()).unwrap();
        assert!(info.axes.iter().any(|a| a.tag == "wght"));
        assert!(info.num_glyphs > 1);
        assert_eq!(
            info.face.family_name,
            file.faces(None).unwrap()[0].family_name
        );
        assert!(info.panose.is_none());
        assert!(info.created > 0);
        let points = file.coverage(None, CmapPolicy::Unicode).unwrap();
        let cp = char::from_u32(points.ranges[0].0).unwrap();
        let glyphs = file
            .glyphs(None, CmapPolicy::Unicode, Some(&format!("{cp}{cp}")), false)
            .unwrap();
        assert_eq!(glyphs.len(), 2);
        assert!(glyphs[0].advance_width.is_some());
        assert_eq!(glyphs[0].id, glyphs[1].id);
    }

    #[test]
    fn name_records_are_charged_with_their_language_labels() {
        let data = include_bytes!("../tests/fixtures/web.ttf");
        let file = FontFile::from_bytes(data.as_slice().into()).unwrap();
        let mut budget = Budget::new(MAX_OUTPUT);
        let names = name_records(&mut file.load(0).unwrap(), &mut budget).unwrap();
        let used = MAX_OUTPUT - budget.0;
        let labels: usize = names
            .iter()
            .filter_map(|n| n.language.as_ref())
            .map(|l| l.len() + ALLOC_OVERHEAD)
            .sum();
        assert!(labels > 0);
        assert!(used >= labels + names.len() * std::mem::size_of::<NameRecord>());
        let again = name_records(&mut file.load(0).unwrap(), &mut Budget::new(used)).unwrap();
        assert_eq!(again.len(), names.len());
        let result = name_records(&mut file.load(0).unwrap(), &mut Budget::new(used - 1));
        assert!(matches!(result, Err(Error::Limit)));
    }

    #[test]
    fn language_lists_keep_values_and_stop_at_the_budget() {
        let mut budget = Budget::new(MAX_OUTPUT);
        assert_eq!(
            language_list(" Latn, Arab ,,Cyrl", &mut budget).unwrap(),
            ["Latn", "Arab", "Cyrl"]
        );
        assert!(language_list("", &mut budget).unwrap().is_empty());
        let used = MAX_OUTPUT - budget.0;
        let text = "Latn,Arab,Cyrl";
        let mut exact = Budget::new(used);
        assert_eq!(language_list(text, &mut exact).unwrap().len(), 3);
        let mut short = Budget::new(used - 1);
        assert!(matches!(language_list(text, &mut short), Err(Error::Limit)));
        // Many one-byte labels cost far more than the bytes of the text.
        let dense = "a,".repeat(1 << 16);
        assert!(matches!(
            language_list(&dense, &mut Budget::new(dense.len())),
            Err(Error::Limit)
        ));
    }

    fn with_languages(design: Option<&str>, supported: Option<&str>) -> FontInfo {
        let data = include_bytes!("../tests/fixtures/web.ttf");
        let file = FontFile::from_bytes(data.as_slice().into()).unwrap();
        let mut font = file.load(0).unwrap();
        let mut meta = Meta::default();
        for (tag, value) in [("dlng", design), ("slng", supported)] {
            if let Some(value) = value {
                meta.data.insert(tag.into(), MetaValue::Text(value.into()));
            }
        }
        font.insert(Box::new(meta));
        let bytes = font.write(&Default::default()).unwrap();
        let file = FontFile::from_bytes(bytes.into()).unwrap();
        file.info(&FontInfoOptions::default()).unwrap()
    }

    #[test]
    fn language_metadata_lists_each_tag_independently() {
        let info = with_languages(Some("Latn, Grek"), None);
        assert_eq!(info.design_languages, ["Latn", "Grek"]);
        assert!(info.supported_languages.is_empty());
        let info = with_languages(None, Some("en-US,fr"));
        assert!(info.design_languages.is_empty());
        assert_eq!(info.supported_languages, ["en-US", "fr"]);
        let info = with_languages(Some("Latn"), Some("Latn,Cyrl"));
        assert_eq!(info.design_languages, ["Latn"]);
        assert_eq!(info.supported_languages, ["Latn", "Cyrl"]);
        let info = with_languages(None, None);
        assert!(info.design_languages.is_empty() && info.supported_languages.is_empty());
    }

    #[test]
    fn palette_records_keep_values_and_stop_at_the_budget() {
        let file = FontFile::from_bytes(font_test_data::NOTO_COLOR_EMOJI_FLAGS.into()).unwrap();
        let info = file
            .info(&FontInfoOptions {
                include_palettes: true,
                ..Default::default()
            })
            .unwrap();
        let entries: usize = info.palettes.iter().map(|p| p.colors.len()).sum();
        assert!(entries > 0);
        assert!(
            info.palettes
                .iter()
                .all(|p| p.entry_name_ids.len() == p.colors.len())
        );
        let mut font = file.load(0).unwrap();
        let mut budget = Budget::new(MAX_OUTPUT);
        palettes(&mut font, &mut budget).unwrap();
        let used = MAX_OUTPUT - budget.0;
        assert!(palettes(&mut font, &mut Budget::new(used)).is_ok());
        assert!(matches!(
            palettes(&mut font, &mut Budget::new(used - 1)),
            Err(Error::Limit)
        ));
    }

    #[test]
    fn list_collection_faces() {
        let file = FontFile::from_bytes(TTC.into()).unwrap();
        let faces = file.faces(None).unwrap();
        assert_eq!(faces.len(), file.face_count());
        assert_eq!(faces[1].index, 1);
    }
}
