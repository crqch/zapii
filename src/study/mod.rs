//! Study plan definitions, Zapisy course classification, ECTS evaluation, and history sync.

pub mod classifier;
pub mod evaluator;
pub mod plans;
pub mod sync;

pub use classifier::{classify_course, match_mandatory_course, parse_manual_category};
pub use evaluator::{
    available_courses_for_requirement, evaluate_study_plan, CandidateCourse, CourseSource,
    CurrentSemesterEcts, EctsCapSummary, EvaluationScope, RequirementGroup, RequirementResult,
    RequirementStatus, RequirementUnit, SemesterProgressSummary, StudyCourseItem, StudyEvaluation,
    StudyInputs,
};
pub use plans::{
    CourseCategory, MandatoryCourseSpec, SpecialtyTag, StudyPlanId, StudyPlanSpec, ThematicTag,
};
pub use sync::{
    build_study_evaluation, load_known_semesters, merge_known_semesters, sync_study_history,
    StudyEvalContext, SyncHistoryResult,
};
