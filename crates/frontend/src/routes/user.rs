use std::sync::Arc;

use crate::penates::{Shell, agenda::HOME, devices};
use axum::{
    Extension,
    extract::Path,
    response::{IntoResponse, Redirect},
};
use headers::{HeaderMapExt, UserAgent};
use http::{HeaderMap, StatusCode};
use rustical_penates::agenda;
use rustical_store::auth::{AuthenticationProvider, Principal};

pub async fn route_user_named<AP: AuthenticationProvider>(
    Path(user_id): Path<String>,
    Extension(auth_provider): Extension<Arc<AP>>,
    shell: Shell,
    user: Principal,
    headers: HeaderMap,
) -> impl IntoResponse {
    if user_id != user.id {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let ua = headers.typed_get::<UserAgent>();
    let ua = ua.as_ref().map_or("", UserAgent::as_str);
    let android = ua.contains("Android");
    let apple = ["iPhone", "iPad", "Macintosh"]
        .iter()
        .any(|d| ua.contains(d));

    let tokens = auth_provider.get_app_tokens(&user.id).await.unwrap();
    devices::page(&shell, &user, &tokens, android, apple)
}

pub async fn route_get_home(user: Principal) -> Redirect {
    Redirect::to(&format!("/frontend/user/{}", user.id))
}

pub async fn route_root(
    user: Option<Principal>,
    calendar: Option<Extension<agenda::Shared>>,
) -> Redirect {
    match user {
        Some(_) if calendar.is_some() => Redirect::to(HOME),
        Some(user) => route_get_home(user).await,
        None => Redirect::to("/frontend/login"),
    }
}
