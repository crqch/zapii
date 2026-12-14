use serde_json::json;
use url::form_urlencoded;

use crate::api::client::{ApiError, FormOutcome, ZapisyClient};
use crate::api::models::{
    CourseDetail, GroupJson, GroupRoster, NewsPage, Notification, PrototypeAction,
    PrototypeBootstrap, StudentProfile, TimetablePage,
};
use crate::api::parsers::{
    course::{parse_course_detail_html, parse_django_messages},
    group::parse_group_roster_html,
    news::parse_news_html,
    profile::parse_profile_html,
    prototype::{parse_prototype_html, parse_timetable_html},
};

impl ZapisyClient {
    pub async fn fetch_prototype(&self) -> Result<PrototypeBootstrap, ApiError> {
        let html = self.get_text("/timetable/prototype/").await?;
        parse_prototype_html(&html)
    }

    pub async fn fetch_course_groups(&self, course_id: i64) -> Result<Vec<GroupJson>, ApiError> {
        let path = format!("/timetable/prototype/course/{course_id}/");
        self.get_json(&path).await
    }

    pub async fn update_groups(&self, group_ids: &[i64]) -> Result<Vec<GroupJson>, ApiError> {
        self.post_json("/timetable/prototype/update/", &group_ids)
            .await
    }

    pub async fn prototype_action(
        &self,
        group_id: i64,
        action: PrototypeAction,
    ) -> Result<(), ApiError> {
        let path = format!("/timetable/prototype/action/{group_id}/");
        let body = json!({ "action": action.as_str() });
        self.post_json_no_content(&path, &body).await
    }

    pub async fn set_queue_priority(&self, group_id: i64, priority: u8) -> Result<(), ApiError> {
        let clamped = priority.clamp(1, 10);
        let gid_str = group_id.to_string();
        let prio_str = clamped.to_string();
        let outcome = self
            .post_form_follow(
                "/records/queue-set-priority/",
                &[("group_id", &gid_str), ("priority", &prio_str)],
            )
            .await?;
        match outcome {
            FormOutcome::Ok(html) | FormOutcome::Redirect { body: html, .. } => {
                let msgs = parse_django_messages(&html);
                if msgs.iter().any(|m| {
                    m.to_ascii_lowercase().contains("nie zmieniony")
                        || m.to_ascii_lowercase().contains("not changed")
                }) {
                    return Err(ApiError::Forbidden(msgs.join("; ")));
                }
                Ok(())
            }
        }
    }

    pub async fn records_enqueue(&self, group_id: i64) -> Result<Vec<String>, ApiError> {
        let gid = group_id.to_string();
        let outcome = self
            .post_form_follow("/records/enqueue/", &[("group_id", &gid)])
            .await?;
        Ok(match outcome {
            FormOutcome::Ok(html) | FormOutcome::Redirect { body: html, .. } => {
                parse_django_messages(&html)
            }
        })
    }

    pub async fn records_dequeue(&self, group_id: i64) -> Result<Vec<String>, ApiError> {
        let gid = group_id.to_string();
        let outcome = self
            .post_form_follow("/records/dequeue/", &[("group_id", &gid)])
            .await?;
        Ok(match outcome {
            FormOutcome::Ok(html) | FormOutcome::Redirect { body: html, .. } => {
                parse_django_messages(&html)
            }
        })
    }

    pub async fn fetch_profile(&self) -> Result<StudentProfile, ApiError> {
        let html = self.get_text("/users/").await?;
        Ok(parse_profile_html(&html, None))
    }

    pub async fn fetch_course_detail(&self, slug: &str) -> Result<CourseDetail, ApiError> {
        let clean_slug = slug.trim_start_matches('/').trim_start_matches("courses/");
        let path = format!("/courses/{clean_slug}");
        let html = self.get_text(&path).await?;
        Ok(parse_course_detail_html(clean_slug, &html))
    }

    pub async fn fetch_group_roster(&self, group_id: i64) -> Result<GroupRoster, ApiError> {
        let path = format!("/courses/group/{group_id}");
        let html = self.get_text(&path).await?;
        Ok(parse_group_roster_html(group_id, &html))
    }

    pub async fn fetch_timetable(
        &self,
        semester_id: Option<i64>,
    ) -> Result<TimetablePage, ApiError> {
        let path = match semester_id {
            Some(id) => format!("/timetable/semester/{id}/"),
            None => "/timetable/".to_string(),
        };
        let html = self.get_text(&path).await?;
        parse_timetable_html(&html)
    }

    pub async fn fetch_calendar_csv(&self) -> Result<String, ApiError> {
        self.get_text("/timetable/calendar-export/").await
    }

    pub async fn fetch_notifications(&self) -> Result<Vec<Notification>, ApiError> {
        self.get_json("/notifications/get").await
    }

    pub async fn delete_notification(&self, uuid: &str) -> Result<Vec<Notification>, ApiError> {
        let body = json!({ "uuid": uuid });
        self.post_json("/notifications/delete", &body).await
    }

    pub async fn delete_all_notifications(&self) -> Result<Vec<Notification>, ApiError> {
        self.post_json("/notifications/delete/all", &json!({}))
            .await
    }

    pub async fn fetch_news(&self, page: u32, query: Option<&str>) -> Result<NewsPage, ApiError> {
        let page = page.max(1);
        let path = {
            let mut qs = form_urlencoded::Serializer::new(String::new());
            qs.append_pair("page", &page.to_string());
            if let Some(q) = query.filter(|s| !s.trim().is_empty()) {
                qs.append_pair("q", q.trim());
            }
            format!("/news/?{}", qs.finish())
        };
        let html = self.get_text(&path).await?;
        Ok(parse_news_html(&html, page))
    }
}
