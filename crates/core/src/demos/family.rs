use std::io;

use serde::Deserialize;
use serde_json::{Value, json};
use time::{Date, Time};

use super::schedule::{self, Interval};
use super::{Source, Task, invalid};

const MAX_EVENTS: usize = 32;

pub(super) struct FamilyWeek;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Notice {
    date: String,
    start: Option<String>,
    end: Option<String>,
    event: String,
}

pub(super) struct Event<'a> {
    notice: Notice,
    day: Date,
    start: Option<Time>,
    slot: Option<Interval>,
    file: &'a str,
    line: u64,
}

pub(super) struct ReviewedAgenda<'a> {
    events: Vec<Event<'a>>,
    conflicts: Vec<[usize; 2]>,
}

impl Task for FamilyWeek {
    type Read<'input> = Vec<Event<'input>>;
    type Verified<'input> = ReviewedAgenda<'input>;

    fn read<'a>(inputs: &[Source<'a>]) -> io::Result<Self::Read<'a>> {
        let mut events = Vec::new();
        for source in inputs {
            let mut csv = csv::Reader::from_reader(source.text.as_bytes());
            let headers = csv.headers()?.clone();
            for row in csv.records() {
                let row = row?;
                let notice: Notice = row.deserialize(Some(&headers))?;
                if notice.event.trim().is_empty() || events.len() >= MAX_EVENTS {
                    return Err(invalid("agenda has a blank event or too many entries"));
                }
                let day = schedule::date(&notice.date)?;
                let start = notice.start.as_deref().map(schedule::clock).transpose()?;
                let end = notice.end.as_deref().map(schedule::clock).transpose()?;
                let slot = start
                    .zip(end)
                    .map(|(start, end)| Interval::new(day, start, end))
                    .transpose()?;
                let line = row
                    .position()
                    .ok_or_else(|| invalid("missing notice row position"))?
                    .line();
                events.push(Event {
                    notice,
                    day,
                    start,
                    slot,
                    file: source.name,
                    line,
                });
            }
        }
        Ok(events)
    }

    fn verify(mut events: Self::Read<'_>) -> io::Result<Self::Verified<'_>> {
        events.sort_by_key(|event| (event.day, event.start.is_none(), event.start));
        let mut conflicts = Vec::new();
        for (index, event) in events.iter().enumerate() {
            for (later, other) in events.iter().enumerate().skip(index + 1) {
                if event
                    .slot
                    .zip(other.slot)
                    .is_some_and(|(a, b)| a.overlaps(b))
                {
                    conflicts.push([index + 1, later + 1]);
                }
            }
        }
        Ok(ReviewedAgenda { events, conflicts })
    }

    fn present(review: Self::Verified<'_>) -> Value {
        let agenda: Vec<_> = review
            .events
            .into_iter()
            .enumerate()
            .map(|(index, event)| {
                json!({
                    "entry": index + 1,
                    "event": event.notice.event, "date": event.day.to_string(),
                    "start": event.notice.start, "end": event.notice.end,
                    "needs_time_confirmation": event.slot.is_none(),
                    "source": {"file": event.file, "line": event.line},
                })
            })
            .collect();
        json!({"clock": "shared local time", "agenda": agenda, "conflicts": review.conflicts})
    }
}
