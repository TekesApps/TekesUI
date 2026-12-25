//! Strict ISO/epoch admission shared by the localized and portable formatters.
use super::*;

#[derive(Debug)]
pub(super) struct FormatDateFn {
    pub(super) locale: String,
}
impl CatalogFunctionAdapter for FormatDateFn {
    fn name(&self) -> &str {
        "formatDate"
    }
    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }
    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let value = args
            .get("value")
            .ok_or_else(|| expr_err("formatDate requires 'value'"))?;
        let pattern = args
            .get("format")
            .and_then(DynamicValue::as_str)
            .ok_or_else(|| expr_err("formatDate requires string 'format'"))?;
        validate_pattern(pattern)?;
        let dt = CivilDateTime::from_value(value)?;
        #[cfg(target_os = "macos")]
        let result = localized(dt, pattern, &self.locale)?;
        #[cfg(not(target_os = "macos"))]
        let result = {
            let _ = &self.locale;
            format_tr35_date(dt, pattern)
        };
        if result.len() > 4096 {
            return Err(expr_err("formatDate output exceeds 4096 bytes"));
        }

        Ok(DynamicValue::String(result))
    }
}

#[derive(Clone, Copy, Debug)]
struct CivilDateTime {
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    offset: i32,
    millis: u32,
    #[cfg(not(target_os = "macos"))]
    weekday: u32, // 0=Sunday..=6=Saturday
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn parse_exact_digits(raw: &str, len: usize, label: &str) -> Result<u32, RuntimeError> {
    if raw.len() != len || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(expr_err(format!("invalid {label} in ISO 8601 date/time")));
    }
    raw.parse::<u32>()
        .map_err(|_| expr_err(format!("invalid {label} in ISO 8601 date/time")))
}

fn parse_tz_offset(raw: &str) -> Result<i32, RuntimeError> {
    let body = raw
        .strip_prefix('+')
        .or_else(|| raw.strip_prefix('-'))
        .ok_or_else(|| expr_err("invalid timezone offset in ISO 8601 date/time"))?;
    let (hh, mm) = body
        .split_once(':')
        .ok_or_else(|| expr_err("timezone offset must use ±HH:MM format"))?;
    let h = parse_exact_digits(hh, 2, "timezone hour")?;
    let m = parse_exact_digits(mm, 2, "timezone minute")?;
    if h > 18 || m > 59 || (h == 18 && m != 0) {
        return Err(expr_err(
            "out-of-range timezone offset in ISO 8601 date/time",
        ));
    }
    // Foundation only represents fixed offsets up to 18 hours.
    let seconds = (h * 3600 + m * 60) as i32;
    Ok(if raw.starts_with('-') {
        -seconds
    } else {
        seconds
    })
}

impl CivilDateTime {
    fn from_value(value: &DynamicValue) -> Result<Self, RuntimeError> {
        match value {
            DynamicValue::String(s) => Self::parse_iso8601(s),
            DynamicValue::Number(ms)
                if (-62_167_219_200_000.0..253_402_300_800_000.0).contains(ms) =>
            {
                let ms = ms.floor() as i64;
                Ok(Self::from_unix_ms(ms))
            }
            _ => Err(expr_err(
                "formatDate requires ISO 8601 string or finite epoch ms number",
            )),
        }
    }

    fn parse_iso8601(s: &str) -> Result<Self, RuntimeError> {
        if s.len() > 128 {
            return Err(expr_err("ISO 8601 date/time exceeds 128 bytes"));
        }
        if s.is_empty() {
            return Err(expr_err("empty ISO 8601 date/time string"));
        }
        let (date_str, time_opt) = match s.split_once('T') {
            Some((d, t)) => (d, Some(t)),
            None => (s, None),
        };
        let mut offset = 0;
        let mut millis = 0;
        let date_parts: Vec<&str> = date_str.split('-').collect();
        if date_parts.len() != 3 {
            return Err(expr_err(format!("invalid ISO 8601 date '{s}'")));
        }
        let year = parse_exact_digits(date_parts[0], 4, "year")? as i32;
        let month = parse_exact_digits(date_parts[1], 2, "month")?;
        let day = parse_exact_digits(date_parts[2], 2, "day")?;
        let max_day = days_in_month(year, month);
        if max_day == 0 || day < 1 || day > max_day {
            return Err(expr_err(format!("out-of-range ISO 8601 date '{s}'")));
        }

        let (hour, minute, second) = if let Some(t_raw) = time_opt {
            if t_raw.is_empty() {
                return Err(expr_err("missing time component after 'T'"));
            }
            let time_core = if let Some(stripped) = t_raw.strip_suffix('Z') {
                stripped
            } else if let Some(pos) = t_raw.rfind(['+', '-']) {
                offset = parse_tz_offset(&t_raw[pos..])?;
                &t_raw[..pos]
            } else {
                t_raw
            };
            let time_no_frac = match time_core.split_once('.') {
                Some((base, frac)) => {
                    if frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
                        return Err(expr_err("invalid fractional seconds in ISO 8601 time"));
                    }
                    if base.len() != 8 {
                        return Err(expr_err("fraction requires ISO 8601 seconds"));
                    }
                    millis = frac
                        .bytes()
                        .chain([b'0'; 3])
                        .take(3)
                        .fold(0, |n, b| n * 10 + u32::from(b - b'0'));
                    base
                }
                None => time_core,
            };
            let tp: Vec<&str> = time_no_frac.split(':').collect();
            if tp.len() != 2 && tp.len() != 3 {
                return Err(expr_err(format!("invalid ISO 8601 time '{s}'")));
            }
            let h = parse_exact_digits(tp[0], 2, "hour")?;
            let m = parse_exact_digits(tp[1], 2, "minute")?;
            let sec = if tp.len() == 3 {
                parse_exact_digits(tp[2], 2, "second")?
            } else {
                0
            };
            if h > 23 || m > 59 || sec > 59 {
                return Err(expr_err(format!("out-of-range ISO 8601 time '{s}'")));
            }
            (h, m, sec)
        } else {
            (0, 0, 0)
        };

        Ok(Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            offset,
            millis,
            #[cfg(not(target_os = "macos"))]
            weekday: compute_weekday(year, month, day),
        })
    }

    fn from_unix_ms(ms: i64) -> Self {
        let secs = ms.div_euclid(1000);
        let days = secs.div_euclid(86_400);
        let sod = secs.rem_euclid(86_400);
        let hour = (sod / 3_600) as u32;
        let minute = ((sod % 3_600) / 60) as u32;
        let second = (sod % 60) as u32;
        // Howard Hinnant civil_from_days algorithm.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097) as u64;
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = (y + i64::from(m <= 2)) as i32;
        Self {
            year,
            month: m as u32,
            day: d as u32,
            hour,
            minute,
            second,
            offset: 0,
            millis: ms.rem_euclid(1000) as u32,
            #[cfg(not(target_os = "macos"))]
            weekday: (days + 4).rem_euclid(7) as u32,
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn compute_weekday(year: i32, month: u32, day: u32) -> u32 {
    // Sakamoto algorithm: 0 = Sunday ..= 6 = Saturday.
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    ((y + y.div_euclid(4) - y.div_euclid(100)
        + y.div_euclid(400)
        + T[(month - 1) as usize]
        + day as i32)
        .rem_euclid(7)) as u32
}

#[cfg(not(target_os = "macos"))]
fn format_tr35_date(dt: CivilDateTime, pattern: &str) -> String {
    const MONTHS_SHORT: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const MONTHS_FULL: [&str; 12] = [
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
    const DAYS_FULL: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];

    let mut out = String::new();
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0usize;
    let mut quoted = false;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\'' {
            if chars.get(i + 1) == Some(&ch) {
                out.push(ch);
                i += 1;
            } else {
                quoted = !quoted;
            }
            i += 1;
            continue;
        }
        if !quoted && ch.is_ascii_alphabetic() {
            let start = i;
            while i < chars.len() && chars[i] == ch {
                i += 1;
            }
            let len = i - start;
            match (ch, len) {
                ('y', 2) => out.push_str(&format!("{:02}", dt.year.rem_euclid(100))),
                ('y', _) => out.push_str(&format!("{:04}", dt.year)),
                ('M', 1) => out.push_str(&dt.month.to_string()),
                ('M', 2) => out.push_str(&format!("{:02}", dt.month)),
                ('M', 3) => out.push_str(MONTHS_SHORT[(dt.month - 1) as usize]),
                ('M', _) => out.push_str(MONTHS_FULL[(dt.month - 1) as usize]),
                ('d', 1) => out.push_str(&dt.day.to_string()),
                ('d', _) => out.push_str(&format!("{:02}", dt.day)),
                ('E', 1..=3) => out.push_str(DAYS_SHORT[dt.weekday as usize]),
                ('E', _) => out.push_str(DAYS_FULL[dt.weekday as usize]),
                ('H', 1) => out.push_str(&dt.hour.to_string()),
                ('H', _) => out.push_str(&format!("{:02}", dt.hour)),
                ('h', 1) => {
                    let h12 = match dt.hour % 12 {
                        0 => 12,
                        h => h,
                    };
                    out.push_str(&h12.to_string());
                }
                ('h', _) => {
                    let h12 = match dt.hour % 12 {
                        0 => 12,
                        h => h,
                    };
                    out.push_str(&format!("{:02}", h12));
                }
                ('m', 1) => out.push_str(&dt.minute.to_string()),
                ('m', _) => out.push_str(&format!("{:02}", dt.minute)),
                ('s', 1) => out.push_str(&dt.second.to_string()),
                ('s', _) => out.push_str(&format!("{:02}", dt.second)),
                ('a', _) => out.push_str(if dt.hour < 12 { "AM" } else { "PM" }),
                ('S', _) => out.push_str(&format!("{:03}000000", dt.millis)[..len]),
                ('X' | 'x' | 'Z', _) => {
                    if dt.offset == 0 && (ch == 'X' || (ch == 'Z' && len == 5)) {
                        out.push('Z');
                    } else {
                        let mins = dt.offset.unsigned_abs() / 60;
                        out.push(if dt.offset < 0 { '-' } else { '+' });
                        out.push_str(&format!("{:02}", mins / 60));
                        if ch != 'Z' && len == 1 && mins.is_multiple_of(60) {
                            continue;
                        }
                        if len == 5 || (ch != 'Z' && len == 3) {
                            out.push(':');
                        }
                        out.push_str(&format!("{:02}", mins % 60));
                    }
                }
                _ => unreachable!("validated portable pattern"),
            }
        } else {
            out.push(ch);
            i += 1;
        }
    }
    out
}

// Foundation can silently discard invalid pattern letters. Reject them before
// entering the formatter and bound both the width and number of expansions.
fn validate_pattern(pattern: &str) -> Result<(), RuntimeError> {
    if pattern.is_empty() || pattern.len() > 256 || pattern.chars().any(char::is_control) {
        return Err(expr_err("invalid or oversized formatDate pattern"));
    }
    let mut quoted = false;
    let mut fields = 0;
    let mut seen = [false; 128];
    let mut chars = pattern.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\'' {
            if chars.next_if_eq(&ch).is_none() {
                quoted = !quoted;
            }
            continue;
        }
        if quoted || !ch.is_ascii_alphabetic() {
            continue;
        }
        let mut n = 1;
        while chars.next_if_eq(&ch).is_some() {
            n += 1;
        }
        fields += 1;
        let valid = match ch {
            'G' | 'Q' | 'q' | 'M' | 'L' | 'U' | 'a' | 'b' | 'B' | 'Z' | 'X' | 'x' => n <= 5,
            'y' | 'Y' | 'u' | 'r' | 'S' | 'A' | 'g' => n <= 9,
            'w' | 'd' | 'h' | 'H' | 'K' | 'k' | 'm' | 's' => n <= 2,
            'W' | 'F' => n == 1,
            'D' => n <= 3,
            'E' | 'e' => n <= 6,
            'c' => n == 1 || (3..=6).contains(&n),
            'z' | 'V' => n <= 4,
            'v' | 'O' => n == 1 || n == 4,
            _ => false,
        };
        if fields > 32 || !valid {
            return Err(expr_err("invalid or excessive formatDate pattern fields"));
        }
        #[cfg(not(target_os = "macos"))]
        if !"yMdEhHmsaSXxZ".contains(ch)
            || (ch == 'Z' && n == 4)
            || (matches!(ch, 'M' | 'E') && n > 4)
            || (ch == 'a' && n > 3)
        {
            return Err(expr_err("formatDate field unavailable on this platform"));
        }
        seen[ch as usize] = true;
    }
    let has = |letters: &str| letters.bytes().any(|b| seen[b as usize]);
    if quoted
        || fields == 0
        || (has("hK") && !has("abB"))
        || (has("Hk") && has("abhK"))
        || (has("Y") && has("MLd") && !has("w"))
    {
        return Err(expr_err(
            "invalid formatDate quoting or incompatible date/time fields",
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn localized(dt: CivilDateTime, pattern: &str, locale: &str) -> Result<String, RuntimeError> {
    use objc2_foundation::{NSCalendar, NSDate, NSDateFormatter, NSLocale, NSString, NSTimeZone};
    // Inverse of civil_from_days above, with March as the first month.
    let year = i64::from(dt.year) - i64::from(dt.month <= 2);
    let era = year.div_euclid(400);
    let y = year.rem_euclid(400);
    let month = (dt.month + 9) % 12;
    let doy = i64::from((153 * month + 2) / 5 + dt.day - 1);
    let days = era * 146097 + y * 365 + y / 4 - y / 100 + doy - 719468;
    let seconds = days * 86400 + i64::from(dt.hour * 3600 + dt.minute * 60 + dt.second)
        - i64::from(dt.offset);
    // Convert the wall clock to an instant once, then present in its source
    // offset. Date-only values, naive timestamps and numeric epochs use UTC.
    let instant = seconds as f64 + f64::from(dt.millis) / 1000.0;
    objc2::rc::autoreleasepool(|_| {
        let locale = NSLocale::localeWithLocaleIdentifier(&NSString::from_str(locale));
        let zone = NSTimeZone::timeZoneForSecondsFromGMT(dt.offset as isize);
        let calendar = NSCalendar::calendarWithIdentifier(&NSString::from_str("gregorian"))
            .ok_or_else(|| expr_err("Gregorian calendar unavailable"))?;
        calendar.setLocale(Some(&locale));
        calendar.setTimeZone(&zone);
        let formatter = NSDateFormatter::new();
        formatter.setLocale(Some(&locale));
        formatter.setCalendar(Some(&calendar));
        formatter.setTimeZone(Some(&zone));
        formatter.setGregorianStartDate(Some(&NSDate::dateWithTimeIntervalSince1970(
            -62_168_000_000.0,
        )));
        formatter.setDateFormat(Some(&NSString::from_str(pattern)));
        let result = formatter
            .stringFromDate(&NSDate::dateWithTimeIntervalSince1970(instant))
            .to_string();
        if result.is_empty() {
            return Err(expr_err("formatDate could not render pattern"));
        }
        Ok(result)
    })
}
