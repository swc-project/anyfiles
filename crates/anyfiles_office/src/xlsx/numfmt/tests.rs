use super::*;

#[test]
fn fixed_point_uses_excel_half_away_from_zero_rounding() {
    assert_eq!(
        format_excel_number(2.5, "0", DateSystem::Epoch1900, None),
        "3"
    );
    assert_eq!(
        format_excel_number(-2.5, "0", DateSystem::Epoch1900, None),
        "-3"
    );
    assert_eq!(
        format_excel_number(1.25, "0.0", DateSystem::Epoch1900, None),
        "1.3"
    );
    assert_eq!(
        format_excel_number(1.005, "0.00", DateSystem::Epoch1900, None),
        "1.01"
    );
    assert_eq!(
        format_excel_number(9.95, "0.0", DateSystem::Epoch1900, None),
        "10.0"
    );
    assert_eq!(
        format_excel_number(0.125, "0.0%", DateSystem::Epoch1900, None),
        "12.5%"
    );
    assert_eq!(
        format_excel_number(0.025, "0%", DateSystem::Epoch1900, None),
        "3%"
    );
}

#[test]
fn fraction_honors_literal_denominators() {
    assert_eq!(
        format_excel_number(0.5, "# ?/8", DateSystem::Epoch1900, None),
        "4/8"
    );
    assert_eq!(
        format_excel_number(0.3, "# ?/8", DateSystem::Epoch1900, None),
        "2/8"
    );
    assert_eq!(
        format_excel_number(1.5, "# ?/10", DateSystem::Epoch1900, None),
        "1 5/10"
    );
    assert_eq!(
        format_excel_number(0.5, "# ?/?", DateSystem::Epoch1900, None),
        "1/2"
    );
}

#[test]
fn fixed_point_preserves_internal_literals_between_placeholders() {
    assert_eq!(
        format_excel_number(123456789.0, "000-00-0000", DateSystem::Epoch1900, None),
        "123-45-6789"
    );
    assert_eq!(
        format_excel_number(42.0, "000-00-0000", DateSystem::Epoch1900, None),
        "000-00-0042"
    );
    assert_eq!(
        format_excel_number(5551234567.0, "(000) 000-0000", DateSystem::Epoch1900, None),
        "(555) 123-4567"
    );
    assert_eq!(
        format_excel_number(12345.0, "00-00", DateSystem::Epoch1900, None),
        "123-45"
    );
    assert_eq!(
        format_excel_number(1234.5, "#,##0.00", DateSystem::Epoch1900, None),
        "1,234.50"
    );
}

#[test]
fn elapsed_and_clock_fields_use_consistent_rounding() {
    assert_eq!(
        format_excel_number(3599.6 / 86_400.0, "[h]:mm:ss", DateSystem::Epoch1900, None),
        "1:00:00"
    );
    assert_eq!(
        format_excel_number(
            3599.6 / 86_400.0,
            "[h]:mm:ss.0",
            DateSystem::Epoch1900,
            None
        ),
        "0:59:59.6"
    );
    assert_eq!(
        format_excel_number(
            3599.96 / 86_400.0,
            "[h]:mm:ss.0",
            DateSystem::Epoch1900,
            None
        ),
        "1:00:00.0"
    );
    assert_eq!(
        format_excel_number(59.6 / 86_400.0, "[m]:ss", DateSystem::Epoch1900, None),
        "1:00"
    );
}

#[test]
fn general_section_recognized_after_stripping_directives() {
    assert_eq!(
        format_excel_number(123.0, "[Red]General", DateSystem::Epoch1900, None),
        "123"
    );
    assert_eq!(
        format_excel_number(-123.0, "[Red]General", DateSystem::Epoch1900, None),
        "-123"
    );
    assert_eq!(
        format_excel_number(123.0, "[>=100]General;0", DateSystem::Epoch1900, None),
        "123"
    );
    assert_eq!(
        format_excel_number(-123.0, "0;[Red]General", DateSystem::Epoch1900, None),
        "123"
    );
}

#[test]
fn unicode_format_text_does_not_panic_in_prefix_checks() {
    // The prefix checks for `am/pm`, `a/p`, and `general` must not slice inside a UTF-8 character.
    for code in [
        "aaé",
        "gaé",
        "aéé",
        "0.0\"é\"aaé",
        "hh:mm aaé",
        "ggé",
        "\"é\"a€",
    ] {
        for value in [0.0, 1.5, 45000.25, -3.0] {
            let _ = format_excel_number(value, code, DateSystem::Epoch1900, None);
        }
    }
}

#[test]
fn ascii_prefix_checks_stay_case_insensitive() {
    assert!(starts_with_ignore_ascii_case("AM/PM", "am/pm"));
    assert!(starts_with_ignore_ascii_case("a/P x", "a/p"));
    assert!(starts_with_ignore_ascii_case("General", "general"));
    assert!(!starts_with_ignore_ascii_case("a/", "a/p"));
    assert!(!starts_with_ignore_ascii_case("aaé", "a/p"));
    assert_eq!(
        format_excel_number(0.5, "h:mm AM/PM", DateSystem::Epoch1900, None),
        "12:00 PM"
    );
}

#[test]
fn scientific_mantissa_carry_moves_the_exponent() {
    let fmt = |v: f64| format_excel_number(v, "0.0E+0", DateSystem::Epoch1900, None);
    assert_eq!(fmt(9.94), "9.9E+0");
    assert_eq!(fmt(9.96), "1.0E+1");
    assert_eq!(fmt(10.0), "1.0E+1");
    assert_eq!(fmt(99.96), "1.0E+2");
    assert_eq!(fmt(-9.96), "-1.0E+1");
    assert_eq!(fmt(0.0), "0.0E+0");
    assert_eq!(fmt(0.99996), "1.0E+0");
    assert_eq!(
        format_excel_number(9.96, "0.0E+00", DateSystem::Epoch1900, None),
        "1.0E+01"
    );
    assert_eq!(
        format_excel_number(9.996, "0.00E+00", DateSystem::Epoch1900, None),
        "1.00E+01"
    );
    assert_eq!(
        format_excel_number(9.95, "0.0", DateSystem::Epoch1900, None),
        "10.0"
    );
}

#[test]
fn engineering_scientific_carry_keeps_exponent_multiple() {
    let fmt = |v: f64| format_excel_number(v, "##0.0E+0", DateSystem::Epoch1900, None);
    assert_eq!(fmt(999.96), "1.0E+3");
    assert_eq!(fmt(99.96), "100.0E+0");
}

#[test]
fn fraction_keeps_the_magnitude_of_large_values() {
    let fmt = |v: f64, code: &str| format_excel_number(v, code, DateSystem::Epoch1900, None);
    // 2^64 does not fit in a `u64` whole part.
    assert_eq!(fmt(18446744073709551616.0, "# ?/?"), "18446744073709551616");
    assert_eq!(
        fmt(-18446744073709551616.0, "# ?/?"),
        "-18446744073709551616"
    );
    assert_eq!(fmt(1e20, "# ?/8"), "100000000000000000000");
    // Without a whole-part placeholder the numerator carries the magnitude.
    assert_eq!(fmt(1e20, "?/?"), "100000000000000000000/1");
}

#[test]
fn fraction_carry_adds_one_to_the_whole_part() {
    let fmt = |v: f64, code: &str| format_excel_number(v, code, DateSystem::Epoch1900, None);
    assert_eq!(fmt(1.96, "# ?/8"), "2");
    assert_eq!(fmt(999999999999.96, "# ?/8"), "1000000000000");
    assert_eq!(fmt(-999999999999.96, "# ?/8"), "-1000000000000");
}

#[test]
fn ordinary_fractions_are_unchanged() {
    let fmt = |v: f64, code: &str| format_excel_number(v, code, DateSystem::Epoch1900, None);
    assert_eq!(fmt(0.5, "# ?/?"), "1/2");
    assert_eq!(fmt(3.25, "# ?/?"), "3 1/4");
    assert_eq!(fmt(-3.25, "# ?/?"), "-3 1/4");
    assert_eq!(fmt(2.0, "# ?/?"), "2");
    assert_eq!(fmt(0.5, "# ?/8"), "4/8");
    assert_eq!(fmt(1.5, "?/?"), "3/2");
    assert_eq!(fmt(1234.5, "General"), "1234.5");
}
