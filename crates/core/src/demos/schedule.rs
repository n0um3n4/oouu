use std::io;

use time::{Date, Time, macros::format_description};

use super::invalid;

pub(super) fn date(text: &str) -> io::Result<Date> {
    Date::parse(text, format_description!("[year]-[month]-[day]"))
        .map_err(|_| invalid("expected a valid date in YYYY-MM-DD form"))
}

pub(super) fn clock(text: &str) -> io::Result<Time> {
    Time::parse(text, format_description!("[hour]:[minute]"))
        .map_err(|_| invalid("expected a valid local time in HH:MM form"))
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Interval {
    day: Date,
    start: Time,
    end: Time,
}

impl Interval {
    pub(super) fn new(day: Date, start: Time, end: Time) -> io::Result<Self> {
        if start >= end {
            return Err(invalid("end must be after start on the same date"));
        }
        Ok(Self { day, start, end })
    }

    pub(super) fn overlaps(self, other: Self) -> bool {
        self.day == other.day && self.start < other.end && other.start < self.end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_must_be_possible_ordered_and_on_the_same_day_to_overlap() {
        let day = date("2026-12-07").unwrap();
        let tomorrow = date("2026-12-08").unwrap();
        let start = clock("08:59").unwrap();
        let end = clock("09:45").unwrap();
        assert!(date("2026-02-29").is_err());
        assert!(clock("09:60").is_err());
        assert!(Interval::new(day, end, start).is_err());
        assert!(
            !Interval::new(day, start, end)
                .unwrap()
                .overlaps(Interval::new(tomorrow, start, end).unwrap())
        );
        let late = Interval::new(day, clock("10:00").unwrap(), clock("11:00").unwrap()).unwrap();
        let early = Interval::new(day, start, end).unwrap();
        assert!(!late.overlaps(early));
    }
}
