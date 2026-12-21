use crate::Error;
use crate::addressbook::AddressbookResourceService;
use axum::{
    extract::{Path, State},
    response::{IntoResponse, Response},
};
use caldata::VcardParser;
use http::StatusCode;
use rustical_dav_push::DavPushStore;
use rustical_store::{Addressbook, AddressbookStore, auth::Principal};
use tracing::instrument;
use uuid::Uuid;

#[instrument(skip(resource_service))]
pub async fn route_import<AS: AddressbookStore, DP: DavPushStore>(
    Path((principal, addressbook_id)): Path<(String, String)>,
    user: Principal,
    State(resource_service): State<AddressbookResourceService<AS, DP>>,
    body: String,
) -> Result<Response, Error> {
    if !user.is_principal(&principal) {
        return Err(Error::Unauthorized);
    }

    let parser = VcardParser::from_slice(body.as_bytes());

    let mut objects = vec![];
    for res in parser {
        let mut card = match res {
            Ok(card) => card,
            Err(err) => return Ok((StatusCode::BAD_REQUEST, err.to_string()).into_response()),
        };
        let existing = card.get_uid().map(ToOwned::to_owned);
        let uid = existing.unwrap_or_else(|| {
            let uid = Uuid::new_v4().to_string();
            card.set_uid(Some(uid.clone()));
            uid
        });
        objects.push((uid, card.into()));
    }

    if objects.is_empty() {
        return Ok((StatusCode::BAD_REQUEST, "empty addressbook data").into_response());
    }

    let addressbook = Addressbook {
        principal,
        id: addressbook_id,
        displayname: None,
        description: None,
        deleted_at: None,
        synctoken: 0,
        push_topic: uuid::Uuid::new_v4().to_string(),
    };

    let addr_store = resource_service.addr_store;
    addr_store
        .import_addressbook(addressbook, objects, false)
        .await?;

    Ok(StatusCode::OK.into_response())
}
