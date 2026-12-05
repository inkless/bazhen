//! Numbers written as JavaScript writes them. A verdict's text was first written by a JavaScript
//! judge, and runs judged before and after compare by that text, so a number in it reads the same
//! whichever judged it.

use std::fmt::Write as _;

/// `x` as JavaScript's `String(x)` writes it: the shortest digits that read back as `x`, ties to
/// even, in exponent form past 1e21 and below 1e-6, and `Infinity` or `NaN` where not finite.
pub(crate) fn num(x: f64) -> String {
    if x.is_nan() {
        "NaN".to_owned()
    } else if x.is_infinite() {
        if x > 0.0 { "Infinity" } else { "-Infinity" }.to_owned()
    } else {
        ryu_js::Buffer::new().format_finite(x).to_owned()
    }
}

/// The most fractional digits a finite `f64` has written out exactly.
const EXACT_DIGITS: usize = 1100;

/// `x` as JavaScript's `x.toFixed(digits)` writes it: rounded on its exact value, a tie away from
/// zero, where Rust's `{:.n}` rounds a tie to even.
pub(crate) fn fixed(x: f64, digits: usize) -> String {
    if !x.is_finite() || x.abs() >= 1e21 {
        return num(x);
    }
    if x < 0.0 {
        return format!("-{}", fixed(-x, digits));
    }
    // Negative zero, which Rust writes with its sign and JavaScript without.
    let x = x.abs();
    let mut exact = String::new();
    // Writing to a String can't fail.
    let _ = write!(exact, "{x:.EXACT_DIGITS$}");
    let (whole, fraction) = exact.split_once('.').unwrap_or((&exact, ""));
    let mut kept: Vec<u8> = whole.bytes().chain(fraction.bytes().take(digits)).collect();
    let mut carry = fraction.as_bytes().get(digits).is_some_and(|d| *d >= b'5');
    for digit in kept.iter_mut().rev() {
        if !carry {
            break;
        }
        if *digit == b'9' {
            *digit = b'0';
        } else {
            *digit += 1;
            carry = false;
        }
    }
    if carry {
        kept.insert(0, b'1');
    }
    let (int, frac) = kept.split_at(kept.len().saturating_sub(digits));
    let mut text = String::from_utf8_lossy(int).into_owned();
    if digits > 0 {
        text.push('.');
        text.push_str(&String::from_utf8_lossy(frac));
    }
    text
}

/// JavaScript's `Math.round(x)`: to the nearest whole number, a tie up.
pub(crate) fn round(x: f64) -> f64 {
    let floor = x.floor();
    if x - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// `t`, milliseconds since the epoch, as JavaScript's `new Date(t).toISOString()` writes it.
pub(crate) fn iso(t: f64) -> String {
    // A Date drops a millisecond's fraction. Written whole, the time reads back as an i64 with no
    // cast that could wrap.
    let whole = format!("{:.0}", t.trunc());
    whole
        .parse::<i64>()
        .ok()
        .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok())
        .map_or_else(
            || "Invalid Date".to_owned(),
            |at| at.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_numbers_as_javascript_does() {
        assert_eq!(num(4.0), "4");
        assert_eq!(num(1_796_459_706_524.0), "1796459706524");
        assert_eq!(num(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(num(f64::INFINITY), "Infinity");
        assert_eq!(num(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(num(-0.0), "0");
        assert_eq!(num(1e21), "1e+21");
    }

    #[test]
    fn rounds_to_fixed_digits_on_the_exact_value_a_tie_up() {
        assert_eq!(fixed(0.125, 2), "0.13");
        assert_eq!(fixed(0.375, 2), "0.38");
        assert_eq!(fixed(1.005, 2), "1.00");
        assert_eq!(fixed(9.999, 2), "10.00");
        assert_eq!(fixed(0.52, 2), "0.52");
        assert_eq!(fixed(-0.001, 2), "-0.00");
        assert_eq!(fixed(-0.0, 2), "0.00");
        assert_eq!(fixed(24.0, 2), "24.00");
        assert_eq!(fixed(46.66, 1), "46.7");
        assert_eq!(fixed(2.5, 0), "3");
    }

    #[test]
    fn rounds_whole_as_math_round_does() {
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(-2.5), -2.0);
        assert_eq!(round(0.499_999_999_999_999_94), 0.0);
        assert_eq!(round(7.4), 7.0);
    }

    #[test]
    fn writes_a_time_as_to_iso_string_does() {
        assert_eq!(iso(1_796_459_706_524.0), "2026-12-05T08:35:06.524Z");
        assert_eq!(iso(0.0), "1970-01-01T00:00:00.000Z");
    }
}
