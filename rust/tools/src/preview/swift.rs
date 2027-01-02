//! The few Foundation behaviours the preview code of the Swift side leans on.

pub use loom_code_editor::preview::{Rect, Size};

/// `String(Double)` of Swift: the shortest digits that read back, plain from 1e-4 up to 2^53, else `1e-05` or `1.5e+16`.
pub fn double_description(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-inf" } else { "inf" }.into();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value == 0.0 {
        return format!("{sign}0.0");
    }
    let mut scientific = format!("{:e}", value.abs());
    // Among the shortest digits that read back Swift takes the nearest one, a tie to the even digit.
    let digits_count = scientific.split('e').next().unwrap_or("").chars().filter(char::is_ascii_digit).count();
    let nearest = format!("{:.*e}", digits_count - 1, value.abs());
    if nearest.parse::<f64>() == Ok(value.abs()) {
        scientific = nearest;
    }
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    if !(-4..16).contains(&exponent) || value.abs() > 9007199254740992.0 {
        let fraction = if digits.len() > 1 { format!(".{}", &digits[1..]) } else { String::new() };
        let marker = if exponent < 0 { '-' } else { '+' };
        return format!("{sign}{}{fraction}e{marker}{:02}", &digits[..1], exponent.abs());
    }
    if exponent < 0 {
        return format!("{sign}0.{}{digits}", "0".repeat((-exponent - 1) as usize));
    }
    let integer = exponent as usize + 1;
    if digits.len() <= integer {
        format!("{sign}{digits}{}.0", "0".repeat(integer - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..integer], &digits[integer..])
    }
}

/// `Double(_: String)`: decimal, `inf`, `nan` and the hexadecimal floats `strtod` reads.
pub fn parse_double(text: &str) -> Option<f64> {
    let (negative, body) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    if body.starts_with(['+', '-']) {
        return None;
    }
    if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        return loom_compiler::parse_hex(hex, negative, false);
    }
    if body.is_empty() || !body.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-')) {
        return None;
    }
    let value: f64 = body.parse().ok()?;
    Some(if negative { -value } else { value })
}

#[cfg(test)]
mod tests {
    use super::parse_double;

    #[test]
    fn a_number_with_two_signs_is_not_a_number() {
        for text in [
            "++8", "--8", "+-8", "-+8", "++0x8", "--0x8", "++inf", "--.5", "+", "-", "++", "--",
        ] {
            assert_eq!(parse_double(text), None, "{text}");
        }
        for (text, value) in [
            ("8", 8.0),
            ("+8", 8.0),
            ("-8", -8.0),
            ("+0x8", 8.0),
            ("-0x8", -8.0),
            ("8e+0", 8.0),
            ("8e-1", 0.8),
            ("0x1p+3", 8.0),
            ("0x1p-1", 0.5),
        ] {
            assert_eq!(parse_double(text), Some(value), "{text}");
        }
    }

    #[test]
    fn hex_floats_avoid_intermediate_overflow_underflow_and_nan() {
        for (text, expected) in [
            ("0x0p+1024", 0.0_f64),
            ("-0x0p+1024", -0.0_f64),
            ("0x0.8p+1024", f64::from_bits(0x7fe0_0000_0000_0000)),
            ("0x10p-1075", f64::from_bits(8)),
            ("0x10000000000000000p-1086", f64::MIN_POSITIVE),
            ("0x1.00000000000008p0", 1.0_f64),
            ("0x1.00000000000008000000000001p0", 1.0_f64.next_up()),
            ("0x1p-1075", 0.0_f64),
            ("0x1p+1024", f64::INFINITY),
        ] {
            assert_eq!(
                parse_double(text).map(f64::to_bits),
                Some(expected.to_bits()),
                "{text}"
            );
        }
        let wide = format!("0x1{}p-1200", "0".repeat(300));
        assert_eq!(parse_double(&wide).map(f64::to_bits), Some(1.0_f64.to_bits()));
    }
}
