//! OpenType script, language-system and style-attribute records.
use super::*;
use fontoxide_ttlib::{
    ot::types::{AxisValue, FeatureList, ScriptList},
    tables::{Gpos, Gsub, Stat},
};

fn layout_records(
    table: &str,
    scripts: Option<&ScriptList>,
    features: Option<&FeatureList>,
) -> Vec<LayoutRecord> {
    let mut records = Vec::new();
    let tag = |i: u16| {
        features?
            .feature_record
            .get(i as usize)
            .map(|f| f.feature_tag.to_string())
    };
    for s in scripts.into_iter().flat_map(|l| &l.script_record) {
        let Some(script) = s.script.as_ref() else {
            continue;
        };
        for (language, system) in
            script
                .default_lang_sys
                .as_deref()
                .map(|l| (None, l))
                .into_iter()
                .chain(script.lang_sys_record.iter().filter_map(|r| {
                    Some((Some(r.lang_sys_tag.to_string()), r.lang_sys.as_deref()?))
                }))
        {
            records.push(LayoutRecord {
                table: table.to_owned(),
                script: s.script_tag.to_string(),
                language,
                required_feature: tag(system.req_feature_index),
                features: system
                    .feature_index
                    .iter()
                    .filter_map(|i| tag(*i))
                    .collect(),
            });
        }
    }
    records
}

// The script fallback (`DFLT`, `dflt`, `latn`) and the `kern` entry for a font
// with a `kern` table follow `getAvailableFeatures` of fontkit 3.0.0 (MIT). See
// THIRD_PARTY_NOTICES.md.
pub(super) fn features(
    font: &mut Font,
    options: &FontInfoOptions,
) -> Result<(Vec<LayoutRecord>, Vec<String>)> {
    let mut layout = vec![];
    let mut summary = BTreeSet::new();
    for name in ["GSUB", "GPOS"] {
        let (scripts, features) = match name {
            "GSUB" => {
                let Some(t) = font.get::<Gsub>()? else {
                    continue;
                };
                (t.script_list.as_deref(), t.feature_list.as_deref())
            }
            _ => {
                let Some(t) = font.get::<Gpos>()? else {
                    continue;
                };
                (t.script_list.as_deref(), t.feature_list.as_deref())
            }
        };
        let records = layout_records(name, scripts, features);
        if options.feature_script.is_none() && options.feature_language.is_none() {
            summary.extend(
                features
                    .into_iter()
                    .flat_map(|l| l.feature_record.iter().map(|f| f.feature_tag.to_string())),
            );
        } else if let Some(script) = options
            .feature_script
            .as_deref()
            .into_iter()
            .chain(["DFLT", "dflt", "latn"])
            .find(|s| records.iter().any(|r| &r.script == s))
        {
            let mut systems = records.iter().filter(|r| r.script == script);
            if let Some(record) = systems
                .clone()
                .find(|r| r.language == options.feature_language)
                .or_else(|| systems.find(|r| r.language.is_none()))
            {
                summary.extend(
                    record
                        .required_feature
                        .iter()
                        .chain(&record.features)
                        .cloned(),
                );
            }
        }
        layout.extend(records);
    }
    if font.contains(Tag::new(b"morx")) {
        use read_fonts::{FontRead, tables::morx::Morx};
        let data = font.table_data(Tag::new(b"morx"))?;
        let table = Morx::read(data.as_slice().into()).map_err(|e| Error::Parse(e.to_string()))?;
        if options.feature_script.is_some() || options.feature_language.is_some() {
            summary.clear();
        }
        for chain in table.chains().iter() {
            for feature in chain.map_err(|e| Error::Parse(e.to_string()))?.features() {
                if let Some(tag) = aat_feature(feature.feature_type(), feature.feature_settings()) {
                    summary.insert(tag);
                }
            }
        }
    }
    if font.contains(Tag::new(b"kern")) {
        summary.insert("kern".into());
    }
    Ok((layout, summary.into_iter().collect()))
}

pub(super) fn stat(font: &mut Font) -> Result<Option<FontStat>> {
    let Some(t) = font.get::<Stat>()? else {
        return Ok(None);
    };
    let axes = t
        .design_axis_record
        .iter()
        .flat_map(|r| &r.axis)
        .map(|a| StatAxis {
            ordering: a.axis_ordering,
            name_id: a.axis_name_id,
            tag: a.axis_tag.to_string(),
        })
        .collect();
    let coord = |axis_index, value| StatCoordinate { axis_index, value };
    let mut values = Vec::new();
    for v in t
        .axis_value_array
        .iter()
        .flat_map(|a| &a.axis_value)
        .flatten()
    {
        let (format, flags, name_id, coordinates, range_min, range_max, linked_value) =
            match v.as_ref() {
                AxisValue::Format1(r) => (
                    1,
                    r.flags,
                    r.value_name_id,
                    vec![coord(r.axis_index, r.value)],
                    None,
                    None,
                    None,
                ),
                AxisValue::Format2(r) => (
                    2,
                    r.flags,
                    r.value_name_id,
                    vec![coord(r.axis_index, r.nominal_value)],
                    Some(r.range_min_value),
                    Some(r.range_max_value),
                    None,
                ),
                AxisValue::Format3(r) => (
                    3,
                    r.flags,
                    r.value_name_id,
                    vec![coord(r.axis_index, r.value)],
                    None,
                    None,
                    Some(r.linked_value),
                ),
                AxisValue::Format4(r) => (
                    4,
                    r.flags,
                    r.value_name_id,
                    r.axis_value_record
                        .iter()
                        .map(|c| coord(c.axis_index, c.value))
                        .collect(),
                    None,
                    None,
                    None,
                ),
                AxisValue::Unknown(_) => {
                    return Err(Error::Unsupported("unknown STAT axis value format".into()));
                }
            };
        values.push(StatValue {
            format,
            flags: flags.into(),
            name_id,
            coordinates,
            range_min,
            range_max,
            linked_value,
        });
    }
    Ok(Some(FontStat {
        axes,
        values,
        fallback_name_id: (t.version >= 0x00010001).then_some(t.elided_fallback_name_id),
    }))
}

// Apple feature type and selector pairs with OpenType equivalents. This is the
// inverse of `OTMapping` in `src/aat/AATFeatureMap.js` of fontkit 3.0.0 (MIT),
// with the same entry where several tags map to one pair. See
// THIRD_PARTY_NOTICES.md.
fn aat_feature(kind: u16, selector: u16) -> Option<String> {
    let tag = match (kind, selector) {
        (1, 0) => "rlig",
        (1, 2) => "liga",
        (1, 4) => "dlig",
        (1, 18) => "clig",
        (1, 20) => "hist",
        (2, 2) => "curs",
        (4, 0) => "vert",
        (6, 0) => "tnum",
        (6, 1) => "pnum",
        (8, 0) => "init",
        (8, 2) => "fina",
        (8, 8) => "med2",
        (10, 1) => "sups",
        (10, 2) => "subs",
        (10, 3) => "ordn",
        (11, 1) => "afrc",
        (11, 2) => "numr",
        (14, 4) => "zero",
        (15, 10) => "mgrk",
        (19, 4) => "titl",
        (20, 0) => "trad",
        (20, 1) => "smpl",
        (20, 2) => "jp78",
        (20, 3) => "jp83",
        (20, 4) => "jp90",
        (20, 10) => "expt",
        (20, 11) => "jp04",
        (20, 12) => "hojo",
        (20, 13) => "nlck",
        (20, 14) => "tnam",
        (21, 0) => "onum",
        (21, 1) => "lnum",
        (22, 0) => "fwid",
        (22, 2) => "hwid",
        (22, 3) => "twid",
        (22, 4) => "qwid",
        (22, 5) => "palt",
        (22, 6) => "halt",
        (25, 1) => "pkna",
        (27, 0) => "ccmp",
        (28, 2) => "ruby",
        (31, 0) => "valt",
        (32, 2) => "ital",
        (33, 0) => "case",
        (34, 0) => "hkna",
        (34, 2) => "vkna",
        (36, 0) => "calt",
        (36, 2) => "swsh",
        (36, 4) => "cswh",
        (37, 1) => "smcp",
        (37, 2) => "pcap",
        (38, 1) => "c2sc",
        (38, 2) => "c2pc",
        (35, 2..=40) if selector.is_multiple_of(2) => {
            return Some(format!("ss{:02}", selector / 2));
        }
        (17, 1..=99) => return Some(format!("cv{selector:02}")),
        _ => return None,
    };
    Some(tag.into())
}
