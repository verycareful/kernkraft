// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The date and time functions (`VBA.DateTime`). The clock is the host's.

use super::Args;
use crate::coerce;
use crate::date::{self, SECONDS_PER_DAY};
use crate::fault::{self, Fault, Result};
use crate::format;
use crate::interp::Interpreter;
use crate::value::Value;

pub(super) fn parameters(key: &str) -> Option<Option<&'static [&'static str]>> {
    Some(Some(match key {
        "now" | "date" | "time" | "timer" => &[],
        "year" | "month" | "day" | "hour" | "minute" | "second" | "datevalue" | "timevalue" => {
            &["date"]
        }
        "weekday" => &["date", "firstdayofweek"],
        "dateserial" => &["year", "month", "day"],
        "timeserial" => &["hour", "minute", "second"],
        "dateadd" => &["interval", "number", "date"],
        "datediff" => &[
            "interval",
            "date1",
            "date2",
            "firstdayofweek",
            "firstweekofyear",
        ],
        "datepart" => &["interval", "date", "firstdayofweek", "firstweekofyear"],
        "monthname" => &["month", "abbreviate"],
        "weekdayname" => &["weekday", "abbreviate", "firstdayofweek"],
        _ => return None,
    }))
}

/// Months in each step of an interval that counts in months.
const QUARTER: i64 = 3;
const YEAR: i64 = 12;

fn days_in_month(year: i64, month: i64) -> i64 {
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    date::serial_day(next_year, next_month, 1) - date::serial_day(year, month, 1)
}

/// The first day of week 1 of `year`, when weeks start on `first_day`
/// (1 is Sunday) and `rule` says which week is the first.
fn first_week(year: i64, first_day: i64, rule: i64) -> i64 {
    let january = date::serial_day(year, 1, 1);
    let into = (date::weekday(january) - first_day).rem_euclid(7);
    let start = january - into;
    let in_year = 7 - into;
    match rule {
        // At least four days of the week are in the year.
        2 if in_year < 4 => start + 7,
        // The first whole week.
        3 if in_year < 7 => start + 7,
        _ => start,
    }
}

fn week_of_year(day: i64, first_day: i64, rule: i64) -> i64 {
    let (year, _, _) = date::calendar(day);
    for year in [year + 1, year, year - 1] {
        let start = first_week(year, first_day, rule);
        // Week 1 by the first rule starts in its own year or not at all.
        let own = rule != 1 || date::calendar(day).0 >= year;
        if day >= start && own {
            return (day - start) / 7 + 1;
        }
    }
    1
}

impl Interpreter<'_, '_> {
    fn serial(&mut self, args: &Args, at: usize) -> Result<f64> {
        let value = self.arg(args, at)?;
        coerce::to_date(&value, &self.env)
    }

    fn dated(&self, serial: f64) -> Result<Value> {
        if date::in_range(serial) {
            Ok(Value::Date(serial))
        } else {
            Err(Fault::new(fault::BAD_CALL))
        }
    }

    fn first_day(&mut self, args: &Args, at: usize) -> Result<i64> {
        match self.long_or(args, at, 1)? {
            // As the system is set up: Sunday.
            0 => Ok(1),
            n @ 1..=7 => Ok(n),
            _ => Err(Fault::new(fault::BAD_CALL)),
        }
    }

    fn week_rule(&mut self, args: &Args, at: usize) -> Result<i64> {
        match self.long_or(args, at, 1)? {
            0 => Ok(1),
            n @ 1..=3 => Ok(n),
            _ => Err(Fault::new(fault::BAD_CALL)),
        }
    }

    fn date_add(&mut self, args: &Args) -> Result<Value> {
        let interval = self.string_arg(args, 0)?.to_ascii_lowercase();
        let count = coerce::round_even(self.number(args, 1)?);
        let serial = self.serial(args, 2)?;
        // Far past the span of `Date` in any unit.
        if count.abs() > 1e12 {
            return Err(Fault::new(fault::BAD_CALL));
        }
        let count = count as i64;
        let (day, seconds) = date::split(serial);
        let months = match interval.as_str() {
            "yyyy" => Some(count.saturating_mul(YEAR)),
            "q" => Some(count.saturating_mul(QUARTER)),
            "m" => Some(count),
            _ => None,
        };
        let result = if let Some(months) = months {
            let (year, month, date_of_month) = date::calendar(day);
            let total = (year * YEAR + month - 1).saturating_add(months);
            let (year, month) = (total.div_euclid(YEAR), total.rem_euclid(YEAR) + 1);
            if !(100..=9999).contains(&year) {
                return Err(Fault::new(fault::BAD_CALL));
            }
            let date_of_month = date_of_month.min(days_in_month(year, month));
            date::join(date::serial_day(year, month, date_of_month), seconds)
        } else {
            let unit = match interval.as_str() {
                "y" | "d" | "w" => SECONDS_PER_DAY,
                "ww" => 7 * SECONDS_PER_DAY,
                "h" => 3600,
                "n" => 60,
                "s" => 1,
                _ => return Err(Fault::new(fault::BAD_CALL)),
            };
            let total =
                (day * SECONDS_PER_DAY + seconds).saturating_add(count.saturating_mul(unit));
            date::join(
                total.div_euclid(SECONDS_PER_DAY),
                total.rem_euclid(SECONDS_PER_DAY),
            )
        };
        self.dated(result)
    }

    fn date_diff(&mut self, args: &Args) -> Result<Value> {
        let interval = self.string_arg(args, 0)?.to_ascii_lowercase();
        let (from, to) = (self.serial(args, 1)?, self.serial(args, 2)?);
        let first_day = self.first_day(args, 3)?;
        let ((from_day, from_second), (to_day, to_second)) = (date::split(from), date::split(to));
        let (from_date, to_date) = (date::calendar(from_day), date::calendar(to_day));
        // Each unit counts the boundaries passed.
        let seconds = |unit: i64| {
            (to_day * SECONDS_PER_DAY + to_second).div_euclid(unit)
                - (from_day * SECONDS_PER_DAY + from_second).div_euclid(unit)
        };
        let week = |day: i64| day - (date::weekday(day) - first_day).rem_euclid(7);
        let n = match interval.as_str() {
            "yyyy" => to_date.0 - from_date.0,
            "q" => {
                (to_date.0 * 4 + (to_date.1 - 1) / QUARTER)
                    - (from_date.0 * 4 + (from_date.1 - 1) / QUARTER)
            }
            "m" => (to_date.0 * YEAR + to_date.1) - (from_date.0 * YEAR + from_date.1),
            "y" | "d" => to_day - from_day,
            // Whole weeks between the two days.
            "w" => (to_day - from_day) / 7,
            "ww" => (week(to_day) - week(from_day)) / 7,
            "h" => seconds(3600),
            "n" => seconds(60),
            "s" => seconds(1),
            _ => return Err(Fault::new(fault::BAD_CALL)),
        };
        i32::try_from(n)
            .map(Value::Long)
            .map_err(|_| Fault::new(fault::OVERFLOW))
    }

    fn date_part(&mut self, args: &Args) -> Result<Value> {
        let interval = self.string_arg(args, 0)?.to_ascii_lowercase();
        let serial = self.serial(args, 1)?;
        let first_day = self.first_day(args, 2)?;
        let rule = self.week_rule(args, 3)?;
        let (day, seconds) = date::split(serial);
        let (year, month, date_of_month) = date::calendar(day);
        let n = match interval.as_str() {
            "yyyy" => year,
            "q" => (month - 1) / QUARTER + 1,
            "m" => month,
            "y" => day - date::serial_day(year, 1, 1) + 1,
            "d" => date_of_month,
            "w" => (date::weekday(day) - first_day).rem_euclid(7) + 1,
            "ww" => week_of_year(day, first_day, rule),
            "h" => seconds / 3600,
            "n" => seconds / 60 % 60,
            "s" => seconds % 60,
            _ => return Err(Fault::new(fault::BAD_CALL)),
        };
        Ok(Value::Integer(n as i16))
    }

    pub(super) fn date_function(&mut self, key: &str, args: &Args) -> Result<Option<Value>> {
        if matches!(
            key,
            "year" | "month" | "day" | "hour" | "minute" | "second" | "weekday"
        ) {
            if matches!(args.optional(0), Some(Value::Null)) {
                return Ok(Some(Value::Null));
            }
            let (day, seconds) = date::split(self.serial(args, 0)?);
            let (year, month, date_of_month) = date::calendar(day);
            let n = match key {
                "year" => year,
                "month" => month,
                "day" => date_of_month,
                "hour" => seconds / 3600,
                "minute" => seconds / 60 % 60,
                "second" => seconds % 60,
                _ => (date::weekday(day) - self.first_day(args, 1)?).rem_euclid(7) + 1,
            };
            return Ok(Some(Value::Integer(n as i16)));
        }
        Ok(Some(match key {
            "now" => {
                let (day, seconds) = date::split(self.host.now());
                Value::Date(date::join(day, seconds))
            }
            "date" => Value::Date(date::split(self.host.now()).0 as f64),
            "time" => Value::Date(date::join(0, date::split(self.host.now()).1)),
            "timer" => {
                let now = self.host.now();
                let fraction = (now - now.trunc()).abs();
                Value::Single((fraction * SECONDS_PER_DAY as f64) as f32)
            }
            "datevalue" => {
                let serial = self.serial(args, 0)?;
                Value::Date(serial.trunc())
            }
            "timevalue" => {
                let serial = self.serial(args, 0)?;
                Value::Date(date::join(0, date::split(serial).1))
            }
            "dateserial" => {
                let year = self.long(args, 0)?;
                let month = self.long(args, 1)?;
                let day = self.long(args, 2)?;
                if !(-10_000..=10_000).contains(&year) {
                    return Err(Fault::new(fault::BAD_CALL));
                }
                // Months and days past their ends carry over.
                let total = date::full_year(year) * YEAR + month - 1;
                let (year, month) = (total.div_euclid(YEAR), total.rem_euclid(YEAR) + 1);
                let serial = date::serial_day(year, month, 1) + day - 1;
                self.dated(serial as f64)?
            }
            "timeserial" => {
                let hour = self.long(args, 0)?;
                let minute = self.long(args, 1)?;
                let second = self.long(args, 2)?;
                let total = hour * 3600 + minute * 60 + second;
                let serial = date::join(
                    total.div_euclid(SECONDS_PER_DAY),
                    total.rem_euclid(SECONDS_PER_DAY),
                );
                self.dated(serial)?
            }
            "dateadd" => self.date_add(args)?,
            "datediff" => self.date_diff(args)?,
            "datepart" => self.date_part(args)?,
            "monthname" => {
                let month = self.long(args, 0)?;
                if !(1..=12).contains(&month) {
                    return Err(Fault::new(fault::BAD_CALL));
                }
                let short = self.long_or(args, 1, 0)? != 0;
                let name = format::month_name(month, short);
                self.env.text(&name)
            }
            "weekdayname" => {
                let weekday = self.long(args, 0)?;
                if !(1..=7).contains(&weekday) {
                    return Err(Fault::new(fault::BAD_CALL));
                }
                let short = self.long_or(args, 1, 0)? != 0;
                let first = self.first_day(args, 2)?;
                let name = format::weekday_name((weekday + first - 2) % 7 + 1, short);
                self.env.text(&name)
            }
            _ => return Ok(None),
        }))
    }
}
