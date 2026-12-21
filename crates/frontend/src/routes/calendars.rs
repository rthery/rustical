use std::sync::Arc;

use crate::penates::{Shell, calendars};
use axum::{Extension, extract::Path, response::IntoResponse};
use http::StatusCode;
use rustical_store::{CalendarStore, auth::Principal};

pub async fn route_calendars<CS: CalendarStore>(
    Path(user_id): Path<String>,
    Extension(cal_store): Extension<Arc<CS>>,
    shell: Shell,
    user: Principal,
) -> impl IntoResponse {
    if user_id != user.id {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let mut calendars = vec![];
    for group in user.memberships() {
        calendars.extend(cal_store.get_calendars(group).await.unwrap());
    }

    let mut calendar_infos = vec![];
    for calendar in calendars {
        calendar_infos.push((
            cal_store
                .calendar_metadata(&calendar.principal, &calendar.id)
                .await
                .unwrap(),
            calendar,
        ));
    }

    calendars::list(&shell, &user, &calendar_infos)
}
