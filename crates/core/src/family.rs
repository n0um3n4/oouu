use std::collections::BTreeMap;
use std::fmt::Write;
use std::io;

use chrono::NaiveDate;

use crate::artifact::ArtifactId;
use crate::calendar::read_events;
use crate::oouu::{DueDate, Review};

pub(crate) fn plan(calendar: &[u8], notes: &[u8]) -> io::Result<Review> {
    let mut events = read_events(calendar)?;
    events.sort_by_cached_key(|event| event.when());
    let mut report = String::from("Family week\n\nCalendar\n");
    let mut facts = BTreeMap::new();
    for (index, event) in events.iter().enumerate() {
        let when = event.when();
        let _ = writeln!(
            report,
            "{when} · {} (calendar line {})",
            event.title, event.line
        );
        facts.insert(
            format!("Calendar · {}", event.uid),
            format!("{} · {when}", event.title),
        );
        if let Some(other) = events[index + 1..]
            .iter()
            .find(|other| event.overlaps(other))
        {
            let conflict = format!("{} overlaps with {}", event.title, other.title);
            let _ = writeln!(
                report,
                "{conflict} (calendar lines {} and {})",
                event.line, other.line
            );
            facts.insert(
                format!("Conflict · {} and {}", event.title, other.title),
                conflict,
            );
        }
    }
    report.push_str("\nDates from your notes\n");
    let notes_text = std::str::from_utf8(notes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Use UTF-8 notes."))?;
    let mut reminders = Vec::new();
    for (index, text) in notes_text
        .trim_start_matches('\u{feff}')
        .lines()
        .enumerate()
    {
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let line = index + 1;
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Notes line {line}. Use YYYY-MM-DD | a short reminder."),
            )
        };
        let (day, reminder) = text.split_once('|').ok_or_else(invalid)?;
        let day = NaiveDate::parse_from_str(day.trim(), "%Y-%m-%d").map_err(|_| invalid())?;
        let reminder = reminder.trim();
        if reminder.is_empty() || reminder.len() > 240 || reminder.chars().any(char::is_control) {
            return Err(invalid());
        }
        if reminders.len() == 500 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Use up to 500 reminders.",
            ));
        }
        reminders.push((day, line, reminder));
    }
    reminders.sort_unstable();
    let mut dates = Vec::new();
    for (day, line, reminder) in reminders {
        dates.push(DueDate {
            label: reminder.into(),
            on: day.to_string(),
        });
        let _ = writeln!(report, "{day} · {reminder} (notes line {line})");
        facts.insert(format!("Reminder · {day} · {reminder}"), day.to_string());
    }
    let _ = writeln!(
        report,
        "\nCalendar SHA-256: {}\nNotes SHA-256: {}",
        ArtifactId::of(calendar),
        ArtifactId::of(notes)
    );
    Ok(Review {
        text: report,
        facts,
        dates,
    })
}
