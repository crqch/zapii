use chrono::{Datelike, Duration, NaiveDate, NaiveTime, Utc, Weekday};

use crate::api::models::GroupJson;

/// Generates an RFC 5545 iCalendar (`.ics`) document for the supplied groups
/// using weekly recurring events in `Europe/Warsaw`.
pub fn groups_to_ics(groups: &[GroupJson], reference_date: Option<NaiveDate>) -> String {
    let base_date = reference_date.unwrap_or_else(|| Utc::now().date_naive());
    let monday = base_date - Duration::days(base_date.weekday().num_days_from_monday() as i64);

    let mut out = String::new();
    out.push_str("BEGIN:VCALENDAR\r\n");
    out.push_str("VERSION:2.0\r\n");
    out.push_str("PRODID:-//zapii//Zapisy II UWr Client//EN\r\n");
    out.push_str("CALSCALE:GREGORIAN\r\n");

    let dtstamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();

    for g in groups {
        for (idx, term) in g.term.iter().enumerate() {
            let offset_days = i64::from(term.day_of_week.saturating_sub(1).min(6));
            let date = monday + Duration::days(offset_days);
            let start = term
                .start_naive()
                .unwrap_or_else(|| NaiveTime::from_hms_opt(8, 0, 0).unwrap());
            let end = term
                .end_naive()
                .unwrap_or_else(|| NaiveTime::from_hms_opt(10, 0, 0).unwrap());
            let rrule_day = ical_weekday(date.weekday());

            let summary = escape_ics(&format!("{} ({})", g.course.name, g.group_type));
            let location = if term.classrooms.is_empty() {
                "Instytut Informatyki UWr".to_string()
            } else {
                escape_ics(&format!(
                    "Sala {}, Instytut Informatyki UWr",
                    term.classrooms
                ))
            };
            let description = escape_ics(&format!("Teacher: {}", g.teacher.name));

            out.push_str("BEGIN:VEVENT\r\n");
            out.push_str(&format!(
                "UID:zapii-group-{}-{}@zapisy.ii.uni.wroc.pl\r\n",
                g.id, idx
            ));
            out.push_str(&format!("DTSTAMP:{dtstamp}\r\n"));
            out.push_str(&format!(
                "DTSTART;TZID=Europe/Warsaw:{}T{}\r\n",
                date.format("%Y%m%d"),
                start.format("%H%M%S")
            ));
            out.push_str(&format!(
                "DTEND;TZID=Europe/Warsaw:{}T{}\r\n",
                date.format("%Y%m%d"),
                end.format("%H%M%S")
            ));
            out.push_str(&format!("RRULE:FREQ=WEEKLY;BYDAY={rrule_day}\r\n"));
            out.push_str(&format!("SUMMARY:{summary}\r\n"));
            out.push_str(&format!("LOCATION:{location}\r\n"));
            out.push_str(&format!("DESCRIPTION:{description}\r\n"));
            out.push_str("END:VEVENT\r\n");
        }
    }

    out.push_str("END:VCALENDAR\r\n");
    out
}

pub fn groups_to_csv(groups: &[GroupJson]) -> String {
    let mut out = String::from("GroupId,Course,Type,Teacher,Day,Start,End,Rooms,Status\n");
    for g in groups {
        let status = if g.is_enrolled {
            "enrolled"
        } else if g.is_enqueued {
            "enqueued"
        } else if g.is_pinned {
            "pinned"
        } else {
            "other"
        };
        for t in &g.term {
            out.push_str(&format!(
                "{},\"{}\",\"{}\",\"{}\",{},{},{},\"{}\",{}\n",
                g.id,
                g.course.name.replace('"', "\"\""),
                g.group_type.replace('"', "\"\""),
                g.teacher.name.replace('"', "\"\""),
                t.day_of_week,
                t.start_time,
                t.end_time,
                t.classrooms.replace('"', "\"\""),
                status
            ));
        }
    }
    out
}

fn ical_weekday(wd: Weekday) -> &'static str {
    match wd {
        Weekday::Mon => "MO",
        Weekday::Tue => "TU",
        Weekday::Wed => "WE",
        Weekday::Thu => "TH",
        Weekday::Fri => "FR",
        Weekday::Sat => "SA",
        Weekday::Sun => "SU",
    }
}

fn escape_ics(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\n', "\\n")
}
