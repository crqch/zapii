use scraper::{ElementRef, Html, Selector};

use crate::api::models::{GroupRoster, StudentRosterEntry};
use crate::api::parsers::prototype::{clean_text, extract_trailing_i64};

pub fn parse_group_roster_html(group_id: i64, html: &str) -> GroupRoster {
    let doc = Html::parse_document(html);
    let mut roster = GroupRoster {
        group_id,
        ..Default::default()
    };

    if let Ok(sel) = Selector::parse("header h1") {
        if let Some(el) = doc.select(&sel).next() {
            roster.course_name = clean_text(&el.text().collect::<String>());
        }
    }
    if let Ok(sel) = Selector::parse("header h4") {
        if let Some(el) = doc.select(&sel).next() {
            roster.group_title = clean_text(&el.text().collect::<String>());
        }
    }
    if let Ok(sel) = Selector::parse("header h6") {
        if let Some(el) = doc.select(&sel).next() {
            roster.terms_text = clean_text(&el.text().collect::<String>());
        }
    }

    if let Ok(sec_sel) = Selector::parse("div.table-responsive-sm") {
        let p_sel = Selector::parse("p").unwrap();
        let mut sections = doc.select(&sec_sel);

        if let Some(enrolled_sec) = sections.next() {
            if let Some(p) = enrolled_sec.select(&p_sel).next() {
                roster.limit_summary = clean_text(&p.text().collect::<String>());
            }
            roster.enrolled = parse_students_table(enrolled_sec);
        }

        if let Some(queued_sec) = sections.next() {
            roster.queued = parse_students_table(queued_sec);
        }
    }

    roster
}

fn parse_students_table(section: ElementRef<'_>) -> Vec<StudentRosterEntry> {
    let row_sel = Selector::parse("table tbody tr").unwrap();
    let td_sel = Selector::parse("td").unwrap();
    let a_sel = Selector::parse("a").unwrap();
    let badge_sel = Selector::parse("span.badge").unwrap();

    let mut out = Vec::new();
    for tr in section.select(&row_sel) {
        let tds: Vec<_> = tr.select(&td_sel).collect();
        if tds.len() < 5 {
            continue;
        }
        let first_name = clean_text(&tds[0].text().collect::<String>());
        let last_name = clean_text(&tds[1].text().collect::<String>());
        let user_id = tds[0]
            .select(&a_sel)
            .next()
            .and_then(|a| a.value().attr("href"))
            .and_then(extract_trailing_i64);
        let album = clean_text(&tds[2].text().collect::<String>());
        let program = clean_text(&tds[3].text().collect::<String>());
        let study_semester = clean_text(&tds[4].text().collect::<String>());
        let badges = tds
            .get(5)
            .map(|td| {
                td.select(&badge_sel)
                    .map(|b| clean_text(&b.text().collect::<String>()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        out.push(StudentRosterEntry {
            first_name,
            last_name,
            user_id,
            album,
            program,
            study_semester,
            badges,
        });
    }
    out
}
