use scraper::{Html, Selector};

use crate::api::client::ApiError;
use crate::api::models::{
    CourseListItem, FilterData, GroupJson, PrototypeBootstrap, SemesterRef, TimetablePage,
};

pub fn parse_prototype_html(html: &str) -> Result<PrototypeBootstrap, ApiError> {
    let doc = Html::parse_document(html);

    let groups_raw = extract_script_text(&doc, "#timetable-data")
        .ok_or_else(|| ApiError::Parse("Missing #timetable-data script tag".to_string()))?;
    let courses_raw = extract_script_text(&doc, "#courses-list")
        .ok_or_else(|| ApiError::Parse("Missing #courses-list script tag".to_string()))?;
    let filters_raw = extract_script_text(&doc, "#filters-data")
        .ok_or_else(|| ApiError::Parse("Missing #filters-data script tag".to_string()))?;

    let groups: Vec<GroupJson> = serde_json::from_str(&groups_raw)?;
    let courses: Vec<CourseListItem> = serde_json::from_str(&courses_raw)?;
    let filters: FilterData = serde_json::from_str(&filters_raw)?;

    Ok(PrototypeBootstrap {
        groups,
        courses,
        filters,
    })
}

pub fn parse_timetable_html(html: &str) -> Result<TimetablePage, ApiError> {
    let doc = Html::parse_document(html);
    let groups_raw = extract_script_text(&doc, "#timetable-data")
        .ok_or_else(|| ApiError::Parse("Missing #timetable-data on timetable page".to_string()))?;
    let groups: Vec<GroupJson> = serde_json::from_str(&groups_raw)?;

    let mut current_semester = None;
    if let Ok(sel) = Selector::parse(".dropdown button[disabled] strong") {
        if let Some(el) = doc.select(&sel).next() {
            let txt = clean_text(&el.text().collect::<String>());
            let stripped = txt
                .strip_prefix("Semestr ")
                .or_else(|| txt.strip_prefix("Semester "))
                .unwrap_or(&txt)
                .trim()
                .to_string();
            if !stripped.is_empty() {
                current_semester = Some(stripped);
            }
        }
    }

    let mut semesters = Vec::new();
    if let Ok(sel) = Selector::parse("a.semester-link") {
        for el in doc.select(&sel) {
            let Some(href) = el.value().attr("href") else {
                continue;
            };
            if let Some(id) = extract_trailing_i64(href) {
                let name = clean_text(&el.text().collect::<String>());
                semesters.push(SemesterRef { id, name });
            }
        }
    }

    let mut total_ects = None;
    if let Ok(sel) = Selector::parse("#enr-schedule-listByCourse tfoot td.ects") {
        if let Some(el) = doc.select(&sel).next() {
            let raw = clean_text(&el.text().collect::<String>());
            total_ects = raw.parse::<i32>().ok();
        }
    }

    Ok(TimetablePage {
        current_semester,
        semesters,
        groups,
        total_ects,
    })
}

fn extract_script_text(doc: &Html, selector: &str) -> Option<String> {
    let sel = Selector::parse(selector).ok()?;
    let el = doc.select(&sel).next()?;
    let text: String = el.text().collect();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn extract_trailing_i64(href: &str) -> Option<i64> {
    href.trim_end_matches('/')
        .rsplit('/')
        .next()
        .and_then(|s| s.parse::<i64>().ok())
}

pub fn clean_text(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}
