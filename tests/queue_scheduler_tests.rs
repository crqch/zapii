use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use tokio::sync::watch;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use zapii::api::client::ZapisyClient;
use zapii::api::models::{
    CourseListItem, CourseRef, GroupJson, StudentProfile, TeacherRef, TermJson,
};
use zapii::auth::store::PersistedSession;
use zapii::config::{AuthMethod, AutomationConfig};
use zapii::queue::model::ValidationWarning;
use zapii::queue::scheduler::SchedulerClock;
use zapii::queue::validator::validate_queue;
use zapii::queue::{QueueManager, StageActionParams};
use zapii::storage::db::{ActionStatus, ActionType, Database, QueuedActionRecord, TriggerKind};

fn sample_group(id: i64, day: u8, start: &str, end: &str, enrolled: bool, auto: bool) -> GroupJson {
    GroupJson {
        id,
        limit: 20,
        extra: String::new(),
        auto_enrollment: auto,
        course: CourseRef {
            url: format!("/courses/c-{id}"),
            name: format!("Course {id}"),
            short_name: format!("C{id}"),
        },
        group_type: "ćwiczenia".into(),
        url: format!("/courses/group/{id}"),
        teacher: TeacherRef {
            id: Some(1),
            url: String::new(),
            name: "Teacher".into(),
        },
        num_enrolled: 10,
        term: vec![TermJson {
            day_of_week: day,
            start_time: start.into(),
            end_time: end.into(),
            classrooms: "105".into(),
        }],
        guaranteed_spots: Vec::new(),
        is_enrolled: enrolled,
        is_enqueued: false,
        is_pinned: false,
        can_enqueue: false,
        can_dequeue: enrolled,
        action_url: format!("/timetable/prototype/action/{id}/"),
        num_enqueued: None,
        priority: None,
    }
}

#[test]
fn preflight_validator_catches_ects_conflicts_auto_enroll_and_session_expiry() {
    let now = Utc::now();
    let mut groups_cache = HashMap::new();
    groups_cache.insert(1, sample_group(1, 1, "10:15:00", "12:00:00", true, false));
    groups_cache.insert(2, sample_group(2, 1, "11:00:00", "12:30:00", false, false)); // conflicts with 1
    groups_cache.insert(3, sample_group(3, 2, "10:15:00", "12:00:00", false, true)); // auto_enrollment

    let mut courses_cache = HashMap::new();
    courses_cache.insert(
        10,
        CourseListItem {
            id: 10,
            name: "Course 1".into(),
            course_type: None,
            recommended_for_first_year: false,
            owner: None,
            effects: vec![],
            tags: vec![],
            url: String::new(),
            slug: Some("c-1".into()),
            points: Some(30),
        },
    );
    courses_cache.insert(
        20,
        CourseListItem {
            id: 20,
            name: "Course 2".into(),
            course_type: None,
            recommended_for_first_year: false,
            owner: None,
            effects: vec![],
            tags: vec![],
            url: String::new(),
            slug: Some("c-2".into()),
            points: Some(8),
        },
    );

    let profile = StudentProfile {
        username: "jan".into(),
        ects_limit_abolition: Some(now + ChronoDuration::days(10)), // limit = 35
        ..Default::default()
    };

    let session = PersistedSession {
        sessionid: "s".into(),
        csrftoken: "c".into(),
        username: Some("jan".into()),
        auth_method: AuthMethod::Usos,
        obtained_at: now - ChronoDuration::days(13), // expires in 1 day
        last_verified_at: Some(now),
    };

    let actions = vec![
        QueuedActionRecord {
            id: 1,
            action_type: ActionType::Enqueue,
            group_id: 2,
            course_id: Some(20),
            course_name: "Course 2".into(),
            group_label: "g2".into(),
            priority: 8,
            chain_id: None,
            trigger: TriggerKind::AutoOpeningTime,
            resolved_target_time: Some(now + ChronoDuration::days(3)), // after session expiry!
            status: ActionStatus::Armed,
            attempts: 0,
            last_error: None,
            created_at: now,
            updated_at: now,
        },
        QueuedActionRecord {
            id: 2,
            action_type: ActionType::Enqueue,
            group_id: 3,
            course_id: None,
            course_name: "Course 3".into(),
            group_label: "g3".into(),
            priority: 5,
            chain_id: None,
            trigger: TriggerKind::AutoOpeningTime,
            resolved_target_time: None,
            status: ActionStatus::Armed,
            attempts: 0,
            last_error: None,
            created_at: now,
            updated_at: now,
        },
    ];

    let report = validate_queue(
        &actions,
        &groups_cache,
        &courses_cache,
        Some(&profile),
        Some(&session),
        now,
    );

    assert_eq!(report.current_ects, 30);
    assert_eq!(report.staged_added_ects, 8);
    assert_eq!(report.projected_total_ects, 38);
    assert_eq!(report.ects_limit, 35);
    assert!(report
        .warnings
        .iter()
        .any(|w| matches!(w, ValidationWarning::EctsLimitExceeded { .. })));
    assert!(report
        .warnings
        .iter()
        .any(|w| matches!(w, ValidationWarning::TimeConflict { .. })));
    assert!(report
        .warnings
        .iter()
        .any(|w| matches!(w, ValidationWarning::AutoEnrollmentGroup { group_id: 3 })));
    assert!(report
        .warnings
        .iter()
        .any(|w| matches!(w, ValidationWarning::SessionExpiresBeforeOpening { .. })));
    assert!(report
        .warnings
        .iter()
        .any(|w| matches!(w, ValidationWarning::MissingOpeningTime { group_id: 3 })));
}

struct Retry403Then204 {
    attempts: Arc<AtomicUsize>,
}

impl Respond for Retry403Then204 {
    fn respond(&self, _: &Request) -> ResponseTemplate {
        let n = self.attempts.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            ResponseTemplate::new(403).set_body_string("Not open yet")
        } else {
            ResponseTemplate::new(204)
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scheduler_fires_on_opening_retries_403_and_sets_priority() {
    let server = MockServer::start().await;
    let action_hits = Arc::new(AtomicUsize::new(0));
    let prio_hits = Arc::new(AtomicUsize::new(0));

    Mock::given(method("HEAD"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/timetable/prototype/action/5001/"))
        .respond_with(Retry403Then204 {
            attempts: action_hits.clone(),
        })
        .mount(&server)
        .await;

    let prio_hits_c = prio_hits.clone();
    Mock::given(method("POST"))
        .and(path("/records/queue-set-priority/"))
        .respond_with(move |_: &Request| {
            prio_hits_c.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200).set_body_string("<div class='alert alert-success'>OK</div>")
        })
        .mount(&server)
        .await;

    let client = Arc::new(
        ZapisyClient::new(&server.uri(), &format!("{}/cas/", server.uri()), 50, "en").unwrap(),
    );
    client.set_session_cookies("sess_q", "csrf_q");
    // Simulate server clock 29 seconds ahead so a +30s target opens in ~1s while warmup starts immediately.
    client.set_clock_offset_ms(29_000);

    let db = Arc::new(Database::open_in_memory().unwrap());
    let cfg = AutomationConfig {
        clock_sync: false,
        fire_offset_ms: 50,
        warmup_secs: 15,
        max_retries: 4,
        max_requests_per_sec: 50,
        poll_when_open_secs: 5,
        notify_command: String::new(),
        bell_on_event: false,
    };

    let qm = QueueManager::new(client.clone(), db.clone(), cfg);
    let base_now = Utc::now();
    let clock = SchedulerClock::new(base_now);
    let open_at = base_now + ChronoDuration::seconds(30);

    let g = sample_group(5001, 1, "10:15:00", "12:00:00", false, false);
    let action_id = qm
        .stage_action(StageActionParams {
            action_type: ActionType::Enqueue,
            group: Some(&g),
            group_id: 5001,
            course_id: Some(99),
            priority: 9,
            trigger: TriggerKind::AtTime(open_at),
            chain_id: None,
        })
        .unwrap();
    qm.arm().unwrap();

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let qm_run = qm.clone();
    let handle = tokio::spawn(async move {
        qm_run
            .run_scheduler_with_clock(shutdown_rx, true, clock)
            .await;
    });

    // Wait for warmup, opening trigger (+50ms), 403 retry (+250ms), and priority follow-up.
    let res = tokio::time::timeout(Duration::from_secs(10), handle).await;
    let _ = shutdown_tx.send(true);
    res.expect("scheduler did not finish within timeout")
        .expect("scheduler task panicked");

    let actions = db.list_queued_actions().unwrap();
    let logs = db.list_action_logs(50).unwrap();
    let act = actions.into_iter().find(|a| a.id == action_id).unwrap();
    assert_eq!(act.status, ActionStatus::Enqueued, "logs: {logs:?}");
    assert_eq!(action_hits.load(Ordering::SeqCst), 2, "logs: {logs:?}");
    assert_eq!(prio_hits.load(Ordering::SeqCst), 1, "logs: {logs:?}");
}
