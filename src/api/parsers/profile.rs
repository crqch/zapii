use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, Utc, Weekday};
use chrono_tz::Europe::Warsaw;
use scraper::{Html, Selector};

use crate::api::models::{GroupOpeningTime, StudentProfile};
use crate::api::parsers::prototype::{clean_text, extract_trailing_i64};

pub fn parse_profile_html(html: &str, reference_year: Option<i32>) -> StudentProfile {
    let doc = Html::parse_document(html);
    let mut profile = StudentProfile {
        fetched_at: Some(Utc::now()),
        ..Default::default()
    };

    let ref_year = reference_year.unwrap_or_else(|| Utc::now().year());

    let Ok(tr_sel) = Selector::parse("table.table-infobox tr") else {
        return profile;
    };
    let th_sel = Selector::parse("th").unwrap();
    let td_sel = Selector::parse("td").unwrap();
    let course_li_sel = Selector::parse("ul.voted-courses > li").unwrap();
    let a_sel = Selector::parse("a").unwrap();
    let group_li_sel = Selector::parse("ul.classes-list li a").unwrap();

    // First pass: capture simple key-value rows (including current_semester before date parsing).
    let rows: Vec<_> = doc.select(&tr_sel).collect();
    for tr in &rows {
        let Some(th) = tr.select(&th_sel).next() else {
            continue;
        };
        let Some(td) = tr.select(&td_sel).next() else {
            continue;
        };
        let label = clean_text(&th.text().collect::<String>());
        let value = clean_text(&td.text().collect::<String>());
        match label.as_str() {
            "Login" => profile.username = value,
            "Adres e-mail" | "E-mail" => profile.email = value,
            "Punkty ECTS uzyskane do końca poprzedniego semestru" => {
                profile.prev_ects = value.parse::<i32>().ok();
            }
            "Program" => profile.program = (!value.is_empty()).then_some(value),
            "Semestr studiów" => profile.study_semester = (!value.is_empty()).then_some(value),
            "Aktualny semestr" => profile.current_semester = (!value.is_empty()).then_some(value),
            _ => {}
        }
    }

    let sem_hint = profile.current_semester.as_deref();
    let mut pending_group_opening: Option<DateTime<Utc>> = None;

    for tr in rows {
        if let Some(open_dt) = pending_group_opening.take() {
            for course_li in tr.select(&course_li_sel) {
                let first_link = course_li.select(&a_sel).next();
                let course_name = first_link
                    .map(|a| clean_text(&a.text().collect::<String>()))
                    .unwrap_or_default();
                let course_slug = first_link
                    .and_then(|a| a.value().attr("href"))
                    .and_then(|href| href.trim_end_matches('/').rsplit('/').next())
                    .map(ToString::to_string);

                for g_link in course_li.select(&group_li_sel) {
                    let Some(href) = g_link.value().attr("href") else {
                        continue;
                    };
                    if let Some(group_id) = extract_trailing_i64(href) {
                        let group_label = clean_text(&g_link.text().collect::<String>());
                        profile.group_opening_times.push(GroupOpeningTime {
                            group_id,
                            course_name: course_name.clone(),
                            course_slug: course_slug.clone(),
                            group_label,
                            opening_time: open_dt,
                        });
                    }
                }
            }
            continue;
        }

        let Some(th) = tr.select(&th_sel).next() else {
            continue;
        };
        let Some(td) = tr.select(&td_sel).next() else {
            continue;
        };
        let label = clean_text(&th.text().collect::<String>());
        let value = clean_text(&td.text().collect::<String>());
        match label.as_str() {
            "Zniesienie limitu 35 ECTS" => {
                profile.ects_limit_abolition = parse_zapisy_datetime(&value, sem_hint, ref_year);
            }
            "Koniec wypisów" => {
                profile.records_ending = parse_zapisy_datetime(&value, sem_hint, ref_year);
            }
            "Koniec zapisów" => {
                profile.records_closing = parse_zapisy_datetime(&value, sem_hint, ref_year);
            }
            "Czas T0" => {
                profile.t0_time = parse_zapisy_datetime(&value, sem_hint, ref_year);
            }
            "Czas:" => {
                pending_group_opening = parse_zapisy_datetime(&value, sem_hint, ref_year);
            }
            _ => {}
        }
    }

    profile
}

/// Parses Django's `l j E G:i` datetime strings (English or Polish, no year) into UTC,
/// inferring year from semester string + weekday consistency in Europe/Warsaw.
pub fn parse_zapisy_datetime(
    raw: &str,
    semester_hint: Option<&str>,
    reference_year: i32,
) -> Option<DateTime<Utc>> {
    let cleaned = clean_text(raw);
    if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("none") || cleaned == "-" {
        return None;
    }

    // 1. Try explicit ISO / numeric formats with year first.
    if let Ok(dt) = DateTime::parse_from_rfc3339(&cleaned) {
        return Some(dt.with_timezone(&Utc));
    }
    for fmt in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%d.%m.%Y %H:%M"] {
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(&cleaned, fmt) {
            return naive
                .and_local_timezone(Warsaw)
                .earliest()
                .map(|d| d.with_timezone(&Utc));
        }
    }

    // 2. Tokenize `<Weekday> <Day> <Month> <Hour>:<Minute>` (or without weekday).
    let tokens: Vec<String> = cleaned
        .split_whitespace()
        .map(|s| s.trim_matches(',').trim_matches('·').to_string())
        .filter(|s| !s.is_empty())
        .collect();

    if tokens.len() < 3 {
        return None;
    }

    let time_tok = tokens.last()?;
    let (hour, minute) = parse_hm(time_tok)?;

    let mut idx = 0usize;
    let weekday_opt = parse_weekday(&tokens[0]);
    if weekday_opt.is_some() {
        idx = 1;
    }

    if idx + 1 >= tokens.len() - 1 {
        return None;
    }
    let day: u32 = tokens[idx].parse().ok()?;
    let month: u32 = parse_month(&tokens[idx + 1])?;

    let candidate_years = infer_candidate_years(semester_hint, month, reference_year);
    let chosen_year = if let Some(expected_wd) = weekday_opt {
        candidate_years
            .iter()
            .copied()
            .find(|&y| {
                NaiveDate::from_ymd_opt(y, month, day)
                    .map(|d| d.weekday() == expected_wd)
                    .unwrap_or(false)
            })
            .or_else(|| candidate_years.first().copied())?
    } else {
        *candidate_years.first()?
    };

    let date = NaiveDate::from_ymd_opt(chosen_year, month, day)?;
    let time = NaiveTime::from_hms_opt(hour, minute, 0)?;
    date.and_time(time)
        .and_local_timezone(Warsaw)
        .earliest()
        .map(|d| d.with_timezone(&Utc))
}

fn parse_hm(tok: &str) -> Option<(u32, u32)> {
    let (h, m) = tok.split_once(':')?;
    let hour = h.parse::<u32>().ok()?;
    let minute = m.parse::<u32>().ok()?;
    if hour < 24 && minute < 60 {
        Some((hour, minute))
    } else {
        None
    }
}

fn infer_candidate_years(semester_hint: Option<&str>, month: u32, reference_year: i32) -> Vec<i32> {
    if let Some(hint) = semester_hint {
        // Examples: "2026/27 zimowy", "2026/27 letni", "2026/2027 winter"
        for tok in hint.split_whitespace() {
            if let Some((left, right)) = tok.split_once('/') {
                if let Ok(start_year) = left.parse::<i32>() {
                    let end_year = if right.len() == 2 {
                        let century = (start_year / 100) * 100;
                        let two = right.parse::<i32>().unwrap_or((start_year + 1) % 100);
                        century + two
                    } else {
                        right.parse::<i32>().unwrap_or(start_year + 1)
                    };
                    let lower = hint.to_ascii_lowercase();
                    if lower.contains("zimow") || lower.contains("winter") {
                        return if month >= 8 {
                            vec![start_year, end_year, start_year - 1]
                        } else {
                            vec![end_year, start_year, end_year + 1]
                        };
                    }
                    if lower.contains("letn")
                        || lower.contains("summer")
                        || lower.contains("spring")
                    {
                        return vec![end_year, start_year, end_year + 1];
                    }
                    return vec![start_year, end_year, start_year - 1, end_year + 1];
                }
            } else if let Ok(y) = tok.parse::<i32>() {
                if (2000..=2100).contains(&y) {
                    return vec![y, y + 1, y - 1];
                }
            }
        }
    }
    vec![reference_year, reference_year + 1, reference_year - 1]
}

fn parse_weekday(tok: &str) -> Option<Weekday> {
    match tok.to_ascii_lowercase().as_str() {
        "monday" | "mon" | "poniedziałek" | "poniedzialek" | "pn" => Some(Weekday::Mon),
        "tuesday" | "tue" | "wtorek" | "wt" => Some(Weekday::Tue),
        "wednesday" | "wed" | "środa" | "sroda" | "śr" | "sr" => Some(Weekday::Wed),
        "thursday" | "thu" | "czwartek" | "cz" => Some(Weekday::Thu),
        "friday" | "fri" | "piątek" | "piatek" | "pt" => Some(Weekday::Fri),
        "saturday" | "sat" | "sobota" | "sb" => Some(Weekday::Sat),
        "sunday" | "sun" | "niedziela" | "nd" => Some(Weekday::Sun),
        _ => None,
    }
}

fn parse_month(tok: &str) -> Option<u32> {
    match tok.to_ascii_lowercase().as_str() {
        "january" | "jan" | "styczeń" | "styczen" | "stycznia" => Some(1),
        "february" | "feb" | "luty" | "lutego" => Some(2),
        "march" | "mar" | "marzec" | "marca" => Some(3),
        "april" | "apr" | "kwiecień" | "kwiecien" | "kwietnia" => Some(4),
        "may" | "maj" | "maja" => Some(5),
        "june" | "jun" | "czerwiec" | "czerwca" => Some(6),
        "july" | "jul" | "lipiec" | "lipca" => Some(7),
        "august" | "aug" | "sierpień" | "sierpien" | "sierpnia" => Some(8),
        "september" | "sep" | "sept" | "wrzesień" | "wrzesien" | "września" | "wrzesnia" => {
            Some(9)
        }
        "october" | "oct" | "październik" | "pazdziernik" | "października" | "pazdziernika" => {
            Some(10)
        }
        "november" | "nov" | "listopad" | "listopada" => Some(11),
        "december" | "dec" | "grudzień" | "grudzien" | "grudnia" => Some(12),
        _ => None,
    }
}
