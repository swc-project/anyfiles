use chrono::{Datelike, NaiveDate, NaiveDateTime};

use super::starts_with_ignore_ascii_case;
use crate::xlsx::dates::{
    DateEpochMode, DateSystem, NativeDateValue, PrecisionMode, TemporalKind, is_1900_leap_day,
    serial_to_native_datetime,
};

/// Formats a temporal serial according to a date/time/duration format section.
pub(super) fn format_temporal_section(
    serial: f64,
    section: &str,
    kind: TemporalKind,
    date_system: DateSystem,
) -> String {
    if serial < 0.0 {
        return "###".to_owned();
    }

    // Detect 12-hour clock (`AM/PM` or `A/P`).
    let has_ampm = contains_ampm(section);

    // Tokenize section first so we can determine the displayed precision and disambiguate `m`.
    #[derive(Clone, Debug)]
    enum DTok {
        Lit(String),
        Year(usize),
        MonthOrMin(usize),
        Day(usize),
        Hour(usize),
        Sec(usize),
        SubSec(usize),
        ElapsedH(usize),
        ElapsedM(usize),
        ElapsedS(usize),
        AmPm(bool), // true = AM/PM, false = A/P
    }

    let mut toks: Vec<DTok> = Vec::new();
    let bytes = section.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                let mut lit = String::new();
                while i < bytes.len() && bytes[i] != b'"' {
                    let ch = section[i..].chars().next().expect("char");
                    lit.push(ch);
                    i += ch.len_utf8();
                }
                if i < bytes.len() {
                    i += 1;
                }
                toks.push(DTok::Lit(lit));
            }
            b'\\' => {
                i += 1;
                if i < bytes.len() {
                    let ch = section[i..].chars().next().expect("char");
                    toks.push(DTok::Lit(ch.to_string()));
                    i += ch.len_utf8();
                }
            }
            b'_' => {
                i += 1;
                if i < bytes.len() {
                    i += section[i..].chars().next().map_or(1, char::len_utf8);
                }
                toks.push(DTok::Lit(" ".to_owned()));
            }
            b'*' => {
                i += 1;
                if i < bytes.len() {
                    i += section[i..].chars().next().map_or(1, char::len_utf8);
                }
            }
            b'[' => {
                if let Some(end_rel) = section[i + 1..].find(']') {
                    let inner = &section[i + 1..i + 1 + end_rel];
                    let lower = inner.to_ascii_lowercase();
                    if lower.bytes().all(|b| b == b'h') && !lower.is_empty() {
                        toks.push(DTok::ElapsedH(lower.len()));
                    } else if lower.bytes().all(|b| b == b'm') && !lower.is_empty() {
                        toks.push(DTok::ElapsedM(lower.len()));
                    } else if lower.bytes().all(|b| b == b's') && !lower.is_empty() {
                        toks.push(DTok::ElapsedS(lower.len()));
                    }
                    // Ignore color / locale / condition brackets like [$-409], [Red], etc.
                    i = i + 1 + end_rel + 1;
                } else {
                    i += 1;
                }
            }
            b'y' | b'Y' => {
                let start = i;
                while i < bytes.len() && matches!(bytes[i], b'y' | b'Y') {
                    i += 1;
                }
                toks.push(DTok::Year(i - start));
            }
            b'm' | b'M' => {
                let start = i;
                while i < bytes.len() && matches!(bytes[i], b'm' | b'M') {
                    i += 1;
                }
                toks.push(DTok::MonthOrMin(i - start));
            }
            b'd' | b'D' => {
                let start = i;
                while i < bytes.len() && matches!(bytes[i], b'd' | b'D') {
                    i += 1;
                }
                toks.push(DTok::Day(i - start));
            }
            b'h' | b'H' => {
                let start = i;
                while i < bytes.len() && matches!(bytes[i], b'h' | b'H') {
                    i += 1;
                }
                toks.push(DTok::Hour(i - start));
            }
            b's' | b'S' => {
                let start = i;
                while i < bytes.len() && matches!(bytes[i], b's' | b'S') {
                    i += 1;
                }
                toks.push(DTok::Sec(i - start));
            }
            b'.' if i + 1 < bytes.len() && bytes[i + 1] == b'0' => {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] == b'0' {
                    i += 1;
                }
                toks.push(DTok::SubSec(i - start));
            }
            b'a' | b'A' => {
                let rem = &section[i..];
                if starts_with_ignore_ascii_case(rem, "am/pm") {
                    toks.push(DTok::AmPm(true));
                    i += 5;
                } else if starts_with_ignore_ascii_case(rem, "a/p") {
                    toks.push(DTok::AmPm(false));
                    i += 3;
                } else {
                    toks.push(DTok::Lit(section[i..i + 1].to_owned()));
                    i += 1;
                }
            }
            _ => {
                let ch = section[i..].chars().next().expect("char");
                toks.push(DTok::Lit(ch.to_string()));
                i += ch.len_utf8();
            }
        }
    }

    // Round once at the format's displayed time precision so elapsed and clock fields agree.
    let has_time_tok = toks.iter().any(|t| {
        matches!(
            t,
            DTok::Hour(_)
                | DTok::Sec(_)
                | DTok::SubSec(_)
                | DTok::ElapsedH(_)
                | DTok::ElapsedM(_)
                | DTok::ElapsedS(_)
        )
    });
    let max_subsec_digits = toks
        .iter()
        .filter_map(|t| match t {
            DTok::SubSec(n) => Some(*n),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        .min(3);

    let (
        day_serial,
        hour,
        minute,
        second,
        subsec_nanos,
        elapsed_hours,
        elapsed_minutes,
        elapsed_seconds,
    ) = if has_time_tok {
        let ticks_per_sec = 10u64.pow(max_subsec_digits as u32);
        let total_ticks = (serial * 86_400.0 * ticks_per_sec as f64).round() as u64;
        let total_secs = total_ticks / ticks_per_sec;
        let rem_ticks = total_ticks % ticks_per_sec;
        let rem_ms = (rem_ticks * (1000 / ticks_per_sec)) as u32;
        let days = (total_secs / 86_400) as f64;
        let h = ((total_secs / 3600) % 24) as u32;
        let m = ((total_secs / 60) % 60) as u32;
        let s = (total_secs % 60) as u32;
        (
            days,
            h,
            m,
            s,
            rem_ms * 1_000_000,
            (total_secs / 3600) as i64,
            (total_secs / 60) as i64,
            total_secs as i64,
        )
    } else {
        (serial.floor(), 0u32, 0u32, 0u32, 0u32, 0i64, 0i64, 0i64)
    };

    // Handle Excel's fictitious leap day 1900-02-29 (60 <= serial < 61) in 1900 mode.
    let (year, month, day, weekday_num) = if is_1900_leap_day(day_serial, date_system) {
        // 1900-02-29 is Wednesday in Excel's calendar (between Tue Feb 28 and Thu Mar 1).
        (1900i32, 2u32, 29u32, 3u32)
    } else {
        match serial_to_native_datetime(
            day_serial,
            date_system,
            DateEpochMode::Excel,
            PrecisionMode::Millisecond,
            false,
        ) {
            Ok(NativeDateValue::NaiveDateTime(ndt)) => {
                let d = ndt.date();
                (
                    d.year(),
                    d.month(),
                    d.day(),
                    d.weekday().num_days_from_sunday(),
                )
            }
            _ => {
                let _ = kind;
                return "###".to_owned();
            }
        }
    };

    const MONTHS_SHORT: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const MONTHS_LONG: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const DAYS_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const DAYS_LONG: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];

    let mut out = String::new();
    for idx in 0..toks.len() {
        match &toks[idx] {
            DTok::Lit(s) => out.push_str(s),
            DTok::Year(n) => {
                if *n <= 2 {
                    out.push_str(&format!("{:02}", year.rem_euclid(100)));
                } else {
                    out.push_str(&format!("{year:04}"));
                }
            }
            DTok::MonthOrMin(n) => {
                // In Excel, `m` / `mm` immediately after an hour token or immediately before a
                // second token represents minutes; otherwise month.
                let is_minute = *n <= 2 && {
                    let prev_is_hour = toks[..idx].iter().rev().find_map(|t| match t {
                        DTok::Lit(_) => None,
                        DTok::Hour(_) | DTok::ElapsedH(_) => Some(true),
                        _ => Some(false),
                    });
                    let next_is_sec = toks[idx + 1..].iter().find_map(|t| match t {
                        DTok::Lit(_) => None,
                        DTok::Sec(_) | DTok::ElapsedS(_) => Some(true),
                        _ => Some(false),
                    });
                    prev_is_hour == Some(true) || next_is_sec == Some(true)
                };
                if is_minute {
                    if *n == 1 {
                        out.push_str(&minute.to_string());
                    } else {
                        out.push_str(&format!("{minute:02}"));
                    }
                } else {
                    let mi = (month.saturating_sub(1) as usize).min(11);
                    match *n {
                        1 => out.push_str(&month.to_string()),
                        2 => out.push_str(&format!("{month:02}")),
                        3 => out.push_str(MONTHS_SHORT[mi]),
                        4 => out.push_str(MONTHS_LONG[mi]),
                        _ => out.push_str(&MONTHS_LONG[mi][..1]),
                    }
                }
            }
            DTok::Day(n) => {
                let wi = (weekday_num as usize).min(6);
                match *n {
                    1 => out.push_str(&day.to_string()),
                    2 => out.push_str(&format!("{day:02}")),
                    3 => out.push_str(DAYS_SHORT[wi]),
                    _ => out.push_str(DAYS_LONG[wi]),
                }
            }
            DTok::Hour(n) => {
                let h = if has_ampm {
                    match hour % 12 {
                        0 => 12,
                        other => other,
                    }
                } else {
                    hour
                };
                if *n == 1 {
                    out.push_str(&h.to_string());
                } else {
                    out.push_str(&format!("{h:02}"));
                }
            }
            DTok::Sec(n) => {
                if *n == 1 {
                    out.push_str(&second.to_string());
                } else {
                    out.push_str(&format!("{second:02}"));
                }
            }
            DTok::SubSec(n) => {
                out.push('.');
                let ms = subsec_nanos / 1_000_000;
                let s = format!("{ms:03}");
                for k in 0..*n {
                    out.push(s.as_bytes().get(k).copied().unwrap_or(b'0') as char);
                }
            }
            DTok::ElapsedH(n) => {
                out.push_str(&format!("{elapsed_hours:0width$}", width = *n));
            }
            DTok::ElapsedM(n) => {
                out.push_str(&format!("{elapsed_minutes:0width$}", width = *n));
            }
            DTok::ElapsedS(n) => {
                out.push_str(&format!("{elapsed_seconds:0width$}", width = *n));
            }
            DTok::AmPm(full) => {
                if *full {
                    out.push_str(if hour < 12 { "AM" } else { "PM" });
                } else {
                    out.push_str(if hour < 12 { "A" } else { "P" });
                }
            }
        }
    }
    let _ = (NaiveDate::MIN, NaiveDateTime::MIN);
    out
}

fn contains_ampm(section: &str) -> bool {
    let bytes = section.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                i += 1;
            }
            b'\\' | b'_' | b'*' => i += 2,
            b'[' => {
                if let Some(end) = section[i + 1..].find(']') {
                    i = i + 1 + end + 1;
                } else {
                    i += 1;
                }
            }
            b'a' | b'A' => {
                let rem = &section[i..];
                if starts_with_ignore_ascii_case(rem, "am/pm")
                    || starts_with_ignore_ascii_case(rem, "a/p")
                {
                    return true;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    false
}
