use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::i18n::I18n;
use crate::storage::db::{ActionStatus, ActionType};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ValidationWarning {
    EctsLimitExceeded {
        current: i32,
        staged: i32,
        total: i32,
        limit: i32,
    },
    TimeConflict {
        group_a: i64,
        group_b: i64,
        details: String,
    },
    AutoEnrollmentGroup {
        group_id: i64,
    },
    SessionExpiresBeforeOpening {
        expires: DateTime<Utc>,
        opens: DateTime<Utc>,
    },
    MissingOpeningTime {
        group_id: i64,
    },
    DuplicateGroup {
        group_id: i64,
    },
}

impl ValidationWarning {
    pub fn format(&self, i18n: &I18n) -> String {
        match self {
            Self::EctsLimitExceeded { total, limit, .. } => i18n.tf(
                "warnings.ects_exceeded",
                &[("total", &total.to_string()), ("limit", &limit.to_string())],
            ),
            Self::TimeConflict {
                group_a,
                group_b,
                details,
            } => i18n.tf(
                "warnings.time_conflict",
                &[
                    ("a", &group_a.to_string()),
                    ("b", &group_b.to_string()),
                    ("details", details),
                ],
            ),
            Self::AutoEnrollmentGroup { group_id } => {
                i18n.tf("warnings.auto_enrollment", &[("id", &group_id.to_string())])
            }
            Self::SessionExpiresBeforeOpening { expires, opens } => i18n.tf(
                "warnings.session_expiry",
                &[
                    ("expires", &expires.format("%Y-%m-%d %H:%M").to_string()),
                    ("opens", &opens.format("%Y-%m-%d %H:%M").to_string()),
                ],
            ),
            Self::MissingOpeningTime { group_id } => i18n.tf(
                "warnings.missing_opening_time",
                &[("id", &group_id.to_string())],
            ),
            Self::DuplicateGroup { group_id } => {
                i18n.tf("warnings.duplicate_group", &[("id", &group_id.to_string())])
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationReport {
    pub current_ects: i32,
    pub staged_added_ects: i32,
    pub projected_total_ects: i32,
    pub ects_limit: i32,
    pub warnings: Vec<ValidationWarning>,
}

impl ValidationReport {
    pub fn has_errors(&self) -> bool {
        self.warnings.iter().any(|w| {
            matches!(
                w,
                ValidationWarning::EctsLimitExceeded { .. }
                    | ValidationWarning::AutoEnrollmentGroup { .. }
                    | ValidationWarning::SessionExpiresBeforeOpening { .. }
            )
        })
    }

    pub fn format_warnings(&self, i18n: &I18n) -> Vec<String> {
        self.warnings.iter().map(|w| w.format(i18n)).collect()
    }
}

#[derive(Debug, Clone)]
pub enum QueueEvent {
    StatusChanged {
        action_id: i64,
        group_id: i64,
        status: ActionStatus,
    },
    ActionSucceeded {
        action_id: i64,
        group_id: i64,
        action_type: ActionType,
    },
    ActionFailed {
        action_id: i64,
        group_id: i64,
        error: String,
    },
    EnrolledDetected {
        group_id: i64,
        course_name: String,
    },
    ArmChanged(bool),
    ClockSynced(i64),
    LogAppended(String),
}
