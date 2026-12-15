use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use chrono::{DateTime, Duration, Utc};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config as MatcherConfig, Matcher};

use crate::api::models::{
    CourseDetail, CourseListItem, FilterData, GroupJson, GroupRoster, NewsItem, Notification,
    PrototypeAction, SemesterRef, StudentProfile,
};
use crate::auth::store::PersistedSession;
use crate::config::keymap::{Action, KeyCombo, Keymap};
use crate::config::theme::{IconSet, Theme};
use crate::config::{AuthMethod, Config, DefaultTab};
use crate::i18n::{I18n, Locale};
use crate::queue::model::ValidationReport;
use crate::queue::validator::validate_queue;
use crate::storage::db::{
    ActionLogEntry, ActionType, CourseOverrideRecord, ManualCreditRecord, NewManualCredit,
    QueuedActionRecord, SemesterHistoryRecord,
};
use crate::study::{
    evaluate_study_plan, parse_manual_category, EvaluationScope, StudyEvaluation, StudyInputs,
    StudyPlanId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Timetable,
    Courses,
    Queue,
    Profile,
    Inbox,
    StudyPlan,
}

impl Tab {
    pub fn all() -> [Tab; 6] {
        [
            Tab::Timetable,
            Tab::Courses,
            Tab::Queue,
            Tab::Profile,
            Tab::Inbox,
            Tab::StudyPlan,
        ]
    }

    pub fn from_default(d: DefaultTab) -> Self {
        match d {
            DefaultTab::Timetable => Self::Timetable,
            DefaultTab::Courses => Self::Courses,
            DefaultTab::Queue => Self::Queue,
            DefaultTab::Profile => Self::Profile,
            DefaultTab::Inbox => Self::Inbox,
            DefaultTab::StudyPlan => Self::StudyPlan,
        }
    }

    pub fn from_one_based(n: usize) -> Option<Self> {
        match n {
            1 => Some(Self::Timetable),
            2 => Some(Self::Courses),
            3 => Some(Self::Queue),
            4 => Some(Self::Profile),
            5 => Some(Self::Inbox),
            6 => Some(Self::StudyPlan),
            _ => None,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Timetable => 0,
            Self::Courses => 1,
            Self::Queue => 2,
            Self::Profile => 3,
            Self::Inbox => 4,
            Self::StudyPlan => 5,
        }
    }

    pub fn next(self) -> Self {
        let all = Self::all();
        all[(self.index() + 1) % all.len()]
    }

    pub fn prev(self) -> Self {
        let all = Self::all();
        all[(self.index() + all.len() - 1) % all.len()]
    }

    pub fn title(self, i18n: &I18n) -> String {
        match self {
            Self::Timetable => i18n.t_owned("tabs.timetable"),
            Self::Courses => i18n.t_owned("tabs.courses"),
            Self::Queue => i18n.t_owned("tabs.queue"),
            Self::Profile => i18n.t_owned("tabs.profile"),
            Self::Inbox => i18n.t_owned("tabs.inbox"),
            Self::StudyPlan => i18n.t_owned("tabs.study_plan"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Search,
    Command,
    Visual,
    Filter,
    Help,
    Login,
    Priority,
    Roster,
    AddCredit,
    SemesterSelect,
    StudyDetail,
}

impl Mode {
    pub fn label(self, i18n: &I18n) -> String {
        match self {
            Self::Normal => i18n.t_owned("modes.normal"),
            Self::Search => i18n.t_owned("modes.search"),
            Self::Command => i18n.t_owned("modes.command"),
            Self::Visual => i18n.t_owned("modes.visual"),
            Self::Filter => i18n.t_owned("modes.filter"),
            Self::Help => i18n.t_owned("modes.help"),
            Self::Login => i18n.t_owned("modes.login"),
            Self::Priority => i18n.t_owned("modes.priority"),
            Self::Roster => i18n.t_owned("modes.roster"),
            Self::AddCredit => i18n.t_owned("modes.add_credit"),
            Self::SemesterSelect => i18n.t_owned("modes.semester_select"),
            Self::StudyDetail => i18n.t_owned("modes.study_detail"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimetableSource {
    Prototype,
    Semester { id: Option<i64>, name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemesterOption {
    Prototype,
    CurrentSemester(Option<String>),
    PastSemester {
        id: i64,
        name: String,
        cached_ects: Option<i32>,
        cached_courses: Option<usize>,
    },
    CustomId(i64),
}

#[derive(Debug, Clone, Default)]
pub struct SemesterSelectorState {
    pub query: String,
    pub cursor: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudyPlanFocus {
    Requirements,
    Courses,
}

#[derive(Debug, Clone)]
pub struct AddCreditModalState {
    pub preset_idx: usize,
    pub title: String,
    pub ects_buf: String,
    pub category_idx: usize,
    pub active_field: usize,
}

impl AddCreditModalState {
    pub const CATEGORIES: [&'static str; 18] = [
        "internship",
        "language",
        "hs",
        "thesis",
        "project",
        "team-project",
        "team-work",
        "i1",
        "iinz",
        "i2",
        "k1",
        "kinz",
        "k2",
        "ps",
        "s",
        "o1",
        "o2",
        "publication",
    ];

    pub fn new(i18n: &I18n) -> Self {
        let mut s = Self {
            preset_idx: 0,
            title: String::new(),
            ects_buf: "4".to_string(),
            category_idx: 0,
            active_field: 0,
        };
        s.apply_preset(0, i18n);
        s
    }

    pub fn preset_label(&self, i18n: &I18n) -> String {
        let key = match self.preset_idx % 6 {
            0 => "study.preset_internship",
            1 => "study.preset_english",
            2 => "study.preset_hs",
            3 => "study.preset_thesis_10",
            4 => "study.preset_thesis_20",
            _ => "study.preset_custom",
        };
        i18n.t_owned(key)
    }

    pub fn current_category(&self) -> &'static str {
        Self::CATEGORIES[self.category_idx % Self::CATEGORIES.len()]
    }

    pub fn apply_preset(&mut self, idx: usize, i18n: &I18n) {
        self.preset_idx = idx % 6;
        match self.preset_idx {
            0 => {
                self.title = i18n.t_owned("study.req_internship");
                self.ects_buf = "4".to_string();
                self.category_idx = 0;
            }
            1 => {
                self.title = i18n.t_owned("study.req_language_b2");
                self.ects_buf = "12".to_string();
                self.category_idx = 1;
            }
            2 => {
                self.title = i18n.t_owned("study.req_hs");
                self.ects_buf = "5".to_string();
                self.category_idx = 2;
            }
            3 => {
                self.title = i18n.t_owned("study.req_diploma");
                self.ects_buf = "10".to_string();
                self.category_idx = 3;
            }
            4 => {
                self.title = i18n.t_owned("study.req_diploma");
                self.ects_buf = "20".to_string();
                self.category_idx = 3;
            }
            _ => {
                self.title.clear();
                self.ects_buf = "5".to_string();
            }
        }
    }

    pub fn cycle_preset(&mut self, forward: bool, i18n: &I18n) {
        let next = if forward {
            (self.preset_idx + 1) % 6
        } else {
            (self.preset_idx + 5) % 6
        };
        self.apply_preset(next, i18n);
    }

    pub fn cycle_category(&mut self, forward: bool) {
        let len = Self::CATEGORIES.len();
        self.category_idx = if forward {
            (self.category_idx + 1) % len
        } else {
            (self.category_idx + len - 1) % len
        };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoursesFocus {
    CourseList,
    GroupsTable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InboxFocus {
    Notifications,
    NewsList,
}

#[derive(Debug, Clone, Default)]
pub struct FilterState {
    pub first_year_only: bool,
    pub open_only: bool,
    pub enrolled_only: bool,
    pub selected_tags: HashSet<i64>,
    pub selected_effects: HashSet<i64>,
    pub selected_types: HashSet<i64>,
    pub cursor: usize,
}

impl FilterState {
    pub fn clear(&mut self) {
        self.first_year_only = false;
        self.open_only = false;
        self.enrolled_only = false;
        self.selected_tags.clear();
        self.selected_effects.clear();
        self.selected_types.clear();
    }

    pub fn is_active(&self) -> bool {
        self.first_year_only
            || self.open_only
            || self.enrolled_only
            || !self.selected_tags.is_empty()
            || !self.selected_effects.is_empty()
            || !self.selected_types.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct LoginModalState {
    pub method: AuthMethod,
    pub username: String,
    pub password: String,
    pub remember: bool,
    pub active_field: usize,
    pub error: Option<String>,
}

impl LoginModalState {
    pub fn new(default_method: AuthMethod, remember: bool) -> Self {
        Self {
            method: default_method,
            username: String::new(),
            password: String::new(),
            remember,
            active_field: if default_method == AuthMethod::Cookie {
                2
            } else {
                1
            },
            error: None,
        }
    }

    pub fn cycle_method(&mut self, forward: bool) {
        self.method = match (self.method, forward) {
            (AuthMethod::Usos, true) | (AuthMethod::Cookie, false) => AuthMethod::Django,
            (AuthMethod::Django, true) | (AuthMethod::Usos, false) => AuthMethod::Cookie,
            (AuthMethod::Cookie, true) | (AuthMethod::Django, false) => AuthMethod::Usos,
        };
    }
}

#[derive(Debug, Clone)]
pub enum PriorityTarget {
    ServerGroup(i64),
    LocalAction(i64),
}

#[derive(Debug, Clone)]
pub enum SideEffect {
    SyncAll,
    FetchCourseGroups(i64),
    FetchCourseDetail {
        course_id: i64,
        slug: String,
    },
    FetchGroupRoster(i64),
    FetchTimetable(Option<i64>),
    PrototypeAction {
        group_id: i64,
        action: PrototypeAction,
    },
    SetPriority {
        group_id: i64,
        priority: u8,
    },
    StageQueue {
        action_type: ActionType,
        group_id: i64,
        course_id: Option<i64>,
        priority: u8,
    },
    StageChain {
        group_ids: Vec<i64>,
    },
    RemoveQueueAction(i64),
    SetLocalQueuePriority {
        action_id: i64,
        priority: u8,
    },
    ToggleArm,
    ArmQueue,
    DisarmQueue,
    RunValidation,
    DeleteNotification(String),
    ClearNotifications,
    FetchNews(u32),
    Login {
        method: AuthMethod,
        username: String,
        password: String,
        remember: bool,
    },
    ExportIcs(PathBuf),
    ExportCsv(PathBuf),
    ReloadConfig,
    SyncStudyHistory {
        all_semesters: bool,
        force: bool,
    },
    SaveStudyPlanOverride(Option<StudyPlanId>),
    SaveStudyScope(EvaluationScope),
    AddManualCredit(NewManualCredit),
    DeleteManualCredit(i64),
    ToggleCourseExcluded {
        slug: String,
        excluded: bool,
    },
    FetchMissingActiveDetails(Vec<String>),
    SaveTheme(String),
    SaveLanguage(Locale),
    Quit,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub is_error: bool,
    pub expires_at: DateTime<Utc>,
}

pub struct AppState {
    pub config: Config,
    pub theme: Theme,
    pub icons: IconSet,
    pub keymap: Keymap,
    pub i18n: I18n,

    pub tab: Tab,
    pub mode: Mode,
    pub return_mode: Mode,
    pub should_quit: bool,

    // Auth & clock
    pub session: Option<PersistedSession>,
    pub clock_offset_ms: i64,
    pub now_utc: DateTime<Utc>,
    pub is_syncing: bool,

    // Vim input buffers
    pub count_buf: String,
    pub pending_keys: Vec<KeyCombo>,
    pub search_query: String,
    pub search_forward: bool,
    pub command_input: String,
    pub command_suggestions: Vec<String>,
    pub command_sugg_idx: usize,

    // Domain data
    pub courses: Vec<CourseListItem>,
    pub filtered_course_indices: Vec<usize>,
    pub filters: FilterData,
    pub filter_state: FilterState,
    pub groups_by_id: HashMap<i64, GroupJson>,
    pub groups_by_course: HashMap<i64, Vec<i64>>,
    pub course_details_by_slug: HashMap<String, CourseDetail>,
    pub profile: Option<StudentProfile>,
    pub notifications: Vec<Notification>,
    pub news: Vec<NewsItem>,
    pub news_page: u32,
    pub news_has_next: bool,

    // Queue data
    pub queue_armed: bool,
    pub queued_actions: Vec<QueuedActionRecord>,
    pub action_logs: Vec<ActionLogEntry>,
    pub validation: ValidationReport,

    // Cursors & view state
    pub timetable_prototype_mode: bool,
    pub timetable_source: TimetableSource,
    pub available_semesters: Vec<SemesterRef>,
    pub viewed_semester_groups: Vec<GroupJson>,
    pub viewed_semester_total_ects: Option<i32>,
    pub semester_selector: SemesterSelectorState,
    pub timetable_cursor: usize,
    pub courses_focus: CoursesFocus,
    pub course_cursor: usize,
    pub group_cursor: usize,
    pub show_syllabus: bool,
    pub visual_selected_groups: HashSet<i64>,
    pub queue_cursor: usize,
    pub profile_cursor: usize,
    pub inbox_focus: InboxFocus,
    pub notif_cursor: usize,
    pub news_cursor: usize,
    pub help_scroll: u16,
    pub roster_modal: Option<GroupRoster>,
    pub roster_scroll: u16,
    pub priority_target: Option<PriorityTarget>,
    pub priority_buf: String,
    pub login_modal: LoginModalState,
    pub add_credit_modal: AddCreditModalState,
    pub toast: Option<Toast>,
    pub last_viewport_height: usize,

    // Study plan & ECTS tracking
    pub semester_history: Vec<SemesterHistoryRecord>,
    pub manual_credits: Vec<ManualCreditRecord>,
    pub course_overrides: HashMap<String, CourseOverrideRecord>,
    pub study_plan_override: Option<StudyPlanId>,
    pub study_scope: EvaluationScope,
    pub study_evaluation: StudyEvaluation,
    pub study_focus: StudyPlanFocus,
    pub study_req_cursor: usize,
    pub study_course_cursor: usize,
    pub study_detail_scroll: u16,
}

impl AppState {
    pub fn new(config: Config, i18n: I18n, session: Option<PersistedSession>) -> Self {
        let theme = config.build_theme();
        let icons = IconSet::from_mode(config.ui.icons);
        let keymap = config.build_keymap();
        let tab = Tab::from_default(config.general.default_tab);
        let login_modal = LoginModalState::new(config.auth.method, config.auth.auto_relogin);
        let add_credit_modal = AddCreditModalState::new(&i18n);
        let study_plan_override = if config.study.plan.eq_ignore_ascii_case("auto") {
            None
        } else {
            StudyPlanId::parse(&config.study.plan)
        };
        let study_scope = if config.study.include_planned {
            EvaluationScope::WithPlanned
        } else {
            EvaluationScope::WithEnrolled
        };
        let now_utc = Utc::now();

        Self {
            config,
            theme,
            icons,
            keymap,
            i18n,
            tab,
            mode: Mode::Normal,
            return_mode: Mode::Normal,
            should_quit: false,
            session,
            clock_offset_ms: 0,
            now_utc,
            is_syncing: false,
            count_buf: String::new(),
            pending_keys: Vec::new(),
            search_query: String::new(),
            search_forward: true,
            command_input: String::new(),
            command_suggestions: Vec::new(),
            command_sugg_idx: 0,
            courses: Vec::new(),
            filtered_course_indices: Vec::new(),
            filters: FilterData::default(),
            filter_state: FilterState::default(),
            groups_by_id: HashMap::new(),
            groups_by_course: HashMap::new(),
            course_details_by_slug: HashMap::new(),
            profile: None,
            notifications: Vec::new(),
            news: Vec::new(),
            news_page: 1,
            news_has_next: false,
            queue_armed: false,
            queued_actions: Vec::new(),
            action_logs: Vec::new(),
            validation: ValidationReport {
                current_ects: 0,
                staged_added_ects: 0,
                projected_total_ects: 0,
                ects_limit: 35,
                warnings: Vec::new(),
            },
            timetable_prototype_mode: true,
            timetable_source: TimetableSource::Prototype,
            available_semesters: Vec::new(),
            viewed_semester_groups: Vec::new(),
            viewed_semester_total_ects: None,
            semester_selector: SemesterSelectorState::default(),
            timetable_cursor: 0,
            courses_focus: CoursesFocus::CourseList,
            course_cursor: 0,
            group_cursor: 0,
            show_syllabus: false,
            visual_selected_groups: HashSet::new(),
            queue_cursor: 0,
            profile_cursor: 0,
            inbox_focus: InboxFocus::Notifications,
            notif_cursor: 0,
            news_cursor: 0,
            help_scroll: 0,
            roster_modal: None,
            roster_scroll: 0,
            priority_target: None,
            priority_buf: String::new(),
            login_modal,
            add_credit_modal,
            toast: None,
            last_viewport_height: 20,
            semester_history: Vec::new(),
            manual_credits: Vec::new(),
            course_overrides: HashMap::new(),
            study_plan_override,
            study_scope,
            study_evaluation: StudyEvaluation::default(),
            study_focus: StudyPlanFocus::Requirements,
            study_req_cursor: 0,
            study_course_cursor: 0,
            study_detail_scroll: 0,
        }
    }

    pub fn set_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.toast = Some(Toast {
            message: msg.into(),
            is_error,
            expires_at: self.now_utc + Duration::seconds(5),
        });
    }

    pub fn server_now_utc(&self) -> DateTime<Utc> {
        self.now_utc + Duration::milliseconds(self.clock_offset_ms)
    }

    pub fn recompute_validation(&mut self) {
        let courses_map: HashMap<i64, CourseListItem> =
            self.courses.iter().map(|c| (c.id, c.clone())).collect();
        self.validation = validate_queue(
            &self.queued_actions,
            &self.groups_by_id,
            &courses_map,
            self.profile.as_ref(),
            self.session.as_ref(),
            self.server_now_utc(),
        );
        self.recompute_study_evaluation();
    }

    pub fn recompute_study_evaluation(&mut self) {
        self.study_evaluation = evaluate_study_plan(&StudyInputs {
            plan_override: self.study_plan_override,
            scope: self.study_scope,
            az_exemptions: self.config.study.az_exemptions,
            now_utc: self.server_now_utc(),
            profile: self.profile.as_ref(),
            courses_catalog: &self.courses,
            filters: &self.filters,
            groups_by_id: &self.groups_by_id,
            queued_actions: &self.queued_actions,
            course_details: &self.course_details_by_slug,
            semester_history: &self.semester_history,
            manual_credits: &self.manual_credits,
            overrides: &self.course_overrides,
        });
        let req_len = self.study_evaluation.requirements.len();
        if self.study_req_cursor >= req_len {
            self.study_req_cursor = req_len.saturating_sub(1);
        }
        let c_len = self.study_evaluation.courses.len();
        if self.study_course_cursor >= c_len {
            self.study_course_cursor = c_len.saturating_sub(1);
        }
    }

    pub fn recompute_course_filter(&mut self) {
        let query = self.search_query.trim();
        let mut candidate_indices: Vec<usize> = (0..self.courses.len())
            .filter(|&idx| self.course_matches_facets(&self.courses[idx]))
            .collect();

        if !query.is_empty() {
            let mut matcher = Matcher::new(MatcherConfig::DEFAULT);
            let pattern = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
            let mut scored: Vec<(usize, u32)> = candidate_indices
                .into_iter()
                .filter_map(|idx| {
                    let c = &self.courses[idx];
                    let owner = c
                        .owner
                        .and_then(|id| self.filters.owner_name(id))
                        .unwrap_or_default();
                    let haystack = format!("{} {}", c.name, owner);
                    let mut buf = Vec::new();
                    let score = pattern.score(
                        nucleo_matcher::Utf32Str::new(&haystack, &mut buf),
                        &mut matcher,
                    )?;
                    Some((idx, score))
                })
                .collect();
            scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            candidate_indices = scored.into_iter().map(|(i, _)| i).collect();
        }

        self.filtered_course_indices = candidate_indices;
        if self.course_cursor >= self.filtered_course_indices.len() {
            self.course_cursor = self.filtered_course_indices.len().saturating_sub(1);
        }
    }

    fn course_matches_facets(&self, c: &CourseListItem) -> bool {
        if self.filter_state.first_year_only && !c.recommended_for_first_year {
            return false;
        }
        if !self.filter_state.selected_tags.is_empty()
            && !c
                .tags
                .iter()
                .any(|t| self.filter_state.selected_tags.contains(t))
        {
            return false;
        }
        if !self.filter_state.selected_effects.is_empty()
            && !c
                .effects
                .iter()
                .any(|e| self.filter_state.selected_effects.contains(e))
        {
            return false;
        }
        if !self.filter_state.selected_types.is_empty() {
            let ok = c
                .course_type
                .map(|ct| self.filter_state.selected_types.contains(&ct))
                .unwrap_or(false);
            if !ok {
                return false;
            }
        }
        if self.filter_state.open_only || self.filter_state.enrolled_only {
            let gids = self.groups_by_course.get(&c.id);
            let Some(gids) = gids else {
                return false;
            };
            if self.filter_state.open_only
                && !gids.iter().any(|gid| {
                    self.groups_by_id
                        .get(gid)
                        .map(|g| g.num_enrolled < g.total_limit())
                        .unwrap_or(false)
                })
            {
                return false;
            }
            if self.filter_state.enrolled_only
                && !gids.iter().any(|gid| {
                    self.groups_by_id
                        .get(gid)
                        .map(|g| g.is_enrolled || g.is_enqueued)
                        .unwrap_or(false)
                })
            {
                return false;
            }
        }
        true
    }

    pub fn visible_timetable_groups(&self) -> Vec<&GroupJson> {
        let mut list: Vec<&GroupJson> = match &self.timetable_source {
            TimetableSource::Prototype => {
                let mut armed_ids: HashSet<i64> = HashSet::new();
                for a in &self.queued_actions {
                    if a.status.is_pending() {
                        armed_ids.insert(a.group_id);
                    }
                }
                self.groups_by_id
                    .values()
                    .filter(|g| {
                        g.is_enrolled || g.is_enqueued || g.is_pinned || armed_ids.contains(&g.id)
                    })
                    .collect()
            }
            TimetableSource::Semester { .. } => self.viewed_semester_groups.iter().collect(),
        };
        list.sort_by_key(|g| {
            let day = g.term.first().map(|t| t.day_of_week).unwrap_or(9);
            let start = g
                .term
                .first()
                .map(|t| t.start_time.as_str())
                .unwrap_or("99:99:99");
            (day, start.to_string(), g.id)
        });
        list
    }

    pub fn populated_semesters(&self) -> Vec<&SemesterRef> {
        self.available_semesters
            .iter()
            .filter(|s| {
                !self
                    .semester_history
                    .iter()
                    .any(|h| h.semester_id == s.id && h.courses.is_empty())
            })
            .collect()
    }

    pub fn filtered_semester_options(&self) -> Vec<SemesterOption> {
        let q_raw = self.semester_selector.query.trim();
        let q = crate::study::classifier::normalize_polish(q_raw);
        let mut out = Vec::new();

        if q.is_empty() || "prototype".contains(&q) || "prototyp".contains(&q) {
            out.push(SemesterOption::Prototype);
        }

        let cur_sem = self
            .profile
            .as_ref()
            .and_then(|p| p.current_semester.clone());
        let cur_sem_norm = cur_sem
            .as_deref()
            .map(crate::study::classifier::normalize_polish);
        let cur_matches = q.is_empty()
            || "current".contains(&q)
            || "biezacy".contains(&q)
            || "aktualny".contains(&q)
            || cur_sem_norm
                .as_deref()
                .map(|s| s.contains(&q))
                .unwrap_or(false);
        if cur_matches {
            out.push(SemesterOption::CurrentSemester(cur_sem));
        }

        let mut listed_ids = HashSet::new();
        for s in self.populated_semesters() {
            let id_str = s.id.to_string();
            let name_norm = crate::study::classifier::normalize_polish(&s.name);
            let is_cur_dup = cur_sem_norm
                .as_deref()
                .map(|c| c == name_norm)
                .unwrap_or(false);
            if is_cur_dup && (q.is_empty() || !id_str.contains(&q)) {
                listed_ids.insert(s.id);
                continue;
            }
            if q.is_empty() || name_norm.contains(&q) || id_str.contains(&q) {
                let hist = self.semester_history.iter().find(|h| h.semester_id == s.id);
                let cached_ects = hist.and_then(|h| {
                    h.total_ects.or_else(|| {
                        let any_pts = h.courses.iter().any(|c| c.points.is_some());
                        any_pts.then(|| h.courses.iter().filter_map(|c| c.points).sum())
                    })
                });
                let cached_courses = hist.map(|h| h.courses.len());
                listed_ids.insert(s.id);
                out.push(SemesterOption::PastSemester {
                    id: s.id,
                    name: s.name.clone(),
                    cached_ects,
                    cached_courses,
                });
            }
        }

        if let Ok(custom_id) = q_raw.parse::<i64>() {
            if custom_id > 0 && !listed_ids.contains(&custom_id) {
                out.push(SemesterOption::CustomId(custom_id));
            }
        }

        out
    }

    pub fn open_semester_selector(&mut self) {
        self.return_mode = self.mode;
        self.semester_selector.query.clear();
        let options = self.filtered_semester_options();
        let initial_idx = match &self.timetable_source {
            TimetableSource::Prototype => 0,
            TimetableSource::Semester { id: Some(id), .. } => options
                .iter()
                .position(
                    |opt| matches!(opt, SemesterOption::PastSemester { id: oid, .. } if oid == id),
                )
                .unwrap_or(0),
            TimetableSource::Semester { id: None, .. } => options
                .iter()
                .position(|opt| matches!(opt, SemesterOption::CurrentSemester(_)))
                .unwrap_or(0),
        };
        self.semester_selector.cursor = initial_idx;
        self.mode = Mode::SemesterSelect;
    }

    pub fn cycle_timetable_semester(&mut self, forward: bool) -> Vec<SideEffect> {
        let populated: Vec<SemesterRef> = self.populated_semesters().into_iter().cloned().collect();
        if populated.is_empty() {
            if matches!(self.timetable_source, TimetableSource::Prototype) {
                self.timetable_prototype_mode = false;
                self.timetable_cursor = 0;
                return vec![SideEffect::FetchTimetable(None)];
            }
            self.timetable_prototype_mode = true;
            self.timetable_source = TimetableSource::Prototype;
            self.timetable_cursor = 0;
            return Vec::new();
        }

        let total = 1 + populated.len();
        let current_idx = match &self.timetable_source {
            TimetableSource::Prototype => 0,
            TimetableSource::Semester { id: Some(id), .. } => populated
                .iter()
                .position(|s| s.id == *id)
                .map(|p| p + 1)
                .unwrap_or(0),
            TimetableSource::Semester { id: None, .. } => 1,
        };
        let next_idx = if forward {
            (current_idx + 1) % total
        } else {
            (current_idx + total - 1) % total
        };
        self.timetable_cursor = 0;
        if next_idx == 0 {
            self.timetable_prototype_mode = true;
            self.timetable_source = TimetableSource::Prototype;
            Vec::new()
        } else {
            let sem = populated[next_idx - 1].clone();
            self.timetable_prototype_mode = false;
            self.timetable_source = TimetableSource::Semester {
                id: Some(sem.id),
                name: sem.name,
            };
            vec![SideEffect::FetchTimetable(Some(sem.id))]
        }
    }

    pub fn selected_course(&self) -> Option<&CourseListItem> {
        let idx = *self.filtered_course_indices.get(self.course_cursor)?;
        self.courses.get(idx)
    }

    pub fn selected_course_groups(&self) -> Vec<&GroupJson> {
        let Some(course) = self.selected_course() else {
            return Vec::new();
        };
        let mut groups: Vec<&GroupJson> = self
            .groups_by_course
            .get(&course.id)
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| self.groups_by_id.get(id))
                    .collect()
            })
            .unwrap_or_default();
        groups.sort_by_key(|g| {
            let day = g.term.first().map(|t| t.day_of_week).unwrap_or(9);
            let start = g
                .term
                .first()
                .map(|t| t.start_time.clone())
                .unwrap_or_default();
            (g.group_type.clone(), day, start, g.id)
        });
        groups
    }

    pub fn active_group_id(&self) -> Option<i64> {
        match self.tab {
            Tab::Timetable => self
                .visible_timetable_groups()
                .get(self.timetable_cursor)
                .map(|g| g.id),
            Tab::Courses => self
                .selected_course_groups()
                .get(self.group_cursor)
                .map(|g| g.id),
            Tab::Queue => self
                .queued_actions
                .get(self.queue_cursor)
                .map(|a| a.group_id),
            Tab::Profile => self
                .profile
                .as_ref()
                .and_then(|p| p.group_opening_times.get(self.profile_cursor))
                .map(|g| g.group_id),
            Tab::Inbox | Tab::StudyPlan => None,
        }
    }

    pub fn next_opening_countdown(&self) -> Option<String> {
        let now = self.server_now_utc();
        let next_dt = self
            .queued_actions
            .iter()
            .filter(|a| a.status.is_pending())
            .filter_map(|a| a.resolved_target_time)
            .filter(|&dt| dt > now)
            .min()
            .or_else(|| {
                self.profile
                    .as_ref()
                    .and_then(|p| p.t0_time)
                    .filter(|&dt| dt > now)
            })?;
        Some(format_countdown(next_dt - now))
    }

    pub fn ingest_groups(&mut self, course_id: Option<i64>, groups: Vec<GroupJson>) {
        let mut course_ids_touched = Vec::new();
        for g in groups {
            let gid = g.id;
            if let Some(cid) = course_id {
                let entry = self.groups_by_course.entry(cid).or_default();
                if !entry.contains(&gid) {
                    entry.push(gid);
                }
                if !course_ids_touched.contains(&cid) {
                    course_ids_touched.push(cid);
                }
            } else if let Some(slug) = g.course.slug() {
                // Link to cached course by slug or name.
                if let Some(c) = self
                    .courses
                    .iter()
                    .find(|c| c.slug.as_deref() == Some(slug) || c.name == g.course.name)
                {
                    let entry = self.groups_by_course.entry(c.id).or_default();
                    if !entry.contains(&gid) {
                        entry.push(gid);
                    }
                }
            }
            self.groups_by_id.insert(gid, g);
        }
        self.recompute_validation();
    }

    pub fn apply_action(
        &mut self,
        action: Action,
        explicit_count: Option<usize>,
    ) -> Vec<SideEffect> {
        let count = explicit_count.unwrap_or(1).max(1);
        let mut effects = Vec::new();

        match action {
            Action::Quit => {
                self.should_quit = true;
                effects.push(SideEffect::Quit);
            }
            Action::Cancel => {
                self.visual_selected_groups.clear();
                self.mode = Mode::Normal;
            }
            Action::HelpToggle => {
                self.return_mode = self.mode;
                self.help_scroll = 0;
                self.mode = if self.mode == Mode::Help {
                    Mode::Normal
                } else {
                    Mode::Help
                };
            }
            Action::CommandMode => {
                self.return_mode = self.mode;
                self.mode = Mode::Command;
                self.command_input.clear();
                self.update_command_suggestions();
            }
            Action::SearchForward | Action::SearchBackward => {
                self.return_mode = self.mode;
                self.search_forward = action == Action::SearchForward;
                self.mode = Mode::Search;
            }
            Action::FilterModal => {
                self.return_mode = self.mode;
                self.mode = Mode::Filter;
            }
            Action::VisualMode => {
                if self.mode == Mode::Visual {
                    self.visual_selected_groups.clear();
                    self.mode = Mode::Normal;
                } else {
                    self.mode = Mode::Visual;
                    if let Some(gid) = self.active_group_id() {
                        self.visual_selected_groups.insert(gid);
                    }
                }
            }
            Action::NextTab => {
                if let Some(c) = explicit_count {
                    if let Some(t) = Tab::from_one_based(c) {
                        self.tab = t;
                        return effects;
                    }
                }
                self.tab = self.tab.next();
            }
            Action::PrevTab => {
                self.tab = self.tab.prev();
            }
            Action::Tab1 => self.tab = Tab::Timetable,
            Action::Tab2 => self.tab = Tab::Courses,
            Action::Tab3 => self.tab = Tab::Queue,
            Action::Tab4 => self.tab = Tab::Profile,
            Action::Tab5 => self.tab = Tab::Inbox,
            Action::Tab6 => self.tab = Tab::StudyPlan,
            Action::PaneLeft | Action::CursorLeft => match self.tab {
                Tab::Courses => self.courses_focus = CoursesFocus::CourseList,
                Tab::Inbox => self.inbox_focus = InboxFocus::Notifications,
                Tab::StudyPlan => self.study_focus = StudyPlanFocus::Requirements,
                Tab::Timetable => {
                    self.move_cursor_up(1);
                }
                _ => {}
            },
            Action::PaneRight | Action::CursorRight => match self.tab {
                Tab::Courses => {
                    self.courses_focus = CoursesFocus::GroupsTable;
                    if let Some(c) = self.selected_course() {
                        if !self.groups_by_course.contains_key(&c.id) {
                            effects.push(SideEffect::FetchCourseGroups(c.id));
                        }
                    }
                }
                Tab::Inbox => self.inbox_focus = InboxFocus::NewsList,
                Tab::StudyPlan => self.study_focus = StudyPlanFocus::Courses,
                Tab::Timetable => {
                    self.move_cursor_down(1);
                }
                _ => {}
            },
            Action::CursorDown => {
                self.move_cursor_down(count);
                if self.tab == Tab::Courses && self.courses_focus == CoursesFocus::CourseList {
                    if let Some(c) = self.selected_course() {
                        if !self.groups_by_course.contains_key(&c.id) {
                            effects.push(SideEffect::FetchCourseGroups(c.id));
                        }
                    }
                }
            }
            Action::CursorUp => {
                self.move_cursor_up(count);
                if self.tab == Tab::Courses && self.courses_focus == CoursesFocus::CourseList {
                    if let Some(c) = self.selected_course() {
                        if !self.groups_by_course.contains_key(&c.id) {
                            effects.push(SideEffect::FetchCourseGroups(c.id));
                        }
                    }
                }
            }
            Action::CursorTop => {
                if let Some(c) = explicit_count {
                    self.jump_to_line(c.saturating_sub(1));
                } else {
                    self.jump_to_line(0);
                }
            }
            Action::CursorBottom => {
                if let Some(c) = explicit_count {
                    self.jump_to_line(c.saturating_sub(1));
                } else {
                    self.jump_to_line(usize::MAX);
                }
            }
            Action::HalfPageDown => {
                let step = (self.last_viewport_height / 2).max(1) * count;
                self.move_cursor_down(step);
            }
            Action::HalfPageUp => {
                let step = (self.last_viewport_height / 2).max(1) * count;
                self.move_cursor_up(step);
            }
            Action::PageDown => {
                let step = self.last_viewport_height.max(1) * count;
                self.move_cursor_down(step);
            }
            Action::PageUp => {
                let step = self.last_viewport_height.max(1) * count;
                self.move_cursor_up(step);
            }
            Action::TopOfScreen => self.jump_to_line(0),
            Action::MiddleOfScreen => {
                let len = self.current_list_len();
                self.jump_to_line(len / 2);
            }
            Action::BottomOfScreen => self.jump_to_line(usize::MAX),
            Action::Select => {
                if self.mode == Mode::Visual {
                    if let Some(gid) = self.active_group_id() {
                        if !self.visual_selected_groups.remove(&gid) {
                            self.visual_selected_groups.insert(gid);
                        }
                    }
                    return effects;
                }
                match self.tab {
                    Tab::Courses => match self.courses_focus {
                        CoursesFocus::CourseList => {
                            if let Some(c) = self.selected_course().cloned() {
                                self.courses_focus = CoursesFocus::GroupsTable;
                                self.group_cursor = 0;
                                effects.push(SideEffect::FetchCourseGroups(c.id));
                                if let Some(slug) = c.slug {
                                    effects.push(SideEffect::FetchCourseDetail {
                                        course_id: c.id,
                                        slug,
                                    });
                                }
                            }
                        }
                        CoursesFocus::GroupsTable => {
                            if let Some(gid) = self.active_group_id() {
                                effects.push(SideEffect::FetchGroupRoster(gid));
                            }
                        }
                    },
                    Tab::Timetable | Tab::Queue => {
                        if let Some(gid) = self.active_group_id() {
                            effects.push(SideEffect::FetchGroupRoster(gid));
                        }
                    }
                    Tab::StudyPlan => {
                        let has_item = match self.study_focus {
                            StudyPlanFocus::Requirements => {
                                self.study_req_cursor < self.study_evaluation.requirements.len()
                            }
                            StudyPlanFocus::Courses => {
                                self.study_course_cursor < self.study_evaluation.courses.len()
                            }
                        };
                        if has_item {
                            self.study_detail_scroll = 0;
                            self.mode = Mode::StudyDetail;
                        }
                    }
                    _ => {}
                }
            }
            Action::EnqueueOrStage => {
                if self.mode == Mode::Visual && !self.visual_selected_groups.is_empty() {
                    let ids: Vec<i64> = self.visual_selected_groups.iter().copied().collect();
                    effects.push(SideEffect::StageChain { group_ids: ids });
                    self.visual_selected_groups.clear();
                    self.mode = Mode::Normal;
                    return effects;
                }
                if let Some(gid) = self.active_group_id() {
                    if let Some(g) = self.groups_by_id.get(&gid) {
                        if g.auto_enrollment {
                            self.set_toast(
                                self.i18n
                                    .tf("warnings.auto_enrollment", &[("id", &gid.to_string())]),
                                true,
                            );
                        } else if g.can_enqueue && !g.is_enrolled && !g.is_enqueued {
                            effects.push(SideEffect::PrototypeAction {
                                group_id: gid,
                                action: PrototypeAction::Enqueue,
                            });
                        } else {
                            let course_id = self.selected_course().map(|c| c.id);
                            effects.push(SideEffect::StageQueue {
                                action_type: ActionType::Enqueue,
                                group_id: gid,
                                course_id,
                                priority: 5,
                            });
                        }
                    }
                }
            }
            Action::DequeueOrRemove | Action::DeleteItem => match self.tab {
                Tab::Queue => {
                    if let Some(act) = self.queued_actions.get(self.queue_cursor) {
                        effects.push(SideEffect::RemoveQueueAction(act.id));
                    }
                }
                Tab::Inbox if self.inbox_focus == InboxFocus::Notifications => {
                    if let Some(n) = self.notifications.get(self.notif_cursor) {
                        effects.push(SideEffect::DeleteNotification(n.id.clone()));
                    }
                }
                Tab::StudyPlan if self.study_focus == StudyPlanFocus::Courses => {
                    if let Some(item) = self.study_evaluation.courses.get(self.study_course_cursor)
                    {
                        match item.source {
                            crate::study::CourseSource::ManualCredit(id) => {
                                effects.push(SideEffect::DeleteManualCredit(id));
                            }
                            _ => {
                                effects.push(SideEffect::ToggleCourseExcluded {
                                    slug: item.slug.clone(),
                                    excluded: !item.excluded,
                                });
                            }
                        }
                    }
                }
                _ => {
                    if let Some(gid) = self.active_group_id() {
                        effects.push(SideEffect::PrototypeAction {
                            group_id: gid,
                            action: PrototypeAction::Dequeue,
                        });
                    }
                }
            },
            Action::ClearAllItems => {
                if self.tab == Tab::Inbox {
                    effects.push(SideEffect::ClearNotifications);
                }
            }
            Action::TogglePin => {
                if self.mode == Mode::Visual && !self.visual_selected_groups.is_empty() {
                    for &gid in &self.visual_selected_groups {
                        let act = if self
                            .groups_by_id
                            .get(&gid)
                            .map(|g| g.is_pinned)
                            .unwrap_or(false)
                        {
                            PrototypeAction::Unpin
                        } else {
                            PrototypeAction::Pin
                        };
                        effects.push(SideEffect::PrototypeAction {
                            group_id: gid,
                            action: act,
                        });
                    }
                    self.visual_selected_groups.clear();
                    self.mode = Mode::Normal;
                    return effects;
                }
                if let Some(gid) = self.active_group_id() {
                    let act = if self
                        .groups_by_id
                        .get(&gid)
                        .map(|g| g.is_pinned)
                        .unwrap_or(false)
                    {
                        PrototypeAction::Unpin
                    } else {
                        PrototypeAction::Pin
                    };
                    effects.push(SideEffect::PrototypeAction {
                        group_id: gid,
                        action: act,
                    });
                }
            }
            Action::SetPriority => {
                if self.tab == Tab::Queue {
                    if let Some(act) = self.queued_actions.get(self.queue_cursor) {
                        self.priority_target = Some(PriorityTarget::LocalAction(act.id));
                        self.priority_buf = act.priority.to_string();
                        self.mode = Mode::Priority;
                    }
                } else if let Some(gid) = self.active_group_id() {
                    self.priority_target = Some(PriorityTarget::ServerGroup(gid));
                    self.priority_buf = self
                        .groups_by_id
                        .get(&gid)
                        .and_then(|g| g.priority)
                        .unwrap_or(5)
                        .to_string();
                    self.mode = Mode::Priority;
                }
            }
            Action::IncreasePriority => {
                if self.tab == Tab::Queue {
                    if let Some(act) = self.queued_actions.get(self.queue_cursor) {
                        let next = (act.priority + 1).min(10);
                        effects.push(SideEffect::SetLocalQueuePriority {
                            action_id: act.id,
                            priority: next,
                        });
                    }
                } else if let Some(gid) = self.active_group_id() {
                    let cur = self
                        .groups_by_id
                        .get(&gid)
                        .and_then(|g| g.priority)
                        .unwrap_or(5);
                    effects.push(SideEffect::SetPriority {
                        group_id: gid,
                        priority: (cur + 1).min(10),
                    });
                }
            }
            Action::DecreasePriority => {
                if self.tab == Tab::Queue {
                    if let Some(act) = self.queued_actions.get(self.queue_cursor) {
                        let next = act.priority.saturating_sub(1).max(1);
                        effects.push(SideEffect::SetLocalQueuePriority {
                            action_id: act.id,
                            priority: next,
                        });
                    }
                } else if let Some(gid) = self.active_group_id() {
                    let cur = self
                        .groups_by_id
                        .get(&gid)
                        .and_then(|g| g.priority)
                        .unwrap_or(5);
                    effects.push(SideEffect::SetPriority {
                        group_id: gid,
                        priority: cur.saturating_sub(1).max(1),
                    });
                }
            }
            Action::ToggleArmQueue => effects.push(SideEffect::ToggleArm),
            Action::RunCheck => effects.push(SideEffect::RunValidation),
            Action::Refresh => effects.push(SideEffect::SyncAll),
            Action::ToggleSemester => {
                if self.tab == Tab::Timetable {
                    self.open_semester_selector();
                } else if self.tab == Tab::StudyPlan {
                    self.study_scope = self.study_scope.next();
                    self.recompute_study_evaluation();
                    let label = self.i18n.t_owned(self.study_scope.i18n_key());
                    self.set_toast(
                        self.i18n.tf("study.scope_set_toast", &[("scope", &label)]),
                        false,
                    );
                    effects.push(SideEffect::SaveStudyScope(self.study_scope));
                }
            }
            Action::PrevSemester => {
                if self.tab == Tab::Timetable {
                    effects.extend(self.cycle_timetable_semester(false));
                }
            }
            Action::NextSemester => {
                if self.tab == Tab::Timetable {
                    effects.extend(self.cycle_timetable_semester(true));
                }
            }
            Action::CyclePlan => {
                let next = self.study_evaluation.plan_id.next();
                self.study_plan_override = Some(next);
                self.recompute_study_evaluation();
                let label = self.i18n.t_owned(next.i18n_name_key());
                self.set_toast(
                    self.i18n.tf("study.plan_set_toast", &[("plan", &label)]),
                    false,
                );
                effects.push(SideEffect::SaveStudyPlanOverride(Some(next)));
            }
            Action::AddCredit => {
                self.return_mode = self.mode;
                self.add_credit_modal = AddCreditModalState::new(&self.i18n);
                self.mode = Mode::AddCredit;
            }
            Action::SyncHistory => {
                if self.session.is_none() {
                    self.set_toast(self.i18n.t_owned("auth.auth_required"), true);
                } else {
                    self.set_toast(self.i18n.t_owned("study.sync_started"), false);
                    effects.push(SideEffect::SyncStudyHistory {
                        all_semesters: false,
                        force: true,
                    });
                }
            }
            Action::ToggleSyllabus => {
                self.show_syllabus = !self.show_syllabus;
                if self.show_syllabus {
                    if let Some(c) = self.selected_course().cloned() {
                        if let Some(slug) = c.slug.or_else(|| {
                            self.groups_by_course
                                .get(&c.id)
                                .and_then(|ids| ids.first())
                                .and_then(|gid| self.groups_by_id.get(gid))
                                .and_then(|g| g.course.slug().map(ToString::to_string))
                        }) {
                            effects.push(SideEffect::FetchCourseDetail {
                                course_id: c.id,
                                slug,
                            });
                        }
                    }
                }
            }
            Action::SearchNext => self.move_cursor_down(1),
            Action::SearchPrev => self.move_cursor_up(1),
            Action::SwitchSubPane => {
                if self.tab == Tab::Inbox {
                    self.inbox_focus = match self.inbox_focus {
                        InboxFocus::Notifications => InboxFocus::NewsList,
                        InboxFocus::NewsList => InboxFocus::Notifications,
                    };
                }
            }
        }

        effects
    }

    fn current_list_len(&self) -> usize {
        match self.tab {
            Tab::Timetable => self.visible_timetable_groups().len(),
            Tab::Courses => match self.courses_focus {
                CoursesFocus::CourseList => self.filtered_course_indices.len(),
                CoursesFocus::GroupsTable => self.selected_course_groups().len(),
            },
            Tab::Queue => self.queued_actions.len(),
            Tab::Profile => self
                .profile
                .as_ref()
                .map(|p| p.group_opening_times.len())
                .unwrap_or(0),
            Tab::Inbox => match self.inbox_focus {
                InboxFocus::Notifications => self.notifications.len(),
                InboxFocus::NewsList => self.news.len(),
            },
            Tab::StudyPlan => match self.study_focus {
                StudyPlanFocus::Requirements => self.study_evaluation.requirements.len(),
                StudyPlanFocus::Courses => self.study_evaluation.courses.len(),
            },
        }
    }

    fn move_cursor_down(&mut self, by: usize) {
        let len = self.current_list_len();
        if len == 0 {
            return;
        }
        let max_idx = len - 1;
        let cur = self.current_cursor_mut();
        *cur = (*cur).saturating_add(by).min(max_idx);
        if self.mode == Mode::Visual && self.tab == Tab::Courses {
            if let Some(gid) = self.active_group_id() {
                self.visual_selected_groups.insert(gid);
            }
        }
    }

    fn move_cursor_up(&mut self, by: usize) {
        let cur = self.current_cursor_mut();
        *cur = cur.saturating_sub(by);
        if self.mode == Mode::Visual && self.tab == Tab::Courses {
            if let Some(gid) = self.active_group_id() {
                self.visual_selected_groups.insert(gid);
            }
        }
    }

    fn jump_to_line(&mut self, target: usize) {
        let len = self.current_list_len();
        if len == 0 {
            return;
        }
        let max_idx = len - 1;
        *self.current_cursor_mut() = target.min(max_idx);
    }

    fn current_cursor_mut(&mut self) -> &mut usize {
        match self.tab {
            Tab::Timetable => &mut self.timetable_cursor,
            Tab::Courses => match self.courses_focus {
                CoursesFocus::CourseList => &mut self.course_cursor,
                CoursesFocus::GroupsTable => &mut self.group_cursor,
            },
            Tab::Queue => &mut self.queue_cursor,
            Tab::Profile => &mut self.profile_cursor,
            Tab::Inbox => match self.inbox_focus {
                InboxFocus::Notifications => &mut self.notif_cursor,
                InboxFocus::NewsList => &mut self.news_cursor,
            },
            Tab::StudyPlan => match self.study_focus {
                StudyPlanFocus::Requirements => &mut self.study_req_cursor,
                StudyPlanFocus::Courses => &mut self.study_course_cursor,
            },
        }
    }

    pub fn update_command_suggestions(&mut self) {
        let prefix = self.command_input.trim_start();
        if let Some(arg) = prefix.strip_prefix("theme ") {
            let arg_l = arg.trim_start().to_ascii_lowercase();
            let presets = Theme::available_presets();
            let mut matches: Vec<String> = presets
                .iter()
                .filter(|p| p.to_ascii_lowercase().starts_with(&arg_l))
                .map(|p| format!("theme {p}"))
                .collect();
            if matches.is_empty() {
                matches = presets
                    .iter()
                    .filter(|p| p.to_ascii_lowercase().contains(&arg_l))
                    .map(|p| format!("theme {p}"))
                    .collect();
            }
            self.command_suggestions = matches;
        } else if let Some(arg) = prefix.strip_prefix("lang ") {
            let arg_l = arg.trim_start().to_ascii_lowercase();
            self.command_suggestions = ["en", "pl"]
                .iter()
                .filter(|l| l.starts_with(&arg_l))
                .map(|l| format!("lang {l}"))
                .collect();
        } else if let Some(arg) = prefix.strip_prefix("plan ") {
            let arg_l = arg.trim_start().to_ascii_lowercase();
            self.command_suggestions = [
                "auto",
                "inf-inz-2024",
                "inf-lic-2022",
                "inf-inz-2019",
                "inf-lic-2019",
                "inf-mgr-2024",
            ]
            .iter()
            .filter(|p| p.starts_with(&arg_l))
            .map(|p| format!("plan {p}"))
            .collect();
        } else if let Some(arg) = prefix.strip_prefix("scope ") {
            let arg_l = arg.trim_start().to_ascii_lowercase();
            self.command_suggestions = ["completed", "enrolled", "planned"]
                .iter()
                .filter(|s| s.starts_with(&arg_l))
                .map(|s| format!("scope {s}"))
                .collect();
        } else {
            let all = [
                "arm",
                "check",
                "credit add ",
                "disarm",
                "enroll ",
                "export csv ",
                "export ics ",
                "help",
                "lang ",
                "login",
                "plan ",
                "priority ",
                "quit",
                "refresh",
                "reload",
                "scope ",
                "semester ",
                "stage ",
                "sync",
                "sync-history",
                "theme ",
                "unenroll ",
            ];
            self.command_suggestions = all
                .iter()
                .filter(|cmd| cmd.starts_with(prefix))
                .map(|s| (*s).to_string())
                .collect();
        }
        self.command_sugg_idx = 0;
    }

    pub fn execute_command(&mut self, raw: &str) -> Vec<SideEffect> {
        let trimmed = raw.trim();
        let mut parts = trimmed.split_whitespace();
        let Some(cmd) = parts.next() else {
            return Vec::new();
        };

        match cmd {
            "q" | "quit" | "wq" => {
                self.should_quit = true;
                vec![SideEffect::Quit]
            }
            "sync" | "refresh" => vec![SideEffect::SyncAll],
            "arm" => vec![SideEffect::ArmQueue],
            "disarm" => vec![SideEffect::DisarmQueue],
            "check" => vec![SideEffect::RunValidation],
            "help" | "h" => {
                self.mode = Mode::Help;
                Vec::new()
            }
            "login" => {
                self.mode = Mode::Login;
                Vec::new()
            }
            "reload" => vec![SideEffect::ReloadConfig],
            "semester" | "sem" => {
                let arg = parts.collect::<Vec<_>>().join(" ");
                let arg_trim = arg.trim();
                if arg_trim.is_empty() {
                    self.tab = Tab::Timetable;
                    self.open_semester_selector();
                    Vec::new()
                } else if arg_trim.eq_ignore_ascii_case("prototype")
                    || arg_trim.eq_ignore_ascii_case("prototyp")
                {
                    self.tab = Tab::Timetable;
                    self.timetable_prototype_mode = true;
                    self.timetable_source = TimetableSource::Prototype;
                    self.timetable_cursor = 0;
                    Vec::new()
                } else if arg_trim.eq_ignore_ascii_case("current") {
                    self.tab = Tab::Timetable;
                    self.timetable_prototype_mode = false;
                    self.timetable_cursor = 0;
                    vec![SideEffect::FetchTimetable(None)]
                } else if let Ok(id) = arg_trim.parse::<i64>() {
                    self.tab = Tab::Timetable;
                    self.timetable_prototype_mode = false;
                    self.timetable_cursor = 0;
                    let name = self
                        .available_semesters
                        .iter()
                        .find(|s| s.id == id)
                        .map(|s| s.name.clone())
                        .unwrap_or_else(|| format!("#{id}"));
                    self.timetable_source = TimetableSource::Semester { id: Some(id), name };
                    vec![SideEffect::FetchTimetable(Some(id))]
                } else {
                    let q = crate::study::classifier::normalize_polish(arg_trim);
                    if let Some(found) = self
                        .available_semesters
                        .iter()
                        .find(|s| crate::study::classifier::normalize_polish(&s.name).contains(&q))
                        .cloned()
                    {
                        self.tab = Tab::Timetable;
                        self.timetable_prototype_mode = false;
                        self.timetable_cursor = 0;
                        self.timetable_source = TimetableSource::Semester {
                            id: Some(found.id),
                            name: found.name,
                        };
                        vec![SideEffect::FetchTimetable(Some(found.id))]
                    } else {
                        self.set_toast("Usage: :semester <prototype|current|id|name>", true);
                        Vec::new()
                    }
                }
            }
            "sync-history" => {
                self.set_toast(self.i18n.t_owned("study.sync_started"), false);
                vec![SideEffect::SyncStudyHistory {
                    all_semesters: false,
                    force: true,
                }]
            }
            "plan" => {
                if let Some(arg) = parts.next() {
                    if arg.eq_ignore_ascii_case("auto") {
                        self.study_plan_override = None;
                        self.recompute_study_evaluation();
                        let label = self
                            .i18n
                            .t_owned(self.study_evaluation.plan_id.i18n_name_key());
                        self.set_toast(
                            self.i18n.tf("study.plan_set_toast", &[("plan", &label)]),
                            false,
                        );
                        vec![SideEffect::SaveStudyPlanOverride(None)]
                    } else if let Some(pid) = StudyPlanId::parse(arg) {
                        self.study_plan_override = Some(pid);
                        self.recompute_study_evaluation();
                        let label = self.i18n.t_owned(pid.i18n_name_key());
                        self.set_toast(
                            self.i18n.tf("study.plan_set_toast", &[("plan", &label)]),
                            false,
                        );
                        vec![SideEffect::SaveStudyPlanOverride(Some(pid))]
                    } else {
                        self.set_toast(
                            "Usage: :plan <auto|inf-inz-2024|inf-lic-2022|inf-inz-2019|inf-lic-2019|inf-mgr-2024>",
                            true,
                        );
                        Vec::new()
                    }
                } else {
                    self.tab = Tab::StudyPlan;
                    Vec::new()
                }
            }
            "scope" => {
                if let Some(arg) = parts.next().and_then(EvaluationScope::parse) {
                    self.study_scope = arg;
                    self.recompute_study_evaluation();
                    let label = self.i18n.t_owned(arg.i18n_key());
                    self.set_toast(
                        self.i18n.tf("study.scope_set_toast", &[("scope", &label)]),
                        false,
                    );
                    vec![SideEffect::SaveStudyScope(arg)]
                } else {
                    self.set_toast("Usage: :scope <completed|enrolled|planned>", true);
                    Vec::new()
                }
            }
            "credit" => {
                let sub = parts.next().unwrap_or("");
                if sub == "add" {
                    let cat = parts.next().unwrap_or("");
                    let ects = parts.next().and_then(|s| s.parse::<i32>().ok());
                    let title: String = parts.collect::<Vec<_>>().join(" ");
                    if parse_manual_category(cat).is_some() && ects.is_some() && !title.is_empty() {
                        vec![SideEffect::AddManualCredit(NewManualCredit {
                            title,
                            ects: ects.unwrap_or(0),
                            category: cat.to_string(),
                            tags: Vec::new(),
                            semester: None,
                            note: None,
                        })]
                    } else {
                        self.set_toast("Usage: :credit add <category> <ects> <title...>", true);
                        Vec::new()
                    }
                } else {
                    self.set_toast("Usage: :credit add <category> <ects> <title...>", true);
                    Vec::new()
                }
            }
            "arm!" => vec![SideEffect::ArmQueue],
            "enroll" => {
                if let Some(gid) = parts.next().and_then(|s| s.parse::<i64>().ok()) {
                    vec![SideEffect::PrototypeAction {
                        group_id: gid,
                        action: PrototypeAction::Enqueue,
                    }]
                } else {
                    self.set_toast("Usage: :enroll <group_id>", true);
                    Vec::new()
                }
            }
            "unenroll" | "dequeue" => {
                if let Some(gid) = parts.next().and_then(|s| s.parse::<i64>().ok()) {
                    vec![SideEffect::PrototypeAction {
                        group_id: gid,
                        action: PrototypeAction::Dequeue,
                    }]
                } else {
                    self.set_toast("Usage: :unenroll <group_id>", true);
                    Vec::new()
                }
            }
            "stage" => {
                let gid = parts.next().and_then(|s| s.parse::<i64>().ok());
                let prio = parts
                    .next()
                    .and_then(|s| s.parse::<u8>().ok())
                    .unwrap_or(5)
                    .clamp(1, 10);
                if let Some(group_id) = gid {
                    vec![SideEffect::StageQueue {
                        action_type: ActionType::Enqueue,
                        group_id,
                        course_id: None,
                        priority: prio,
                    }]
                } else {
                    self.set_toast("Usage: :stage <group_id> [priority]", true);
                    Vec::new()
                }
            }
            "priority" | "prio" => {
                let gid = parts.next().and_then(|s| s.parse::<i64>().ok());
                let prio = parts.next().and_then(|s| s.parse::<u8>().ok());
                if let (Some(group_id), Some(priority)) = (gid, prio) {
                    vec![SideEffect::SetPriority {
                        group_id,
                        priority: priority.clamp(1, 10),
                    }]
                } else {
                    self.set_toast("Usage: :priority <group_id> <1..10>", true);
                    Vec::new()
                }
            }
            "theme" => {
                if let Some(name) = parts.next() {
                    if let Some(canonical) = Theme::find_preset(name) {
                        self.config.ui.theme = canonical.to_string();
                        self.theme = self.config.build_theme();
                        self.set_toast(format!("Theme: {}", self.theme.name), false);
                        vec![SideEffect::SaveTheme(canonical.to_string())]
                    } else {
                        self.set_toast(
                            format!(
                                "Unknown theme '{name}'. Themes: {}",
                                Theme::available_presets().join(", ")
                            ),
                            true,
                        );
                        Vec::new()
                    }
                } else {
                    self.set_toast(
                        format!("Themes: {}", Theme::available_presets().join(", ")),
                        false,
                    );
                    Vec::new()
                }
            }
            "lang" => {
                if let Some(l) = parts.next().and_then(Locale::parse) {
                    self.i18n.set_locale(l);
                    self.config.general.language = l.as_code().to_string();
                    self.set_toast(format!("Language: {}", l.as_code()), false);
                    vec![SideEffect::SaveLanguage(l)]
                } else {
                    self.set_toast("Usage: :lang <en|pl>", true);
                    Vec::new()
                }
            }
            "tab" => {
                if let Some(n) = parts.next().and_then(|s| s.parse::<usize>().ok()) {
                    if let Some(t) = Tab::from_one_based(n) {
                        self.tab = t;
                    }
                }
                Vec::new()
            }
            "export" => {
                let kind = parts.next().unwrap_or("");
                let path = parts.next().unwrap_or("timetable");
                match kind {
                    "ics" => vec![SideEffect::ExportIcs(PathBuf::from(path))],
                    "csv" => vec![SideEffect::ExportCsv(PathBuf::from(path))],
                    _ => {
                        self.set_toast("Usage: :export <ics|csv> <path>", true);
                        Vec::new()
                    }
                }
            }
            _ => {
                self.set_toast(format!("Unknown command: {cmd}"), true);
                Vec::new()
            }
        }
    }
}

pub fn format_countdown(dur: chrono::Duration) -> String {
    let secs = dur.num_seconds().max(0);
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3600;
    let mins = (secs % 3600) / 60;
    let rem_secs = secs % 60;
    if days > 0 {
        format!("{days}d {hours:02}:{mins:02}:{rem_secs:02}")
    } else {
        format!("{hours:02}:{mins:02}:{rem_secs:02}")
    }
}
