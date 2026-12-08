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
    Pin(f64),
    Range {
        min: Option<f64>,
        default: Option<f64>,
        max: Option<f64>,
    },
}

/// How to handle an explicitly requested character or glyph absent from the face.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Missing {
    Ignore,
    Error,
}

/// Selectors and preservation policies for a standalone font subset.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct SubsetOptions {
    pub face: Option<FaceSelector>,
    pub format: Option<OutputFormat>,
    pub cmap: CmapPolicy,
    pub text: Option<String>,
    pub ranges: Option<Vec<(u32, u32)>>,
    pub glyph_ids: Option<Vec<u32>>,
    pub glyph_names: Option<Vec<String>>,
    pub all_glyphs: bool,
    pub features: Option<Vec<String>>,
    pub scripts: Option<Vec<String>>,
    pub axes: BTreeMap<String, AxisSetting>,
    pub name_ids: Option<Vec<u16>>,
    pub name_language_ids: Option<Vec<u16>>,
    pub drop_tables: Vec<String>,
    pub retain_glyph_ids: bool,
    pub retain_glyph_names: bool,
    pub hinting: Option<bool>,
    pub notdef_outline: bool,
    pub layout_closure: Option<bool>,
    pub bidi_closure: Option<bool>,
    pub all_variation_sequences: bool,
    pub legacy_names: Option<bool>,
    pub update_instance_names: bool,
    pub downgrade_cff2: bool,
    pub missing_unicode: Option<Missing>,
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
        retain_all_variation_sequences: opts.all_variation_sequences,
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
    options.drop_tables = vec![Item::Str("DSIG".into())];
    if drop_graphite {
        options
            .drop_tables
            .extend(["Feat", "Glat", "Gloc", "Silf", "Sill"].map(|s| Item::Str(s.into())))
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
        let options = configure(&font, opts)?;
        instance(&mut font, opts)?;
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
        let mut nominal = (*mapping.nominal).clone();
        for &cp in &points {
            if let Some(id) = mapping.id(cp) {
                nominal.insert(cp, id);
            } else if opts.missing_unicode == Some(Missing::Error)
                && !mapping
                    .variations
                    .get(&cp)
                    .is_some_and(|v| v.iter().any(|(base, _)| points.contains(base)))
                && !mapping.variations.iter().any(|(selector, entries)| {
                    (opts.all_variation_sequences || points.contains(selector))
                        && entries
                            .iter()
                            .any(|(base, gid)| *base == cp && gid.is_some())
                })
            {
                return Err(Error::Value(format!("missing U+{cp:04X}")));
            }
        }
        if let Some(cmap) = font.get::<Cmap>()? {
            cmap.tables.retain(|s| s.format == 14);
            let mut unicode = CmapSubtable::new(12);
            unicode.platform_id = 3;
            unicode.plat_enc_id = 10;
            unicode.language = Some(0);
            unicode.cmap = Arc::new(nominal);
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
        let format = opts.format.unwrap_or(match self.format {
            FontFormat::Woff => OutputFormat::Woff,
            FontFormat::Woff2 => OutputFormat::Woff2,
            _ => OutputFormat::Sfnt,
        });
        write_font(&mut font, format)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use font_test_data::{NOTO_COLOR_EMOJI_FLAGS, NOTO_SANS_JP_CFF, VAZIRMATN_VAR};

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
    fn keep_color_layers_and_flag_ligature() {
        let font = FontFile::from_bytes(NOTO_COLOR_EMOJI_FLAGS.into()).unwrap();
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
