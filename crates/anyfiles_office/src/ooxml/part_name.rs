//! OPC part names and relative URI resolution (ECMA-376 Part 2 §9.1–9.2 & Annex A).

use std::fmt;

use crate::ooxml::error::{Error, ErrorReason, Result};

/// Case-insensitive lookup key for an OPC [`PartName`] (ECMA-376 Part 2 §9.1.1.7).
#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct PartKey(String);

impl PartKey {
    /// Returns the lowercased OPC part name string (starting with `/`).
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A validated, normalized OPC part name (always starting with `/`, e.g. `/xl/workbook.xml`).
///
/// Preserves original letter casing while providing ASCII case-insensitive matching
/// through [`PartName::key`] and [`PartName::eq_ignore_ascii_case`].
#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct PartName(String);

impl PartName {
    /// Returns the package content types part name `/[Content_Types].xml`.
    pub fn content_types() -> Self {
        Self("/[Content_Types].xml".to_owned())
    }

    /// Returns the package-level relationships part name `/_rels/.rels`.
    pub fn package_rels() -> Self {
        Self("/_rels/.rels".to_owned())
    }

    /// Parses and validates an OPC part name (with or without a leading `/`).
    pub fn parse(input: &str) -> Result<Self> {
        let stripped = input.strip_prefix('/').unwrap_or(input);
        Self::from_segments_str(stripped, false)
    }

    /// Converts a ZIP entry name into an OPC part name.
    ///
    /// Rejects directory entries (trailing `/`), empty names, NUL bytes,
    /// empty segments, `.` or `..` segments, and percent-encoded slashes.
    pub fn from_zip_entry(entry_name: &str) -> Result<Self> {
        if entry_name.is_empty() || entry_name.ends_with('/') {
            return Err(Error::value(
                Some(ErrorReason::InvalidPartName),
                format!("invalid OPC ZIP entry name: {entry_name:?}"),
            ));
        }
        let normalized = entry_name.strip_prefix('/').unwrap_or(entry_name);
        Self::from_segments_str(normalized, true)
    }

    fn from_segments_str(raw: &str, from_zip: bool) -> Result<Self> {
        if raw.is_empty() {
            return Err(Error::value(
                Some(ErrorReason::InvalidPartName),
                "OPC part name must not be empty",
            ));
        }
        if raw.contains('\0') || raw.contains('\\') || raw.contains('?') || raw.contains('#') {
            return Err(Error::value(
                Some(ErrorReason::InvalidPartName),
                format!("invalid character in OPC part name: {raw:?}"),
            ));
        }
        if raw.ends_with('/') {
            return Err(Error::value(
                Some(ErrorReason::InvalidPartName),
                format!("OPC part name must not end with '/': {raw:?}"),
            ));
        }

        let mut out = String::with_capacity(raw.len() + 1);
        for seg in raw.split('/') {
            if seg.is_empty() || seg == "." || seg == ".." || seg.ends_with('.') {
                return Err(Error::value(
                    Some(ErrorReason::InvalidPartName),
                    format!("invalid segment {seg:?} in OPC part name: {raw:?}"),
                ));
            }
            let decoded = if from_zip {
                seg.to_owned()
            } else {
                percent_decode_segment(seg)?
            };
            // A decoded segment becomes the ZIP entry name, so it must obey the same rules as a
            // literal segment that the ZIP reader validates when the package is reopened.
            if decoded.contains(['/', '\\', '\0', '?', '#'])
                || decoded.is_empty()
                || decoded == "."
                || decoded == ".."
                || decoded.ends_with('.')
            {
                return Err(Error::value(
                    Some(ErrorReason::InvalidPartName),
                    format!("invalid decoded segment {decoded:?} in OPC part name: {raw:?}"),
                ));
            }
            out.push('/');
            out.push_str(&decoded);
        }
        Ok(Self(out))
    }

    /// Returns the canonical OPC part name starting with `/`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the corresponding ZIP archive entry path without the leading `/`.
    pub fn to_zip_name(&self) -> &str {
        self.0.strip_prefix('/').unwrap_or(&self.0)
    }

    /// Returns the ASCII case-insensitive lookup key for this part name.
    pub fn key(&self) -> PartKey {
        PartKey(self.0.to_ascii_lowercase())
    }

    /// Compares two part names using OPC ASCII case-insensitive equality.
    pub fn eq_ignore_ascii_case(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(&other.0)
    }

    /// Returns the lowercase file extension of this part, if any.
    pub fn extension(&self) -> Option<&str> {
        let filename = self.file_name();
        let dot = filename.rfind('.')?;
        let ext = &filename[dot + 1..];
        if ext.is_empty() { None } else { Some(ext) }
    }

    /// Returns the final path segment (file name) of this part.
    pub fn file_name(&self) -> &str {
        match self.0.rfind('/') {
            Some(pos) => &self.0[pos + 1..],
            None => &self.0,
        }
    }

    /// Returns the directory prefix ending with `/` (e.g. `/xl/` for `/xl/workbook.xml`,
    /// `/` for `/workbook.xml`).
    pub fn directory(&self) -> &str {
        match self.0.rfind('/') {
            Some(pos) => &self.0[..=pos],
            None => "/",
        }
    }

    /// Returns the relationships part name associated with this part
    /// (e.g. `/xl/_rels/workbook.xml.rels` for `/xl/workbook.xml`).
    pub fn rels_part(&self) -> Self {
        let dir = self.directory();
        let name = self.file_name();
        Self(format!("{dir}_rels/{name}.rels"))
    }

    /// Returns `true` if this part is an OPC relationships part (`/_rels/.rels` or `*/_rels/*.rels`).
    pub fn is_rels_part(&self) -> bool {
        let lower = self.0.to_ascii_lowercase();
        if !lower.ends_with(".rels") {
            return false;
        }
        let dir = match lower.rfind('/') {
            Some(pos) => &lower[..=pos],
            None => return false,
        };
        dir.ends_with("/_rels/")
    }

    /// Resolves a relationship `Target` URI relative to this source part.
    ///
    /// Handles both absolute OPC targets (`/xl/styles.xml`) and relative targets
    /// (`worksheets/sheet1.xml`, `../media/image1.png`). Rejects targets that escape
    /// the package root or contain invalid segments.
    pub fn resolve_relative(&self, target: &str) -> Result<Self> {
        resolve_target(Some(self), target)
    }

    /// Resolves a package-level relationship `Target` URI relative to the package root `/`.
    pub fn resolve_from_root(target: &str) -> Result<Self> {
        resolve_target(None, target)
    }

    /// Computes a relative OPC relationship target from `source_part` (or package root
    /// when `None`) to `self`.
    pub fn relative_to(&self, source_part: Option<&Self>) -> String {
        let base_dir = source_part.map_or("/", Self::directory);
        let base_segs: Vec<&str> = base_dir
            .trim_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        let target_segs: Vec<&str> = self
            .0
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();

        let mut common = 0usize;
        while common < base_segs.len()
            && common + 1 < target_segs.len()
            && base_segs[common].eq_ignore_ascii_case(target_segs[common])
        {
            common += 1;
        }

        let mut parts = Vec::new();
        for _ in common..base_segs.len() {
            parts.push("..".to_owned());
        }
        for &seg in &target_segs[common..] {
            parts.push(percent_encode_segment(seg));
        }
        parts.join("/")
    }
}

impl fmt::Display for PartName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn resolve_target(source_part: Option<&PartName>, target: &str) -> Result<PartName> {
    // Strip optional fragment identifier (internal targets may carry `#...` only for links,
    // not for part resolution, though stripping before path normalization is standard RFC 3986).
    let path_part = target.split('#').next().unwrap_or(target);
    if path_part.is_empty() {
        return Err(Error::value(
            Some(ErrorReason::InvalidPartName),
            "empty OPC relationship target",
        ));
    }
    if path_part.contains('\0') || path_part.contains('?') {
        return Err(Error::value(
            Some(ErrorReason::InvalidPartName),
            format!("invalid OPC relationship target: {target:?}"),
        ));
    }

    // Some Windows producers emit backslashes in relative targets; normalize them carefully.
    let normalized = path_part.replace('\\', "/");

    let mut stack: Vec<String> = Vec::new();
    let rest = if let Some(abs) = normalized.strip_prefix('/') {
        abs
    } else {
        if let Some(src) = source_part {
            for seg in src
                .directory()
                .trim_matches('/')
                .split('/')
                .filter(|s| !s.is_empty())
            {
                stack.push(seg.to_owned());
            }
        }
        &normalized
    };

    if rest.ends_with('/') {
        return Err(Error::value(
            Some(ErrorReason::InvalidPartName),
            format!("OPC target must not end with '/': {target:?}"),
        ));
    }

    for seg in rest.split('/') {
        match seg {
            "" => {
                return Err(Error::value(
                    Some(ErrorReason::InvalidPartName),
                    format!("empty path segment in OPC target: {target:?}"),
                ));
            }
            "." => continue,
            ".." => {
                if stack.pop().is_none() {
                    return Err(Error::value(
                        Some(ErrorReason::InvalidPartName),
                        format!("OPC target escapes package root: {target:?}"),
                    ));
                }
            }
            other => {
                if other.ends_with('.') {
                    return Err(Error::value(
                        Some(ErrorReason::InvalidPartName),
                        format!("OPC segment must not end with '.': {target:?}"),
                    ));
                }
                let decoded = percent_decode_segment(other)?;
                if decoded.is_empty()
                    || decoded == "."
                    || decoded == ".."
                    || decoded.contains('/')
                    || decoded.contains('\\')
                    || decoded.contains('\0')
                {
                    return Err(Error::value(
                        Some(ErrorReason::InvalidPartName),
                        format!("forbidden encoded path segment in OPC target: {target:?}"),
                    ));
                }
                stack.push(decoded);
            }
        }
    }

    if stack.is_empty() {
        return Err(Error::value(
            Some(ErrorReason::InvalidPartName),
            format!("OPC target resolves to package root: {target:?}"),
        ));
    }

    let mut out = String::new();
    for seg in stack {
        out.push('/');
        out.push_str(&seg);
    }
    Ok(PartName(out))
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode_segment(seg: &str) -> Result<String> {
    if !seg.contains('%') {
        return Ok(seg.to_owned());
    }
    let bytes = seg.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(Error::value(
                    Some(ErrorReason::InvalidPartName),
                    format!("truncated percent-encoding in OPC segment: {seg:?}"),
                ));
            }
            let hi = hex_val(bytes[i + 1]).ok_or_else(|| {
                Error::value(
                    Some(ErrorReason::InvalidPartName),
                    format!("invalid percent-encoding in OPC segment: {seg:?}"),
                )
            })?;
            let lo = hex_val(bytes[i + 2]).ok_or_else(|| {
                Error::value(
                    Some(ErrorReason::InvalidPartName),
                    format!("invalid percent-encoding in OPC segment: {seg:?}"),
                )
            })?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| {
        Error::value(
            Some(ErrorReason::InvalidPartName),
            format!("non-UTF-8 percent-encoded OPC segment: {seg:?}"),
        )
    })
}

fn percent_encode_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for &b in seg.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'.'
                    | b'_'
                    | b'~'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
                    | b':'
                    | b'@'
            );
        if unreserved {
            out.push(b as char);
        } else {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}
