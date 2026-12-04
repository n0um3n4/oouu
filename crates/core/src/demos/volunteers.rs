use std::collections::{BTreeMap, BTreeSet};
use std::io;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::schedule::{self, Interval};
use super::{Source, Task, invalid};

const MAX_ROWS: usize = 64;
pub(super) struct Volunteers;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShiftRow {
    shift: String,
    title: String,
    date: String,
    start: String,
    end: String,
    places: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Signup {
    volunteer_id: String,
    name: String,
    shift: String,
}

struct Located<T> {
    row: T,
    line: u64,
}

struct Shift {
    row: ShiftRow,
    interval: Interval,
    volunteers: Vec<String>,
}

pub(super) struct EventInputs<'a> {
    shifts: BTreeMap<String, Shift>,
    signups: Vec<Located<Signup>>,
    signups_file: &'a str,
}

pub(super) struct VerifiedRoster<'a> {
    shifts: BTreeMap<String, Shift>,
    review: Vec<Value>,
    signups_file: &'a str,
}

impl Task for Volunteers {
    type Read<'input> = EventInputs<'input>;
    type Verified<'input> = VerifiedRoster<'input>;

    fn read<'a>(inputs: &[Source<'a>]) -> io::Result<Self::Read<'a>> {
        let [shifts_file, signups_file] = inputs else {
            return Err(invalid("expected shift and signup tables"));
        };
        let mut shifts = BTreeMap::new();
        for Located { row, .. } in records::<ShiftRow>(shifts_file.text)? {
            let interval = Interval::new(
                schedule::date(&row.date)?,
                schedule::clock(&row.start)?,
                schedule::clock(&row.end)?,
            )?;
            if row.places == 0 || shifts.contains_key(&row.shift) {
                return Err(invalid("shift must have unique ID and positive capacity"));
            }
            shifts.insert(
                row.shift.clone(),
                Shift {
                    row,
                    interval,
                    volunteers: Vec::new(),
                },
            );
        }
        Ok(EventInputs {
            shifts,
            signups: records(signups_file.text)?,
            signups_file: signups_file.name,
        })
    }

    fn verify(mut input: Self::Read<'_>) -> io::Result<Self::Verified<'_>> {
        let mut seen = BTreeSet::new();
        let mut review = Vec::new();
        let mut valid = Vec::new();
        for signup in &input.signups {
            let row = &signup.row;
            if row.volunteer_id.trim().is_empty() || row.name.trim().is_empty() {
                return Err(invalid("signup must identify a volunteer"));
            }
            if !seen.insert((&row.volunteer_id, &row.shift)) {
                review.push(json!({"reason": "duplicate_signup", "lines": [signup.line]}));
            } else if let Some(shift) = input.shifts.get(&row.shift) {
                valid.push((signup, shift.interval));
            } else {
                review.push(json!({"reason": "unknown_shift", "lines": [signup.line]}));
            }
        }
        let mut disputed = BTreeSet::new();
        for (index, (one, interval)) in valid.iter().enumerate() {
            for (other, later) in valid.iter().skip(index + 1) {
                if one.row.volunteer_id == other.row.volunteer_id && interval.overlaps(*later) {
                    disputed.extend([one.line, other.line]);
                    review.push(
                        json!({"reason": "overlapping_shifts", "lines": [one.line, other.line]}),
                    );
                }
            }
        }
        for (signup, _) in valid {
            if !disputed.contains(&signup.line) {
                let shift = input
                    .shifts
                    .get_mut(&signup.row.shift)
                    .ok_or_else(|| invalid("accepted signup lost its shift"))?;
                shift.volunteers.push(signup.row.name.clone());
            }
        }
        Ok(VerifiedRoster {
            shifts: input.shifts,
            review,
            signups_file: input.signups_file,
        })
    }

    fn present(review: Self::Verified<'_>) -> Value {
        let mut roster = Vec::new();
        let mut openings = Vec::new();
        for shift in review.shifts.into_values() {
            let places_open = shift.row.places.saturating_sub(shift.volunteers.len());
            if places_open > 0 {
                openings.push(format!("{} needs {} more", shift.row.title, places_open));
            }
            roster.push(json!({
                "shift": shift.row.shift, "title": shift.row.title, "date": shift.row.date,
                "start": shift.row.start, "end": shift.row.end, "volunteers": shift.volunteers,
                "unfilled": places_open, "over_capacity": shift.volunteers.len() > shift.row.places,
            }));
        }
        let reminder = if openings.is_empty() {
            "Please review the proposed roster.".to_owned()
        } else {
            format!(
                "Please review the proposed roster. {}.",
                openings.join(". ")
            )
        };
        json!({
            "roster": roster, "review": review.review, "signup_source": review.signups_file,
            "reminder_draft": reminder,
        })
    }
}

fn records<T: DeserializeOwned>(text: &str) -> io::Result<Vec<Located<T>>> {
    let mut csv = csv::Reader::from_reader(text.as_bytes());
    let headers = csv.headers()?.clone();
    let mut output = Vec::new();
    for record in csv.records() {
        if output.len() >= MAX_ROWS {
            return Err(invalid("volunteer table exceeds row limit"));
        }
        let record = record?;
        let line = record
            .position()
            .ok_or_else(|| invalid("missing signup row position"))?
            .line();
        output.push(Located {
            row: record.deserialize(Some(&headers))?,
            line,
        });
    }
    Ok(output)
}
