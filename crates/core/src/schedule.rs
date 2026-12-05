//! Calendar repeats with an explicit time zone and a persisted due time.

use chrono::{DateTime, Datelike, Days, NaiveDate, NaiveTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleRule {
    pub repeat: Repeat,
    pub time: String,
    pub zone: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "frequency", rename_all = "snake_case", deny_unknown_fields)]
pub enum Repeat {
    Daily,
    Weekly { days: Vec<u8> },
    Monthly { day: u32 },
}

#[derive(Debug)]
pub struct Schedule {
    repeat: Repeat,
    time: NaiveTime,
    zone: Tz,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Due {
    pub latest: i64,
    pub missed_since: Option<i64>,
    pub next: i64,
}

impl ScheduleRule {
    pub fn checked(&self) -> Result<Schedule, &'static str> {
        match &self.repeat {
            Repeat::Weekly { days }
                if days.is_empty()
                    || days.len() > 7
                    || !days.iter().all(|day| (1..=7).contains(day)) =>
            {
                return Err("Choose a day of the week.");
            }
            Repeat::Monthly { day } if !(1..=31).contains(day) => {
                return Err("Choose a day from 1 to 31.");
            }
            _ => {}
        }
        let time = self
            .time
            .parse::<NaiveTime>()
            .or_else(|_| NaiveTime::parse_from_str(&self.time, "%H:%M"))
            .map_err(|_| "Choose a time.")?;
        if self.time.len() != 5 {
            return Err("Use hours and minutes for the time.");
        }
        let zone = self
            .zone
            .parse()
            .map_err(|_| "Choose a supported time zone.")?;
        Ok(Schedule {
            repeat: self.repeat.clone(),
            time,
            zone,
        })
    }
}

impl Schedule {
    pub fn next_after(&self, after: i64) -> Option<i64> {
        self.find(after, true)
    }

    pub fn due(&self, first: i64, now: i64) -> Option<Due> {
        if first > now {
            return None;
        }
        let latest = self.find(now, false)?;
        (latest >= first).then_some(Due {
            latest,
            missed_since: (latest > first).then_some(first),
            next: self.next_after(now)?,
        })
    }

    pub fn next_three(&self, now: i64) -> Option<[i64; 3]> {
        let first = self.next_after(now)?;
        let second = self.next_after(first)?;
        Some([first, second, self.next_after(second)?])
    }

    fn find(&self, instant: i64, future: bool) -> Option<i64> {
        let date = DateTime::<Utc>::from_timestamp(instant, 0)?
            .with_timezone(&self.zone)
            .date_naive();
        for offset in 0..=35 {
            let days = Days::new(offset);
            let day = if future {
                date.checked_add_days(days)?
            } else {
                date.checked_sub_days(days)?
            };
            if self.on_date(day) {
                let Some(at) = self.on_clock(day) else {
                    continue;
                };
                if (future && at > instant) || (!future && at <= instant) {
                    return Some(at);
                }
            }
        }
        None
    }

    fn on_date(&self, date: NaiveDate) -> bool {
        match &self.repeat {
            Repeat::Daily => true,
            Repeat::Weekly { days } => days.contains(&(date.weekday().number_from_monday() as u8)),
            Repeat::Monthly { day } => {
                date.day() == *day
                    || (date.day() < *day
                        && date
                            .succ_opt()
                            .is_some_and(|next| next.month() != date.month()))
            }
        }
    }

    fn on_clock(&self, date: NaiveDate) -> Option<i64> {
        let mut at = date.and_time(self.time);
        loop {
            if let Some(instant) = self.zone.from_local_datetime(&at).earliest() {
                return Some(instant.timestamp());
            }
            at = at.checked_add_signed(TimeDelta::minutes(1))?;
            if at.date() != date {
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn epoch(value: &str) -> i64 {
        DateTime::parse_from_rfc3339(value).unwrap().timestamp()
    }

    fn schedule(repeat: Repeat, time: &str, zone: &str) -> Schedule {
        ScheduleRule {
            repeat,
            time: time.into(),
            zone: zone.into(),
        }
        .checked()
        .unwrap()
    }

    #[test]
    fn catches_up_once_and_reports_the_beginning_of_missed_runs() {
        let repeats = schedule(Repeat::Daily, "10:00", "UTC");
        let first = epoch("2026-04-01T10:00:00Z");
        assert_eq!(repeats.due(first, first - 1), None);
        assert_eq!(repeats.due(first, first).unwrap().missed_since, None);
        let date = epoch("2026-04-05T11:00:00Z");
        assert_eq!(
            repeats.due(first, date),
            Some(Due {
                latest: epoch("2026-04-05T10:00:00Z"),
                missed_since: Some(first),
                next: epoch("2026-04-06T10:00:00Z"),
            })
        );
    }

    #[test]
    fn uses_the_last_day_and_the_chosen_weekdays() {
        let monthly = schedule(Repeat::Monthly { day: 31 }, "08:00", "UTC");
        assert_eq!(
            monthly.next_three(epoch("2026-02-01T00:00:00Z")),
            Some([
                epoch("2026-02-28T08:00:00Z"),
                epoch("2026-03-31T08:00:00Z"),
                epoch("2026-04-30T08:00:00Z"),
            ])
        );
        let weekly = schedule(Repeat::Weekly { days: vec![1, 3] }, "08:00", "UTC");
        assert_eq!(
            weekly.next_after(epoch("2026-04-05T00:00:00Z")),
            Some(epoch("2026-04-06T08:00:00Z"))
        );
    }

    #[test]
    fn wakes_after_the_spring_gap_and_uses_one_time_in_the_fall_overlap() {
        let spring = schedule(Repeat::Daily, "02:30", "America/New_York");
        assert_eq!(
            spring.next_after(epoch("2026-03-08T05:00:00Z")),
            Some(epoch("2026-03-08T07:00:00Z"))
        );
        let fall = schedule(Repeat::Daily, "01:30", "America/New_York");
        let first = epoch("2026-11-01T05:30:00Z");
        assert_eq!(fall.next_after(first - 1), Some(first));
        assert_eq!(fall.next_after(first), Some(epoch("2026-11-02T06:30:00Z")));
    }

    #[test]
    fn validates_the_schedule_before_the_user_can_enable_it() {
        for (repeat, time, zone) in [
            (Repeat::Weekly { days: vec![] }, "08:00", "UTC"),
            (Repeat::Weekly { days: vec![8] }, "08:00", "UTC"),
            (Repeat::Monthly { day: 0 }, "08:00", "UTC"),
            (Repeat::Daily, "24:00", "UTC"),
            (Repeat::Daily, "08:00:00", "UTC"),
            (Repeat::Daily, "08:00", "Not/AZone"),
        ] {
            assert!(
                ScheduleRule {
                    repeat,
                    time: time.into(),
                    zone: zone.into()
                }
                .checked()
                .is_err()
            );
        }
    }
}
