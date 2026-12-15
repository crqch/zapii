use std::collections::HashSet;

use scraper::{Html, Selector};

use crate::api::client::ApiError;
use crate::api::models::{
    CourseListItem, FilterData, GroupJson, PrototypeBootstrap, SemesterRef, TimetableCourseEntry,
    TimetablePage,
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
    let timetable_data_raw = extract_script_text(&doc, "#timetable-data");

    let mut groups: Vec<GroupJson> = Vec::new();
    if let Some(ref raw) = timetable_data_raw {
        if let Ok(items) = serde_json::from_str::<Vec<serde_json::Value>>(raw) {
            for val in items {
                match serde_json::from_value::<GroupJson>(val) {
                    Ok(mut g) => {
                        // On /timetable/ and /timetable/semester/<id>/, student_timetable_data
                        // returns RecordStatus.ENROLLED groups without setting `is_enrolled = True`.
                        g.is_enrolled = true;
                        groups.push(g);
                    }
                    Err(err) => {
                        tracing::warn!("Skipping malformed timetable group entry: {err}");
                    }
                }
            }
        } else {
            tracing::warn!("Failed to parse #timetable-data as JSON array");
        }
    }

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

    let mut semesters: Vec<SemesterRef> = Vec::new();
    let mut seen_sem_ids = HashSet::new();
    for sel_str in [
        "a.semester-link",
        r#".dropdown-menu a[href*="/timetable/semester/"]"#,
    ] {
        if let Ok(sel) = Selector::parse(sel_str) {
            for el in doc.select(&sel) {
                let Some(href) = el.value().attr("href") else {
                    continue;
                };
                if let Some(id) = extract_trailing_i64(href) {
                    if seen_sem_ids.insert(id) {
                        let name = clean_text(&el.text().collect::<String>());
                        semesters.push(SemesterRef { id, name });
                    }
                }
            }
        }
    }

    let has_course_table = Selector::parse("#enr-schedule-listByCourse")
        .ok()
        .map(|s| doc.select(&s).next().is_some())
        .unwrap_or(false);

    if timetable_data_raw.is_none()
        && !has_course_table
        && current_semester.is_none()
        && semesters.is_empty()
    {
        return Err(ApiError::Parse(
            "Missing #timetable-data and timetable content on page".to_string(),
        ));
    }

    let mut total_ects = None;
    if let Ok(sel) = Selector::parse("#enr-schedule-listByCourse tfoot td.ects") {
        if let Some(el) = doc.select(&sel).next() {
            let raw = clean_text(&el.text().collect::<String>());
            total_ects = raw.parse::<i32>().ok();
        }
    }

    let mut courses = Vec::new();
    if let (Ok(row_sel), Ok(link_sel), Ok(ects_sel)) = (
        Selector::parse("#enr-schedule-listByCourse tbody tr.courseHeader"),
        Selector::parse("td.name a"),
        Selector::parse("td.ects"),
    ) {
        for row in doc.select(&row_sel) {
            let link = row.select(&link_sel).next();
            let name = link
                .map(|a| clean_text(&a.text().collect::<String>()))
                .unwrap_or_default();
            let slug = link
                .and_then(|a| a.value().attr("href"))
                .and_then(|href| {
                    href.trim()
                        .trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or_default()
                .to_string();
            let points = row
                .select(&ects_sel)
                .next()
                .map(|td| clean_text(&td.text().collect::<String>()))
                .and_then(|raw| raw.parse::<i32>().ok());
            if !name.is_empty() || !slug.is_empty() {
                courses.push(TimetableCourseEntry { name, slug, points });
            }
        }
    }

    if courses.is_empty() {
        let mut seen = HashSet::new();
        for g in &groups {
            let slug = g.course.slug().unwrap_or_default().to_string();
            let key = if slug.is_empty() {
                g.course.name.clone()
            } else {
                slug.clone()
            };
            if seen.insert(key) {
                courses.push(TimetableCourseEntry {
                    name: g.course.name.clone(),
                    slug,
                    points: None,
                });
            }
        }
    }

    if total_ects.is_none() && courses.iter().any(|c| c.points.is_some()) {
        total_ects = Some(courses.iter().filter_map(|c| c.points).sum());
    }

    Ok(TimetablePage {
        current_semester,
        semesters,
        groups,
        total_ects,
        courses,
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
    let trimmed = href.trim();
    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    without_query
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .and_then(|s| s.trim().parse::<i64>().ok())
}

pub fn clean_text(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}
