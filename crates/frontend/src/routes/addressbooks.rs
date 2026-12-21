use crate::penates::{Shell, books};
use axum::{Extension, extract::Path, response::IntoResponse};
use http::StatusCode;
use rustical_store::{AddressbookStore, PrefixedCalendarStore, auth::Principal};
use std::sync::Arc;

pub async fn route_addressbooks<AS: AddressbookStore + PrefixedCalendarStore>(
    Path(user_id): Path<String>,
    Extension(addr_store): Extension<Arc<AS>>,
    shell: Shell,
    user: Principal,
) -> impl IntoResponse {
    if user_id != user.id {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let mut addressbooks = vec![];
    for group in user.memberships() {
        addressbooks.extend(addr_store.get_addressbooks(group).await.unwrap());
    }

    let mut addressbook_infos = vec![];
    for addressbook in addressbooks {
        let birthday_id = format!("{}{}", AS::PREFIX, addressbook.id);
        let has_birthdays = match addr_store
            .get_calendar(&addressbook.principal, &birthday_id, true)
            .await
        {
            Ok(_) => true,
            Err(rustical_store::Error::NotFound) => false,
            err => err.map(|_| true).unwrap(),
        };
        addressbook_infos.push((
            addr_store
                .addressbook_metadata(&addressbook.principal, &addressbook.id)
                .await
                .unwrap(),
            has_birthdays,
            addressbook,
        ));
    }

    books::list(&shell, &user, &addressbook_infos)
}
