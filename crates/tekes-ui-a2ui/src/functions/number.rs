//! Locale-sensitive number and currency rendering. A formatter is local to
//! one evaluation and never crosses a session or inherits the user's locale.
use super::RuntimeError;

#[cfg(target_os = "macos")]
pub(super) fn format(
    value: f64,
    decimals: Option<usize>,
    grouping: bool,
    locale: &str,
    currency: Option<&str>,
) -> Result<String, RuntimeError> {
    use super::expr_err;
    use objc2_foundation::{
        NSLocale, NSNumber, NSNumberFormatter, NSNumberFormatterStyle, NSString,
    };
    objc2::rc::autoreleasepool(|_| {
        let f = NSNumberFormatter::new();
        let region = NSLocale::localeWithLocaleIdentifier(&NSString::from_str(locale));
        f.setLocale(Some(&region));
        if let Some(code) = currency {
            let iso = NSString::from_str(code);
            if !NSLocale::ISOCurrencyCodes().containsObject(&iso) {
                return Err(expr_err("unknown ISO 4217 currency code"));
            }
            f.setNumberStyle(NSNumberFormatterStyle::CurrencyStyle);
            f.setCurrencyCode(Some(&iso));
        } else {
            f.setNumberStyle(NSNumberFormatterStyle::DecimalStyle);
            if decimals.is_none() {
                // Keep the shortest decimal representation of the input,
                // including small fractions which Foundation normally rounds.
                let raw = value.to_string();
                f.setMaximumFractionDigits(raw.split_once('.').map_or(0, |(_, frac)| frac.len()));
            }
        }
        f.setUsesGroupingSeparator(grouping);
        if let Some(digits) = decimals {
            f.setMaximumFractionDigits(digits);
            f.setMinimumFractionDigits(digits);
            if f.maximumFractionDigits() != digits || f.minimumFractionDigits() != digits {
                return Err(expr_err("decimal precision exceeds formatter capacity"));
            }
        }
        f.stringFromNumber(&NSNumber::numberWithDouble(if value == 0.0 {
            0.0
        } else {
            value
        }))
        .map(|s| s.to_string())
        .ok_or_else(|| expr_err("number could not be formatted"))
    })
}

#[cfg(not(target_os = "macos"))]
pub(super) fn format(
    value: f64,
    decimals: Option<usize>,
    grouping: bool,
    locale: &str,
    currency: Option<&str>,
) -> Result<String, RuntimeError> {
    let Some(code) = currency else {
        return Ok(format_number_str(value, decimals, grouping, locale));
    };
    let digits = decimals.unwrap_or(if matches!(code, "JPY" | "KRW") { 0 } else { 2 });
    let unit = match code {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" | "CNY" => "¥",
        other => other,
    };
    let number = format_number_str(value.abs(), Some(digits), grouping, locale);
    let sign = if value < 0.0 { "-" } else { "" };
    let space = if unit == code { " " } else { "" };
    Ok(format!("{sign}{unit}{space}{number}"))
}

#[cfg(not(target_os = "macos"))]
fn format_number_str(value: f64, decimals: Option<usize>, grouping: bool, locale: &str) -> String {
    let neg = value.is_sign_negative() && value != 0.0;
    let abs = value.abs();
    let raw = match decimals {
        Some(d) => format!("{abs:.d$}"),
        None => {
            if abs.fract() == 0.0 && abs < 1e15 {
                format!("{abs:.0}")
            } else {
                format!("{abs}")
            }
        }
    };
    let (int_part, frac_part) = match raw.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (raw.as_str(), None),
    };
    let sep = if locale.starts_with("de") || locale.starts_with("fr") {
        if locale.starts_with("fr") { ' ' } else { '.' }
    } else {
        ','
    };
    let dec_sep = if locale.starts_with("de") || locale.starts_with("fr") {
        ','
    } else {
        '.'
    };
    let grouped_int = if grouping && int_part.len() > 3 {
        let mut buf = String::with_capacity(int_part.len() + int_part.len() / 3);
        let bytes = int_part.as_bytes();
        let rem = bytes.len() % 3;
        for (idx, &b) in bytes.iter().enumerate() {
            if idx > 0 && (idx == rem || (idx > rem && (idx - rem) % 3 == 0)) {
                buf.push(sep);
            }
            buf.push(b as char);
        }
        buf
    } else {
        int_part.to_owned()
    };
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    out.push_str(&grouped_int);
    if let Some(f) = frac_part {
        out.push(dec_sep);
        out.push_str(f);
    }
    out
}
