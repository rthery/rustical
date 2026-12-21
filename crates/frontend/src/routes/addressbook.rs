use std::sync::Arc;

use axum::{
    Extension,
    extract::Path,
    response::{IntoResponse, Redirect, Response},
};
use axum_extra::TypedHeader;
use headers::Referer;
use http::StatusCode;
use rustical_store::{AddressbookStore, PrefixedCalendarStore, auth::Principal};

use crate::penates::{Shell, books};

pub async fn route_addressbook<AS: AddressbookStore + PrefixedCalendarStore>(
    Path((owner, addrbook_id)): Path<(String, String)>,
    Extension(store): Extension<Arc<AS>>,
    shell: Shell,
    user: Principal,
) -> Result<Response, rustical_store::Error> {
    if !user.is_principal(&owner) {
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    }
    let addressbook = store.get_addressbook(&owner, &addrbook_id, true).await?;
    let meta = store.addressbook_metadata(&owner, &addrbook_id).await?;
    let birthday_id = format!("{}{}", AS::PREFIX, addrbook_id);
    let has_birthdays = match store.get_calendar(&owner, &birthday_id, true).await {
        Ok(_) => true,
        Err(rustical_store::Error::NotFound) => false,
        Err(err) => return Err(err),
    };
    Ok(books::one(
        &shell,
        &user,
        &meta,
        has_birthdays,
        &addressbook,
    ))
}

pub async fn route_addressbook_restore<AS: AddressbookStore>(
    Path((owner, addressbook_id)): Path<(String, String)>,
    Extension(store): Extension<Arc<AS>>,
    user: Principal,
    referer: Option<TypedHeader<Referer>>,
) -> Result<Response, rustical_store::Error> {
    if !user.is_principal(&owner) {
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    }
    store.restore_addressbook(&owner, &addressbook_id).await?;
    Ok(referer.map_or_else(
        || (StatusCode::CREATED, "Restored").into_response(),
        |referer| Redirect::to(&referer.to_string()).into_response(),
    ))
}
