use super::{
    NextcloudFlow, NextcloudFlows, NextcloudLoginPoll, NextcloudLoginResponse,
    NextcloudSuccessResponse,
};
use crate::penates::{Shell, public};
use crate::routes::app_token::generate_app_token;
use axum::{
    Extension, Form, Json,
    extract::Path,
    response::{IntoResponse, Response},
};
use axum_extra::TypedHeader;
use chrono::{Duration, Utc};
use headers::{HeaderMapExt, Host, UserAgent};
use http::{HeaderMap, StatusCode};
use rustical_store::auth::{AuthenticationProvider, Principal};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tracing::instrument;

const MAX_FLOWS: usize = 2000;
const MAX_APP_NAME: usize = 100;

pub async fn post_nextcloud_login(
    Extension(state): Extension<Arc<NextcloudFlows>>,
    TypedHeader(host): TypedHeader<Host>,
    headers: HeaderMap,
) -> Result<Json<NextcloudLoginResponse>, StatusCode> {
    let flow_id = uuid::Uuid::new_v4().to_string();
    let token = uuid::Uuid::new_v4().to_string();

    let app_name = headers.typed_get::<UserAgent>().map_or_else(
        || "Unnamed Client".to_owned(),
        |ua| ua.to_string().chars().take(MAX_APP_NAME).collect(),
    );

    {
        let mut flows = state.flows.write().await;
        // Flows must not last longer than 10 minutes
        // We also enforce that condition here to prevent a memory leak where unpolled flows would
        // never be cleaned up
        flows.retain(|_, flow| Utc::now() - flow.created_at < Duration::minutes(10));
        // Anyone can start one: the oldest unanswered makes room.
        if flows.len() >= MAX_FLOWS {
            let oldest = flows
                .iter()
                .filter(|(_, f)| f.response.is_none())
                .min_by_key(|(_, f)| f.created_at)
                .map(|(id, _)| id.clone())
                .ok_or(StatusCode::TOO_MANY_REQUESTS)?;
            flows.remove(&oldest);
        }
        flows.insert(
            flow_id.clone(),
            NextcloudFlow {
                app_name: app_name.clone(),
                created_at: Utc::now(),
                token: token.clone(),
                response: None,
            },
        );
    }
    Ok(Json(NextcloudLoginResponse {
        login: format!("https://{host}/index.php/login/v2/flow/{flow_id}"),
        poll: NextcloudLoginPoll {
            token,
            endpoint: format!("https://{host}/index.php/login/v2/poll/{flow_id}"),
        },
    }))
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NextcloudPollForm {
    token: String,
}

#[allow(clippy::significant_drop_tightening)]
pub async fn post_nextcloud_poll(
    Extension(state): Extension<Arc<NextcloudFlows>>,
    Path(flow_id): Path<String>,
    Form(form): Form<NextcloudPollForm>,
) -> Response {
    let mut flows = state.flows.write().await;

    // Flows must not last longer than 10 minutes
    flows.retain(|_, flow| Utc::now() - flow.created_at < Duration::minutes(10));

    if let Some(flow) = flows.get(&flow_id).cloned() {
        if flow.token != form.token {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let Some(response) = flow.response else {
            return StatusCode::NOT_FOUND.into_response();
        };
        flows.remove(&flow_id);
        Json(response).into_response()
    } else {
        StatusCode::UNAUTHORIZED.into_response()
    }
}

#[instrument(skip(state, shell))]
pub async fn get_nextcloud_flow(
    Extension(state): Extension<Arc<NextcloudFlows>>,
    Path(flow_id): Path<String>,
    shell: Shell,
    user: Principal,
) -> Response {
    match state.flows.read().await.get(&flow_id) {
        Some(flow) if Utc::now() - flow.created_at < Duration::minutes(10) => {
            public::approve(&shell, &user, &flow.app_name)
        }
        _ => public::expired(&shell),
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NextcloudAuthorizeForm {
    app_name: String,
}

/// The app password is made here, while the approving session is live: it is listed under
/// Devices and can be revoked even before the app fetches it.
#[allow(clippy::significant_drop_tightening)]
#[instrument(skip(state, shell, auth_provider))]
pub async fn post_nextcloud_flow<AP: AuthenticationProvider>(
    shell: Shell,
    user: Principal,
    Extension(state): Extension<Arc<NextcloudFlows>>,
    Extension(auth_provider): Extension<Arc<AP>>,
    Path(flow_id): Path<String>,
    TypedHeader(host): TypedHeader<Host>,
    Form(form): Form<NextcloudAuthorizeForm>,
) -> Result<Response, rustical_store::Error> {
    let mut flows = state.flows.write().await;
    if let Some(flow) = flows.get_mut(&flow_id)
        && flow.response.is_none()
        && Utc::now() - flow.created_at < Duration::minutes(10)
    {
        let app_password = generate_app_token();
        auth_provider
            .add_app_token(&user.id, form.app_name.clone(), app_password.clone())
            .await?;
        flow.app_name = form.app_name;
        flow.response = Some(NextcloudSuccessResponse {
            server: format!("https://{host}"),
            login_name: user.id.clone(),
            app_password,
        });
        Ok(public::success(&shell, &user, &flow.app_name))
    } else {
        Ok(public::expired(&shell))
    }
}
