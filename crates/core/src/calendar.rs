//! Read a bounded iCalendar snapshot with explicit time zones.

use std::collections::BTreeSet;
use std::io;

use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;

use crate::sales_summary::MAX_SNAPSHOT_BYTES;

#[derive(Debug)]
enum Stamp {
    Day(Date),
    Timed {
        instant: EventInstant,
        local: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct EventInstant {
    timestamp: Timestamp,
    // A calendar leap second follows its corresponding POSIX second.
    leap_second: bool,
}

impl Stamp {
    fn label(&self) -> String {
        match self {
            Self::Day(day) => format!("{day} (all day)"),
            Self::Timed { local, .. } => local.clone(),
        }
    }
}

#[derive(Debug)]
pub struct Event {
    pub uid: String,
    pub title: String,
    pub line: usize,
    start: Stamp,
    end: Option<Stamp>,
}

impl Event {
    pub fn when(&self) -> String {
        match (&self.start, &self.end) {
            (Stamp::Day(start), Some(Stamp::Day(end)))
                if end.yesterday().as_ref().ok() != Some(start) =>
            {
                format!(
                    "{start} through {} (all day)",
                    end.yesterday().unwrap_or(*start)
                )
            }
            (Stamp::Timed { .. }, Some(end)) => {
                format!("{} to {}", self.start.label(), end.label())
            }
            _ => self.start.label(),
        }
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        match (self.span(), other.span()) {
            (Some((start, end)), Some((other_start, other_end))) => {
                start < other_end && other_start < end
            }
            _ => false,
        }
    }

    fn span(&self) -> Option<(EventInstant, EventInstant)> {
        let (Stamp::Timed { instant: start, .. }, Some(Stamp::Timed { instant: end, .. })) =
            (&self.start, &self.end)
        else {
            return None;
        };
        Some((*start, *end))
    }
}

#[derive(Default)]
struct Draft {
    line: usize,
    uid: Option<String>,
    title: Option<String>,
    start: Option<Stamp>,
    end: Option<Stamp>,
    cancelled: bool,
}

impl Draft {
    fn finish(self) -> io::Result<Option<Event>> {
        if self.cancelled {
            return Ok(None);
        }
        let (Some(uid), Some(title), Some(start)) = (self.uid, self.title, self.start) else {
            return Err(at(self.line, "An event needs an ID, a title, and a start."));
        };
        let valid_end = match (&start, &self.end) {
            (_, None) => true,
            (Stamp::Day(start), Some(Stamp::Day(end))) => start < end,
            (Stamp::Timed { instant: start, .. }, Some(Stamp::Timed { instant: end, .. })) => {
                start < end
            }
            _ => false,
        };
        if !valid_end {
            return Err(at(
                self.line,
                "The event end must follow its start and use the same date type.",
            ));
        }
        Ok(Some(Event {
            uid,
            title,
            line: self.line,
            start,
            end: self.end,
        }))
    }
}

pub fn read_events(source: &[u8]) -> io::Result<Vec<Event>> {
    let text = std::str::from_utf8(source).map_err(|_| at(1, "Use a UTF-8 calendar file."))?;
    if source.len() > MAX_SNAPSHOT_BYTES || text.is_empty() {
        return Err(at(1, "Choose an .ics calendar up to 1 MiB."));
    }
    let lines = unfold(text.trim_start_matches('\u{feff}'))?;
    let mut stack = Vec::<&str>::new();
    let mut version = false;
    let mut draft = Draft::default();
    let mut events = Vec::new();
    let mut identifiers = BTreeSet::new();
    if lines
        .first()
        .is_none_or(|(_, text)| text != "BEGIN:VCALENDAR")
        || lines.last().is_none_or(|(_, text)| text != "END:VCALENDAR")
    {
        return Err(at(1, "Choose a complete .ics calendar."));
    }
    for (line, text) in &lines {
        let line = *line;
        let (property, value) = text
            .split_once(':')
            .ok_or_else(|| at(line, "A calendar line is incomplete."))?;
        let mut property = property.split(';');
        let name = property.next().unwrap_or_default();
        match name {
            "BEGIN" => {
                if stack.len() == 8 || (value == "VCALENDAR" && !stack.is_empty()) {
                    return Err(at(line, "The calendar components are nested incorrectly."));
                }
                if value == "VEVENT" {
                    if stack.as_slice() != ["VCALENDAR"] {
                        return Err(at(line, "Place events directly in the calendar."));
                    }
                    draft = Draft {
                        line,
                        ..Default::default()
                    };
                }
                stack.push(value);
            }
            "END" => {
                if stack.pop() != Some(value) {
                    return Err(at(line, "A calendar component ends in the wrong place."));
                }
                if value == "VEVENT"
                    && let Some(event) = std::mem::take(&mut draft).finish()?
                {
                    if events.len() == 500 || !identifiers.insert(event.uid.clone()) {
                        return Err(at(line, "Choose up to 500 events with unique IDs."));
                    }
                    events.push(event);
                }
                if stack.is_empty() && line != lines.last().map_or(0, |(line, _)| *line) {
                    return Err(at(line, "Choose one calendar per file."));
                }
            }
            "VERSION" if stack.as_slice() == ["VCALENDAR"] => version = value == "2.0",
            _ if stack.as_slice() == ["VCALENDAR", "VEVENT"] => match name {
                "UID" => set(&mut draft.uid, calendar_text(value, line)?, line)?,
                "SUMMARY" => set(&mut draft.title, calendar_text(value, line)?, line)?,
                "DTSTART" => set(&mut draft.start, stamp(value, property, line)?, line)?,
                "DTEND" => set(&mut draft.end, stamp(value, property, line)?, line)?,
                "STATUS" => draft.cancelled = value == "CANCELLED",
                "RRULE" | "RDATE" | "EXDATE" | "RECURRENCE-ID" | "DURATION" => {
                    return Err(at(
                        line,
                        "Export individual events with explicit start and end dates.",
                    ));
                }
                _ => {}
            },
            _ => {}
        }
    }
    if !version {
        return Err(at(1, "Use a complete iCalendar 2.0 export."));
    }
    Ok(events)
}

fn unfold(text: &str) -> io::Result<Vec<(usize, String)>> {
    let mut unfolded = Vec::<(usize, String)>::new();
    for (index, text) in text.lines().enumerate() {
        if let Some(part) = text.strip_prefix([' ', '\t']) {
            let Some((_, previous)) = unfolded.last_mut() else {
                return Err(at(index + 1, "A folded line needs a preceding line."));
            };
            if previous.len() + part.len() > 4_096 {
                return Err(at(index + 1, "A calendar line is too long."));
            }
            previous.push_str(part);
        } else if !text.is_empty() {
            if text.len() > 4_096 {
                return Err(at(index + 1, "A calendar line is too long."));
            }
            unfolded.push((index + 1, text.to_owned()));
        }
    }
    Ok(unfolded)
}

fn stamp<'a>(value: &str, params: impl Iterator<Item = &'a str>, line: usize) -> io::Result<Stamp> {
    let mut date_only = false;
    let mut zone = None;
    for parameter in params {
        if parameter == "VALUE=DATE" {
            date_only = true;
        } else if let Some(name) = parameter.strip_prefix("TZID=") {
            zone = Some(name.trim_matches('"'));
        }
    }
    let invalid = || {
        at(
            line,
            "Use a valid date or a time with an explicit time zone.",
        )
    };
    if date_only && zone.is_none() && value.len() == 8 {
        return Date::strptime("%Y%m%d", value)
            .map(Stamp::Day)
            .map_err(|_| invalid());
    }
    let clock = value.strip_suffix('Z').unwrap_or(value);
    if date_only || clock.len() != 15 {
        return Err(invalid());
    }
    let wall = DateTime::strptime("%Y%m%dT%H%M%S", clock).map_err(|_| invalid())?;
    let label = match (value.ends_with('Z'), zone) {
        (true, None) => "UTC",
        (false, Some(name)) => name,
        _ => return Err(invalid()),
    };
    let zone = TimeZone::get(label).map_err(|_| invalid())?;
    let timestamp = zone
        .to_ambiguous_timestamp(wall)
        .unambiguous()
        .map_err(|_| {
            at(
                line,
                "The event time is ambiguous or missing in its time zone.",
            )
        })?;
    Ok(Stamp::Timed {
        instant: EventInstant {
            timestamp,
            leap_second: clock.ends_with("60"),
        },
        local: format!("{} {label}", wall.strftime("%Y-%m-%d %H:%M")),
    })
}

fn calendar_text(value: &str, line: usize) -> io::Result<String> {
    let mut chars = value.chars();
    let mut decoded = String::new();
    while let Some(next) = chars.next() {
        let value = if next != '\\' {
            next
        } else {
            match chars.next() {
                Some('n' | 'N') => ' ',
                Some(escaped @ ('\\' | ',' | ';')) => escaped,
                _ => return Err(at(line, "Check the event text.")),
            }
        };
        decoded.push(value);
    }
    let decoded = decoded.trim();
    if decoded.is_empty() || decoded.len() > 240 || decoded.chars().any(char::is_control) {
        return Err(at(line, "Use short text for the event title and ID."));
    }
    Ok(decoded.to_owned())
}

fn set<T>(slot: &mut Option<T>, value: T, line: usize) -> io::Result<()> {
    if slot.replace(value).is_some() {
        return Err(at(line, "The event repeats a required field."));
    }
    Ok(())
}

fn at(line: usize, text: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("Calendar line {line}. {text}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calendar(events: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{events}\r\nEND:VCALENDAR\r\n")
    }

    const EVENT: &str = "BEGIN:VEVENT\r\nUID:practice\r\nSUMMARY:After-school\\,\r\n practice\r\nDTSTART;TZID=America/New_York:20261207T170000\r\nDTEND;TZID=America/New_York:20261207T180000\r\nEND:VEVENT";

    #[test]
    fn reads_folded_events_and_detects_conflicts_across_time_zones() {
        let another = EVENT
            .replace("practice", "pickup")
            .replace(
                ";TZID=America/New_York:20261207T170000",
                ":20261207T223000Z",
            )
            .replace(
                ";TZID=America/New_York:20261207T180000",
                ":20261207T233000Z",
            );
        let calendar = calendar(&format!("{EVENT}\r\n{another}"));
        let events = read_events(calendar.as_bytes()).unwrap();
        assert_eq!(events[0].title, "After-school,practice");
        assert_eq!(events[0].line, 3);
        assert!(events[0].when().contains("17:00 America/New_York"));
        assert!(events[0].overlaps(&events[1]));
    }

    #[test]
    fn uses_exclusive_calendar_ends_and_skips_cancelled_events() {
        let first = "BEGIN:VEVENT\r\nUID:school\r\nSUMMARY:Break\r\nDTSTART;VALUE=DATE:20261207\r\nDTEND;VALUE=DATE:20261209\r\nEND:VEVENT";
        let text = calendar(&format!(
            "{first}\r\nBEGIN:VEVENT\r\nSTATUS:CANCELLED\r\nEND:VEVENT"
        ));
        let events = read_events(text.as_bytes()).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].when(), "2026-12-07 through 2026-12-08 (all day)");
        assert!(!events[0].overlaps(&events[0]));
    }

    #[test]
    fn orders_a_calendar_leap_second_between_adjacent_seconds() {
        let before = "BEGIN:VEVENT\nUID:before\nSUMMARY:Before\nDTSTART:20161231T235959Z\nDTEND:20161231T235960Z\nEND:VEVENT";
        let after = "BEGIN:VEVENT\nUID:after\nSUMMARY:After\nDTSTART:20161231T235960Z\nDTEND:20170101T000000Z\nEND:VEVENT";
        let events = read_events(calendar(&format!("{before}\n{after}")).as_bytes()).unwrap();
        assert!(!events[0].overlaps(&events[1]));
    }

    #[test]
    fn rejects_incomplete_ambiguous_and_repeating_events() {
        for input in [
            EVENT.replace("UID:practice", "UID:practice\r\nUID:again"),
            EVENT.replace("UID:practice", "UID:practice\r\nRRULE:FREQ=WEEKLY"),
            EVENT.replace("20261207T170000", "20261101T013000"),
            EVENT.replace(";TZID=America/New_York", ""),
            EVENT.replace("20261207T180000", "20261207T160000"),
            EVENT.replace("END:VEVENT", "END:VTODO"),
            EVENT.replace("SUMMARY:After-school", "COMMENT:After-school"),
            format!("{EVENT}\r\n{EVENT}"),
        ] {
            assert!(read_events(calendar(&input).as_bytes()).is_err(), "{input}");
        }
        assert!(read_events(b"\xff").is_err());
    }

    #[test]
    fn enforces_calendar_limits_and_half_open_times() {
        let valid = calendar(EVENT);
        let long = "x".repeat(4_100);
        let many = (0..501)
            .map(|index| EVENT.replace("UID:practice", &format!("UID:{index}")))
            .collect::<Vec<_>>()
            .join("\r\n");
        for invalid in [
            String::new(),
            "x".repeat(MAX_SNAPSHOT_BYTES + 1),
            format!(" {valid}"),
            format!("{valid}\n{valid}"),
            format!("{valid}\nExtra"),
            valid.replace("VERSION:2.0", ""),
            calendar(&long),
            calendar(&format!("PRODID:x\r\n {long}")),
            calendar(&many),
            calendar(&"BEGIN:X\n".repeat(8)),
            calendar("BEGIN:VCALENDAR\nEND:VCALENDAR"),
            calendar(&format!("BEGIN:VTODO\n{EVENT}\nEND:VTODO")),
            calendar(&EVENT.replace("20261207T170000", "20261207")),
            calendar(&EVENT.replace("DTSTART;", "DTSTART;VALUE=DATE;")),
            calendar(&EVENT.replace("T170000", "T990000")),
            calendar(&EVENT.replace("UID:practice", "UID:")),
            calendar(&EVENT.replace("UID:practice", "UID:\u{0000}")),
            calendar(&EVENT.replace("UID:practice", &format!("UID:{}", "x".repeat(241)))),
        ] {
            assert!(read_events(invalid.as_bytes()).is_err());
        }
        let adjacent = EVENT
            .replace("UID:practice", "UID:pickup")
            .replace("T180000", "T190000")
            .replace("T170000", "T180000");
        let events = read_events(calendar(&format!("{EVENT}\n{adjacent}")).as_bytes()).unwrap();
        assert!(!events[0].overlaps(&events[1]));
        assert!(!events[1].overlaps(&events[0]));
    }
}
