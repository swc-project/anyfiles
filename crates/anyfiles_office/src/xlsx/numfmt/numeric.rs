/// Formats a numeric value according to a non-date Excel format section.
pub(super) fn format_numeric_section(mut value: f64, section: &str) -> String {
    // Strip brackets (colors, conditions, locale) and inspect structure.
    let mut clean = String::new();
    let mut percent_count = 0u32;
    let bytes = section.as_bytes();
    let mut i = 0;
    let mut in_quotes = false;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                in_quotes = !in_quotes;
                clean.push('"');
                i += 1;
            }
            b'\\' if !in_quotes => {
                clean.push('\\');
                i += 1;
                if i < bytes.len() {
                    let ch = section[i..].chars().next().expect("char");
                    clean.push(ch);
                    i += ch.len_utf8();
                }
            }
            b'_' if !in_quotes => {
                i += 1;
                if i < bytes.len() {
                    i += section[i..].chars().next().map_or(1, char::len_utf8);
                }
                clean.push_str("\\ ");
            }
            b'*' if !in_quotes => {
                i += 1;
                if i < bytes.len() {
                    i += section[i..].chars().next().map_or(1, char::len_utf8);
                }
            }
            b'[' if !in_quotes => {
                if let Some(end_rel) = section[i + 1..].find(']') {
                    let inner = &section[i + 1..i + 1 + end_rel];
                    // Currency literal inside [$EUR-407]
                    if let Some(rest) = inner.strip_prefix('$') {
                        let sym = rest.split('-').next().unwrap_or("");
                        if !sym.is_empty() {
                            clean.push('"');
                            clean.push_str(sym);
                            clean.push('"');
                        }
                    }
                    i = i + 1 + end_rel + 1;
                } else {
                    i += 1;
                }
            }
            b'%' if !in_quotes => {
                percent_count += 1;
                clean.push('%');
                i += 1;
            }
            _ => {
                let ch = section[i..].chars().next().expect("char");
                clean.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    for _ in 0..percent_count {
        value *= 100.0;
    }

    // Check for fraction format (`/` outside quotes).
    if has_unquoted_char(&clean, b'/') && !has_scientific(&clean) {
        return format_fraction_section(value, &clean);
    }

    // Check for scientific notation (`E+` / `E-` / `e+` / `e-` outside quotes).
    if let Some((mant_fmt, exp_sign_plus, exp_fmt)) = split_scientific(&clean) {
        return format_scientific_section(value, mant_fmt, exp_sign_plus, exp_fmt);
    }

    // Ordinary fixed/integer/currency/percentage format.
    format_fixed_section(value, &clean)
}

fn has_unquoted_char(s: &str, target: u8) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    let mut q = false;
    while i < b.len() {
        match b[i] {
            b'"' => q = !q,
            b'\\' if !q => i += 1,
            c if !q && c == target => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

fn has_scientific(s: &str) -> bool {
    split_scientific(s).is_some()
}

fn split_scientific(s: &str) -> Option<(&str, bool, &str)> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut q = false;
    while i + 1 < b.len() {
        match b[i] {
            b'"' => q = !q,
            b'\\' if !q => i += 1,
            b'E' | b'e' if !q && matches!(b[i + 1], b'+' | b'-') => {
                return Some((&s[..i], b[i + 1] == b'+', &s[i + 2..]));
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn format_scientific_section(
    value: f64,
    mant_fmt: &str,
    always_plus: bool,
    exp_fmt: &str,
) -> String {
    let int_digits = count_placeholders_before_dot(mant_fmt).max(1);
    let frac_digits = count_placeholders_after_dot(mant_fmt);
    let exp_min_digits = count_zero_placeholders(exp_fmt).max(1);

    let (neg, abs) = (value < 0.0, value.abs());
    let (mant, exp) = if abs == 0.0 {
        (0.0, 0i32)
    } else {
        let log10 = abs.log10().floor() as i32;
        // Engineering notation when int_digits > 1 (e.g. ##0.0E+0)
        let step = if int_digits > 1 { int_digits as i32 } else { 1 };
        let mut e = if int_digits > 1 {
            log10.div_euclid(step) * step
        } else {
            log10
        };
        let mut m = abs / 10f64.powi(e);
        // Rounding the mantissa to the displayed decimals can carry into one more integer digit
        // (for example 9.96 -> 10.0). Move the carry into the exponent.
        let (rounded_int, _) = round_half_away_from_zero_decimal(m, frac_digits);
        if rounded_int.len() > int_digits {
            e += step;
            m = abs / 10f64.powi(e);
        }
        (m, e)
    };

    let sign_prefix = if neg { "-" } else { "" };
    let mant_str = format_fixed_section(mant, mant_fmt);
    let exp_sign = if exp < 0 {
        "-"
    } else if always_plus {
        "+"
    } else {
        ""
    };
    format!(
        "{sign_prefix}{mant_str}E{exp_sign}{:0width$}",
        exp.abs(),
        width = exp_min_digits
    )
}

fn format_fraction_section(value: f64, clean: &str) -> String {
    let neg = value < 0.0;
    let abs = value.abs();
    let slash_pos = clean.find('/').unwrap_or(clean.len());
    let before = &clean[..slash_pos];
    let after = &clean[slash_pos + 1..];

    let fixed_denom = parse_literal_fraction_denominator(after);
    let has_whole = before.contains(' ');

    // Keep the whole part and the numerator as `f64` so that large finite values keep their
    // magnitude and a carry cannot overflow an integer. `{:.0}` prints the exact integer value.
    let whole = if has_whole { abs.floor() } else { 0.0 };
    let frac = if has_whole { abs - whole } else { abs };

    let (best_num, best_den) = if let Some(d) = fixed_denom {
        let n = (frac * (d as f64)).round();
        (n, d)
    } else {
        let denom_digits = after
            .bytes()
            .filter(|b| matches!(b, b'?' | b'0' | b'#'))
            .count()
            .clamp(1, 4);
        let max_denom: u64 = 10u64.pow(denom_digits as u32) - 1;

        // Best rational approximation with denominator <= max_denom.
        let mut num = 0.0_f64;
        let mut den = 1u64;
        let mut best_err = frac;
        for d in 1..=max_denom {
            let n = (frac * (d as f64)).round();
            let err = (frac - n / (d as f64)).abs();
            if err + 1e-12 < best_err {
                best_err = err;
                num = n;
                den = d;
                if err < 1e-12 {
                    break;
                }
            }
        }
        (num, den)
    };

    let sign = if neg { "-" } else { "" };
    if has_whole {
        if best_num == 0.0 {
            format!("{sign}{whole:.0}")
        } else if best_num == best_den as f64 {
            format!("{sign}{:.0}", whole + 1.0)
        } else if whole == 0.0 {
            format!("{sign}{best_num:.0}/{best_den}")
        } else {
            format!("{sign}{whole:.0} {best_num:.0}/{best_den}")
        }
    } else {
        format!("{sign}{best_num:.0}/{best_den}")
    }
}

fn parse_literal_fraction_denominator(after: &str) -> Option<u64> {
    let b = after.as_bytes();
    let mut i = 0;
    let mut q = false;
    let mut digits = String::new();
    let mut started = false;
    while i < b.len() {
        match b[i] {
            b'"' => q = !q,
            b'\\' if !q => i += 1,
            c if !q && c.is_ascii_digit() => {
                started = true;
                digits.push(c as char);
            }
            _ if !q && started => break,
            _ => {}
        }
        i += 1;
    }
    if digits.bytes().any(|c| matches!(c, b'1'..=b'9')) {
        digits.parse::<u64>().ok().filter(|&d| d > 0)
    } else {
        None
    }
}

fn format_fixed_section(value: f64, clean: &str) -> String {
    // Parse prefix literals, numeric template, and suffix literals.
    let mut first_num: Option<usize> = None;
    let mut last_num: Option<usize> = None;
    let b = clean.as_bytes();
    let mut i = 0;
    let mut q = false;
    while i < b.len() {
        match b[i] {
            b'"' => q = !q,
            b'\\' if !q => i += 1,
            b'0' | b'#' | b'?' | b'.' if !q => {
                if first_num.is_none() {
                    first_num = Some(i);
                }
                last_num = Some(i);
            }
            _ => {}
        }
        i += 1;
    }

    let Some(start) = first_num else {
        // Pure literal section (e.g. `"-"`)
        return render_format_literals(clean);
    };
    let mut end = last_num.expect("last_num") + 1;
    // Consume trailing scaling commas immediately after numeric placeholders.
    let mut scale_commas = 0u32;
    while end < b.len() && b[end] == b',' {
        scale_commas += 1;
        end += 1;
    }

    let prefix = render_format_literals(&clean[..start]);
    let num_part = &clean[start..end - scale_commas as usize];
    let suffix = render_format_literals(&clean[end..]);

    let scaled = if scale_commas > 0 {
        value / 1000f64.powi(scale_commas as i32)
    } else {
        value
    };

    let (int_tpl, frac_tpl) = split_unquoted_dot(num_part);
    let (int_tokens, has_grouping) = parse_num_template(int_tpl);
    let (frac_tokens, _) = frac_tpl
        .map(parse_num_template)
        .unwrap_or_else(|| (Vec::new(), false));

    let min_int_zeros = int_tokens
        .iter()
        .filter(|t| matches!(t, NumTemplateToken::Placeholder(b'0')))
        .count();
    let frac_places = frac_tokens
        .iter()
        .filter(|t| matches!(t, NumTemplateToken::Placeholder(_)))
        .count();
    let min_frac_zeros = frac_tokens
        .iter()
        .filter(|t| matches!(t, NumTemplateToken::Placeholder(b'0')))
        .count();

    let neg = scaled < 0.0;
    let abs = scaled.abs();
    let (raw_int, raw_frac) = round_half_away_from_zero_decimal(abs, frac_places);

    let int_has_literals = int_tokens
        .iter()
        .any(|t| matches!(t, NumTemplateToken::Literal(_)));
    let int_formatted = if int_has_literals {
        let digits = if raw_int == "0" && min_int_zeros == 0 {
            ""
        } else {
            raw_int.as_str()
        };
        render_int_template(&int_tokens, digits)
    } else {
        // Integer part with zero padding and optional thousands grouping.
        let int_digits = if raw_int == "0" && min_int_zeros == 0 {
            String::new()
        } else if raw_int.len() < min_int_zeros {
            format!("{}{raw_int}", "0".repeat(min_int_zeros - raw_int.len()))
        } else {
            raw_int
        };

        if has_grouping && int_digits.len() > 3 {
            insert_thousands_commas(&int_digits)
        } else {
            int_digits
        }
    };

    // Fractional part respecting trailing `#` vs `0` vs `?` and any internal literals.
    let mut out = String::new();
    if neg && !prefix.starts_with('-') {
        out.push('-');
    }
    out.push_str(&prefix);
    out.push_str(&int_formatted);

    if frac_tpl.is_some() {
        let frac_has_literals = frac_tokens
            .iter()
            .any(|t| matches!(t, NumTemplateToken::Literal(_)));
        if frac_has_literals {
            let frac_str = render_frac_template(&frac_tokens, &raw_frac);
            if !frac_str.is_empty() || min_frac_zeros > 0 {
                out.push('.');
                out.push_str(&frac_str);
            }
        } else {
            let mut frac_chars: Vec<char> = raw_frac.chars().collect();
            while frac_chars.len() > min_frac_zeros && frac_chars.last() == Some(&'0') {
                frac_chars.pop();
            }
            let frac_str: String = frac_chars.into_iter().collect();
            if !frac_str.is_empty() || min_frac_zeros > 0 {
                out.push('.');
                out.push_str(&frac_str);
            }
        }
    }
    out.push_str(&suffix);
    out
}

enum NumTemplateToken {
    Placeholder(u8),
    Literal(char),
}

fn split_unquoted_dot(s: &str) -> (&str, Option<&str>) {
    let b = s.as_bytes();
    let mut i = 0;
    let mut q = false;
    while i < b.len() {
        match b[i] {
            b'"' => q = !q,
            b'\\' if !q => i += 1,
            b'.' if !q => return (&s[..i], Some(&s[i + 1..])),
            _ => {}
        }
        i += 1;
    }
    (s, None)
}

fn parse_num_template(s: &str) -> (Vec<NumTemplateToken>, bool) {
    let mut tokens = Vec::new();
    let mut has_grouping = false;
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    let ch = s[i..].chars().next().expect("char");
                    tokens.push(NumTemplateToken::Literal(ch));
                    i += ch.len_utf8();
                }
                if i < b.len() {
                    i += 1;
                }
            }
            b'\\' => {
                i += 1;
                if i < b.len() {
                    let ch = s[i..].chars().next().expect("char");
                    tokens.push(NumTemplateToken::Literal(ch));
                    i += ch.len_utf8();
                }
            }
            b'0' | b'#' | b'?' => {
                tokens.push(NumTemplateToken::Placeholder(b[i]));
                i += 1;
            }
            b',' => {
                has_grouping = true;
                i += 1;
            }
            _ => {
                let ch = s[i..].chars().next().expect("char");
                tokens.push(NumTemplateToken::Literal(ch));
                i += ch.len_utf8();
            }
        }
    }
    (tokens, has_grouping)
}

fn render_int_template(tokens: &[NumTemplateToken], digits: &str) -> String {
    let placeholder_count = tokens
        .iter()
        .filter(|t| matches!(t, NumTemplateToken::Placeholder(_)))
        .count();
    let digit_bytes = digits.as_bytes();
    let mut out = String::with_capacity(tokens.len() + digit_bytes.len());
    let mut p_idx = 0usize;
    for tok in tokens {
        match *tok {
            NumTemplateToken::Literal(ch) => out.push(ch),
            NumTemplateToken::Placeholder(ph) => {
                let pos_from_right = placeholder_count - 1 - p_idx;
                if p_idx == 0 && digit_bytes.len() > placeholder_count {
                    let overflow_end = digit_bytes.len() - placeholder_count + 1;
                    for &d in &digit_bytes[..overflow_end] {
                        out.push(d as char);
                    }
                } else if digit_bytes.len() > pos_from_right {
                    out.push(digit_bytes[digit_bytes.len() - 1 - pos_from_right] as char);
                } else {
                    match ph {
                        b'0' => out.push('0'),
                        b'?' => out.push(' '),
                        _ => {}
                    }
                }
                p_idx += 1;
            }
        }
    }
    out
}

fn render_frac_template(tokens: &[NumTemplateToken], raw_frac: &str) -> String {
    let frac_bytes = raw_frac.as_bytes();
    // Index of last significant (non-zero) fractional digit for `#` trimming.
    let last_nonzero = frac_bytes.iter().rposition(|&d| d != b'0');
    let mut out = String::with_capacity(tokens.len());
    let mut p_idx = 0usize;
    for tok in tokens {
        match *tok {
            NumTemplateToken::Literal(ch) => out.push(ch),
            NumTemplateToken::Placeholder(ph) => {
                let digit = frac_bytes.get(p_idx).copied().unwrap_or(b'0');
                let past_significant = last_nonzero.is_none_or(|last| p_idx > last);
                if !past_significant || ph == b'0' {
                    out.push(digit as char);
                } else if ph == b'?' {
                    out.push(' ');
                }
                p_idx += 1;
            }
        }
    }
    out
}

fn insert_thousands_commas(digits: &str) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    let len = digits.len();
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn render_format_literals(s: &str) -> String {
    let mut out = String::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    let ch = s[i..].chars().next().expect("char");
                    out.push(ch);
                    i += ch.len_utf8();
                }
                if i < b.len() {
                    i += 1;
                }
            }
            b'\\' => {
                i += 1;
                if i < b.len() {
                    let ch = s[i..].chars().next().expect("char");
                    out.push(ch);
                    i += ch.len_utf8();
                }
            }
            _ => {
                let ch = s[i..].chars().next().expect("char");
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

fn count_placeholders_before_dot(s: &str) -> usize {
    let before = s.split('.').next().unwrap_or(s);
    before
        .bytes()
        .filter(|b| matches!(b, b'0' | b'#' | b'?'))
        .count()
}

fn count_placeholders_after_dot(s: &str) -> usize {
    s.split_once('.').map_or(0, |(_, after)| {
        after
            .bytes()
            .filter(|b| matches!(b, b'0' | b'#' | b'?'))
            .count()
    })
}

fn round_half_away_from_zero_decimal(abs: f64, frac_places: usize) -> (String, String) {
    if !abs.is_finite() || abs == 0.0 {
        return ("0".to_owned(), "0".repeat(frac_places));
    }
    // `f64::to_string()` uses shortest round-trip decimal formatting without scientific notation.
    let s = abs.to_string();
    let (int_part, frac_part) = match s.split_once('.') {
        Some((ip, fp)) => (ip, fp),
        None => (s.as_str(), ""),
    };
    let mut digits: Vec<u8> = Vec::with_capacity(int_part.len() + frac_places + 1);
    digits.extend_from_slice(int_part.as_bytes());
    let frac_bytes = frac_part.as_bytes();
    let take = frac_bytes.len().min(frac_places);
    digits.extend_from_slice(&frac_bytes[..take]);
    if take < frac_places {
        digits.resize(digits.len() + (frac_places - take), b'0');
    }
    let round_up = frac_bytes.get(frac_places).is_some_and(|&d| d >= b'5');
    let mut int_len = int_part.len();
    if round_up {
        let mut carry = true;
        for d in digits.iter_mut().rev() {
            if !carry {
                break;
            }
            if *d == b'9' {
                *d = b'0';
            } else {
                *d += 1;
                carry = false;
            }
        }
        if carry {
            digits.insert(0, b'1');
            int_len += 1;
        }
    }
    let raw_int = String::from_utf8(digits[..int_len].to_vec()).expect("ascii digits");
    let raw_frac = String::from_utf8(digits[int_len..].to_vec()).expect("ascii digits");
    (raw_int, raw_frac)
}

fn count_zero_placeholders(s: &str) -> usize {
    s.bytes().filter(|&b| b == b'0').count()
}
