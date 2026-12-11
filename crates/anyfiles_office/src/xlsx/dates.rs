//! Excel date/time serial conversions, epochs, precision modes, ISO dates, and rebasing.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Utc};

use crate::xlsx::error::{XlsxError, XlsxResult};

/// Workbook calendar epoch system.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum DateSystem {
    /// Windows 1900 date system (with Excel's fictitious 1900-02-29 at serial 60).
    #[default]
    Epoch1900,
    /// Macintosh 1904 date system (`1904-01-01` = serial 0).
    Epoch1904,
}

impl DateSystem {
    /// Returns `"1900"` or `"1904"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Epoch1900 => "1900",
            Self::Epoch1904 => "1904",
        }
    }

    /// Parses `"1900"` or `"1904"`.
    pub fn parse(s: &str) -> XlsxResult<Self> {
        match s {
            "1900" => Ok(Self::Epoch1900),
            "1904" => Ok(Self::Epoch1904),
            other => Err(XlsxError::value(format!(
                "invalid dateSystem {other:?}; expected '1900' or '1904'"
            ))),
        }
    }
}

/// Kind of temporal value represented by an Excel serial.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum TemporalKind {
    /// Calendar date (no time component in format).
    Date,
    /// Calendar date and time.
    DateTime,
    /// Time-of-day only.
    Time,
    /// Elapsed duration (`[h]`, `[m]`, `[s]`).
    Duration,
}

impl TemporalKind {
    /// Returns the canonical string identifier (`"date"`, `"datetime"`, `"time"`, `"duration"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Date => "date",
            Self::DateTime => "datetime",
            Self::Time => "time",
            Self::Duration => "duration",
        }
    }

    /// Parses a temporal kind string.
    pub fn parse(s: &str) -> XlsxResult<Self> {
        match s {
            "date" => Ok(Self::Date),
            "datetime" => Ok(Self::DateTime),
            "time" => Ok(Self::Time),
            "duration" => Ok(Self::Duration),
            other => Err(XlsxError::value(format!("invalid temporal kind {other:?}"))),
        }
    }
}

/// Epoch handling policy for the 1900 date system.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DateEpochMode {
    /// Documented Excel behavior: serials `< 60` use 1899-12-31 base, serial `60` maps to 1900-02-28.
    #[default]
    Excel,
    /// Linear 1899-12-30 + serial days across the entire 1900 date system.
    Linear1900,
}

/// Anchor date for ISO 8601 time-only values (`HH:MM:SS`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum IsoTimeAnchor {
    /// Anchor to the workbook's epoch (`1899-12-31` for 1900 Excel, `1904-01-01` for 1904).
    #[default]
    Workbook,
    /// Always anchor ISO time-only cells to `1899-12-31`.
    Fixed18991231,
}

/// Rounding/truncation precision when projecting Excel serials to native dates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrecisionMode {
    /// Split day at `floor(serial)`, round fractional day to nearest millisecond (ties to even).
    Millisecond,
    /// Split day at `floor(serial)`, round fractional day to nearest microsecond (ties to even).
    Microsecond,
    /// `(serial - offset) * 86_400_000` in binary64, then ECMAScript `Math.round` (half -> +inf).
    JsMillisecond,
    /// `(serial - offset) * 86_400_000` in binary64, then truncate toward zero (ECMAScript TimeClip).
    SheetJsMillisecond,
}

/// Policy for serial `60 <= serial < 61` (fictitious 1900-02-29) on native date projection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LeapDay1900Mode {
    /// Apply normal date conversion (maps 60 to 1900-02-28).
    #[default]
    Convert,
    /// Return raw numeric serial for calendar date/datetime cells with `60 <= serial < 61`.
    Number,
    /// Return raw numeric serial for any numeric temporal cell (including time/duration) with `60 <= serial < 61`.
    TemporalNumber,
}

/// Policy for out-of-range / unrepresentable numeric dates on native projection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum InvalidDatesMode {
    /// Raise an error (`ERR_XLSX_VALUE`).
    #[default]
    Raise,
    /// Return a typed Excel `#VALUE!` error.
    Error,
    /// Return the original tagged `XlsxTemporal`.
    Serial,
    /// Node-only: return a JS `Date(NaN)` invalid date.
    InvalidDate,
}

/// Policy for elapsed-time durations on native projection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DurationMode {
    /// Keep elapsed durations as tagged serials in JS / `timedelta` in Python.
    #[default]
    Serial,
    /// Treat elapsed numeric serials as calendar serials.
    NativeDate,
}

/// Unix epoch `1970-01-01` as proleptic Gregorian days since `0001-01-01` (chrono `num_days_from_ce`).
const UNIX_EPOCH_CE: i64 = 719_163;
/// `1899-12-30` in CE days (`UNIX_EPOCH_CE - 25569`).
const EPOCH_1899_12_30_CE: i64 = UNIX_EPOCH_CE - 25_569;
/// `1899-12-31` in CE days (`UNIX_EPOCH_CE - 25568`).
const EPOCH_1899_12_31_CE: i64 = UNIX_EPOCH_CE - 25_568;
/// `1904-01-01` in CE days (`UNIX_EPOCH_CE - 24107`).
const EPOCH_1904_01_01_CE: i64 = UNIX_EPOCH_CE - 24_107;

/// Minimum/maximum valid JavaScript Date Unix milliseconds (`+-8.64e15`).
pub const JS_DATE_MAX_MS: i64 = 8_640_000_000_000_000;

/// Result of converting an Excel serial to a native calendar timestamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NativeDateValue {
    /// Exact UTC timestamp in Unix milliseconds (for JS `Date` or millisecond modes).
    UnixMillis(i64),
    /// Exact naive calendar date and time with microsecond precision (for Python `datetime`).
    NaiveDateTime(NaiveDateTime),
}

/// Rounds `x` to the nearest integer with ties to even (IEEE 754 `roundTiesToEven`).
#[inline]
pub fn round_ties_to_even(x: f64) -> f64 {
    x.round_ties_even()
}

/// ECMAScript `Math.round(x)`: rounds half toward +infinity.
#[inline]
pub fn js_math_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// Converts a calendar serial in `date_system` to a Unix millisecond timestamp or [`NaiveDateTime`].
///
/// Enforces the exact rules for `jsMillisecond`, `sheetjsMillisecond`, `millisecond`,
/// `microsecond`, `excel` vs `linear1900`, and `1900` vs `1904`.
pub fn serial_to_native_datetime(
    serial: f64,
    date_system: DateSystem,
    epoch_mode: DateEpochMode,
    precision: PrecisionMode,
    for_js: bool,
) -> XlsxResult<NativeDateValue> {
    if !serial.is_finite() {
        return Err(XlsxError::value(format!(
            "cannot convert non-finite Excel serial {serial} to date"
        )));
    }

    match precision {
        PrecisionMode::JsMillisecond | PrecisionMode::SheetJsMillisecond => {
            let offset: f64 = match date_system {
                DateSystem::Epoch1904 => 24_107.0,
                DateSystem::Epoch1900 => match epoch_mode {
                    DateEpochMode::Linear1900 => 25_569.0,
                    DateEpochMode::Excel => {
                        if serial < 60.0 {
                            25_568.0
                        } else {
                            25_569.0
                        }
                    }
                },
            };
            // Do not split into whole/fractional days or use fused arithmetic.
            let diff = serial - offset;
            let raw_ms = diff * 86_400_000.0;
            let ms_f = match precision {
                PrecisionMode::JsMillisecond => js_math_round(raw_ms),
                PrecisionMode::SheetJsMillisecond => raw_ms.trunc(),
                _ => unreachable!(),
            };
            if !ms_f.is_finite() {
                return Err(XlsxError::value(format!(
                    "Excel serial {serial} is out of representable date range"
                )));
            }
            let ms = ms_f as i64;
            if for_js {
                if !(-JS_DATE_MAX_MS..=JS_DATE_MAX_MS).contains(&ms) {
                    return Err(XlsxError::value(format!(
                        "Excel serial {serial} exceeds JS Date range"
                    )));
                }
                Ok(NativeDateValue::UnixMillis(ms))
            } else {
                let dt = DateTime::<Utc>::from_timestamp_millis(ms).ok_or_else(|| {
                    XlsxError::value(format!(
                        "Excel serial {serial} is out of representable datetime range"
                    ))
                })?;
                let ndt = dt.naive_utc();
                check_python_year(ndt.year(), serial)?;
                Ok(NativeDateValue::NaiveDateTime(ndt))
            }
        }
        PrecisionMode::Millisecond | PrecisionMode::Microsecond => {
            let day_floor_f = serial.floor();
            if !day_floor_f.is_finite()
                || day_floor_f < (i64::MIN / 2) as f64
                || day_floor_f > (i64::MAX / 2) as f64
            {
                return Err(XlsxError::value(format!(
                    "Excel serial {serial} is out of representable date range"
                )));
            }
            let whole_days = day_floor_f as i64;
            let frac = serial - day_floor_f;

            // Select base calendar day BEFORE carrying fractional rounding.
            let base_ce_day = match date_system {
                DateSystem::Epoch1904 => EPOCH_1904_01_01_CE.checked_add(whole_days),
                DateSystem::Epoch1900 => match epoch_mode {
                    DateEpochMode::Linear1900 => EPOCH_1899_12_30_CE.checked_add(whole_days),
                    DateEpochMode::Excel => {
                        // In standard 1900 system: 59 and 60 both map to 1900-02-28;
                        // 61 maps to 1900-03-01.
                        if whole_days < 60 {
                            EPOCH_1899_12_31_CE.checked_add(whole_days)
                        } else {
                            EPOCH_1899_12_30_CE.checked_add(whole_days)
                        }
                    }
                },
            }
            .ok_or_else(|| {
                XlsxError::value(format!(
                    "Excel serial {serial} is out of representable date range"
                ))
            })?;

            let (carry_days, sub_micros): (i64, u64) = match precision {
                PrecisionMode::Millisecond => {
                    let ms = round_ties_to_even(frac * 86_400_000.0) as i64;
                    let extra_days = ms.div_euclid(86_400_000);
                    let rem_ms = ms.rem_euclid(86_400_000) as u64;
                    (extra_days, rem_ms * 1000)
                }
                PrecisionMode::Microsecond => {
                    let us = round_ties_to_even(frac * 86_400_000_000.0) as i64;
                    let extra_days = us.div_euclid(86_400_000_000);
                    let rem_us = us.rem_euclid(86_400_000_000) as u64;
                    (extra_days, rem_us)
                }
                _ => unreachable!(),
            };

            // Special Excel 1900 carry rule: both 59.99999999999 and 60.99999999999 carry to March 1.
            let final_ce_day = if date_system == DateSystem::Epoch1900
                && epoch_mode == DateEpochMode::Excel
                && whole_days == 59
                && carry_days > 0
            {
                // 59 -> Feb 28 (EPOCH_1899_12_31_CE + 59), +1 day is Mar 1!
                // Note: 1900 is NOT a leap year in proleptic Gregorian, so Feb 28 + 1 day IS Mar 1!
                base_ce_day.checked_add(carry_days)
            } else {
                base_ce_day.checked_add(carry_days)
            }
            .ok_or_else(|| {
                XlsxError::value(format!(
                    "Excel serial {serial} is out of representable date range"
                ))
            })?;

            if for_js {
                let unix_days = final_ce_day.checked_sub(UNIX_EPOCH_CE).ok_or_else(|| {
                    XlsxError::value(format!("Excel serial {serial} overflows date"))
                })?;
                let day_ms = unix_days.checked_mul(86_400_000).ok_or_else(|| {
                    XlsxError::value(format!("Excel serial {serial} overflows JS Date"))
                })?;
                let total_ms = day_ms
                    .checked_add((sub_micros / 1000) as i64)
                    .ok_or_else(|| {
                        XlsxError::value(format!("Excel serial {serial} overflows JS Date"))
                    })?;
                if !(-JS_DATE_MAX_MS..=JS_DATE_MAX_MS).contains(&total_ms) {
                    return Err(XlsxError::value(format!(
                        "Excel serial {serial} exceeds JS Date range"
                    )));
                }
                Ok(NativeDateValue::UnixMillis(total_ms))
            } else {
                let ce_i32 = i32::try_from(final_ce_day).map_err(|_| {
                    XlsxError::value(format!(
                        "Excel serial {serial} is out of representable date range"
                    ))
                })?;
                let date = NaiveDate::from_num_days_from_ce_opt(ce_i32).ok_or_else(|| {
                    XlsxError::value(format!(
                        "Excel serial {serial} is out of representable date range"
                    ))
                })?;
                check_python_year(date.year(), serial)?;
                let secs = (sub_micros / 1_000_000) as u32;
                let micros = (sub_micros % 1_000_000) as u32;
                let time = NaiveTime::from_num_seconds_from_midnight_opt(secs, micros * 1000)
                    .ok_or_else(|| XlsxError::value("invalid time component"))?;
                Ok(NativeDateValue::NaiveDateTime(NaiveDateTime::new(
                    date, time,
                )))
            }
        }
    }
}

fn check_python_year(year: i32, serial: f64) -> XlsxResult<()> {
    if !(1..=9999).contains(&year) {
        return Err(XlsxError::value(format!(
            "Excel serial {serial} maps to year {year}, outside 1..=9999"
        )));
    }
    Ok(())
}

/// Converts a UTC/naive [`NaiveDateTime`] into an Excel serial in `date_system`.
pub fn naive_datetime_to_serial(ndt: NaiveDateTime, date_system: DateSystem) -> f64 {
    let ce_days = i64::from(ndt.date().num_days_from_ce());
    let day_serial: i64 = match date_system {
        DateSystem::Epoch1904 => ce_days - EPOCH_1904_01_01_CE,
        DateSystem::Epoch1900 => {
            // 1900-03-01 is ce_days = EPOCH_1899_12_30_CE + 61.
            // Dates on or after 1900-03-01 use EPOCH_1899_12_30_CE (serial >= 61).
            // Dates before 1900-03-01 use EPOCH_1899_12_31_CE (serial <= 59).
            let mar_1_1900 = EPOCH_1899_12_30_CE + 61;
            if ce_days >= mar_1_1900 {
                ce_days - EPOCH_1899_12_30_CE
            } else {
                ce_days - EPOCH_1899_12_31_CE
            }
        }
    };
    let time = ndt.time();
    let total_nanos =
        u64::from(time.num_seconds_from_midnight()) * 1_000_000_000 + u64::from(time.nanosecond());
    day_serial as f64 + (total_nanos as f64) / 86_400_000_000_000.0
}

/// Converts a [`NaiveDate`] (midnight) into an Excel serial in `date_system`.
pub fn naive_date_to_serial(date: NaiveDate, date_system: DateSystem) -> f64 {
    let ndt = date.and_hms_opt(0, 0, 0).expect("midnight valid");
    naive_datetime_to_serial(ndt, date_system)
}

/// Converts a [`NaiveTime`] into a fractional-day Excel serial in `[0, 1)`.
pub fn naive_time_to_serial(time: NaiveTime) -> f64 {
    let total_nanos =
        u64::from(time.num_seconds_from_midnight()) * 1_000_000_000 + u64::from(time.nanosecond());
    (total_nanos as f64) / 86_400_000_000_000.0
}

/// Converts Unix milliseconds (UTC) into an Excel serial in `date_system`.
pub fn unix_millis_to_serial(ms: i64, date_system: DateSystem) -> XlsxResult<f64> {
    let dt = DateTime::<Utc>::from_timestamp_millis(ms)
        .ok_or_else(|| XlsxError::value(format!("invalid Unix millisecond timestamp {ms}")))?;
    Ok(naive_datetime_to_serial(dt.naive_utc(), date_system))
}

/// Converts an Excel serial to a [`Duration`] (used for elapsed time / Python `timedelta`).
pub fn serial_to_duration(serial: f64) -> XlsxResult<Duration> {
    if !serial.is_finite() {
        return Err(XlsxError::value(format!(
            "cannot convert non-finite serial {serial} to duration"
        )));
    }
    let micros = round_ties_to_even(serial * 86_400_000_000.0);
    if !micros.is_finite() || micros < (i64::MIN / 2) as f64 || micros > (i64::MAX / 2) as f64 {
        return Err(XlsxError::value(format!(
            "duration serial {serial} overflows representable range"
        )));
    }
    Ok(Duration::microseconds(micros as i64))
}

/// Parsed ISO 8601 temporal cell (`t="d"`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParsedIsoTemporal {
    /// Full date-time instant (normalized to UTC if offset was present, or naive if absent).
    DateTime {
        /// Naive UTC or wall-clock datetime.
        naive: NaiveDateTime,
        /// `true` if the source ISO string contained an explicit `Z` or `±HH:MM` offset.
        has_offset: bool,
    },
    /// Calendar date without time component.
    Date(NaiveDate),
    /// Time-of-day without date component.
    Time(NaiveTime),
}

/// Parses an ISO 8601 string stored in an OOXML `t="d"` cell.
pub fn parse_iso_temporal(s: &str) -> XlsxResult<ParsedIsoTemporal> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Err(XlsxError::invalid(None, "empty ISO date cell value"));
    }
    // Check for explicit timezone offset (`Z`, `z`, or `+HH:MM`/`-HH:MM` after `T`).
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Ok(ParsedIsoTemporal::DateTime {
            naive: dt.with_timezone(&Utc).naive_utc(),
            has_offset: true,
        });
    }
    // Date + time without timezone
    if trimmed.contains('T') || trimmed.contains('t') {
        let normalized = trimmed.replace('t', "T");
        for fmt in [
            "%Y-%m-%dT%H:%M:%S%.f",
            "%Y-%m-%dT%H:%M:%S",
            "%Y-%m-%dT%H:%M",
        ] {
            if let Ok(ndt) = NaiveDateTime::parse_from_str(&normalized, fmt) {
                return Ok(ParsedIsoTemporal::DateTime {
                    naive: ndt,
                    has_offset: false,
                });
            }
        }
        // Try offset without colon (e.g. +0200)
        for fmt in ["%Y-%m-%dT%H:%M:%S%.f%z", "%Y-%m-%dT%H:%M:%S%z"] {
            if let Ok(dt) = DateTime::parse_from_str(&normalized, fmt) {
                return Ok(ParsedIsoTemporal::DateTime {
                    naive: dt.with_timezone(&Utc).naive_utc(),
                    has_offset: true,
                });
            }
        }
        return Err(XlsxError::invalid(
            None,
            format!("invalid ISO datetime cell value {trimmed:?}"),
        ));
    }
    // Time-only (contains ':')
    if trimmed.contains(':') {
        let stripped = trimmed
            .strip_suffix('Z')
            .or_else(|| trimmed.strip_suffix('z'))
            .unwrap_or(trimmed);
        for fmt in ["%H:%M:%S%.f", "%H:%M:%S", "%H:%M"] {
            if let Ok(t) = NaiveTime::parse_from_str(stripped, fmt) {
                return Ok(ParsedIsoTemporal::Time(t));
            }
        }
        return Err(XlsxError::invalid(
            None,
            format!("invalid ISO time cell value {trimmed:?}"),
        ));
    }
    // Date-only
    if let Ok(d) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        return Ok(ParsedIsoTemporal::Date(d));
    }
    Err(XlsxError::invalid(
        None,
        format!("invalid ISO date cell value {trimmed:?}"),
    ))
}

/// Converts a parsed ISO temporal into an Excel serial in `date_system`.
pub fn iso_temporal_to_serial(
    parsed: ParsedIsoTemporal,
    date_system: DateSystem,
) -> (f64, TemporalKind) {
    match parsed {
        ParsedIsoTemporal::DateTime { naive, .. } => (
            naive_datetime_to_serial(naive, date_system),
            TemporalKind::DateTime,
        ),
        ParsedIsoTemporal::Date(d) => (naive_date_to_serial(d, date_system), TemporalKind::Date),
        ParsedIsoTemporal::Time(t) => (naive_time_to_serial(t), TemporalKind::Time),
    }
}

/// Formats an Excel serial as an ISO 8601 string for `dateStorage: 'iso'`.
///
/// Returns `None` for elapsed durations or fictitious serial 60 (1900-02-29), which must
/// remain numeric per the specification.
pub fn format_serial_as_iso(
    serial: f64,
    kind: TemporalKind,
    date_system: DateSystem,
) -> Option<String> {
    if kind == TemporalKind::Duration {
        return None;
    }
    if date_system == DateSystem::Epoch1900 && (60.0..61.0).contains(&serial) {
        return None;
    }
    let NativeDateValue::NaiveDateTime(ndt) = serial_to_native_datetime(
        serial,
        date_system,
        DateEpochMode::Excel,
        PrecisionMode::Millisecond,
        false,
    )
    .ok()?
    else {
        return None;
    };
    let ms = ndt.time().nanosecond() / 1_000_000;
    match kind {
        TemporalKind::Date => Some(ndt.date().format("%Y-%m-%d").to_string()),
        TemporalKind::Time => {
            if ms == 0 {
                Some(ndt.time().format("%H:%M:%S").to_string())
            } else {
                Some(format!("{}.{:03}", ndt.time().format("%H:%M:%S"), ms))
            }
        }
        TemporalKind::DateTime => {
            if ms == 0 {
                Some(ndt.format("%Y-%m-%dT%H:%M:%S").to_string())
            } else {
                Some(format!("{}.{:03}", ndt.format("%Y-%m-%dT%H:%M:%S"), ms))
            }
        }
        TemporalKind::Duration => None,
    }
}

/// Rebases a calendar date/datetime serial from `from` epoch to `to` epoch.
///
/// Rejects fictitious February 29, 1900 (`60 <= serial < 61` in 1900 system) when converting to 1904.
pub fn rebase_calendar_serial(serial: f64, from: DateSystem, to: DateSystem) -> XlsxResult<f64> {
    if from == to {
        return Ok(serial);
    }
    if !serial.is_finite() {
        return Err(XlsxError::value(format!(
            "cannot rebase non-finite serial {serial}"
        )));
    }
    match (from, to) {
        (DateSystem::Epoch1900, DateSystem::Epoch1904) => {
            if (60.0..61.0).contains(&serial) {
                return Err(XlsxError::value(
                    "fictitious February 29, 1900 (serial 60) has no equivalent in the 1904 date system",
                ));
            }
            // In 1900:
            //   serial >= 61 -> date = 1899-12-30 + serial; in 1904 serial' = serial - 1462
            //   serial < 60  -> date = 1899-12-31 + serial; in 1904 serial' = serial - 1461
            // (Check: 1904-01-01 is serial 1462 in 1900 and 0 in 1904 -> 1462 - 1462 = 0.
            //  1900-02-28 is serial 59 in 1900: days from 1900-02-28 to 1904-01-01 = 1 + 306 + 365*3 = 1402 -> 59 - 1461 = -1402.)
            if serial >= 61.0 {
                Ok(serial - 1462.0)
            } else {
                Ok(serial - 1461.0)
            }
        }
        (DateSystem::Epoch1904, DateSystem::Epoch1900) => {
            // In 1904:
            //   1900-03-01 is serial -1401 in 1904 (since 1900 is not a leap year: 306 + 3*365 = 1401 days before 1904-01-01).
            //   serial >= -1401 -> 1900 serial = serial + 1462 (gives 61 for 1900-03-01)
            //   serial <  -1401 -> 1900 serial = serial + 1461 (gives 59 for 1900-02-28)
            if serial >= -1401.0 {
                Ok(serial + 1462.0)
            } else {
                Ok(serial + 1461.0)
            }
        }
        _ => Ok(serial),
    }
}

/// Anchors an ISO time-only value to the requested epoch date for JS `Date` projection.
pub fn iso_time_anchor_date(date_system: DateSystem, anchor: IsoTimeAnchor) -> NaiveDate {
    match anchor {
        IsoTimeAnchor::Fixed18991231 => NaiveDate::from_ymd_opt(1899, 12, 31).expect("valid"),
        IsoTimeAnchor::Workbook => match date_system {
            DateSystem::Epoch1900 => NaiveDate::from_ymd_opt(1899, 12, 31).expect("valid"),
            DateSystem::Epoch1904 => NaiveDate::from_ymd_opt(1904, 1, 1).expect("valid"),
        },
    }
}

/// Returns `true` if `serial` falls on Excel's fictitious leap day (`60 <= serial < 61`) in 1900 mode.
#[inline]
pub fn is_1900_leap_day(serial: f64, date_system: DateSystem) -> bool {
    date_system == DateSystem::Epoch1900 && (60.0..61.0).contains(&serial)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_day_microseconds_do_not_overflow_u32() {
        // 2024-01-15 12:00:00 (serial 45306.5) has 43,200,000,000 us (> u32::MAX).
        let serial = 45306.5;
        let expected = NaiveDate::from_ymd_opt(2024, 1, 15)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        for precision in [PrecisionMode::Millisecond, PrecisionMode::Microsecond] {
            let native = serial_to_native_datetime(
                serial,
                DateSystem::Epoch1900,
                DateEpochMode::Excel,
                precision,
                false,
            )
            .unwrap();
            assert_eq!(native, NativeDateValue::NaiveDateTime(expected));

            let js = serial_to_native_datetime(
                serial,
                DateSystem::Epoch1900,
                DateEpochMode::Excel,
                precision,
                true,
            )
            .unwrap();
            assert_eq!(
                js,
                NativeDateValue::UnixMillis(expected.and_utc().timestamp_millis())
            );
        }

        // Near end-of-day: 2024-01-15 23:59:59.500
        let late_serial = 45306.0 + (86_399.5 / 86_400.0);
        let late_expected = NaiveDate::from_ymd_opt(2024, 1, 15)
            .unwrap()
            .and_hms_milli_opt(23, 59, 59, 500)
            .unwrap();
        for precision in [PrecisionMode::Millisecond, PrecisionMode::Microsecond] {
            let native = serial_to_native_datetime(
                late_serial,
                DateSystem::Epoch1900,
                DateEpochMode::Excel,
                precision,
                false,
            )
            .unwrap();
            assert_eq!(native, NativeDateValue::NaiveDateTime(late_expected));
        }
    }
}
