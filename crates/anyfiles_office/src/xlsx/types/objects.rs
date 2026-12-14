use super::values::{XlsxAnchorSpec, XlsxLink, XlsxRowWrite, XlsxRun, XlsxScalar, XlsxStyle};

/// Chart point/title cell-linked label (`XlsxPointLabel`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxPointLabel {
    /// Single sheet-qualified cell reference.
    pub cell: String,
    /// Optional cached display text.
    pub cached: Option<String>,
    /// Optional label position.
    pub position: Option<String>,
}

/// Per-point chart styling and label override (`XlsxSeriesPoint`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxSeriesPoint {
    /// Zero-based point index.
    pub index: u32,
    /// Optional cell-linked point label.
    pub label: Option<XlsxPointLabel>,
    /// Optional fill color token.
    pub fill: Option<String>,
    /// Optional border color token.
    pub border: Option<String>,
}

/// Chart marker styling (`XlsxChartMarker`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxChartMarker {
    /// Marker symbol (`circle`, `square`, `diamond`, `triangle`, `x`, `star`, `dash`, `dot`, `plus`, `none`, `auto`).
    pub symbol: String,
    /// Optional marker size (`2..=72`).
    pub size: Option<u32>,
    /// Optional fill color token.
    pub fill: Option<String>,
    /// Optional border color token.
    pub border: Option<String>,
}

/// Chart error bars (`XlsxErrorBars`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxErrorBars {
    /// Axis (`"x"` or `"y"`).
    pub axis: String,
    /// Error bar type (`"standardError"`, `"standardDeviation"`, `"percentage"`, `"fixed"`, `"custom"`).
    pub err_type: String,
    /// Direction (`"both"`, `"plus"`, `"minus"`).
    pub direction: Option<String>,
    /// Magnitude for fixed/percentage/standardDeviation.
    pub value: Option<f64>,
    /// Plus formula reference for `"custom"`.
    pub plus: Option<String>,
    /// Minus formula reference for `"custom"`.
    pub minus: Option<String>,
}

/// Chart data labels (`XlsxLabel`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxLabel {
    /// Show numeric values.
    pub value: Option<bool>,
    /// Show category names.
    pub category: Option<bool>,
    /// Show series names.
    pub series: Option<bool>,
    /// Show percentages.
    pub percentage: Option<bool>,
    /// Label position (`bestFit`, `b`, `ctr`, `inBase`, `inEnd`, `l`, `outEnd`, `r`, `t`).
    pub position: Option<String>,
    /// Number format code.
    pub number_format: Option<String>,
}

/// Chart trendline (`XlsxTrendline`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxTrendline {
    /// Trendline type (`linear`, `exp`, `log`, `movingAvg`, `poly`, `power`).
    pub trend_type: Option<String>,
    /// Polynomial order (`2..=6`).
    pub order: Option<u32>,
    /// Moving average period (`>= 2`).
    pub period: Option<u32>,
}

/// Explicit category cache on a chart series.
#[derive(Clone, Debug, PartialEq)]
pub enum XlsxCategoryCache {
    /// String category cache (`c:strCache`).
    Strings(Vec<Option<String>>),
    /// Numeric category cache (`c:numCache`).
    Numbers(Vec<Option<f64>>),
}

/// Single chart data series (`XlsxSeries`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxSeries {
    /// Values range formula (no leading `=`).
    pub values: String,
    /// Optional literal series name.
    pub name: Option<String>,
    /// Optional cell-linked series name reference (mutually exclusive with `name`).
    pub name_ref: Option<XlsxPointLabel>,
    /// Optional categories range formula.
    pub categories: Option<String>,
    /// Optional explicit category point cache.
    pub category_cache: Option<XlsxCategoryCache>,
    /// Optional explicit numeric value point cache.
    pub value_cache: Option<Vec<Option<f64>>>,
    /// Optional X-values range formula (scatter/bubble).
    pub x_values: Option<String>,
    /// Optional bubble sizes range formula.
    pub bubble_sizes: Option<String>,
    /// Target axis (`"primary"` or `"secondary"`).
    pub axis: Option<String>,
    /// Combination chart series type override.
    pub series_type: Option<String>,
    /// Series color token.
    pub color: Option<String>,
    /// Data labels configuration.
    pub labels: Option<XlsxLabel>,
    /// Trendline configuration.
    pub trendline: Option<XlsxTrendline>,
    /// Point marker styling.
    pub marker: Option<XlsxChartMarker>,
    /// Error bars.
    pub error_bars: Option<Vec<XlsxErrorBars>>,
    /// Per-point styling/label overrides.
    pub points: Option<Vec<XlsxSeriesPoint>>,
}

/// Chart axis configuration (`XlsxChartAxis`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxChartAxis {
    /// Axis type (`"category"`, `"date"`, `"value"`, `"series"`).
    pub axis_type: Option<String>,
    /// Base time unit for date axes (`"days"`, `"months"`, `"years"`).
    pub base_time_unit: Option<String>,
    /// Major time unit for date axes (`"days"`, `"months"`, `"years"`).
    pub major_time_unit: Option<String>,
    /// Minor time unit for date axes (`"days"`, `"months"`, `"years"`).
    pub minor_time_unit: Option<String>,
    /// Axis minimum value.
    pub min: Option<f64>,
    /// Axis maximum value.
    pub max: Option<f64>,
    /// Major tick/grid unit.
    pub major_unit: Option<f64>,
    /// Minor tick/grid unit.
    pub minor_unit: Option<f64>,
    /// Logarithmic base.
    pub log_base: Option<f64>,
    /// Reverse axis orientation (`maxMin`).
    pub reverse: Option<bool>,
    /// Axis title text.
    pub title: Option<String>,
    /// Axis number format code.
    pub number_format: Option<String>,
}

/// On-chart data table configuration.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxChartDataTable {
    /// Horizontal borders (default `true`).
    pub horizontal: Option<bool>,
    /// Vertical borders (default `true`).
    pub vertical: Option<bool>,
    /// Outer outline border (default `true`).
    pub outline: Option<bool>,
    /// Legend keys in data table (default `false`).
    pub legend_keys: Option<bool>,
}

/// Embedded or chartsheet chart specification (`XlsxChart`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxChart {
    /// Object name (unique per worksheet among charts).
    pub name: String,
    /// Placement anchor.
    pub anchor: XlsxAnchorSpec,
    /// Chart type (`area`, `bar`, `column`, `line`, `pie`, `doughnut`, `scatter`, `bubble`, `radar`, `stock`, `surface3D`, `contour`).
    pub chart_type: String,
    /// Ordered series list.
    pub series: Vec<XlsxSeries>,
    /// Literal chart title.
    pub title: Option<String>,
    /// Cell-linked chart title reference (mutually exclusive with `title`).
    pub title_ref: Option<XlsxPointLabel>,
    /// Legend position (`b`, `tr`, `l`, `r`, `t`, `none`).
    pub legend: Option<String>,
    /// Literal X-axis title.
    pub x_title: Option<String>,
    /// Cell-linked X-axis title reference.
    pub x_title_ref: Option<XlsxPointLabel>,
    /// Literal Y-axis title.
    pub y_title: Option<String>,
    /// Cell-linked Y-axis title reference.
    pub y_title_ref: Option<XlsxPointLabel>,
    /// Grouping (`clustered`, `stacked`, `percentStacked`, `standard`).
    pub grouping: Option<String>,
    /// Built-in Excel chart style index (`1..=48`).
    pub style_index: Option<u32>,
    /// Wireframe flag for `surface3D` and `contour`.
    pub wireframe: Option<bool>,
    /// Doughnut hole size percentage (`10..=90`).
    pub hole_size: Option<u32>,
    /// Blank cell display policy (`"gap"`, `"zero"`, `"span"`).
    pub display_blanks: Option<String>,
    /// Whether hidden worksheet cells are plotted (inverse of `plotVisOnly`).
    pub show_hidden_data: Option<bool>,
    /// On-chart data table.
    pub data_table: Option<XlsxChartDataTable>,
    /// Primary X axis.
    pub x_axis: Option<XlsxChartAxis>,
    /// Primary Y axis.
    pub y_axis: Option<XlsxChartAxis>,
    /// Secondary X axis.
    pub secondary_x_axis: Option<XlsxChartAxis>,
    /// Secondary Y axis.
    pub secondary_y_axis: Option<XlsxChartAxis>,
}

/// Stored series caches extracted from a chartsheet (`XlsxChartCache`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxChartCache {
    /// Series name.
    pub name: String,
    /// Cached category values.
    pub categories: Option<Vec<XlsxScalar>>,
    /// Cached numeric values.
    pub values: Option<Vec<XlsxScalar>>,
    /// Cached X values.
    pub x_values: Option<Vec<XlsxScalar>>,
}

/// Date-group filter item (`XlsxDateGroup`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XlsxDateGroup {
    /// Grouping precision (`year`, `month`, `day`, `hour`, `minute`, `second`).
    pub unit: String,
    /// Calendar year.
    pub year: i32,
    /// Calendar month (`1..=12`).
    pub month: Option<u32>,
    /// Day of month (`1..=31`).
    pub day: Option<u32>,
    /// Hour (`0..=23`).
    pub hour: Option<u32>,
    /// Minute (`0..=59`).
    pub minute: Option<u32>,
    /// Second (`0..=59`).
    pub second: Option<u32>,
}

/// AutoFilter column criterion (`XlsxFilterColumn`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxFilterColumn {
    /// Zero-based column offset within the filter range.
    pub column: Option<u32>,
    /// Criterion kind (`values`, `custom`, `top10`, `dynamic`, `color`, `icon`).
    pub filter_type: Option<String>,
    /// Selected string values.
    pub values: Option<Vec<String>>,
    /// Selected date-group items.
    pub date_groups: Option<Vec<XlsxDateGroup>>,
    /// Primary comparison operator.
    pub operator: Option<String>,
    /// Primary comparison value (string or number).
    pub value: Option<String>,
    /// Secondary comparison operator.
    pub second_operator: Option<String>,
    /// Secondary comparison value.
    pub second_value: Option<String>,
    /// Logical join (`"and"` or `"or"`).
    pub join: Option<String>,
    /// Explicit include-blank flag.
    pub blank: Option<bool>,
    /// `top10` direction: `true` keeps the top items, `false` the bottom items.
    pub top: Option<bool>,
    /// `top10` unit: `true` makes `value` a percentage, `false` an item count.
    pub percent: Option<bool>,
    /// Icon set name of an `icon` criterion.
    pub icon_set: Option<String>,
    /// Zero-based icon index within the icon set of an `icon` criterion.
    pub icon_id: Option<u32>,
}

/// AutoFilter sort key (`XlsxSortKey`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XlsxSortKey {
    /// Zero-based column offset within the filter range.
    pub column: Option<u32>,
    /// Descending sort flag.
    pub descending: Option<bool>,
}

/// Worksheet or table AutoFilter settings (`XlsxFilter`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxFilter {
    /// Absolute A1 filter range.
    pub range: String,
    /// Per-column filter criteria.
    pub columns: Option<Vec<XlsxFilterColumn>>,
    /// Ordered sort keys.
    pub sort: Option<Vec<XlsxSortKey>>,
}

/// Excel table column specification (`XlsxTableColumn`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxTableColumn {
    /// Column header name (unique within table).
    pub name: String,
    /// Calculated body column formula.
    pub formula: Option<String>,
    /// Built-in totals row function (`sum`, `average`, `count`, `countNums`, `min`, `max`, `stdDev`, `var`, `custom`, `none`).
    pub total_function: Option<String>,
    /// Totals row literal label.
    pub total_label: Option<String>,
    /// Custom totals row formula expression.
    pub total_formula: Option<String>,
    /// Cached value for custom totals cell.
    pub total_cached: Option<XlsxScalar>,
    /// Whether this column's filter dropdown is shown.
    pub filter_button: Option<bool>,
    /// Differential body style (`dataDxfId`).
    pub body_style: Option<XlsxStyle>,
}

/// Excel table specification (`XlsxTable`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxTable {
    /// Workbook-unique table name.
    pub name: String,
    /// Table A1 range (including header and totals rows when enabled).
    pub range: String,
    /// Ordered table columns.
    pub columns: Vec<XlsxTableColumn>,
    /// Table style preset name (e.g. `"TableStyleMedium2"`).
    pub style: Option<String>,
    /// Totals row enabled (default `false`).
    pub totals: Option<bool>,
    /// Header row enabled (default `true`).
    pub header: Option<bool>,
    /// Filter enabled (default `true`).
    pub filter: Option<bool>,
    /// Row stripes shorthand (aliases `row_bands`, default `true`).
    pub stripes: Option<bool>,
    /// First column emphasis.
    pub first_column: Option<bool>,
    /// Last column emphasis.
    pub last_column: Option<bool>,
    /// Row bands emphasis.
    pub row_bands: Option<bool>,
    /// Column bands emphasis.
    pub column_bands: Option<bool>,
    /// Detailed table filter criteria and sort state.
    pub filter_settings: Option<XlsxFilter>,
}

/// Table body splice edit (`XlsxTableEdit`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxTableEdit {
    /// Zero-based body row or column index (`None` appends).
    pub index: Option<u32>,
    /// Explicit append flag.
    pub append: Option<bool>,
    /// Number of body rows/columns to delete.
    pub delete_count: Option<u32>,
    /// Replacement/inserted body rows (for row axis).
    pub rows: Option<Vec<XlsxRowWrite>>,
    /// Replacement/inserted columns (for column axis).
    pub columns: Option<Vec<XlsxTableColumn>>,
}

/// Embedded image object (`XlsxImage`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxImage {
    /// Object name.
    pub name: String,
    /// Placement anchor.
    pub anchor: XlsxAnchorSpec,
    /// Raw encoded media bytes.
    pub data: Vec<u8>,
    /// Media MIME type (`image/png`, `image/jpeg`, `image/gif`, `image/bmp`, `image/svg+xml`, `image/x-wmf`, `image/x-emf`).
    pub media_type: String,
    /// Optional fallback PNG bytes for SVG images.
    pub fallback_png: Option<Vec<u8>>,
    /// Alternative description text (`descr`).
    pub alt: Option<String>,
    /// Title text (`title`).
    pub title: Option<String>,
    /// Optional click hyperlink.
    pub link: Option<XlsxLink>,
    /// Placement mode (`"floating"`, `"inCell"`, `"background"`).
    pub placement: Option<String>,
    /// Decorative accessibility flag.
    pub decorative: Option<bool>,
}

/// Conditional format threshold (`XlsxThreshold`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxThreshold {
    /// Threshold type (`min`, `max`, `num`, `percent`, `percentile`, `formula`, `autoMin`, `autoMax`).
    pub threshold_type: String,
    /// Optional threshold value (string formula or number formatted as string).
    pub value: Option<String>,
    /// Optional color token.
    pub color: Option<String>,
}

/// Conditional formatting visual condition details (`XlsxCondition`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxCondition {
    /// Ordered thresholds (`cfvo`).
    pub thresholds: Option<Vec<XlsxThreshold>>,
    /// Ordered colors for color scales.
    pub colors: Option<Vec<String>>,
    /// Icon set name (`3Arrows`, `3TrafficLights1`, etc.).
    pub icon_set: Option<String>,
    /// Reverse icon order flag.
    pub reverse: Option<bool>,
    /// Icons only (hide cell value).
    pub icons_only: Option<bool>,
    /// Show cell value flag.
    pub show_value: Option<bool>,
    /// Data bar fill color.
    pub bar_color: Option<String>,
    /// Negative data bar fill color.
    pub negative_color: Option<String>,
    /// Data bar axis color.
    pub axis_color: Option<String>,
    /// Data bar gradient fill flag.
    pub gradient: Option<bool>,
    /// Data bar minimum length percentage (an integer from 0 to 4294967295).
    pub min_length: Option<f64>,
    /// Data bar maximum length percentage (an integer from 0 to 4294967295).
    pub max_length: Option<f64>,
    /// Data bar direction (`context`, `leftToRight`, `rightToLeft`).
    pub direction: Option<String>,
    /// Data bar border flag.
    pub bar_border: Option<bool>,
    /// Data bar border color.
    pub border_color: Option<String>,
    /// Data bar axis position (`automatic`, `middle`, `none`).
    pub axis_position: Option<String>,
    /// Top-N rank value (an integer from 0 to 4294967295).
    pub rank: Option<f64>,
    /// Top-N percent flag.
    pub percent: Option<bool>,
    /// Top-N bottom flag.
    pub bottom: Option<bool>,
    /// Text matching substring.
    pub text: Option<String>,
    /// Time period token (`today`, `yesterday`, `last7Days`, `thisMonth`, etc.).
    pub time_period: Option<String>,
    /// Above average flag.
    pub above_average: Option<bool>,
    /// Equal average flag.
    pub equal_average: Option<bool>,
    /// Standard deviations offset (an integer from -2147483648 to 2147483647).
    pub std_dev: Option<f64>,
    /// Identifier (`x14:id`) that links this rule to its extended rule in the worksheet's x14
    /// conditional-formatting extension. Set when a worksheet is read; keeps that link on save.
    pub x14_id: Option<String>,
}

/// Data validation or conditional formatting rule (`XlsxRule`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxRule {
    /// Rule kind (`"validation"` or `"conditionalFormat"`).
    pub kind: String,
    /// Stable rule name within its worksheet and kind.
    pub name: String,
    /// Space-separated A1 ranges (`sqref`).
    pub range: String,
    /// Rule type (e.g. `whole`, `list`, `custom`, `any` for validation; `cellIs`, `expression`, `dataBar`, `colorScale`, `iconSet`, etc. for CF).
    pub rule_type: String,
    /// Comparison operator (`between`, `notBetween`, `equal`, `notEqual`, `lessThan`, `lessThanOrEqual`, `greaterThan`, `greaterThanOrEqual`).
    pub operator: Option<String>,
    /// Rule formula expressions.
    pub formulas: Vec<String>,
    /// Differential style for conditional formats.
    pub style: Option<XlsxStyle>,
    /// Allow blank flag (validation).
    pub allow_blank: Option<bool>,
    /// Shorthand prompt/error message.
    pub message: Option<String>,
    /// Input prompt title.
    pub prompt_title: Option<String>,
    /// Input prompt body text.
    pub prompt: Option<String>,
    /// Error alert title.
    pub error_title: Option<String>,
    /// Error alert body text.
    pub error_text: Option<String>,
    /// Show input prompt flag.
    pub show_prompt: Option<bool>,
    /// Show error alert flag.
    pub show_error: Option<bool>,
    /// Show dropdown arrow flag (default `true`).
    pub show_dropdown: Option<bool>,
    /// Error alert style (`stop`, `warning`, `information`).
    pub error_style: Option<String>,
    /// Conditional formatting priority (1-based, lower wins).
    pub priority: Option<u32>,
    /// Conditional formatting stop-if-true flag.
    pub stop_if_true: Option<bool>,
    /// Visual/ranking condition details.
    pub condition: Option<XlsxCondition>,
}

/// Drawing text box object (`XlsxTextBox`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxTextBox {
    /// Object name.
    pub name: String,
    /// Placement anchor.
    pub anchor: XlsxAnchorSpec,
    /// Plain text or cached caption when `text_ref` is set.
    pub text: String,
    /// Optional workbook-internal single-cell reference for linked caption.
    pub text_ref: Option<String>,
    /// Optional click hyperlink.
    pub link: Option<XlsxLink>,
    /// Optional formatted rich text runs.
    pub runs: Option<Vec<XlsxRun>>,
    /// Optional box/text style.
    pub style: Option<XlsxStyle>,
}

/// Sparkline group object (`XlsxSparkline`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxSparkline {
    /// Group name.
    pub name: String,
    /// Optional target range summary.
    pub range: Option<String>,
    /// Target cell addresses aligned by index with `sources`.
    pub targets: Vec<String>,
    /// Source data range formulas aligned by index with `targets`.
    pub sources: Vec<String>,
    /// Sparkline type (`"line"`, `"column"`, `"stacked"`).
    pub sparkline_type: Option<String>,
    /// Series color token.
    pub color: Option<String>,
    /// Highlight negative values flag.
    pub highlight_negative: Option<bool>,
    /// Negative point color token.
    pub negative_color: Option<String>,
}

/// Union of worksheet report objects (`XlsxObject`).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum XlsxObject {
    /// Excel table.
    Table(XlsxTable),
    /// Embedded chart.
    Chart(XlsxChart),
    /// Embedded image.
    Image(XlsxImage),
    /// Data validation or conditional format rule.
    Rule(XlsxRule),
    /// Drawing text box.
    TextBox(XlsxTextBox),
    /// Sparkline group.
    Sparkline(XlsxSparkline),
}

impl XlsxObject {
    /// Returns the object kind string (`"table"`, `"chart"`, `"image"`, `"validation"`, `"conditionalFormat"`, `"textBox"`, `"sparkline"`).
    pub fn kind(&self) -> &str {
        match self {
            Self::Table(_) => "table",
            Self::Chart(_) => "chart",
            Self::Image(_) => "image",
            Self::Rule(r) => &r.kind,
            Self::TextBox(_) => "textBox",
            Self::Sparkline(_) => "sparkline",
        }
    }

    /// Returns the object's identifying name within its worksheet and kind.
    pub fn name(&self) -> &str {
        match self {
            Self::Table(t) => &t.name,
            Self::Chart(c) => &c.name,
            Self::Image(i) => &i.name,
            Self::Rule(r) => &r.name,
            Self::TextBox(t) => &t.name,
            Self::Sparkline(s) => &s.name,
        }
    }
}
