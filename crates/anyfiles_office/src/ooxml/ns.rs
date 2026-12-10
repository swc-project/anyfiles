//! OOXML namespace URIs, relationship types, content types, and dialect mapping.
//!
//! Covers ECMA-376 Part 1 (Strict), Part 2 (OPC), Part 3 (MCE), Part 4 (Transitional),
//! and standard Microsoft Office extensions used by SpreadsheetML, DrawingML, and OPC.

/// OOXML namespace conformance class (ECMA-376 Part 1 Strict vs Part 4 Transitional).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum Dialect {
    /// ECMA-376 Part 4 Transitional (`http://schemas.openxmlformats.org/...`).
    #[default]
    Transitional,
    /// ECMA-376 Part 1 Strict (`http://purl.oclc.org/ooxml/...`).
    Strict,
}

/// XML built-in `xml` namespace URI.
pub const XML: &str = "http://www.w3.org/XML/1998/namespace";
/// XML built-in `xmlns` namespace URI.
pub const XMLNS: &str = "http://www.w3.org/2000/xmlns/";

/// OPC `[Content_Types].xml` namespace URI.
pub const CONTENT_TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
/// OPC `.rels` relationships namespace URI.
pub const PACKAGE_RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
/// OPC core properties (`cp`) namespace URI.
pub const CORE_PROPERTIES: &str =
    "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
/// OPC digital signature namespace URI.
pub const DIGITAL_SIGNATURE: &str =
    "http://schemas.openxmlformats.org/package/2006/digital-signature";
/// Markup Compatibility and Extensibility (`mc`) namespace URI (ECMA-376 Part 3).
pub const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

/// Dublin Core elements (`dc`) namespace URI.
pub const DC: &str = "http://purl.org/dc/elements/1.1/";
/// Dublin Core terms (`dcterms`) namespace URI.
pub const DCTERMS: &str = "http://purl.org/dc/terms/";
/// Dublin Core types (`dcmitype`) namespace URI.
pub const DCMITYPE: &str = "http://purl.org/dc/dcmitype/";
/// XML Schema Instance (`xsi`) namespace URI.
pub const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";

/// Transitional Office Document relationships (`r`) namespace URI.
pub const OFFICE_RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// Strict Office Document relationships (`r`) namespace URI.
pub const OFFICE_RELS_STRICT: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";

/// Transitional SpreadsheetML main (`s`) namespace URI.
pub const SPREADSHEETML: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
/// Strict SpreadsheetML main (`s`) namespace URI.
pub const SPREADSHEETML_STRICT: &str = "http://purl.oclc.org/ooxml/spreadsheetml/main";

/// Transitional DrawingML main (`a`) namespace URI.
pub const DRAWINGML: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
/// Strict DrawingML main (`a`) namespace URI.
pub const DRAWINGML_STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/main";

/// Transitional DrawingML Chart (`c`) namespace URI.
pub const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
/// Strict DrawingML Chart (`c`) namespace URI.
pub const CHART_STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/chart";

/// Transitional Spreadsheet Drawing (`xdr`) namespace URI.
pub const SPREADSHEET_DRAWING: &str =
    "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
/// Strict Spreadsheet Drawing (`xdr`) namespace URI.
pub const SPREADSHEET_DRAWING_STRICT: &str =
    "http://purl.oclc.org/ooxml/drawingml/spreadsheetDrawing";

/// Transitional Chart Drawing (`cdr`) namespace URI.
pub const CHART_DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/chartDrawing";
/// Strict Chart Drawing (`cdr`) namespace URI.
pub const CHART_DRAWING_STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/chartDrawing";

/// Transitional Extended Properties (`ep`) namespace URI.
pub const EXTENDED_PROPERTIES: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";
/// Strict Extended Properties (`ep`) namespace URI.
pub const EXTENDED_PROPERTIES_STRICT: &str =
    "http://purl.oclc.org/ooxml/officeDocument/extendedProperties";

/// Transitional Custom Properties namespace URI.
pub const CUSTOM_PROPERTIES: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties";
/// Strict Custom Properties namespace URI.
pub const CUSTOM_PROPERTIES_STRICT: &str =
    "http://purl.oclc.org/ooxml/officeDocument/customProperties";

/// Transitional Document Properties Variant Types (`vt`) namespace URI.
pub const DOC_PROPS_VTYPES: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes";
/// Strict Document Properties Variant Types (`vt`) namespace URI.
pub const DOC_PROPS_VTYPES_STRICT: &str =
    "http://purl.oclc.org/ooxml/officeDocument/docPropsVTypes";

/// Transitional WordprocessingML main (`w`) namespace URI.
pub const WORDPROCESSINGML: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// Strict WordprocessingML main (`w`) namespace URI.
pub const WORDPROCESSINGML_STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";

/// Transitional PresentationML main (`p`) namespace URI.
pub const PRESENTATIONML: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
/// Strict PresentationML main (`p`) namespace URI.
pub const PRESENTATIONML_STRICT: &str = "http://purl.oclc.org/ooxml/presentationml/main";

/// Excel 2010 SpreadsheetML extension (`x14`) namespace URI.
pub const X14: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
/// Excel 2010 SpreadsheetML AC extension (`x14ac`) namespace URI.
pub const X14AC: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac";
/// Excel 2013 SpreadsheetML extension (`x15`) namespace URI.
pub const X15: &str = "http://schemas.microsoft.com/office/spreadsheetml/2010/11/main";
/// Excel 2016 SpreadsheetML extension (`x16r2`) namespace URI.
pub const X16R2: &str = "http://schemas.microsoft.com/office/spreadsheetml/2015/02/main";
/// Excel formula extension (`xm`) namespace URI.
pub const XM: &str = "http://schemas.microsoft.com/office/excel/2006/main";
/// Excel revision (`xr`) namespace URI.
pub const XR: &str = "http://schemas.microsoft.com/office/spreadsheetml/2014/revision";
/// Excel revision 2 (`xr2`) namespace URI.
pub const XR2: &str = "http://schemas.microsoft.com/office/spreadsheetml/2015/revision2";
/// Excel revision 3 (`xr3`) namespace URI.
pub const XR3: &str = "http://schemas.microsoft.com/office/spreadsheetml/2016/revision3";
/// Excel dynamic array (`xda`) namespace URI.
pub const XDA: &str = "http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray";
/// Excel rich data (`xlrd`) namespace URI.
pub const XLRD: &str = "http://schemas.microsoft.com/office/spreadsheetml/2017/richdata";
/// Excel rich data 2 (`xlrd2`) namespace URI.
pub const XLRD2: &str = "http://schemas.microsoft.com/office/spreadsheetml/2017/richdata2";
/// DrawingML SVG extension (`asvg`) namespace URI.
pub const ASVG: &str = "http://schemas.microsoft.com/office/drawing/2016/SVG/main";
/// DrawingML 2010 extension (`a14`) namespace URI.
pub const A14: &str = "http://schemas.microsoft.com/office/drawing/2010/main";
/// DrawingML Chart 2010 extension (`c14`) namespace URI.
pub const C14: &str = "http://schemas.microsoft.com/office/drawing/2007/8/2/chart";
/// VML (`v`) namespace URI.
pub const VML: &str = "urn:schemas-microsoft-com:vml";
/// Office VML (`o`) namespace URI.
pub const VML_OFFICE: &str = "urn:schemas-microsoft-com:office:office";
/// Excel VML (`x`) namespace URI.
pub const VML_EXCEL: &str = "urn:schemas-microsoft-com:office:excel";

/// Standard OPC and OOXML relationship type URIs (Transitional canonical form).
pub mod rel_type {
    /// Main Office document relationship (e.g. `xl/workbook.xml`, `word/document.xml`).
    pub const OFFICE_DOCUMENT: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
    /// Worksheet relationship.
    pub const WORKSHEET: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet";
    /// Chartsheet relationship.
    pub const CHARTSHEET: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet";
    /// Shared strings table relationship.
    pub const SHARED_STRINGS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings";
    /// Styles part relationship.
    pub const STYLES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";
    /// DrawingML theme part relationship.
    pub const THEME: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";
    /// Calculation chain relationship.
    pub const CALC_CHAIN: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/calcChain";
    /// Legacy cell comments relationship.
    pub const COMMENTS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments";
    /// Threaded comments relationship.
    pub const THREADED_COMMENTS: &str =
        "http://schemas.microsoft.com/office/2017/10/relationships/threadedComment";
    /// VML drawing relationship.
    pub const VML_DRAWING: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing";
    /// SpreadsheetML drawing relationship.
    pub const DRAWING: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing";
    /// Chart relationship.
    pub const CHART: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart";
    /// Excel table relationship.
    pub const TABLE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/table";
    /// Hyperlink relationship.
    pub const HYPERLINK: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
    /// Image media relationship.
    pub const IMAGE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
    /// External workbook link relationship.
    pub const EXTERNAL_LINK: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink";
    /// External link target path relationship.
    pub const EXTERNAL_LINK_PATH: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLinkPath";
    /// Cell metadata relationship (used e.g. for dynamic arrays and rich values).
    pub const METADATA: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sheetMetadata";
    /// Core properties relationship (OPC Part 2).
    pub const CORE_PROPERTIES: &str =
        "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
    /// Extended properties relationship.
    pub const EXTENDED_PROPERTIES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties";
    /// Custom properties relationship.
    pub const CUSTOM_PROPERTIES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties";
    /// Digital signature origin relationship (OPC Part 2).
    pub const DIGITAL_SIGNATURE_ORIGIN: &str =
        "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/origin";
    /// Digital signature relationship (OPC Part 2).
    pub const DIGITAL_SIGNATURE: &str =
        "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/signature";
    /// Printer settings binary part relationship.
    pub const PRINTER_SETTINGS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/printerSettings";
    /// Pivot table relationship.
    pub const PIVOT_TABLE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable";
    /// Custom XML relationship.
    pub const CUSTOM_XML: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml";
}

/// Standard OOXML media / content types.
pub mod content_type {
    /// OPC relationships XML content type.
    pub const RELATIONSHIPS: &str = "application/vnd.openxmlformats-package.relationships+xml";
    /// OPC core properties content type.
    pub const CORE_PROPERTIES: &str = "application/vnd.openxmlformats-package.core-properties+xml";
    /// Extended properties content type.
    pub const EXTENDED_PROPERTIES: &str =
        "application/vnd.openxmlformats-officedocument.extended-properties+xml";
    /// Custom properties content type.
    pub const CUSTOM_PROPERTIES: &str =
        "application/vnd.openxmlformats-officedocument.custom-properties+xml";
    /// Generic XML content type.
    pub const XML: &str = "application/xml";
    /// VML drawing content type.
    pub const VML_DRAWING: &str = "application/vnd.openxmlformats-officedocument.vmlDrawing";
    /// SpreadsheetML workbook (macro-free XLSX).
    pub const WORKBOOK: &str =
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml";
    /// SpreadsheetML worksheet.
    pub const WORKSHEET: &str =
        "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
    /// SpreadsheetML chartsheet.
    pub const CHARTSHEET: &str =
        "application/vnd.openxmlformats-officedocument.spreadsheetml.chartsheet+xml";
    /// SpreadsheetML shared strings.
    pub const SHARED_STRINGS: &str =
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml";
    /// SpreadsheetML styles.
    pub const STYLES: &str =
        "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml";
    /// SpreadsheetML calculation chain.
    pub const CALC_CHAIN: &str =
        "application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml";
    /// SpreadsheetML comments.
    pub const COMMENTS: &str =
        "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml";
    /// SpreadsheetML table.
    pub const TABLE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml";
    /// SpreadsheetML external link.
    pub const EXTERNAL_LINK: &str =
        "application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml";
    /// SpreadsheetML cell metadata.
    pub const METADATA: &str =
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml";
    /// DrawingML theme.
    pub const THEME: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
    /// DrawingML drawing.
    pub const DRAWING: &str = "application/vnd.openxmlformats-officedocument.drawing+xml";
    /// DrawingML chart.
    pub const CHART: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
    /// PNG image.
    pub const PNG: &str = "image/png";
    /// JPEG image.
    pub const JPEG: &str = "image/jpeg";
    /// GIF image.
    pub const GIF: &str = "image/gif";
    /// BMP image.
    pub const BMP: &str = "image/bmp";
    /// SVG image.
    pub const SVG: &str = "image/svg+xml";
    /// WMF image.
    pub const WMF: &str = "image/x-wmf";
    /// EMF image.
    pub const EMF: &str = "image/x-emf";
}

const TRANSITIONAL_STRICT_NS_PAIRS: &[(&str, &str)] = &[
    (OFFICE_RELS, OFFICE_RELS_STRICT),
    (SPREADSHEETML, SPREADSHEETML_STRICT),
    (DRAWINGML, DRAWINGML_STRICT),
    (CHART, CHART_STRICT),
    (SPREADSHEET_DRAWING, SPREADSHEET_DRAWING_STRICT),
    (CHART_DRAWING, CHART_DRAWING_STRICT),
    (EXTENDED_PROPERTIES, EXTENDED_PROPERTIES_STRICT),
    (CUSTOM_PROPERTIES, CUSTOM_PROPERTIES_STRICT),
    (DOC_PROPS_VTYPES, DOC_PROPS_VTYPES_STRICT),
    (WORDPROCESSINGML, WORDPROCESSINGML_STRICT),
    (PRESENTATIONML, PRESENTATIONML_STRICT),
];

const OFFICE_REL_PREFIX_TRANSITIONAL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
const OFFICE_REL_PREFIX_STRICT: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships/";

/// Detects whether a namespace or relationship URI belongs to Strict or Transitional OOXML.
pub fn dialect_of_uri(uri: &str) -> Option<Dialect> {
    if uri.starts_with("http://purl.oclc.org/ooxml/") {
        return Some(Dialect::Strict);
    }
    if uri.starts_with(OFFICE_REL_PREFIX_TRANSITIONAL)
        || TRANSITIONAL_STRICT_NS_PAIRS.iter().any(|&(t, _)| t == uri)
    {
        return Some(Dialect::Transitional);
    }
    None
}

/// Maps a Strict OOXML XML namespace URI to its canonical Transitional equivalent.
///
/// Unmapped or already-Transitional URIs are returned unchanged.
pub fn canonical_uri(uri: &str) -> &str {
    for &(transitional, strict) in TRANSITIONAL_STRICT_NS_PAIRS {
        if uri == strict {
            return transitional;
        }
    }
    uri
}

/// Converts a known OOXML XML namespace URI to the requested [`Dialect`].
///
/// Unmapped URIs (such as OPC, Dublin Core, or Microsoft extension namespaces)
/// are returned unchanged.
pub fn uri_for_dialect(uri: &str, dialect: Dialect) -> &str {
    for &(transitional, strict) in TRANSITIONAL_STRICT_NS_PAIRS {
        if uri == transitional || uri == strict {
            return match dialect {
                Dialect::Transitional => transitional,
                Dialect::Strict => strict,
            };
        }
    }
    uri
}

/// Checks whether two XML namespace URIs are equivalent across Strict and Transitional dialects.
pub fn ns_eq(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => canonical_uri(x) == canonical_uri(y),
        (None, None) => true,
        _ => false,
    }
}

/// Checks whether two relationship type URIs represent the same OOXML relationship type,
/// matching both Strict (`http://purl.oclc.org/ooxml/officeDocument/relationships/...`)
/// and Transitional (`http://schemas.openxmlformats.org/officeDocument/2006/relationships/...`)
/// variants.
pub fn rel_type_matches(actual: &str, expected: &str) -> bool {
    if actual == expected {
        return true;
    }
    let a = strip_office_rel_prefix(actual);
    let b = strip_office_rel_prefix(expected);
    match (a, b) {
        (Some(sa), Some(sb)) => sa == sb,
        _ => false,
    }
}

fn strip_office_rel_prefix(uri: &str) -> Option<&str> {
    uri.strip_prefix(OFFICE_REL_PREFIX_TRANSITIONAL)
        .or_else(|| uri.strip_prefix(OFFICE_REL_PREFIX_STRICT))
}

/// Returns a relationship type URI adjusted for the requested [`Dialect`].
///
/// OPC package relationship types (such as `core-properties` or `digital-signature/origin`)
/// and vendor relationship types remain unchanged in both dialects.
pub fn rel_type_for_dialect(rel_type: &str, dialect: Dialect) -> String {
    if let Some(suffix) = strip_office_rel_prefix(rel_type) {
        match dialect {
            Dialect::Transitional => format!("{OFFICE_REL_PREFIX_TRANSITIONAL}{suffix}"),
            Dialect::Strict => format!("{OFFICE_REL_PREFIX_STRICT}{suffix}"),
        }
    } else {
        rel_type.to_owned()
    }
}

/// Resolves a canonical OOXML prefix (used by the QName path API) to its namespace URI
/// in the given [`Dialect`].
pub fn prefix_to_uri(prefix: &str, dialect: Dialect) -> Option<&'static str> {
    let uri = match prefix {
        "xml" => XML,
        "xmlns" => XMLNS,
        "s" => SPREADSHEETML,
        "r" => OFFICE_RELS,
        "c" => CHART,
        "a" => DRAWINGML,
        "xdr" => SPREADSHEET_DRAWING,
        "cdr" => CHART_DRAWING,
        "w" => WORDPROCESSINGML,
        "p" => PRESENTATIONML,
        "ep" => EXTENDED_PROPERTIES,
        "op" => CUSTOM_PROPERTIES,
        "vt" => DOC_PROPS_VTYPES,
        "cp" => CORE_PROPERTIES,
        "dc" => DC,
        "dcterms" => DCTERMS,
        "dcmitype" => DCMITYPE,
        "xsi" => XSI,
        "mc" => MC,
        "x14" => X14,
        "x14ac" => X14AC,
        "x15" => X15,
        "x16r2" => X16R2,
        "xm" => XM,
        "xr" => XR,
        "xr2" => XR2,
        "xr3" => XR3,
        "xda" => XDA,
        "xlrd" => XLRD,
        "xlrd2" => XLRD2,
        "asvg" => ASVG,
        "a14" => A14,
        "c14" => C14,
        "v" => VML,
        "o" => VML_OFFICE,
        "x" => VML_EXCEL,
        _ => return None,
    };
    Some(uri_for_dialect_static(uri, dialect))
}

fn uri_for_dialect_static(uri: &'static str, dialect: Dialect) -> &'static str {
    for &(transitional, strict) in TRANSITIONAL_STRICT_NS_PAIRS {
        if uri == transitional || uri == strict {
            return match dialect {
                Dialect::Transitional => transitional,
                Dialect::Strict => strict,
            };
        }
    }
    uri
}

/// Returns the preferred canonical prefix for a known OOXML namespace URI.
pub fn uri_to_prefix(uri: &str) -> Option<&'static str> {
    match canonical_uri(uri) {
        XML => Some("xml"),
        SPREADSHEETML => Some("s"),
        OFFICE_RELS => Some("r"),
        CHART => Some("c"),
        DRAWINGML => Some("a"),
        SPREADSHEET_DRAWING => Some("xdr"),
        CHART_DRAWING => Some("cdr"),
        WORDPROCESSINGML => Some("w"),
        PRESENTATIONML => Some("p"),
        EXTENDED_PROPERTIES => Some("ep"),
        CUSTOM_PROPERTIES => Some("op"),
        DOC_PROPS_VTYPES => Some("vt"),
        CORE_PROPERTIES => Some("cp"),
        DC => Some("dc"),
        DCTERMS => Some("dcterms"),
        DCMITYPE => Some("dcmitype"),
        XSI => Some("xsi"),
        MC => Some("mc"),
        X14 => Some("x14"),
        X14AC => Some("x14ac"),
        X15 => Some("x15"),
        X16R2 => Some("x16r2"),
        XM => Some("xm"),
        XR => Some("xr"),
        XR2 => Some("xr2"),
        XR3 => Some("xr3"),
        XDA => Some("xda"),
        XLRD => Some("xlrd"),
        XLRD2 => Some("xlrd2"),
        ASVG => Some("asvg"),
        A14 => Some("a14"),
        C14 => Some("c14"),
        VML => Some("v"),
        VML_OFFICE => Some("o"),
        VML_EXCEL => Some("x"),
        _ => None,
    }
}
