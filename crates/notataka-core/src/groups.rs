//! Note dates as the Library shows them. Local time.

use std::time::SystemTime;

use chrono::{DateTime, Datelike, Local, NaiveDate};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DateGroup {
    Today,
    Yesterday,
    /// 2 through 7 days ago.
    Week,
    /// 8 through 30 days ago.
    Month,
    /// More than 30 days ago.
    Older,
}

fn local_date(modified: SystemTime) -> DateTime<Local> {
    DateTime::<Local>::from(modified)
}

/// Whole local days between `day` and `today`; negative when `day` is in the future.
fn days_ago(day: NaiveDate, today: NaiveDate) -> i64 {
    (today - day).num_days()
}

pub fn date_group(modified: SystemTime, now: DateTime<Local>) -> DateGroup {
    let then = local_date(modified);
    let day = then.date_naive();
    let today = now.date_naive();
    match days_ago(day, today) {
        d if d <= 0 => DateGroup::Today,
        1 => DateGroup::Yesterday,
        2..=7 => DateGroup::Week,
        8..=30 => DateGroup::Month,
        _ => DateGroup::Older,
    }
}

/// `14:30` today, a weekday for yesterday and inside the week, else `26 Sep`, with the year appended
/// when it is not the current year.
pub fn row_date(modified: SystemTime, now: DateTime<Local>) -> String {
    let then = local_date(modified);
    match date_group(modified, now) {
        DateGroup::Today => then.format("%H:%M").to_string(),
        DateGroup::Yesterday | DateGroup::Week => then.format("%A").to_string(),
        _ if then.year() == now.year() => then.format("%-d %b").to_string(),
        _ => then.format("%-d %b %Y").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn now() -> DateTime<Local> {
        // A Saturday.
        Local.with_ymd_and_hms(2026, 9, 26, 14, 30, 0).unwrap()
    }

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> SystemTime {
        Local.with_ymd_and_hms(y, m, d, h, min, 0).unwrap().into()
    }

    #[test]
    fn today_and_yesterday_split_at_local_midnight() {
        assert_eq!(date_group(at(2026, 9, 26, 0, 0), now()), DateGroup::Today);
        assert_eq!(
            date_group(at(2026, 9, 25, 23, 59), now()),
            DateGroup::Yesterday
        );
        assert_eq!(
            date_group(at(2026, 9, 25, 0, 0), now()),
            DateGroup::Yesterday
        );
    }

    #[test]
    fn week_is_days_two_through_seven_ago() {
        assert_eq!(date_group(at(2026, 9, 24, 12, 0), now()), DateGroup::Week);
        assert_eq!(date_group(at(2026, 9, 19, 12, 0), now()), DateGroup::Week);
        assert_eq!(date_group(at(2026, 9, 18, 12, 0), now()), DateGroup::Month);
    }

    #[test]
    fn month_is_days_eight_through_thirty_ago() {
        assert_eq!(date_group(at(2026, 8, 27, 12, 0), now()), DateGroup::Month);
        assert_eq!(date_group(at(2026, 8, 26, 12, 0), now()), DateGroup::Older);
    }

    #[test]
    fn future_is_today() {
        let future: SystemTime = (now() + Duration::hours(3)).into();
        assert_eq!(date_group(future, now()), DateGroup::Today);
        assert_eq!(row_date(future, now()), "17:30");
    }

    #[test]
    fn epoch_fallback_lands_in_1970() {
        assert_eq!(date_group(SystemTime::UNIX_EPOCH, now()), DateGroup::Older);
    }

    #[test]
    fn row_dates_follow_the_group() {
        assert_eq!(row_date(at(2026, 9, 26, 9, 5), now()), "09:05");
        assert_eq!(row_date(at(2026, 9, 25, 9, 5), now()), "Friday");
        assert_eq!(row_date(at(2026, 9, 22, 9, 5), now()), "Tuesday");
        assert_eq!(row_date(at(2026, 9, 2, 9, 5), now()), "2 Sep");
        assert_eq!(row_date(at(2025, 12, 31, 9, 5), now()), "31 Dec 2025");
    }
}
