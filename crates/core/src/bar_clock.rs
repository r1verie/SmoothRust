//! The status island has its own clock. Calendar entries and weather stay at minute precision.
use crate::date::{minutes, Date};
use crate::i18n::{date_month, month_short, weekday, weekday_short};
use std::fmt::Write;

/// Walk runs of identical letters. A backslash quotes the next character, including a token.
fn parts(mut pattern: &str) -> impl Iterator<Item = (&str, bool)> {
    std::iter::from_fn(move || {
        let first = pattern.chars().next()?;
        let escaped = first == '\\' && pattern.len() > 1;
        let len = if escaped {
            pattern = &pattern[1..];
            pattern.chars().next()?.len_utf8()
        } else {
            pattern.find(|c| c != first).unwrap_or(pattern.len())
        };
        let (part, rest) = pattern.split_at(len);
        pattern = rest;
        Some((part, escaped))
    })
}

/// What a run of letters stands for, however it is written; `None` for plain text. T-Clock uses m for the
/// month and n for the minute, everybody else writes HH:mm and YYYY: after an hour and a colon m is the minute.
fn tokens(pattern: &str) -> impl Iterator<Item = (&str, bool, Option<&'static str>)> {
    // 1: an hour was just there, 2: and a colon after it.
    let mut hour = 0;
    parts(pattern).map(move |(part, escaped)| {
        let before = std::mem::take(&mut hour);
        let known = match part {
            _ if escaped => None,
            "m" if before == 2 => Some("n"),
            "mm" if before == 2 => Some("nn"),
            "d" | "D" => Some("d"),
            "dd" | "DD" => Some("dd"),
            "ddd" | "DDD" => Some("ddd"),
            "dddd" | "DDDD" => Some("dddd"),
            "m" | "M" => Some("m"),
            "mm" | "MM" => Some("mm"),
            "mmm" | "MMM" => Some("mmm"),
            "mmmm" | "MMMM" => Some("mmmm"),
            "yy" | "YY" => Some("yy"),
            "y" | "Y" | "yyyy" | "YYYY" => Some("yyyy"),
            "h" => Some("h"),
            "hh" => Some("hh"),
            "H" => Some("H"),
            "HH" => Some("HH"),
            "n" => Some("n"),
            "nn" => Some("nn"),
            "s" => Some("s"),
            "ss" => Some("ss"),
            "tt" => Some("tt"),
            _ => None,
        };
        hour = match known {
            Some("h" | "hh" | "H" | "HH") => 1,
            None if before == 1 && part == ":" => 2,
            _ => 0,
        };
        (part, escaped, known)
    })
}

/// Reject multiline or unreasonably long patterns from pasted text and hand-edited settings.
pub fn pattern(input: &str) -> &str {
    let s = input.trim();
    if s.chars().nth(64).is_some() || s.chars().any(char::is_control) {
        ""
    } else {
        s
    }
}

pub fn shows_seconds(format: &str, seconds: bool) -> bool {
    if format.is_empty() {
        seconds
    } else {
        tokens(format).any(|t| matches!(t.2, Some("s" | "ss")))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Date,
    Time,
}

/// Keep punctuation within a section (e.g. HH:nn:ss) in that section's style.
/// A separator between date and time belongs to the date, in either order.
pub fn sections(mut format: &str) -> impl Iterator<Item = (Section, &str)> {
    use Section::{Date, Time};
    std::iter::from_fn(move || {
        if format.is_empty() {
            return None;
        }
        let mut kind = None;
        let (mut offset, mut time_end) = (0, 0);
        let mut end = format.len();
        for (part, escaped, known) in tokens(format) {
            let start = offset;
            offset += part.len() + usize::from(escaped);
            let next = match known {
                Some(t) if t.starts_with(['d', 'm', 'y']) => Date,
                Some(_) => Time,
                None => continue,
            };
            if *kind.get_or_insert(next) != next {
                end = if next == Time { start } else { time_end };
                break;
            }
            if next == Time {
                time_end = offset;
            }
        }
        let (section, rest) = format.split_at(end);
        format = rest;
        Some((kind.unwrap_or(Date), section))
    })
}

/// A custom pattern replaces both the short date and the time. An empty one leaves the date
/// to the view, where it has its own colour.
pub fn display(now: i64, h24: bool, seconds: bool, format: &str) -> String {
    let min = minutes(now);
    let (hour, minute, second) = (min / 60, min % 60, now.rem_euclid(60));
    let hour12 = (hour + 11) % 12 + 1;
    let period = if hour < 12 { "AM" } else { "PM" };
    if format.is_empty() {
        return match (seconds, h24) {
            (false, _) => crate::date::clock(min, h24),
            (true, true) => format!("{hour}:{minute:02}:{second:02}"),
            (true, false) => format!("{hour12}:{minute:02}:{second:02} {period}"),
        };
    }
    let day = Date::of(now);
    let mut out = String::with_capacity(format.len() + 16);
    for (part, _, known) in tokens(format) {
        let Some(known) = known else {
            out.push_str(part);
            continue;
        };
        match known {
            "dddd" => out.push_str(weekday(day.weekday())),
            "ddd" => out.push_str(weekday_short(day.weekday())),
            "mmmm" => out.push_str(date_month(day.m)),
            "mmm" => out.push_str(month_short(day.m)),
            "tt" => out.push_str(period),
            "yyyy" => write!(out, "{:04}", day.y).unwrap(),
            "yy" => write!(out, "{:02}", day.y.rem_euclid(100)).unwrap(),
            _ => {
                let n = match known {
                    "d" | "dd" => day.d as i64,
                    "m" | "mm" => day.m as i64,
                    "H" | "HH" => hour,
                    "h" | "hh" => hour12,
                    "n" | "nn" => minute,
                    _ => second,
                };
                write!(out, "{n:0width$}", width = known.len()).unwrap();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_clocks_keep_their_hour_convention() {
        for h24 in [true, false] {
            for m in 0..1440 {
                assert_eq!(display(m * 60 + 17, h24, false, ""), crate::date::clock(m, h24));
            }
        }
        assert_eq!(display(0, true, true, ""), "0:00:00");
        assert_eq!(display(0, false, true, ""), "12:00:00 AM");
        assert_eq!(display(43209, false, true, ""), "12:00:09 PM");
        assert_eq!(display(86399, true, true, ""), "23:59:59");
    }

    #[test]
    fn only_the_visible_format_requests_seconds() {
        assert!(shows_seconds("", true));
        assert!(!shows_seconds("", false));
        assert!(shows_seconds("HH:nn:ss", false));
        assert!(shows_seconds("s", false));
        assert!(!shows_seconds(r"HH:nn \s sss", true));
        assert_eq!(display(5, true, true, r"HH:nn \s"), "00:00 s");
    }

    #[test]
    fn local_midnight_and_leap_days() {
        let t = Date::new(2024, 3, 1).at(0);
        let f = |t| display(t, false, false, "yyyy-mm-dd • HH:nn:ss | h:nn tt");
        assert_eq!(f(t - 1), "2024-02-29 • 23:59:59 | 11:59 PM");
        assert_eq!(f(t), "2024-03-01 • 00:00:00 | 12:00 AM");
        assert_eq!(display(t + 3723, true, false, "d/m/yy hh:n:s"), "1/3/24 01:2:3");
    }

    #[test]
    fn separates_date_and_time_without_changing_the_text() {
        use Section::{Date, Time};
        let runs = |s| sections(s).collect::<Vec<_>>();
        assert_eq!(runs("d/m | dddd dd mmmm | HH:nn:ss"), [(Date, "d/m | dddd dd mmmm | "), (Time, "HH:nn:ss")]);
        assert_eq!(runs("h:nn tt • dd/mm"), [(Time, "h:nn tt"), (Date, " • dd/mm")]);
        assert_eq!(runs("dd HH:nn yyyy"), [(Date, "dd "), (Time, "HH:nn"), (Date, " yyyy")]);
        assert_eq!(runs(r"dd/mm \H"), [(Date, r"dd/mm \H")]);
        assert_eq!(runs(r"HH:nn:ss \d"), [(Time, r"HH:nn:ss \d")]);
        assert!(runs("").is_empty());
        for pattern in [r"dd/mm \🕒 HH:nn:ss", "HH:nn · yyyy-mm-dd · hh:nn tt", "ddHHmm", "🕒"] {
            let render = |f| display(45123, true, false, f);
            assert_eq!(sections(pattern).map(|(_, f)| render(f)).collect::<String>(), render(pattern));
        }
    }

    #[test]
    fn the_year_and_the_usual_way_to_write_a_clock() {
        let t = Date::new(2026, 12, 31).at(14 * 60 + 5) + 9;
        let f = |f| display(t, true, false, f);
        assert_eq!(f("dd.mm.yyyy HH:nn"), "31.12.2026 14:05");
        assert_eq!(f("DD.MM.YYYY HH:mm:ss"), "31.12.2026 14:05:09");
        assert_eq!(f("d/m/yy h:m tt"), "31/12/26 2:5 PM");
        assert_eq!(f("y"), "2026");
        assert_eq!(f("HH:mm | dd-mm-yyyy"), "14:05 | 31-12-2026");
        assert_eq!(f(r"HH:\m mm"), "14:m 12");
        assert_eq!(sections("YYYY HH:mm").map(|(s, f)| (s, f)).collect::<Vec<_>>(), [(Section::Date, "YYYY "), (Section::Time, "HH:mm")]);
    }

    #[test]
    fn safe_single_line_patterns() {
        assert_eq!(pattern("  HH:nn  "), "HH:nn");
        assert_eq!(pattern("HH\nnn"), "");
        assert_eq!(pattern(&"🕒".repeat(65)), "");
        assert_eq!(display(0, true, false, "🕒 HH:nn"), "🕒 00:00");
    }
}
