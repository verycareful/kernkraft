// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! VBA's `Date` (MS-VBAL section 2.1): a double counting days from
//! 1899-12-30, the time of day in the fraction.

pub(crate) const SECONDS_PER_DAY: i64 = 86_400;
/// 1 January 100 and 31 December 9999, the ends of `Date`.
pub(crate) const FIRST_DAY: i64 = -657_434;
pub(crate) const LAST_DAY: i64 = 2_958_465;
/// Days from 1899-12-30 to 1970-01-01.
const UNIX_EPOCH: i64 = 25_569;

pub(crate) const MONTHS: [&str; 12] = [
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
/// From Sunday, which `Weekday` counts as day 1.
pub(crate) const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
/// The length of the short names of months and days.
pub(crate) const SHORT_NAME: usize = 3;

/// Years and days are held within this before they are counted.
const FARTHEST_YEAR: i64 = 1_000_000_000;

/// The serial day of a calendar date. The month must be 1 to 12; a day past
/// the month's end runs into the next.
pub(crate) fn serial_day(year: i64, month: i64, day: i64) -> i64 {
    // Far outside any date, and small enough for the sums below.
    let year = year.clamp(-FARTHEST_YEAR, FARTHEST_YEAR);
    let day = day.clamp(-FARTHEST_YEAR, FARTHEST_YEAR);
    // Counted in years that start in March, so the leap day comes last.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let from_march = (month + 9) % 12;
    let day_of_year = (153 * from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468 + UNIX_EPOCH
}

/// Year, month and day of a serial day.
pub(crate) fn calendar(day: i64) -> (i64, i64, i64) {
    let day = day - UNIX_EPOCH + 719_468;
    let era = day.div_euclid(146_097);
    let day_of_era = day - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let from_march = (5 * day_of_year + 2) / 153;
    let date = day_of_year - (153 * from_march + 2) / 5 + 1;
    let month = if from_march < 10 {
        from_march + 3
    } else {
        from_march - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, date)
}

/// The whole day and the seconds after midnight, to the nearest second. Before
/// 1899-12-30 the fraction still counts forward from midnight.
pub(crate) fn split(serial: f64) -> (i64, i64) {
    let day = serial.trunc();
    let seconds = ((serial - day).abs() * SECONDS_PER_DAY as f64).round() as i64;
    if seconds >= SECONDS_PER_DAY {
        (day as i64 + 1, seconds - SECONDS_PER_DAY)
    } else {
        (day as i64, seconds)
    }
}

pub(crate) fn join(day: i64, seconds: i64) -> f64 {
    let fraction = seconds as f64 / SECONDS_PER_DAY as f64;
    if day < 0 {
        day as f64 - fraction
    } else {
        day as f64 + fraction
    }
}

pub(crate) fn in_range(serial: f64) -> bool {
    serial > (FIRST_DAY - 1) as f64 && serial < (LAST_DAY + 1) as f64
}

/// Day of the week, 1 for Sunday.
pub(crate) fn weekday(day: i64) -> i64 {
    // Serial day 0 was a Saturday.
    (day + 6).rem_euclid(7) + 1
}

/// Whether a short date pattern puts the day before the month.
pub(crate) fn day_first(pattern: &str) -> bool {
    match (pattern.find('d'), pattern.find('M')) {
        (Some(d), Some(m)) => d < m,
        _ => false,
    }
}

/// A two-digit year: 0 to 29 are in the 2000s.
pub(crate) fn full_year(year: i64) -> i64 {
    match year {
        0..=29 => year + 2000,
        30..=99 => year + 1900,
        _ => year,
    }
}

fn month_named(word: &str) -> Option<i64> {
    let word = word.to_ascii_lowercase();
    if word.len() < SHORT_NAME {
        return None;
    }
    MONTHS
        .iter()
        .position(|m| m.to_ascii_lowercase().starts_with(&word))
        .map(|at| at as i64 + 1)
}

/// `h:mm`, `h:mm:ss` or `h`, each perhaps with AM or PM; seconds after
/// midnight.
fn time_of(words: &[&str]) -> Option<i64> {
    let joined = words.join(" ").to_ascii_uppercase();
    let (clock, half) = if let Some(rest) = joined.strip_suffix("AM").or(joined.strip_suffix('A')) {
        (rest.trim(), Some(false))
    } else if let Some(rest) = joined.strip_suffix("PM").or(joined.strip_suffix('P')) {
        (rest.trim(), Some(true))
    } else {
        (joined.as_str(), None)
    };
    let mut parts = clock.split(':').map(|p| p.trim().parse::<i64>().ok());
    let mut hour = parts.next()??;
    let minute = match parts.next() {
        Some(m) => m?,
        None if half.is_some() => 0,
        None => return None,
    };
    let second = match parts.next() {
        Some(s) => s?,
        None => 0,
    };
    if parts.next().is_some() || !(0..60).contains(&minute) || !(0..60).contains(&second) {
        return None;
    }
    match half {
        Some(afternoon) => {
            if !(0..=12).contains(&hour) {
                return None;
            }
            hour %= 12;
            if afternoon {
                hour += 12;
            }
        }
        None if !(0..24).contains(&hour) => return None,
        None => {}
    }
    Some(hour * 3600 + minute * 60 + second)
}

fn valid_day(year: i64, month: i64, day: i64) -> Option<i64> {
    // Ranges first: far outside them the calendar's arithmetic overflows.
    if !(1..=9999).contains(&year) || !(1..=31).contains(&day) {
        return None;
    }
    let serial = serial_day(year, month, day);
    let real = (1..=12).contains(&month) && day >= 1 && calendar(serial) == (year, month, day);
    (real && (FIRST_DAY..=LAST_DAY).contains(&serial)).then_some(serial)
}

/// A date without its time: `2020-01-05`, `1/5/2020`, `5-Jan-20`,
/// `January 5, 2020`.
fn date_of(words: &[&str], day_first: bool) -> Option<i64> {
    let parts: Vec<&str> = words
        .iter()
        .flat_map(|w| w.split(['/', '-', ',', '.']))
        .filter(|p| !p.is_empty())
        .collect();
    let [a, b, c] = parts[..] else {
        return None;
    };
    let number = |p: &str| p.parse::<i64>().ok();
    if let Some(month) = month_named(a) {
        return valid_day(full_year(number(c)?), month, number(b)?);
    }
    if let Some(month) = month_named(b) {
        return valid_day(full_year(number(c)?), month, number(a)?);
    }
    let (x, y, z) = (number(a)?, number(b)?, number(c)?);
    if a.len() == 4 {
        return valid_day(x, y, z);
    }
    let year = full_year(z);
    let (first, second) = if day_first { (y, x) } else { (x, y) };
    // The other order is taken when only it names a real day.
    valid_day(year, first, second).or_else(|| valid_day(year, second, first))
}

/// A date, a time or both, as `CDate` reads them.
pub(crate) fn parse(text: &str, day_first: bool) -> Option<f64> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return None;
    }
    let is_half = |w: &str| matches!(w.to_ascii_uppercase().as_str(), "AM" | "PM" | "A" | "P");
    // Where the time starts: the first word with a colon, or the hour before
    // a lone AM or PM.
    let time_at = words.iter().position(|w| w.contains(':')).or_else(|| {
        let last = words.len().checked_sub(1)?;
        (is_half(words[last]) && last > 0).then(|| last - 1)
    });
    match time_at {
        Some(0) => Some(join(0, time_of(&words)?)),
        Some(at) => Some(join(
            date_of(&words[..at], day_first)?,
            time_of(&words[at..])?,
        )),
        None => Some(join(date_of(&words, day_first)?, 0)),
    }
}

/// `h:mm:ss AM`.
pub(crate) fn clock_text(seconds: i64) -> String {
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let half = if hour < 12 { "AM" } else { "PM" };
    let hour = match hour % 12 {
        0 => 12,
        h => h,
    };
    format!("{hour}:{minute:02}:{second:02} {half}")
}
