use std::collections::BTreeSet;

use crate::ooxml::ns::{SPREADSHEETML, X14, XM};
use crate::ooxml::xml::{QName, XmlElement, XmlNode};
use crate::xlsx::address::CellRange;
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::styles::{
    StyleSheet, build_color_element, normalize_color_token, parse_color_element,
};
use crate::xlsx::types::{XlsxCondition, XlsxRule, XlsxSparkline, XlsxThreshold};

// ---------------------------------------------------------------------------
// Data Validations & Conditional Formatting

/// Parses worksheet `<dataValidations>` into [`XlsxRule`] items.
pub fn parse_data_validations(el: &XmlElement) -> Vec<XlsxRule> {
    let mut out = Vec::new();
    for (idx, dv) in el
        .children_named(Some(SPREADSHEETML), "dataValidation")
        .enumerate()
    {
        let range = dv.attr("sqref").unwrap_or("A1").to_owned();
        let rule_type = dv.attr("type").unwrap_or("any").to_owned();
        let operator = dv.attr("operator").map(str::to_owned);
        let allow_blank = dv.attr("allowBlank").map(|v| v == "1" || v == "true");
        let show_prompt = dv.attr("showInputMessage").map(|v| v == "1" || v == "true");
        let show_error = dv.attr("showErrorMessage").map(|v| v == "1" || v == "true");
        // In OOXML, showDropDown="1" actually HIDES the dropdown arrow!
        let show_dropdown = Some(
            !dv.attr("showDropDown")
                .is_some_and(|v| v == "1" || v == "true"),
        );
        let error_style = dv.attr("errorStyle").map(str::to_owned);
        let prompt_title = dv.attr("promptTitle").map(str::to_owned);
        let prompt = dv.attr("prompt").map(str::to_owned);
        let error_title = dv.attr("errorTitle").map(str::to_owned);
        let error_text = dv.attr("error").map(str::to_owned);
        let mut formulas = Vec::new();
        if let Some(f1) = dv.child(Some(SPREADSHEETML), "formula1") {
            formulas.push(f1.text_content());
        }
        if let Some(f2) = dv.child(Some(SPREADSHEETML), "formula2") {
            formulas.push(f2.text_content());
        }
        out.push(XlsxRule {
            kind: "validation".to_owned(),
            name: format!("validation_{}", idx + 1),
            range,
            rule_type,
            operator,
            formulas,
            style: None,
            allow_blank,
            message: prompt.clone().or_else(|| error_text.clone()),
            prompt_title,
            prompt,
            error_title,
            error_text,
            show_prompt,
            show_error,
            show_dropdown,
            error_style,
            priority: None,
            stop_if_true: None,
            condition: None,
        });
    }
    out
}

/// Builds a `<dataValidations>` XML element from validation [`XlsxRule`] items.
pub fn build_data_validations(rules: &[&XlsxRule], s_ns: &str) -> XlsxResult<XmlElement> {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "dataValidations"));
    el.set_attr(QName::local("count"), rules.len().to_string());
    for r in rules {
        let ranges = CellRange::parse_sqref(&r.range)?;
        let mut dv = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "dataValidation"));
        if r.rule_type != "any" && !r.rule_type.is_empty() {
            dv.set_attr(QName::local("type"), &r.rule_type);
        }
        if let Some(op) = &r.operator {
            dv.set_attr(QName::local("operator"), op);
        }
        if r.allow_blank == Some(true) {
            dv.set_attr(QName::local("allowBlank"), "1");
        }
        // showDropdown defaults to true; in OOXML showDropDown="1" hides the arrow.
        if r.show_dropdown == Some(false) {
            dv.set_attr(QName::local("showDropDown"), "1");
        }
        if let Some(es) = &r.error_style {
            dv.set_attr(QName::local("errorStyle"), es);
        }
        let has_prompt = r.prompt.is_some() || r.prompt_title.is_some();
        if r.show_prompt.unwrap_or(has_prompt) {
            dv.set_attr(QName::local("showInputMessage"), "1");
        }
        let eff_err = r.error_text.as_deref().or(r.message.as_deref());
        let has_err = eff_err.is_some() || r.error_title.is_some();
        if r.show_error.unwrap_or(has_err) {
            dv.set_attr(QName::local("showErrorMessage"), "1");
        }
        if let Some(pt) = &r.prompt_title {
            dv.set_attr(QName::local("promptTitle"), pt);
        }
        if let Some(p) = &r.prompt {
            dv.set_attr(QName::local("prompt"), p);
        }
        if let Some(et) = &r.error_title {
            dv.set_attr(QName::local("errorTitle"), et);
        }
        if let Some(e) = eff_err {
            dv.set_attr(QName::local("error"), e);
        }
        dv.set_attr(QName::local("sqref"), CellRange::format_sqref(&ranges));
        if r.rule_type != "any" {
            if let Some(f1) = r.formulas.first() {
                let mut f_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "formula1"));
                f_el.set_text(f1.as_str());
                dv.children.push(XmlNode::Element(f_el));
            }
            if let Some(f2) = r.formulas.get(1) {
                let mut f_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "formula2"));
                f_el.set_text(f2.as_str());
                dv.children.push(XmlNode::Element(f_el));
            }
        }
        el.children.push(XmlNode::Element(dv));
    }
    Ok(el)
}

/// URI of the `<cfRule>` extension that holds the `x14:id` link to an extended rule.
const X14_CF_LINK_URI: &str = "{B025F937-C7B1-47D3-B67F-A62EFF666E3E}";

/// URI of the worksheet extension that holds the extended conditional-formatting rules.
const X14_CF_GROUP_URI: &str = "{78C0D931-6437-407d-A8EE-F3AAD75D9E15}";

/// Parses `<conditionalFormatting>` elements into [`XlsxRule`] items.
pub fn parse_conditional_formatting(
    cf_el: &XmlElement,
    styles: &StyleSheet,
    start_idx: usize,
) -> Vec<XlsxRule> {
    let range = cf_el.attr("sqref").unwrap_or("A1").to_owned();
    let mut out = Vec::new();
    for (offset, rule) in cf_el
        .children_named(Some(SPREADSHEETML), "cfRule")
        .enumerate()
    {
        let rule_type = rule.attr("type").unwrap_or("expression").to_owned();
        let operator = rule.attr("operator").map(str::to_owned);
        let priority = rule.attr("priority").and_then(|s| s.parse::<u32>().ok());
        let stop_if_true = rule.attr("stopIfTrue").map(|v| v == "1" || v == "true");
        let style = rule
            .attr("dxfId")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(|id| styles.dxfs.get(id).cloned());
        let formulas: Vec<String> = rule
            .children_named(Some(SPREADSHEETML), "formula")
            .map(XmlElement::text_content)
            .collect();

        let mut cond = XlsxCondition::default();
        let mut has_cond = false;
        if let Some(r) = rule
            .attr("rank")
            .and_then(|s| parse_cf_integer(s, 0.0, U32_MAX))
        {
            cond.rank = Some(r);
            has_cond = true;
        }
        if let Some(p) = rule.attr("percent").map(|v| v == "1" || v == "true") {
            cond.percent = Some(p);
            has_cond = true;
        }
        if let Some(b) = rule.attr("bottom").map(|v| v == "1" || v == "true") {
            cond.bottom = Some(b);
            has_cond = true;
        }
        if let Some(t) = rule.attr("text") {
            cond.text = Some(t.to_owned());
            has_cond = true;
        }
        if let Some(tp) = rule.attr("timePeriod") {
            cond.time_period = Some(tp.to_owned());
            has_cond = true;
        }
        if let Some(aa) = rule.attr("aboveAverage").map(|v| v == "1" || v == "true") {
            cond.above_average = Some(aa);
            has_cond = true;
        }
        if let Some(ea) = rule.attr("equalAverage").map(|v| v == "1" || v == "true") {
            cond.equal_average = Some(ea);
            has_cond = true;
        }
        if let Some(sd) = rule
            .attr("stdDev")
            .and_then(|s| parse_cf_integer(s, I32_MIN, I32_MAX))
        {
            cond.std_dev = Some(sd);
            has_cond = true;
        }

        if let Some(id) = parse_x14_rule_id(rule) {
            cond.x14_id = Some(id);
            has_cond = true;
        }

        if let Some(cs) = rule.child(Some(SPREADSHEETML), "colorScale") {
            has_cond = true;
            cond.thresholds = Some(parse_cfvo_list(cs));
            let colors: Vec<String> = cs
                .children_named(Some(SPREADSHEETML), "color")
                .filter_map(parse_color_element)
                .collect();
            if !colors.is_empty() {
                cond.colors = Some(colors);
            }
        }
        if let Some(db) = rule.child(Some(SPREADSHEETML), "dataBar") {
            has_cond = true;
            cond.thresholds = Some(parse_cfvo_list(db));
            cond.bar_color = db
                .child(Some(SPREADSHEETML), "color")
                .and_then(parse_color_element);
            cond.show_value = db.attr("showValue").map(|v| v == "1" || v == "true");
            cond.min_length = db
                .attr("minLength")
                .and_then(|s| parse_cf_integer(s, 0.0, U32_MAX));
            cond.max_length = db
                .attr("maxLength")
                .and_then(|s| parse_cf_integer(s, 0.0, U32_MAX));
        }
        if let Some(is) = rule.child(Some(SPREADSHEETML), "iconSet") {
            has_cond = true;
            cond.icon_set = is.attr("iconSet").map(str::to_owned);
            cond.reverse = is.attr("reverse").map(|v| v == "1" || v == "true");
            cond.icons_only = is.attr("showValue").map(|v| v == "0" || v == "false");
            cond.show_value = is.attr("showValue").map(|v| v == "1" || v == "true");
            cond.thresholds = Some(parse_cfvo_list(is));
        }

        out.push(XlsxRule {
            kind: "conditionalFormat".to_owned(),
            name: format!("cf_{}", start_idx + offset + 1),
            range: range.clone(),
            rule_type,
            operator,
            formulas,
            style,
            allow_blank: None,
            message: None,
            prompt_title: None,
            prompt: None,
            error_title: None,
            error_text: None,
            show_prompt: None,
            show_error: None,
            show_dropdown: None,
            error_style: None,
            priority,
            stop_if_true,
            condition: if has_cond { Some(cond) } else { None },
        });
    }
    out
}

/// Reads the `x14:id` that links a base `<cfRule>` to its extended rule.
fn parse_x14_rule_id(rule: &XmlElement) -> Option<String> {
    let ext_lst = rule.child(Some(SPREADSHEETML), "extLst")?;
    ext_lst
        .children_named(Some(SPREADSHEETML), "ext")
        .filter(|ext| {
            ext.attr("uri")
                .is_some_and(|u| u.eq_ignore_ascii_case(X14_CF_LINK_URI))
        })
        .find_map(|ext| ext.child(Some(X14), "id"))
        .map(|id| id.text_content().trim().to_owned())
        .filter(|id| !id.is_empty())
}

/// Collects the ids of the extended rules in the preserved extended conditional-formatting
/// extensions of a worksheet.
pub fn preserved_x14_rule_ids(preserved: &[XmlElement]) -> BTreeSet<String> {
    fn collect(el: &XmlElement, out: &mut BTreeSet<String>) {
        for child in el.child_elements() {
            if child.name.local == "cfRule"
                && child.name.namespace.as_deref() == Some(X14)
                && let Some(id) = child.attr("id")
            {
                out.insert(id.trim().to_owned());
            }
            collect(child, out);
        }
    }
    let mut ids = BTreeSet::new();
    for ext in preserved.iter().filter(|e| {
        e.attr("uri")
            .is_some_and(|u| u.eq_ignore_ascii_case(X14_CF_GROUP_URI))
    }) {
        collect(ext, &mut ids);
    }
    ids
}

/// Moves the extended conditional-formatting rules of a preserved worksheet extension into the
/// generated extension of the same kind, so that base rules keep the rules that they link to.
///
/// Returns `false` when `preserved` is not an extended conditional-formatting extension or
/// `ext_children` has no generated one. The caller then keeps its usual handling.
pub fn merge_preserved_x14_conditional_formattings(
    ext_children: &mut [XmlElement],
    preserved: &XmlElement,
) -> bool {
    let is_cf_group = |ext: &XmlElement| {
        ext.attr("uri")
            .is_some_and(|u| u.eq_ignore_ascii_case(X14_CF_GROUP_URI))
    };
    if !is_cf_group(preserved) {
        return false;
    }
    let Some(preserved_group) = preserved.child(Some(X14), "conditionalFormattings") else {
        return false;
    };
    let Some(group) = ext_children
        .iter_mut()
        .filter(|e| is_cf_group(e))
        .find_map(|e| {
            e.child_elements_mut()
                .find(|c| c.name.local == "conditionalFormattings")
        })
    else {
        return false;
    };
    // The moved rules lose the namespace declarations of their old ancestors. Declare the
    // bindings that were in scope for them on the rules themselves.
    let mut merged = preserved_group.children.clone();
    for node in &mut merged {
        if let XmlNode::Element(el) = node {
            for decl in preserved_group.ns_decls.iter().chain(&preserved.ns_decls) {
                if !el.ns_decls.iter().any(|d| d.prefix == decl.prefix) {
                    el.ns_decls.push(decl.clone());
                }
            }
        }
    }
    merged.append(&mut group.children);
    group.children = merged;
    true
}

const U32_MAX: f64 = u32::MAX as f64;
const I32_MIN: f64 = i32::MIN as f64;
const I32_MAX: f64 = i32::MAX as f64;

/// Parses a conditional-format attribute that SpreadsheetML types as an integer.
///
/// A value that is not an integer within `min..=max` is not kept, so a later save does not
/// have to write it back.
fn parse_cf_integer(text: &str, min: f64, max: f64) -> Option<f64> {
    let v = text.trim().parse::<f64>().ok()?;
    (v.is_finite() && v.fract() == 0.0 && (min..=max).contains(&v)).then_some(v)
}

/// Formats a number for a conditional-format attribute that SpreadsheetML types as an integer
/// (`unsignedInt` or `int`), and rejects a value that the type cannot hold.
fn format_cf_integer(attr: &str, value: f64, min: f64, max: f64) -> XlsxResult<String> {
    if !value.is_finite() || value.fract() != 0.0 || !(min..=max).contains(&value) {
        return Err(XlsxError::value(format!(
            "conditional format {attr} must be an integer from {min} to {max}, got {value}"
        )));
    }
    Ok((value as i64).to_string())
}

fn parse_cfvo_list(parent: &XmlElement) -> Vec<XlsxThreshold> {
    parent
        .children_named(Some(SPREADSHEETML), "cfvo")
        .map(|c| XlsxThreshold {
            threshold_type: c.attr("type").unwrap_or("min").to_owned(),
            value: c.attr("val").map(str::to_owned),
            color: None,
        })
        .collect()
}

/// Builds `<conditionalFormatting>` elements (and optional `x14:conditionalFormattings` extension
/// for extended data bar options like `direction`, `barBorder`/`borderColor`, `axisPosition`,
/// `negativeColor`, `axisColor`, `gradient`).
pub fn build_conditional_formattings(
    rules: &[&XlsxRule],
    styles: &mut StyleSheet,
    s_ns: &str,
) -> XlsxResult<(Vec<XmlElement>, Option<XmlElement>)> {
    build_conditional_formattings_avoiding(rules, styles, s_ns, &BTreeSet::new())
}

/// Like [`build_conditional_formattings`], but generated `x14:id` values never equal an id of
/// `reserved_x14_ids` (see [`preserved_x14_rule_ids`]) or the `x14_id` of a rule, so that rules
/// that were read keep their links when both groups share one extension.
pub fn build_conditional_formattings_avoiding(
    rules: &[&XlsxRule],
    styles: &mut StyleSheet,
    s_ns: &str,
    reserved_x14_ids: &BTreeSet<String>,
) -> XlsxResult<(Vec<XmlElement>, Option<XmlElement>)> {
    let mut cfs = Vec::new();
    let mut x14_entries = Vec::new();
    let mut taken: BTreeSet<String> = reserved_x14_ids
        .iter()
        .map(|id| id.to_ascii_uppercase())
        .chain(
            rules
                .iter()
                .filter_map(|r| r.condition.as_ref()?.x14_id.as_deref())
                .map(str::to_ascii_uppercase),
        )
        .collect();
    let mut next_guid = 1u64;

    for (idx, r) in rules.iter().enumerate() {
        let ranges = CellRange::parse_sqref(&r.range)?;
        let sqref = CellRange::format_sqref(&ranges);
        let mut cf_el = XmlElement::new(QName::new(
            Some(s_ns),
            None::<&str>,
            "conditionalFormatting",
        ));
        cf_el.set_attr(QName::local("sqref"), &sqref);

        let mut rule_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "cfRule"));
        rule_el.set_attr(QName::local("type"), &r.rule_type);
        let prio = r.priority.unwrap_or((idx + 1) as u32);
        rule_el.set_attr(QName::local("priority"), prio.to_string());
        if let Some(op) = &r.operator {
            rule_el.set_attr(QName::local("operator"), op);
        }
        if r.stop_if_true == Some(true) {
            rule_el.set_attr(QName::local("stopIfTrue"), "1");
        }
        if let Some(st) = &r.style {
            let dxf_id = styles.intern_dxf(st.clone())?;
            rule_el.set_attr(QName::local("dxfId"), dxf_id.to_string());
        }

        let mut base_rule_guid: Option<String> = None;
        if let Some(cond) = &r.condition {
            if let Some(rank) = cond.rank {
                rule_el.set_attr(
                    QName::local("rank"),
                    format_cf_integer("rank", rank, 0.0, U32_MAX)?,
                );
            }
            if cond.percent == Some(true) {
                rule_el.set_attr(QName::local("percent"), "1");
            }
            if cond.bottom == Some(true) {
                rule_el.set_attr(QName::local("bottom"), "1");
            }
            if let Some(t) = &cond.text {
                rule_el.set_attr(QName::local("text"), t);
            }
            if let Some(tp) = &cond.time_period {
                rule_el.set_attr(QName::local("timePeriod"), tp);
            }
            if let Some(aa) = cond.above_average {
                rule_el.set_attr(QName::local("aboveAverage"), if aa { "1" } else { "0" });
            }
            if cond.equal_average == Some(true) {
                rule_el.set_attr(QName::local("equalAverage"), "1");
            }
            if let Some(sd) = cond.std_dev {
                rule_el.set_attr(
                    QName::local("stdDev"),
                    format_cf_integer("stdDev", sd, I32_MIN, I32_MAX)?,
                );
            }

            match r.rule_type.as_str() {
                "colorScale" => {
                    let mut cs =
                        XmlElement::new(QName::new(Some(s_ns), None::<&str>, "colorScale"));
                    let thresholds = cond.thresholds.as_deref().unwrap_or(&[]);
                    for th in thresholds {
                        cs.children
                            .push(XmlNode::Element(build_cfvo_element(th, s_ns)));
                    }
                    if let Some(colors) = &cond.colors {
                        for c in colors {
                            let norm = normalize_color_token(c)?;
                            cs.children
                                .push(XmlNode::Element(build_color_element("color", s_ns, &norm)));
                        }
                    } else {
                        for th in thresholds {
                            if let Some(c) = &th.color {
                                let norm = normalize_color_token(c)?;
                                cs.children.push(XmlNode::Element(build_color_element(
                                    "color", s_ns, &norm,
                                )));
                            }
                        }
                    }
                    rule_el.children.push(XmlNode::Element(cs));
                }
                "dataBar" => {
                    let mut db = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "dataBar"));
                    if let Some(sv) = cond.show_value {
                        db.set_attr(QName::local("showValue"), if sv { "1" } else { "0" });
                    }
                    if let Some(ml) = cond.min_length {
                        db.set_attr(
                            QName::local("minLength"),
                            format_cf_integer("minLength", ml, 0.0, U32_MAX)?,
                        );
                    }
                    if let Some(ml) = cond.max_length {
                        db.set_attr(
                            QName::local("maxLength"),
                            format_cf_integer("maxLength", ml, 0.0, U32_MAX)?,
                        );
                    }
                    let thresholds = cond.thresholds.as_deref().unwrap_or(&[]);
                    if thresholds.is_empty() {
                        db.children.push(XmlNode::Element(build_cfvo_element(
                            &XlsxThreshold {
                                threshold_type: "min".to_owned(),
                                value: None,
                                color: None,
                            },
                            s_ns,
                        )));
                        db.children.push(XmlNode::Element(build_cfvo_element(
                            &XlsxThreshold {
                                threshold_type: "max".to_owned(),
                                value: None,
                                color: None,
                            },
                            s_ns,
                        )));
                    } else {
                        for th in thresholds {
                            db.children
                                .push(XmlNode::Element(build_cfvo_element(th, s_ns)));
                        }
                    }
                    let bar_col = cond
                        .bar_color
                        .as_deref()
                        .map(normalize_color_token)
                        .transpose()?
                        .unwrap_or_else(|| "FF638EC6".to_owned());
                    db.children.push(XmlNode::Element(build_color_element(
                        "color", s_ns, &bar_col,
                    )));
                    rule_el.children.push(XmlNode::Element(db));

                    // Extended x14 dataBar options
                    if cond.direction.is_some()
                        || cond.bar_border.is_some()
                        || cond.border_color.is_some()
                        || cond.axis_position.is_some()
                        || cond.negative_color.is_some()
                        || cond.axis_color.is_some()
                        || cond.gradient.is_some()
                    {
                        let rule_guid = loop {
                            let guid = format!("{{A1B2C3D4-0001-4000-8000-{next_guid:012X}}}");
                            next_guid += 1;
                            if taken.insert(guid.to_ascii_uppercase()) {
                                break guid;
                            }
                        };
                        let mut xcf = XmlElement::new(QName::new(
                            Some(X14),
                            Some("x14"),
                            "conditionalFormatting",
                        ));
                        let mut xrule =
                            XmlElement::new(QName::new(Some(X14), Some("x14"), "cfRule"));
                        xrule.set_attr(QName::local("type"), "dataBar");
                        xrule.set_attr(QName::local("id"), &rule_guid);
                        let mut xdb =
                            XmlElement::new(QName::new(Some(X14), Some("x14"), "dataBar"));
                        if let Some(g) = cond.gradient {
                            xdb.set_attr(QName::local("gradient"), if g { "1" } else { "0" });
                        }
                        if let Some(bb) = cond.bar_border {
                            xdb.set_attr(QName::local("border"), if bb { "1" } else { "0" });
                        }
                        if let Some(dir) = &cond.direction {
                            xdb.set_attr(QName::local("direction"), dir);
                        }
                        if let Some(ap) = &cond.axis_position {
                            xdb.set_attr(QName::local("axisPosition"), ap);
                        }
                        if let Some(bc) = &cond.border_color {
                            let norm = normalize_color_token(bc)?;
                            let mut el = build_color_element("borderColor", X14, &norm);
                            el.name.prefix = Some("x14".to_owned());
                            xdb.children.push(XmlNode::Element(el));
                        }
                        if let Some(nc) = &cond.negative_color {
                            let norm = normalize_color_token(nc)?;
                            let mut el = build_color_element("negativeFillColor", X14, &norm);
                            el.name.prefix = Some("x14".to_owned());
                            xdb.children.push(XmlNode::Element(el));
                        }
                        if let Some(ac) = &cond.axis_color {
                            let norm = normalize_color_token(ac)?;
                            let mut el = build_color_element("axisColor", X14, &norm);
                            el.name.prefix = Some("x14".to_owned());
                            xdb.children.push(XmlNode::Element(el));
                        }
                        xrule.children.push(XmlNode::Element(xdb));
                        xcf.children.push(XmlNode::Element(xrule));
                        let mut xsq = XmlElement::new(QName::new(Some(XM), Some("xm"), "sqref"));
                        xsq.set_text(&sqref);
                        xcf.children.push(XmlNode::Element(xsq));
                        x14_entries.push(xcf);
                        base_rule_guid = Some(rule_guid);
                    }
                }
                "iconSet" => {
                    let mut is = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "iconSet"));
                    if let Some(name) = &cond.icon_set {
                        is.set_attr(QName::local("iconSet"), name);
                    }
                    if cond.reverse == Some(true) {
                        is.set_attr(QName::local("reverse"), "1");
                    }
                    if cond.icons_only == Some(true) || cond.show_value == Some(false) {
                        is.set_attr(QName::local("showValue"), "0");
                    }
                    for th in cond.thresholds.as_deref().unwrap_or(&[]) {
                        is.children
                            .push(XmlNode::Element(build_cfvo_element(th, s_ns)));
                    }
                    rule_el.children.push(XmlNode::Element(is));
                }
                _ => {}
            }
        }

        for f in &r.formulas {
            let mut f_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "formula"));
            f_el.set_text(f.as_str());
            rule_el.children.push(XmlNode::Element(f_el));
        }

        // A rule that generated no extended rule keeps the link that it was read with.
        if base_rule_guid.is_none()
            && let Some(id) = r.condition.as_ref().and_then(|c| c.x14_id.as_ref())
        {
            base_rule_guid = Some(id.clone());
        }
        if let Some(guid) = base_rule_guid {
            let mut ext_lst = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "extLst"));
            let mut ext = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "ext"));
            ext.set_attr(QName::local("uri"), X14_CF_LINK_URI);
            ext.ensure_ns_decl(Some("x14"), X14);
            let mut id_el = XmlElement::new(QName::new(Some(X14), Some("x14"), "id"));
            id_el.set_text(guid);
            ext.children.push(XmlNode::Element(id_el));
            ext_lst.children.push(XmlNode::Element(ext));
            rule_el.children.push(XmlNode::Element(ext_lst));
        }

        cf_el.children.push(XmlNode::Element(rule_el));
        cfs.push(cf_el);
    }

    let x14_ext = if x14_entries.is_empty() {
        None
    } else {
        let mut ext = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "ext"));
        ext.set_attr(QName::local("uri"), X14_CF_GROUP_URI);
        ext.ensure_ns_decl(Some("x14"), X14);
        ext.ensure_ns_decl(Some("xm"), XM);
        let mut group =
            XmlElement::new(QName::new(Some(X14), Some("x14"), "conditionalFormattings"));
        for e in x14_entries {
            group.children.push(XmlNode::Element(e));
        }
        ext.children.push(XmlNode::Element(group));
        Some(ext)
    };

    Ok((cfs, x14_ext))
}

fn build_cfvo_element(th: &XlsxThreshold, s_ns: &str) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "cfvo"));
    el.set_attr(QName::local("type"), &th.threshold_type);
    if let Some(v) = &th.value {
        el.set_attr(QName::local("val"), v);
    }
    el
}

// ---------------------------------------------------------------------------
// Sparklines (`x14:sparklineGroups`)

/// Builds an `<ext>` element containing `<x14:sparklineGroups>`.
pub fn build_sparklines_ext(sparklines: &[&XlsxSparkline], s_ns: &str) -> XlsxResult<XmlElement> {
    let mut ext = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "ext"));
    ext.set_attr(
        QName::local("uri"),
        "{05C60535-1F16-4fd2-B633-F4F36F0B64E0}",
    );
    ext.ensure_ns_decl(Some("x14"), X14);
    ext.ensure_ns_decl(Some("xm"), XM);
    let mut groups = XmlElement::new(QName::new(Some(X14), Some("x14"), "sparklineGroups"));
    for sp in sparklines {
        if sp.targets.len() != sp.sources.len() {
            return Err(XlsxError::value(format!(
                "sparkline {:?} targets ({}) and sources ({}) lengths must match",
                sp.name,
                sp.targets.len(),
                sp.sources.len()
            )));
        }
        let mut grp = XmlElement::new(QName::new(Some(X14), Some("x14"), "sparklineGroup"));
        if let Some(t) = &sp.sparkline_type
            && t != "line"
        {
            grp.set_attr(QName::local("type"), t);
        }
        if sp.highlight_negative == Some(true) {
            grp.set_attr(QName::local("negative"), "1");
        }
        if let Some(c) = &sp.color {
            let norm = normalize_color_token(c)?;
            let mut el = build_color_element("colorSeries", X14, &norm);
            el.name.prefix = Some("x14".to_owned());
            grp.children.push(XmlNode::Element(el));
        }
        if let Some(nc) = &sp.negative_color {
            let norm = normalize_color_token(nc)?;
            let mut el = build_color_element("colorNegative", X14, &norm);
            el.name.prefix = Some("x14".to_owned());
            grp.children.push(XmlNode::Element(el));
        }
        let mut list = XmlElement::new(QName::new(Some(X14), Some("x14"), "sparklines"));
        for (target, source) in sp.targets.iter().zip(&sp.sources) {
            let mut item = XmlElement::new(QName::new(Some(X14), Some("x14"), "sparkline"));
            let mut f = XmlElement::new(QName::new(Some(XM), Some("xm"), "f"));
            f.set_text(source.strip_prefix('=').unwrap_or(source));
            let mut sq = XmlElement::new(QName::new(Some(XM), Some("xm"), "sqref"));
            sq.set_text(target.as_str());
            item.children.push(XmlNode::Element(f));
            item.children.push(XmlNode::Element(sq));
            list.children.push(XmlNode::Element(item));
        }
        grp.children.push(XmlNode::Element(list));
        groups.children.push(XmlNode::Element(grp));
    }
    ext.children.push(XmlNode::Element(groups));
    Ok(ext)
}

/// Parses `<x14:sparklineGroups>` into [`XlsxSparkline`] items.
pub fn parse_sparklines_ext(ext_lst: &XmlElement) -> Vec<XlsxSparkline> {
    let mut out = Vec::new();
    let mut idx = 0usize;
    for ext in ext_lst.children_named(Some(SPREADSHEETML), "ext") {
        if let Some(groups) = ext.child(Some(X14), "sparklineGroups") {
            for grp in groups.children_named(Some(X14), "sparklineGroup") {
                idx += 1;
                let sparkline_type = Some(grp.attr("type").unwrap_or("line").to_owned());
                let highlight_negative = grp.attr("negative").map(|v| v == "1" || v == "true");
                let color = grp
                    .child(Some(X14), "colorSeries")
                    .and_then(parse_color_element);
                let negative_color = grp
                    .child(Some(X14), "colorNegative")
                    .and_then(parse_color_element);
                let mut targets = Vec::new();
                let mut sources = Vec::new();
                if let Some(list) = grp.child(Some(X14), "sparklines") {
                    for sp in list.children_named(Some(X14), "sparkline") {
                        if let (Some(f), Some(sq)) =
                            (sp.child(Some(XM), "f"), sp.child(Some(XM), "sqref"))
                        {
                            sources.push(f.text_content());
                            targets.push(sq.text_content());
                        }
                    }
                }
                out.push(XlsxSparkline {
                    name: format!("sparkline_{idx}"),
                    range: None,
                    targets,
                    sources,
                    sparkline_type,
                    color,
                    highlight_negative,
                    negative_color,
                });
            }
        }
    }
    out
}
