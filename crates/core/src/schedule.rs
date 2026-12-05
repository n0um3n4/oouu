//! Calendar repeats with an explicit time zone and a persisted due time.

use jiff::civil::{Date, Time};
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{Timestamp, ToSpan};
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
    time: Time,
    zone: TimeZone,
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
        let time = Time::strptime("%H:%M", &self.time).map_err(|_| "Choose a time.")?;
        if self.time.len() != 5 {
            return Err("Use hours and minutes for the time.");
        }
        let zone = TimeZone::get(&self.zone).map_err(|_| "Choose a supported time zone.")?;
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
        let date = self
            .zone
            .to_datetime(Timestamp::from_second(instant).ok()?)
            .date();
        for offset in 0..=35 {
            let signed_offset = if future { offset } else { -offset };
            let day = date.checked_add(signed_offset.days()).ok()?;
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

    fn on_date(&self, date: Date) -> bool {
        match &self.repeat {
            Repeat::Daily => true,
            Repeat::Weekly { days } => {
                days.contains(&(date.weekday().to_monday_one_offset() as u8))
            }
            Repeat::Monthly { day } => date.day() as u32 == (*day).min(date.days_in_month() as u32),
        }
    }

    fn on_clock(&self, date: Date) -> Option<i64> {
        let mut at = date.to_datetime(self.time);
        loop {
            let instant = self.zone.to_ambiguous_timestamp(at);
            if !matches!(instant.offset(), AmbiguousOffset::Gap { .. }) {
                return Some(instant.earlier().ok()?.as_second());
            }
            at = at.checked_add(1.minute()).ok()?;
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
        value.parse::<Timestamp>().unwrap().as_second()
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
    fn skips_a_local_date_entirely_removed_by_a_time_zone_change() {
        let daily = schedule(Repeat::Daily, "08:00", "Pacific/Apia");
        assert_eq!(
            daily.next_after(epoch("2011-12-29T20:00:00Z")),
            Some(epoch("2011-12-30T18:00:00Z"))
        );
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
