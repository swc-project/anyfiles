//! Integration tests for the clean-room XLSX core primitives (`anyfiles_office::xlsx`).

use anyfiles_office::xlsx::address::{CellCoord, CellRange};
use anyfiles_office::xlsx::dates::{
    DateEpochMode, DateSystem, NativeDateValue, PrecisionMode, rebase_calendar_serial,
    serial_to_native_datetime,
};
use anyfiles_office::xlsx::error::XlsxErrorCode;
use anyfiles_office::xlsx::formula::formula_references;
use chrono::DateTime;

#[test]
fn address_and_range_roundtrip() {
    let c = CellCoord::parse_a1("XFD1048576").unwrap();
    assert_eq!(c.to_a1(), "XFD1048576");
    let r = CellRange::parse_a1("B2:D5").unwrap();
    assert_eq!(r.to_a1(), "B2:D5");
}

#[test]
fn formula_references_spec_example() {
    let refs =
        formula_references("IF(LOG10(1E+10)>1,B1_Data+$B3,'O''Brien, West'!$A$1:B2)").unwrap();
    assert_eq!(refs, vec!["B1_Data", "$B3", "'O''Brien, West'!$A$1:B2"]);
}

#[test]
fn date_precision_modes_and_calendar_rebasing() {
    let NativeDateValue::UnixMillis(ms) = serial_to_native_datetime(
        45000.0000004456,
        DateSystem::Epoch1900,
        DateEpochMode::Excel,
        PrecisionMode::JsMillisecond,
        true,
    )
    .unwrap() else {
        panic!("expected UnixMillis");
    };
    let dt = DateTime::from_timestamp_millis(ms).unwrap();
    assert_eq!(
        dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
        "2023-03-15T00:00:00.039Z"
    );

    for (serial, expected_ms) in [
        (45292.43471065972, "000"),
        (45292.434710662616, "001"),
        (45292.434710671296, "002"),
    ] {
        let NativeDateValue::UnixMillis(ms) = serial_to_native_datetime(
            serial,
            DateSystem::Epoch1900,
            DateEpochMode::Excel,
            PrecisionMode::SheetJsMillisecond,
            true,
        )
        .unwrap() else {
            panic!("expected UnixMillis");
        };
        let d = DateTime::from_timestamp_millis(ms).unwrap();
        let formatted = d.format("%S%.3f").to_string();
        assert!(
            formatted.ends_with(expected_ms),
            "serial {serial} produced {formatted}, expected suffix {expected_ms}"
        );
    }

    assert_eq!(
        rebase_calendar_serial(45292.5, DateSystem::Epoch1900, DateSystem::Epoch1904).unwrap(),
        43830.5
    );
    let leap_err =
        rebase_calendar_serial(60.0, DateSystem::Epoch1900, DateSystem::Epoch1904).unwrap_err();
    assert_eq!(leap_err.code, XlsxErrorCode::Value);
}
