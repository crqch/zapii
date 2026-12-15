use scraper::{Html, Selector};

use crate::api::models::{CourseDetail, CourseGroupExtra};
use crate::api::parsers::prototype::{clean_text, extract_trailing_i64};

pub fn parse_course_detail_html(slug: &str, html: &str) -> CourseDetail {
    let doc = Html::parse_document(html);
    let mut detail = CourseDetail {
        slug: slug.to_string(),
        ..Default::default()
    };

    if let Ok(h1_sel) = Selector::parse("h1") {
        if let Some(h1) = doc.select(&h1_sel).next() {
            let small_sel = Selector::parse("small").unwrap();
            let small_txt = h1
                .select(&small_sel)
                .next()
                .map(|s| clean_text(&s.text().collect::<String>()))
                .unwrap_or_default();
            let full = clean_text(&h1.text().collect::<String>());
            if !small_txt.is_empty() {
                detail.semester_short = Some(small_txt.clone());
                detail.name = full
                    .strip_suffix(&small_txt)
                    .unwrap_or(&full)
                    .trim()
                    .to_string();
            } else {
                detail.name = full;
            }
        }
    }

    if let Ok(tr_sel) = Selector::parse("table.table-infobox tbody tr") {
        let th_sel = Selector::parse("th").unwrap();
        let td_sel = Selector::parse("td").unwrap();
        let li_sel = Selector::parse("li").unwrap();

        for tr in doc.select(&tr_sel) {
            let Some(th) = tr.select(&th_sel).next() else {
                continue;
            };
            let Some(td) = tr.select(&td_sel).next() else {
                continue;
            };
            let label = clean_text(&th.text().collect::<String>());
            let value = clean_text(&td.text().collect::<String>());

            match label.as_str() {
                "Język wykładowy" | "Language" | "Lecture language" => {
                    detail.language = (!value.is_empty()).then_some(value);
                }
                "Opiekun" | "Coordinator" | "Owner" => {
                    detail.owner = (!value.is_empty()).then_some(value);
                }
                "Liczba godzin" | "Hours" | "Number of hours" => {
                    let parts: Vec<String> = td
                        .select(&li_sel)
                        .map(|li| clean_text(&li.text().collect::<String>()))
                        .filter(|s| !s.is_empty())
                        .collect();
                    detail.hours = if parts.is_empty() {
                        (!value.is_empty()).then_some(value)
                    } else {
                        Some(parts.join(" + "))
                    };
                }
                "Rodzaj" | "Type" | "Course type" => {
                    detail.course_type = (!value.is_empty()).then_some(value);
                }
                "ECTS" => detail.points = value.parse::<i32>().ok(),
                "Polecany dla I roku" | "Recommended for first year" => {
                    detail.recommended_for_first_year = parse_yes_no(&value);
                }
                "Egzamin" | "Exam" => {
                    detail.has_exam = parse_yes_no(&value);
                }
                "Tagi" | "Tags" => {
                    let items: Vec<String> = td
                        .select(&li_sel)
                        .map(|li| clean_text(&li.text().collect::<String>()))
                        .filter(|s| !s.is_empty())
                        .collect();
                    detail.tags = if !items.is_empty() {
                        items
                    } else {
                        value
                            .split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(ToString::to_string)
                            .collect()
                    };
                }
                "Grupy efektów kształcenia" | "Learning outcomes" | "Effects" => {
                    let items: Vec<String> = td
                        .select(&li_sel)
                        .map(|li| clean_text(&li.text().collect::<String>()))
                        .filter(|s| !s.is_empty())
                        .collect();
                    detail.effects = if !items.is_empty() {
                        items
                    } else {
                        value
                            .split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(ToString::to_string)
                            .collect()
                    };
                }
                _ => {}
            }
        }
    }

    if let Ok(desc_sel) = Selector::parse("div.description") {
        if let Some(desc) = doc.select(&desc_sel).next() {
            let raw = clean_text(&desc.text().collect::<String>());
            let trimmed = raw
                .strip_prefix("Opis przedmiotu:")
                .unwrap_or(&raw)
                .trim()
                .to_string();
            detail.description = trimmed;
        }
    }

    // Parse per-group queue counts & current priority from groups_section.html tables.
    if let Ok(row_sel) = Selector::parse("div.tutorial table tbody tr") {
        let td_sel = Selector::parse("td").unwrap();
        let a_sel = Selector::parse("a").unwrap();
        let inp_sel = Selector::parse(r#"input[name="group_id"]"#).unwrap();
        let prio_sel = Selector::parse(r#"select[name="priority"] option[selected]"#).unwrap();
        let form_sel = Selector::parse("form").unwrap();

        for row in doc.select(&row_sel) {
            let tds: Vec<_> = row.select(&td_sel).collect();
            if tds.len() < 5 {
                continue;
            }
            let group_id = row
                .select(&inp_sel)
                .next()
                .and_then(|el| el.value().attr("value"))
                .and_then(|v| v.parse::<i64>().ok())
                .or_else(|| {
                    row.select(&a_sel)
                        .filter_map(|a| a.value().attr("href"))
                        .find(|href| href.contains("/courses/group/"))
                        .and_then(extract_trailing_i64)
                });

            let Some(group_id) = group_id else {
                continue;
            };

            let num_enrolled = clean_text(&tds[3].text().collect::<String>())
                .parse::<i32>()
                .unwrap_or(0);
            let num_enqueued = clean_text(&tds[4].text().collect::<String>())
                .parse::<i32>()
                .unwrap_or(0);

            let mut can_enqueue = false;
            let mut can_dequeue = false;
            for form in row.select(&form_sel) {
                let action = form.value().attr("action").unwrap_or("");
                if action.contains("enqueue") {
                    can_enqueue = true;
                } else if action.contains("dequeue") {
                    can_dequeue = true;
                }
            }

            let priority = row
                .select(&prio_sel)
                .next()
                .and_then(|opt| opt.value().attr("value"))
                .and_then(|v| v.parse::<u8>().ok());

            detail.groups_extra.push(CourseGroupExtra {
                group_id,
                num_enrolled,
                num_enqueued,
                priority,
                can_enqueue,
                can_dequeue,
            });
        }
    }

    detail
}

pub fn parse_django_messages(html: &str) -> Vec<String> {
    let doc = Html::parse_document(html);
    let Ok(sel) = Selector::parse("div.alert") else {
        return Vec::new();
    };
    doc.select(&sel)
        .map(|el| clean_text(&el.text().collect::<String>()))
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_yes_no(val: &str) -> Option<bool> {
    match val.trim().to_ascii_lowercase().as_str() {
        "tak" | "yes" | "true" => Some(true),
        "nie" | "no" | "false" => Some(false),
        _ => None,
    }
}
