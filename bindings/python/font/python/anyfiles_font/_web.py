"""Web font inspection and packaging."""
import json
import os
import re
from functools import lru_cache
from dataclasses import dataclass
from types import MappingProxyType
from typing import Literal, Mapping, Sequence, final
from typing_extensions import Buffer, NotRequired, TypedDict
from ._native import (
    FontFile, FontError, FontFaceError, FontLimitError, FontParseError,
    UnsupportedFontError, process_font,
)

FontInput = Buffer | str | os.PathLike[str]
FontSource = FontInput | FontFile
CmapPolicy = Literal["unicode", "harfbuzz", "legacy"]
FontFormat = Literal["ttf", "otf", "ttc", "woff", "woff2"]
OutputFormat = Literal["sfnt", "woff", "woff2"]
Outline = Literal["glyf", "cff", "cff2"]
FaceSelector = int | str
UnicodeRange = tuple[int, int]

class AxisRange(TypedDict):
    min: NotRequired[float]
    max: NotRequired[float]
    default: NotRequired[float]
AxisSetting = float | AxisRange


@final
@dataclass(frozen=True, slots=True)
class NominalGlyph:
    variation: Literal["default", "alternate", "unsupported"] | None
    id: int | None
    name: str | None
    advance_width: float | None
    code_points: tuple[int, ...]


@final
@dataclass(frozen=True, slots=True)
class LayoutRecord:
    table: Literal["GSUB", "GPOS"]
    script: str
    language: str | None
    required_feature: str | None
    features: tuple[str, ...]


@final
@dataclass(frozen=True, slots=True)
class FontPalette:
    index: int
    flags: int
    name_id: int | None
    colors: tuple[int, ...]
    entry_name_ids: tuple[int | None, ...]


@final
@dataclass(frozen=True, slots=True)
class StatAxis:
    ordering: int
    name_id: int
    tag: str


@final
@dataclass(frozen=True, slots=True)
class StatCoordinate:
    axis_index: int
    value: float


@final
@dataclass(frozen=True, slots=True)
class StatValue:
    format: int
    name_id: int
    flags: int
    coordinates: tuple[StatCoordinate, ...]
    range_min: float | None
    range_max: float | None
    linked_value: float | None


@final
@dataclass(frozen=True, slots=True)
class FontStat:
    fallback_name_id: int | None
    axes: tuple[StatAxis, ...]
    values: tuple[StatValue, ...]


@final
@dataclass(frozen=True, slots=True)
class FontFace:
    legacy_family_name: str | None
    legacy_subfamily_name: str | None
    index: int
    postscript_name: str | None
    family_name: str | None
    subfamily_name: str | None


@final
@dataclass(frozen=True, slots=True)
class NameRecord:
    name_id: int
    platform_id: int
    encoding_id: int
    language_id: int
    language: str | None
    value: str | None


@final
@dataclass(frozen=True, slots=True)
class FontAxis:
    tag: str
    name_id: int
    name: str | None
    min: float
    default: float
    max: float
    hidden: bool


@final
@dataclass(frozen=True, slots=True)
class FontInstance:
    name: str | None
    name_id: int
    postscript_name: str | None
    coordinates: Mapping[str, float]


@final
@dataclass(frozen=True, slots=True)
class FontInfo:
    best_family_name: str | None
    best_subfamily_name: str | None
    best_full_name: str | None
    typo_ascent: int | None
    typo_descent: int | None
    typo_line_gap: int | None
    win_ascent: int | None
    win_descent: int | None
    fs_selection: int | None
    family_class: int | None
    fixed_pitch: bool | None
    use_typo_metrics: bool | None
    panose: tuple[int, ...] | None
    effective_ascent: int
    effective_descent: int
    effective_line_gap: int
    font_revision: float
    created: int
    modified: int
    design_languages: tuple[str, ...]
    supported_languages: tuple[str, ...]
    layout: tuple[LayoutRecord, ...]
    stat: FontStat | None
    palettes: tuple[FontPalette, ...]
    face: FontFace
    format: FontFormat
    outline: Outline | None
    full_name: str | None
    version: str | None
    copyright: str | None
    names: tuple[NameRecord, ...]
    units_per_em: int
    num_glyphs: int
    ascent: int
    descent: int
    line_gap: int
    underline_position: int | None
    underline_thickness: int | None
    italic_angle: float | None
    cap_height: int | None
    x_height: int | None
    bbox: tuple[int, int, int, int]
    weight_class: int | None
    width_class: int | None
    italic: bool
    embedding_flags: int | None
    axes: tuple[FontAxis, ...]
    instances: tuple[FontInstance, ...]
    features: tuple[str, ...]
    tables: tuple[str, ...]


@final
@dataclass(frozen=True, slots=True)
class VariationCoverage:
    selector: int
    ranges: tuple[UnicodeRange, ...]


@final
@dataclass(frozen=True, slots=True)
class FontCoverage:
    ranges: tuple[UnicodeRange, ...]
    variations: tuple[VariationCoverage, ...]


@final
@dataclass(frozen=True, slots=True)
class FontCoveragePlan:
    ranges: tuple[UnicodeRange, ...]
    unicode_range: str | None
    missing_code_points: tuple[int, ...]
    fallback_text: str


def _tuple(value):
    if isinstance(value, list):
        return tuple(_tuple(item) for item in value)
    return value


def _record(cls, values):
    fields = {}
    for name, value in values.items():
        attr = _snake_case(name)
        child = _CHILDREN.get((cls, attr))
        if child is not None and value is not None:
            value = tuple(_record(child, item) for item in value) if isinstance(value, list) else _record(child, value)
        elif isinstance(value, list):
            value = _tuple(value)
        elif isinstance(value, dict):
            value = MappingProxyType(value)
        fields[attr] = value
    return cls(**fields)


@lru_cache(maxsize=256)
def _snake_case(name):
    return re.sub(r"[A-Z]", lambda match: "_" + match[0].lower(), name)


_CHILDREN = {
    (StatValue, "coordinates"): StatCoordinate,
    (FontStat, "axes"): StatAxis,
    (FontStat, "values"): StatValue,
    (FontInfo, "layout"): LayoutRecord,
    (FontInfo, "stat"): FontStat,
    (FontInfo, "palettes"): FontPalette,
    (FontInfo, "face"): FontFace,
    (FontInfo, "names"): NameRecord,
    (FontInfo, "axes"): FontAxis,
    (FontInfo, "instances"): FontInstance,
    (FontCoverage, "variations"): VariationCoverage,
}

def _source(source, operation):
    if isinstance(source, FontFile):
        if operation == "open":
            raise TypeError("open_font expects font bytes or a local path")
        return source
    if isinstance(source, (str, os.PathLike)):
        path = os.fspath(source)
        if not isinstance(path, str):
            raise TypeError("font paths must be strings")
        return path
    view = memoryview(source)
    if view.nbytes > 256 * 1024 * 1024:
        raise FontLimitError("font exceeds the size limit")
    return source if isinstance(source, bytes) else view.tobytes()


def _axes(value):
    if not isinstance(value, Mapping):
        raise TypeError("axes must be a mapping of axis tags to coordinates")
    axes = {}
    for tag, setting in value.items():
        if not isinstance(tag, str):
            raise TypeError("axis tags must be strings")
        if isinstance(setting, Mapping):
            coords = dict(setting)
            if any(key not in {"min", "default", "max"} for key in coords):
                raise ValueError("unknown axis range property")
            values = coords.values()
            axes[tag] = coords
        else:
            values = (setting,)
            axes[tag] = setting
        if any(type(n) not in (float, int) for n in values):
            raise TypeError("axis coordinates must be numbers")
    return axes


def _sequence(key, value):
    if isinstance(value, (str, bytes)) or not isinstance(value, Sequence):
        raise TypeError(f"{key} must be a sequence")
    if key == "ranges":
        pairs = []
        for pair in value:
            if isinstance(pair, (str, bytes)) or not isinstance(pair, Sequence):
                raise TypeError("a Unicode range must be a pair of integers")
            if len(pair) != 2:
                raise ValueError("a Unicode range must have two endpoints")
            if any(type(n) is not int for n in pair):
                raise TypeError("range endpoints must be integers")
            pairs.append(list(pair))
        return pairs
    expected = int if key in {"glyph_ids", "name_ids", "name_language_ids"} else str
    if any(not isinstance(item, expected) or isinstance(item, bool) for item in value):
        raise TypeError(f"{key} must contain {expected.__name__} values")
    return list(value)


def _call(operation, source, options, record=None):
    source = _source(source, operation)
    opts = {}
    for key, value in options.items():
        if key == "source" or value is None:
            continue
        if key == "woff2_quality":
            if type(value) is not int:
                raise TypeError("woff2_quality must be an integer")
            if not 0 <= value <= 11:
                raise ValueError("woff2_quality must be from 0 to 11")
        if key == "axes":
            value = _axes(value)
        elif key in _SEQUENCES:
            value = _sequence(key, value)
        if key in _FLAGS and not isinstance(value, bool):
            raise TypeError(f"{key} must be a boolean")
        if key in _STRINGS and not isinstance(value, str):
            raise TypeError(f"{key} must be a string")
        if key == "face" and (isinstance(value, bool) or not isinstance(value, (str, int))):
            raise TypeError("face must be a string or integer")
        first, *rest = key.split("_")
        opts[first + "".join(word.title() for word in rest)] = value
    request = json.dumps({"operation": operation, "options": opts}, allow_nan=False)
    result = process_font(source, request)
    if record is None:
        return result
    data = json.loads(result)
    return tuple(_record(record, item) for item in data) if isinstance(data, list) else _record(record, data)


_SEQUENCES = {"ranges", "glyph_ids", "glyph_names", "features", "scripts", "drop_tables", "name_ids", "name_language_ids"}
_FLAGS = {"all_glyphs", "bidi_closure", "legacy_names", "resolve_variations", "include_palettes",
          "all_variation_sequences", "update_instance_names", "downgrade_cff2", "retain_glyph_ids",
          "retain_glyph_names", "hinting", "notdef_outline", "layout_closure"}
_STRINGS = {"format", "text", "language", "feature_language", "feature_script", "cmap", "missing_glyph", "missing_unicode"}


def open_font(source: FontInput) -> FontFile:
    """Snapshot one font source for repeated calls."""
    return _call("open", source, locals())


def read_font_glyphs(source: FontSource, *, face: FaceSelector | None = None, text: str | None = None, cmap: CmapPolicy | None = None, resolve_variations: bool = False) -> tuple[NominalGlyph, ...]:
    """Read nominal glyph identities, names, Unicode values and advances."""
    return _call("glyphs", source, locals(), NominalGlyph)


def list_font_faces(
    source: FontSource,
    *,
    language: str | None = None,
) -> tuple[FontFace, ...]:
    """List faces in collection order with localized family and style."""
    return _call("faces", source, locals(), FontFace)


def read_font_info(
    source: FontSource,
    *,
    feature_language: str | None = None,
    feature_script: str | None = None,
    include_palettes: bool | None = None,
    face: FaceSelector | None = None,
    language: str | None = None,
) -> FontInfo:
    """Read metadata for one face."""
    return _call("info", source, locals(), FontInfo)


def plan_font_coverage(
    source: FontSource,
    *,
    text: str,
    cmap: CmapPolicy | None = None,
    face: FaceSelector | None = None,
) -> FontCoveragePlan:
    """Split text by nominal coverage without shaping or resolving variation sequences."""
    if not isinstance(text, str):
        raise TypeError("text must be a string")
    return _call("planCoverage", source, locals(), FontCoveragePlan)


def read_font_coverage(
    source: FontSource,
    *,
    cmap: CmapPolicy | None = None,
    face: FaceSelector | None = None,
) -> FontCoverage:
    """Read nominal Unicode and variation-sequence coverage for one face."""
    return _call("coverage", source, locals(), FontCoverage)


def convert_font(
    source: FontSource,
    *,
    format: OutputFormat,
    face: FaceSelector | None = None,
    collection: bool | None = None,
    woff2_quality: int | None = None,
) -> bytes:
    """Keep all faces by default. Set collection=False for face zero, or specify face instead."""
    if collection is not None:
        if not isinstance(collection, bool):
            raise TypeError("collection must be a boolean")
        if face is not None:
            raise ValueError("choose collection or face, not both")
        if not collection:
            face = 0
    return _call("convert", source, {"format": format, "face": face, "woff2_quality": woff2_quality})


def subset_font(
    source: FontSource,
    *,
    name_language_ids: Sequence[int] | None = None,
    downgrade_cff2: bool | None = None,
    update_instance_names: bool | None = None,
    all_variation_sequences: bool | None = None,
    bidi_closure: bool | None = None,
    legacy_names: bool | None = None,
    cmap: CmapPolicy | None = None,
    face: FaceSelector | None = None,
    format: OutputFormat | None = None,
    woff2_quality: int | None = None,
    text: str | None = None,
    ranges: Sequence[UnicodeRange] | None = None,
    glyph_ids: Sequence[int] | None = None,
    glyph_names: Sequence[str] | None = None,
    all_glyphs: bool | None = None,
    features: Sequence[str] | None = None,
    scripts: Sequence[str] | None = None,
    axes: Mapping[str, AxisSetting] | None = None,
    retain_glyph_ids: bool | None = None,
    retain_glyph_names: bool | None = None,
    hinting: bool | None = None,
    notdef_outline: bool | None = None,
    layout_closure: bool | None = None,
    name_ids: Sequence[int] | None = None,
    drop_tables: Sequence[str] | None = None,
    missing_unicode: Literal["ignore", "error"] | None = None,
    missing_glyph: Literal["ignore", "error"] | None = None,
) -> bytes:
    """Build a deployable single-face font from a union of selectors."""
    return _call("subset", source, locals())
