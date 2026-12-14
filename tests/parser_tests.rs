use chrono::{Datelike, NaiveDate, Timelike};
use chrono_tz::Europe::Warsaw;
use zapii::api::export::groups_to_ics;
use zapii::api::parsers::{
    course::parse_course_detail_html,
    group::parse_group_roster_html,
    news::parse_news_html,
    profile::{parse_profile_html, parse_zapisy_datetime},
    prototype::parse_prototype_html,
};

#[test]
fn parses_prototype_bootstrap_and_null_flags() {
    let html = include_str!("fixtures/prototype.html");
    let boot = parse_prototype_html(html).expect("parse prototype fixture");
    assert_eq!(boot.groups.len(), 2);
    assert_eq!(boot.courses.len(), 2);
    assert_eq!(boot.filters.all_effects.len(), 2);
    assert_eq!(boot.filters.owner_name(12).as_deref(), Some("Anna Nowak"));

    let g1 = &boot.groups[0];
    assert_eq!(g1.id, 1001);
    assert!(g1.is_enrolled);
    assert_eq!(g1.total_limit(), 22);
    assert_eq!(g1.course.slug(), Some("aisd-26z"));

    // Verify `can_enqueue: null` in JSON does not fail deserialization.
    let g2 = &boot.groups[1];
    assert!(g2.auto_enrollment);
    assert!(!g2.can_enqueue);
    assert!(g2.is_pinned);
}

#[test]
fn parses_profile_in_english_and_polish_with_year_inference() {
    let en_html = include_str!("fixtures/profile_en.html");
    let p_en = parse_profile_html(en_html, Some(2026));
    assert_eq!(p_en.username, "jan.student");
    assert_eq!(p_en.prev_ects, Some(120));
    assert_eq!(p_en.current_semester.as_deref(), Some("2026/27 zimowy"));
    assert_eq!(p_en.group_opening_times.len(), 1);
    assert_eq!(p_en.group_opening_times[0].group_id, 2001);

    let t0_en = p_en.t0_time.expect("t0 parsed").with_timezone(&Warsaw);
    assert_eq!((t0_en.year(), t0_en.month(), t0_en.day()), (2026, 9, 30));
    assert_eq!((t0_en.hour(), t0_en.minute()), (12, 0));

    let pl_html = include_str!("fixtures/profile_pl.html");
    let p_pl = parse_profile_html(pl_html, Some(2026));
    assert_eq!(p_pl.username, "ania.student");
    assert_eq!(p_pl.group_opening_times[0].group_id, 3001);

    let got_pl = p_pl.group_opening_times[0]
        .opening_time
        .with_timezone(&Warsaw);
    assert_eq!((got_pl.year(), got_pl.month(), got_pl.day()), (2026, 9, 28));
    assert_eq!((got_pl.hour(), got_pl.minute()), (10, 0));

    // Dec/Jan wraparound check: 2026/27 zimowy -> Jan 2027
    let jan_dt = parse_zapisy_datetime(
        "poniedziałek 18 stycznia 9:15",
        Some("2026/27 zimowy"),
        2026,
    )
    .expect("jan wraparound")
    .with_timezone(&Warsaw);
    assert_eq!((jan_dt.year(), jan_dt.month(), jan_dt.day()), (2027, 1, 18));
}

#[test]
fn parses_course_detail_roster_news_and_exports_ics() {
    let course_html = include_str!("fixtures/course_detail.html");
    let detail = parse_course_detail_html("aisd-26z", course_html);
    assert_eq!(detail.name, "Algorytmy i struktury danych");
    assert_eq!(detail.points, Some(7));
    assert_eq!(detail.has_exam, Some(true));
    assert_eq!(detail.recommended_for_first_year, Some(false));
    assert_eq!(detail.groups_extra.len(), 1);
    assert_eq!(detail.groups_extra[0].group_id, 1001);
    assert_eq!(detail.groups_extra[0].num_enqueued, 4);
    assert_eq!(detail.groups_extra[0].priority, Some(8));

    let roster_html = include_str!("fixtures/group_roster.html");
    let roster = parse_group_roster_html(1001, roster_html);
    assert_eq!(roster.enrolled.len(), 1);
    assert_eq!(roster.enrolled[0].full_name(), "Alicja Kowalska");
    assert_eq!(roster.queued.len(), 2);
    assert_eq!(roster.queued[1].album, "330003");

    let news_html = include_str!("fixtures/news.html");
    let news = parse_news_html(news_html, 1);
    assert_eq!(news.items.len(), 1);
    assert_eq!(news.items[0].id, 55);
    assert!(!news.has_prev);
    assert!(news.has_next);

    let boot = parse_prototype_html(include_str!("fixtures/prototype.html")).unwrap();
    let ics = groups_to_ics(&boot.groups, NaiveDate::from_ymd_opt(2026, 10, 5));
    assert!(ics.contains("BEGIN:VCALENDAR"));
    assert!(ics.contains("DTSTART;TZID=Europe/Warsaw:20261005T101500"));
    assert!(ics.contains("RRULE:FREQ=WEEKLY;BYDAY=MO"));
    assert!(ics.contains("END:VCALENDAR"));
}
