//! Select characters and glyphs, restrict variation axes, and serialize one face.
use super::*;
use crate::glyphs::Mapping;
use fontoxide_subset::{Item, Options, Subsetter};
use fontoxide_ttlib::tables::{Cmap, Fvar, cmap::CmapSubtable};
use fontoxide_varlib::instancer::{
    AxisLimits, AxisTriple, InstancerOptions, instantiate_variable_font,
};
use std::collections::BTreeMap;

/// User coordinates for one variation axis.
#[derive(Debug, serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum AxisSetting {
    /// Produce a single design coordinate.
    Pin(f64),
    /// Restrict the design interval, keeping omitted endpoints.
    Range {
        /// Lower endpoint in design units.
        min: Option<f64>,
        /// Target default design coordinate.
        default: Option<f64>,
        /// Upper endpoint in design units.
        max: Option<f64>,
    },
}

/// How to handle an explicitly requested character or glyph absent from the face.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Missing {
    /// Skip missing selections.
    Ignore,
    /// Fail when a requested item is absent.
    Error,
}

/// Selectors and preservation policies for a standalone font subset.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct SubsetOptions {
    /// Collection index or PostScript name.
    pub face: Option<FaceSelector>,
    /// Output wrapper, defaulting to the input wrapper.
    pub format: Option<OutputFormat>,
    /// Compression effort for WOFF2 output (0 to 11, default 8).
    pub woff2_quality: Option<u32>,
    /// Character map used for Unicode selection.
    pub cmap: CmapPolicy,
    /// Select Unicode scalars in this text.
    pub text: Option<String>,
    /// Inclusive Unicode scalar intervals.
    pub ranges: Option<Vec<(u32, u32)>>,
    /// Original glyph IDs to retain.
    pub glyph_ids: Option<Vec<u32>>,
    /// Exact source glyph names to retain.
    pub glyph_names: Option<Vec<String>>,
    /// Select every glyph for instancing.
    pub all_glyphs: bool,
    /// Layout feature tags to retain.
    pub features: Option<Vec<String>>,
    /// Script or script.language tags to retain.
    pub scripts: Option<Vec<String>>,
    /// Variation-axis pins and ranges, keyed by axis tag.
    pub axes: BTreeMap<String, AxisSetting>,
    /// Name IDs to retain in addition to references from other tables.
    pub name_ids: Option<Vec<u16>>,
    /// Raw language IDs to retain.
    pub name_language_ids: Option<Vec<u16>>,
    /// Optional tables to omit from the subset.
    pub drop_tables: Vec<String>,
    /// Preserve original IDs for selected glyphs.
    pub retain_glyph_ids: bool,
    /// Preserve source PostScript glyph names.
    pub retain_glyph_names: bool,
    /// Keep hinting instructions by default.
    pub hinting: Option<bool>,
    /// Retain the visible outline of glyph zero.
    pub notdef_outline: bool,
    /// Include substitution outputs when retaining layout features.
    pub layout_closure: Option<bool>,
    /// Include available mirrored Unicode partners.
    pub bidi_closure: Option<bool>,
    /// Retain all variation sequences for selected base characters.
    pub all_variation_sequences: bool,
    /// Keep names in legacy platform encodings.
    pub legacy_names: Option<bool>,
    /// Update the names for the new default variation location.
    pub update_instance_names: bool,
    /// Emit static CFF1 outlines when every CFF2 axis is pinned.
    pub downgrade_cff2: bool,
    /// Policy for missing characters, defaulting to ignore.
    pub missing_unicode: Option<Missing>,
    /// Policy for missing glyph IDs or names, defaulting to error.
    pub missing_glyph: Option<Missing>,
}

pub(super) fn validate_tag(tag: &str) -> Result<()> {
    if tag.len() != 4 || !tag.bytes().all(|b| (32..=126).contains(&b)) {
        return Err(Error::Value(format!("invalid OpenType tag: {tag:?}")));
    }
    Ok(())
}

fn configure(font: &Font, opts: &SubsetOptions) -> Result<Options> {
    let strings = |tags: Option<&Vec<String>>| {
        tags.map_or_else(
            || vec![Item::Str("*".into())],
            |v| v.iter().cloned().map(Item::Str).collect(),
        )
    };
    let mut options = Options {
        layout_features: strings(opts.features.as_ref()),
        layout_scripts: strings(opts.scripts.as_ref()),
        hinting: opts.hinting.unwrap_or(true),
        glyph_names: opts.retain_glyph_names,
        retain_gids: opts.retain_glyph_ids,
        notdef_outline: opts.notdef_outline,
        layout_closure: opts.layout_closure.unwrap_or(true),
        bidi_closure: opts.bidi_closure.unwrap_or(true),
        retain_all_variation_sequences: opts.all_variation_sequences || opts.all_glyphs,
        name_legacy: opts.legacy_names.unwrap_or(true),
        name_ids: opts
            .name_ids
            .as_deref()
            .unwrap_or(&[0, 1, 2, 3, 4, 5, 6, 13, 14])
            .iter()
            .map(|&n| Item::Int(n.into()))
            .collect(),
        name_languages: opts.name_language_ids.as_ref().map_or_else(
            || vec![Item::Str("*".into())],
            |ids| ids.iter().map(|&n| Item::Int(n.into())).collect(),
        ),
        ..Default::default()
    };
    for tag in opts.features.iter().flatten() {
        validate_tag(tag)?
    }
    for script in opts.scripts.iter().flatten() {
        if let Some((s, l)) = script.split_once('.') {
            validate_tag(s)?;
            validate_tag(l)?;
        } else {
            validate_tag(script)?
        }
    }
    let drop_graphite = font.contains(Tag::new(b"GSUB")) || font.contains(Tag::new(b"GPOS"));
    options.drop_tables = ["DSIG", "LTSH", "JSTF", "EBSC"]
        .map(|tag| Item::Str(tag.into()))
        .into();
    if drop_graphite {
        options
            .drop_tables
            .extend(["Feat", "Glat", "Gloc", "Silf", "Sill"].map(|s| Item::Str(s.into())))
    }
    for (required, consumer) in [
        ("CPAL", "COLR"),
        ("CBLC", "CBDT"),
        ("CBDT", "CBLC"),
        ("EBLC", "EBDT"),
        ("EBDT", "EBLC"),
        ("vhea", "vmtx"),
        ("vmtx", "vhea"),
        ("fvar", "gvar"),
        ("fvar", "HVAR"),
        ("fvar", "VVAR"),
        ("fvar", "MVAR"),
        ("fvar", "avar"),
    ] {
        if opts.drop_tables.iter().any(|s| s == required)
            && !opts.drop_tables.iter().any(|s| s == consumer)
            && font.contains(Tag(consumer
                .as_bytes()
                .try_into()
                .expect("four-byte table tag")))
        {
            return Err(Error::Value(format!("{consumer} requires {required}")));
        }
    }
    for tag in &opts.drop_tables {
        validate_tag(tag)?;
        if matches!(
            tag.as_str(),
            "head"
                | "maxp"
                | "cmap"
                | "hhea"
                | "hmtx"
                | "name"
                | "OS/2"
                | "post"
                | "glyf"
                | "loca"
                | "CFF "
                | "CFF2"
        ) {
            return Err(Error::Value(format!("required table: {tag}")));
        }
        options.drop_tables.push(Item::Str(tag.trim_end().into()));
    }
    // These tables contain no glyph references and can be retained as raw bytes.
    options
        .no_subset_tables
        .extend(["meta", "ltag", "PCLT", "FFTM"].map(|s| Item::Str(s.into())));
    for t in font.tags() {
        let tag = t.to_string();
        let name = tag.trim_end();
        if options
            .drop_tables
            .iter()
            .chain(&options.no_subset_tables)
            .any(|i| matches!(i,Item::Str(s) if s==name))
        {
            continue;
        }
        if !matches!(
            name,
            "cmap"
                | "glyf"
                | "hmtx"
                | "vmtx"
                | "hdmx"
                | "gvar"
                | "VORG"
                | "post"
                | "GSUB"
                | "GPOS"
                | "GDEF"
                | "EBLC"
                | "CBLC"
                | "EBDT"
                | "CBDT"
                | "sbix"
                | "kern"
                | "SVG"
                | "MATH"
                | "VARC"
                | "ankr"
                | "bsln"
                | "lcar"
                | "opbd"
                | "prop"
                | "CFF"
                | "CFF2"
                | "COLR"
                | "HVAR"
                | "VVAR"
        ) {
            return Err(Error::Unsupported(format!(
                "specify dropTables to omit unsupported table {tag}"
            )));
        }
    }
    Ok(options)
}

fn instance(font: &mut Font, opts: &SubsetOptions) -> Result<()> {
    if opts.axes.is_empty() && !opts.downgrade_cff2 && !opts.update_instance_names {
        return Ok(());
    }
    let cff2 = font.contains(Tag::new(b"CFF2"));
    let var = font
        .get::<Fvar>()?
        .ok_or_else(|| Error::Value("axis options require a variable font".into()))?;
    let mut limits = AxisLimits::new();
    let mut pins = 0;
    for (tag, setting) in &opts.axes {
        validate_tag(tag)?;
        let a = var
            .axes
            .iter()
            .find(|a| a.axis_tag == tag.as_bytes())
            .ok_or_else(|| Error::Value(format!("unknown axis {tag}")))?;
        if !(a.min_value <= a.default_value && a.default_value <= a.max_value) {
            return Err(Error::Parse("invalid source axis bounds".into()));
        }
        let (lo, def, hi) = match *setting {
            AxisSetting::Pin(n) => (n, n, n),
            AxisSetting::Range { min, default, max } => {
                if min.zip(max).is_some_and(|(min, max)| min > max) {
                    return Err(Error::Value("inverted axis range".into()));
                }
                (
                    min.unwrap_or(a.min_value),
                    default.unwrap_or(a.default_value),
                    max.unwrap_or(a.max_value),
                )
            }
        };
        if ![lo, def, hi].iter().all(|n| n.is_finite()) {
            return Err(Error::Value("axis values must be finite".into()));
        }
        let lo = lo.clamp(a.min_value, a.max_value);
        let hi = hi.clamp(a.min_value, a.max_value);
        let def = def.clamp(lo, hi);
        pins += usize::from(lo == hi);
        limits.insert(
            tag.clone(),
            Some(
                AxisTriple::new(Some(lo), Some(def), Some(hi))
                    .map_err(|e| Error::Value(e.to_string()))?,
            ),
        );
    }
    if opts.downgrade_cff2 && (!cff2 || pins != var.axes.len()) {
        return Err(Error::Value(
            "CFF2 downgrade requires pinning every axis of a CFF2 font".into(),
        ));
    }
    if opts.update_instance_names && !font.contains(Tag::new(b"STAT")) {
        return Err(Error::Value("name updates require STAT".into()));
    }
    instantiate_variable_font(
        font,
        &limits,
        &InstancerOptions {
            update_font_names: opts.update_instance_names,
            downgrade_cff2: opts.downgrade_cff2,
            ..Default::default()
        },
    )
    .map_err(|e| Error::Value(e.to_string()))
}

impl FontFile {
    /// Build a standalone subset from the union of the supplied selectors.
    pub fn subset(&self, opts: &SubsetOptions) -> Result<Vec<u8>> {
        let format = opts.format.unwrap_or(match self.format {
            FontFormat::Woff => OutputFormat::Woff,
            FontFormat::Woff2 => OutputFormat::Woff2,
            _ => OutputFormat::Sfnt,
        });
        let quality = compression_quality(format, opts.woff2_quality)?;
        let selectors = opts.text.is_some()
            || opts.ranges.is_some()
            || opts.glyph_ids.is_some()
            || opts.glyph_names.is_some();
        if opts.all_glyphs == selectors {
            return Err(Error::Value(
                "select glyphs by text, ranges, IDs or names, or select all glyphs".into(),
            ));
        }
        let mut font = self.load(self.face_index(opts.face.as_ref())?)?;
        instance(&mut font, opts)?;
        let options = configure(&font, opts)?;
        let mapping = Mapping::read(&mut font, opts.cmap)?;
        let count = font.glyph_count()? as u32;
        let mut gids: BTreeSet<_> = opts.glyph_ids.iter().flatten().copied().collect();
        if opts.all_glyphs {
            gids.extend(0..count);
        }
        if let Some(names) = &opts.glyph_names {
            let order = font.glyph_order()?;
            let ids: BTreeMap<_, _> = order
                .names()
                .iter()
                .enumerate()
                .map(|(i, s)| (s, i as u32))
                .collect();
            for name in names {
                if let Some(id) = ids.get(name) {
                    gids.insert(*id);
                } else if opts.missing_glyph != Some(Missing::Ignore) {
                    return Err(Error::Value(format!("unknown glyph name: {name}")));
                }
            }
        }
        if opts.missing_glyph != Some(Missing::Ignore) && gids.last().is_some_and(|&id| id >= count)
        {
            return Err(Error::Value("unknown glyph ID".into()));
        }
        gids.retain(|&id| id < count);
        let mut points = BTreeSet::new();
        if let Some(text) = &opts.text {
            points.extend(text.chars().map(u32::from));
        }
        // Normalize overlaps before expanding to at most the Unicode scalar space.
        let mut ranges = opts.ranges.clone().unwrap_or_default();
        ranges.sort_unstable();
        let mut next = 0;
        for (lo, hi) in ranges {
            if hi < lo || char::from_u32(lo).is_none() || char::from_u32(hi).is_none() {
                return Err(Error::Value("invalid Unicode range".into()));
            }
            points.extend((lo.max(next)..=hi).filter(|&n| char::from_u32(n).is_some()));
            next = next.max(hi + 1);
        }
        points.extend(
            mapping
                .nominal
                .iter()
                .filter_map(|(&cp, id)| gids.contains(id).then_some(cp)),
        );
        // A selector can be meaningful without its own nominal mapping. Collect
        // covered pairs once so strict range checks do not rescan format 14.
        let mut sequences = BTreeSet::new();
        if opts.missing_unicode == Some(Missing::Error) {
            for (&selector, entries) in &mapping.variations {
                if !opts.all_variation_sequences && !opts.all_glyphs && !points.contains(&selector)
                {
                    continue;
                }
                for &(base, alternate) in entries {
                    if points.contains(&base)
                        && alternate
                            .or_else(|| mapping.id(base))
                            .is_some_and(|g| g != 0)
                    {
                        sequences.insert(base);
                        sequences.insert(selector);
                    }
                }
            }
        }
        let mut nominal = mapping.nominal.clone();
        for &cp in &points {
            match mapping.id(cp) {
                Some(id) if !nominal.contains_key(&cp) => {
                    Arc::make_mut(&mut nominal).insert(cp, id);
                }
                None if opts.missing_unicode == Some(Missing::Error)
                    && !sequences.contains(&cp) =>
                {
                    return Err(Error::Value(format!("missing U+{cp:04X}")));
                }
                _ => {}
            }
        }
        if let Some(cmap) = font.get::<Cmap>()? {
            cmap.tables.retain(|s| s.format == 14);
            let mut unicode = CmapSubtable::new(12);
            unicode.platform_id = 3;
            unicode.plat_enc_id = 10;
            unicode.language = Some(0);
            unicode.cmap = nominal;
            cmap.tables.push(unicode);
        }
        let mut subset = Subsetter::new(options);
        subset.populate(
            &[],
            &gids.into_iter().collect::<Vec<_>>(),
            &points.into_iter().collect::<Vec<_>>(),
            "",
        );
        subset.subset(&mut font).map_err(|e| match e {
            fontoxide_subset::Error::Unsupported(_) => Error::Unsupported(e.to_string()),
            _ => Error::Parse(e.to_string()),
        })?;
        font.flavor_data = None;
        write_font(&mut font, format, quality)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use font_test_data::{NOTO_COLOR_EMOJI_FLAGS, NOTO_SANS_JP_CFF, VAZIRMATN_VAR};

    #[test]
    fn keeps_or_drops_vertical_metrics_as_a_pair() {
        let font = FontFile::from_bytes(font_test_data::MPLUS1CODE_VERTICAL_SUBSET.into()).unwrap();
        let mut options = SubsetOptions {
            all_glyphs: true,
            ..Default::default()
        };
        let bytes = font.subset(&options).unwrap();
        let mut face = FontFile::from_bytes(bytes.into()).unwrap().load(0).unwrap();
        let vhea = face.table_data(Tag::new(b"vhea")).unwrap();
        let vmtx = face.table_data(Tag::new(b"vmtx")).unwrap();
        let metric_count = usize::from(u16::from_be_bytes([vhea[34], vhea[35]]));
        let glyph_count = face.glyph_count().unwrap();
        assert!((1..=glyph_count).contains(&metric_count));
        assert_eq!(
            vmtx.len(),
            4 * metric_count + 2 * (glyph_count - metric_count)
        );

        options.drop_tables.push("vmtx".into());
        assert!(matches!(font.subset(&options), Err(Error::Value(_))));
        options.drop_tables.push("vhea".into());
        let bytes = font.subset(&options).unwrap();
        let face = FontFile::from_bytes(bytes.into()).unwrap().load(0).unwrap();
        assert!(!face.contains(Tag::new(b"vhea")));
        assert!(!face.contains(Tag::new(b"vmtx")));
    }

    #[test]
    fn subset_keeps_requested_mapping_and_format() {
        let font = FontFile::from_bytes(NOTO_SANS_JP_CFF.into()).unwrap();
        let coverage = font.coverage(None, CmapPolicy::Unicode).unwrap();
        let cp = coverage.ranges[0].0;
        let bytes = font
            .subset(&SubsetOptions {
                text: Some(char::from_u32(cp).unwrap().to_string()),
                format: Some(OutputFormat::Woff2),
                ..Default::default()
            })
            .unwrap();
        let output = FontFile::from_bytes(bytes.into()).unwrap();
        assert_eq!(output.format(), FontFormat::Woff2);
        assert_eq!(
            output.coverage(None, CmapPolicy::Unicode).unwrap().ranges,
            vec![(cp, cp)]
        );
        assert!(
            output.load(0).unwrap().glyph_count().unwrap()
                < font.load(0).unwrap().glyph_count().unwrap()
        );
    }

    #[test]
    fn drops_obsolete_tables_only_when_subsetting() {
        use fontoxide_ttlib::table::DefaultTable;

        let source = FontFile::from_bytes(
            include_bytes!("../tests/fixtures/web.ttf")
                .as_slice()
                .into(),
        )
        .unwrap();
        let options = SubsetOptions {
            text: Some("A".into()),
            ..Default::default()
        };
        let expected = source.subset(&options).unwrap();
        for tag in [b"LTSH", b"JSTF", b"EBSC", b"zzzz"] {
            let mut font = source.load(0).unwrap();
            font.insert(Box::new(DefaultTable::new(Tag::new(tag), vec![0; 8])));
            let bytes = write_font(&mut font, OutputFormat::Sfnt, 8).unwrap();
            let input = FontFile::from_bytes(bytes.into()).unwrap();
            let explicit = SubsetOptions {
                text: options.text.clone(),
                drop_tables: vec![String::from_utf8_lossy(tag).into_owned()],
                ..Default::default()
            };
            assert_eq!(input.subset(&explicit).unwrap(), expected);
            if tag == b"zzzz" {
                assert!(matches!(input.subset(&options), Err(Error::Unsupported(_))));
            } else {
                assert_eq!(input.subset(&options).unwrap(), expected);
                let bytes = input.convert(OutputFormat::Sfnt, None).unwrap();
                let converted = FontFile::from_bytes(bytes.into()).unwrap().load(0).unwrap();
                assert!(converted.contains(Tag::new(tag)));
            }
        }
    }

    #[test]
    fn pin_all_axes_and_keep_all_glyphs() {
        let font = FontFile::from_bytes(VAZIRMATN_VAR.into()).unwrap();
        let opts = SubsetOptions {
            all_glyphs: true,
            axes: BTreeMap::from([("wght".into(), AxisSetting::Pin(400.0))]),
            ..Default::default()
        };
        let output = FontFile::from_bytes(font.subset(&opts).unwrap().into()).unwrap();
        let mut static_font = output.load(0).unwrap();
        assert!(!static_font.contains(Tag::new(b"fvar")));
        assert_eq!(
            static_font.glyph_count().unwrap(),
            font.load(0).unwrap().glyph_count().unwrap()
        );
    }

    #[test]
    fn downgrade_pinned_cff2() {
        let source = FontFile::from_bytes(font_test_data::CANTARELL_VF_TRIMMED.into()).unwrap();
        let mut font = source.load(0).unwrap();
        assert!(font.contains(Tag::new(b"CFF2")));
        let axes = font
            .require::<Fvar>()
            .unwrap()
            .axes
            .iter()
            .map(|a| {
                (
                    Tag::new(&a.axis_tag).to_string(),
                    AxisSetting::Pin(a.default_value),
                )
            })
            .collect();
        let output = source
            .subset(&SubsetOptions {
                all_glyphs: true,
                axes,
                downgrade_cff2: true,
                ..Default::default()
            })
            .unwrap();
        let static_font = FontFile::from_bytes(output.into())
            .unwrap()
            .load(0)
            .unwrap();
        assert!(static_font.contains(Tag::new(b"CFF ")));
        assert!(!static_font.contains(Tag::new(b"fvar")));
    }

    #[test]
    fn keep_color_layers_and_flag_ligature() {
        let font = FontFile::from_bytes(NOTO_COLOR_EMOJI_FLAGS.into()).unwrap();
        assert!(matches!(
            font.subset(&SubsetOptions {
                text: Some("🇪🇨".into()),
                drop_tables: vec!["CPAL".into()],
                ..Default::default()
            }),
            Err(Error::Value(_))
        ));
        let opts = SubsetOptions {
            text: Some("🇪🇨".into()),
            format: Some(OutputFormat::Woff2),
            ..Default::default()
        };
        let output = FontFile::from_bytes(font.subset(&opts).unwrap().into()).unwrap();
        let subset = output.load(0).unwrap();
        for name in [b"COLR", b"CPAL", b"GSUB"] {
            assert!(subset.contains(Tag::new(name)));
        }
    }
}
