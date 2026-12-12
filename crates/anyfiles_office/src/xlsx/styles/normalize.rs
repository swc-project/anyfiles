use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::types::{XlsxBorder, XlsxFill, XlsxFont, XlsxStyle};

/// Validates and normalizes an Excel color token (`RRGGBB`, `AARRGGBB`, `#...`, `theme:N[:tint]`, `indexed:N`).
pub fn normalize_color_token(raw: &str) -> XlsxResult<String> {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("theme:") {
        let mut parts = rest.split(':');
        let idx_s = parts
            .next()
            .ok_or_else(|| XlsxError::value(format!("invalid theme color {raw:?}")))?;
        let idx: u32 = idx_s
            .parse()
            .map_err(|_| XlsxError::value(format!("invalid theme index in {raw:?}")))?;
        if let Some(tint_s) = parts.next() {
            let tint: f64 = tint_s
                .parse()
                .ok()
                .filter(|v: &f64| v.is_finite() && (-1.0..=1.0).contains(v))
                .ok_or_else(|| XlsxError::value(format!("invalid theme tint in {raw:?}")))?;
            if parts.next().is_some() {
                return Err(XlsxError::value(format!("invalid theme color {raw:?}")));
            }
            return Ok(format!("theme:{idx}:{tint}"));
        }
        return Ok(format!("theme:{idx}"));
    }
    if let Some(rest) = trimmed.strip_prefix("indexed:") {
        let idx: u32 = rest
            .parse()
            .map_err(|_| XlsxError::value(format!("invalid indexed color {raw:?}")))?;
        return Ok(format!("indexed:{idx}"));
    }
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if (hex.len() == 6 || hex.len() == 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        if hex.len() == 6 {
            return Ok(format!("FF{}", hex.to_ascii_uppercase()));
        }
        return Ok(hex.to_ascii_uppercase());
    }
    Err(XlsxError::value(format!(
        "invalid color {raw:?}; expected 6/8 hex digits, theme:N[:tint], or indexed:N"
    )))
}

pub(super) fn validate_style_patch(style: &XlsxStyle) -> XlsxResult<()> {
    if let Some(rot) = style.rotation
        && !((-90..=90).contains(&rot) || rot == 255)
    {
        return Err(XlsxError::value(format!(
            "rotation {rot} must be in -90..=90 or 255"
        )));
    }
    if let Some(ro) = style.reading_order
        && ro > 2
    {
        return Err(XlsxError::value(format!(
            "readingOrder {ro} must be 0, 1, or 2"
        )));
    }
    Ok(())
}

pub(super) fn patch_font(target: &mut XlsxFont, patch: &XlsxFont) -> XlsxResult<()> {
    if let Some(v) = &patch.name {
        target.name = Some(v.clone());
    }
    if let Some(v) = patch.size {
        if !v.is_finite() || v <= 0.0 {
            return Err(XlsxError::value(format!("invalid font size {v}")));
        }
        target.size = Some(v);
    }
    if let Some(v) = patch.bold {
        target.bold = Some(v);
    }
    if let Some(v) = patch.italic {
        target.italic = Some(v);
    }
    if let Some(v) = patch.underline {
        target.underline = Some(v);
        if !v {
            target.underline_style = None;
        }
    }
    if let Some(v) = &patch.underline_style {
        target.underline_style = Some(v.clone());
        target.underline = Some(v != "none");
    }
    if let Some(v) = &patch.color {
        target.color = Some(normalize_color_token(v)?);
    }
    if let Some(v) = patch.strike {
        target.strike = Some(v);
    }
    if let Some(v) = &patch.script {
        target.script = Some(v.clone());
    }
    if let Some(v) = &patch.scheme {
        target.scheme = Some(v.clone());
    }
    if let Some(v) = patch.family {
        target.family = Some(v);
    }
    if let Some(v) = patch.charset {
        target.charset = Some(v);
    }
    if let Some(v) = patch.outline {
        target.outline = Some(v);
    }
    if let Some(v) = patch.shadow {
        target.shadow = Some(v);
    }
    Ok(())
}

pub(super) fn normalize_border(b: &XlsxBorder) -> XlsxResult<Option<XlsxBorder>> {
    if b.style.is_empty() || b.style == "none" {
        return Ok(None);
    }
    let color = match &b.color {
        Some(c) => Some(normalize_color_token(c)?),
        None => None,
    };
    Ok(Some(XlsxBorder {
        style: b.style.clone(),
        color,
    }))
}

pub(super) fn normalize_fill(fill: &XlsxFill) -> XlsxResult<XlsxFill> {
    let mut out = fill.clone();
    if out.fill_type.is_none() {
        out.fill_type = Some(
            if out.gradient.is_some() || out.stops.is_some() {
                "gradient"
            } else {
                "pattern"
            }
            .to_owned(),
        );
    }
    if let Some(fg) = &out.foreground {
        out.foreground = Some(normalize_color_token(fg)?);
    }
    if let Some(bg) = &out.background {
        out.background = Some(normalize_color_token(bg)?);
    }
    if let Some(stops) = &mut out.stops {
        for s in stops.iter_mut() {
            if !s.position.is_finite() || !(0.0..=1.0).contains(&s.position) {
                return Err(XlsxError::value(format!(
                    "gradient stop position {} must be in [0, 1]",
                    s.position
                )));
            }
            s.color = normalize_color_token(&s.color)?;
        }
    }
    Ok(out)
}
