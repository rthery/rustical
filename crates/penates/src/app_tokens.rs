//! `RustiCal`'s app tokens in Penates mode: core device tokens (scope `dav`) that follow
//! the owner's Atrium credential epoch. Every other principal store method is the inner
//! store's.

use std::cell::Cell;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::DateTime;
use penates_core::auth::Sessions;
use penates_core::db::Db;
use penates_core::tokens::{self, Credentials, NewRow};
use rustical_store::Error;
use rustical_store::auth::{AppToken, AuthenticationProvider, Principal};

pub const SCOPE: &str = "dav";

pub const APP_TOKEN_SCHEMA: &str = "
CREATE TABLE app_token (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES user (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    token_hash BLOB NOT NULL UNIQUE,
    scope TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER,
    epoch INTEGER NOT NULL,
    checked_at INTEGER NOT NULL,
    revoked_at INTEGER,
    revoked_reason TEXT
);
";

/// What the last token check of a request found, for the rate limit and the 503.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    None,
    Invalid,
    Unavailable,
}

/// Per-request state set by the Penates middleware around `RustiCal`'s handlers.
#[derive(Debug)]
pub struct RequestCtx {
    /// Hash of the signed-in session cookie, when the request has one.
    pub session: Option<[u8; 32]>,
    pub outcome: Cell<Outcome>,
}

tokio::task_local! {
    pub static REQUEST: RequestCtx;
}

fn record(outcome: Outcome) {
    let _ = REQUEST.try_with(|r| r.outcome.set(outcome));
}

fn other(message: &'static str) -> Error {
    Error::Other(anyhow::anyhow!(message))
}

fn db_error(e: penates_core::Error) -> Error {
    Error::Other(e.into())
}

/// Printed tokens carry `RustiCal`'s `<id prefix>_` hint before the secret.
fn secret(token: &str) -> &str {
    token.split_once('_').map_or(token, |(_, s)| s)
}

/// A token name within core's limits: control characters dropped, length capped.
fn token_name(name: &str) -> Option<String> {
    let mut out = String::with_capacity(name.len().min(tokens::MAX_NAME));
    for ch in name.trim().chars().filter(|c| !c.is_control()) {
        if out.len() + ch.len_utf8() > tokens::MAX_NAME {
            break;
        }
        out.push(ch);
    }
    tokens::valid_name(&out).then_some(out)
}

/// The principal store with app tokens replaced by core device tokens.
pub struct TokenAuth<AP: AuthenticationProvider> {
    inner: Arc<AP>,
    sessions: Arc<Sessions>,
    db: Db,
}

impl<AP: AuthenticationProvider> std::fmt::Debug for TokenAuth<AP> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenAuth").finish_non_exhaustive()
    }
}

impl<AP: AuthenticationProvider> TokenAuth<AP> {
    pub const fn new(inner: Arc<AP>, sessions: Arc<Sessions>, db: Db) -> Self {
        Self {
            inner,
            sessions,
            db,
        }
    }

    /// The Atrium id of the principal, `None` when no Atrium user has its name.
    async fn atrium_id(&self, principal: &str) -> Result<Option<i64>, Error> {
        let name = principal.to_owned();
        self.db
            .read(move |c| -> penates_core::Result<Option<i64>> {
                let mut stmt = c.prepare_cached("SELECT id FROM user WHERE name = ?1")?;
                let id = stmt.query_map([name], |r| r.get(0))?.next().transpose()?;
                Ok(id)
            })
            .await
            .map_err(db_error)
    }
}

#[async_trait]
impl<AP: AuthenticationProvider> AuthenticationProvider for TokenAuth<AP> {
    async fn get_principals(&self) -> Result<Vec<Principal>, Error> {
        self.inner.get_principals().await
    }

    async fn get_principal(&self, id: &str) -> Result<Option<Principal>, Error> {
        self.inner.get_principal(id).await
    }

    async fn remove_principal(&self, id: &str) -> Result<(), Error> {
        self.inner.remove_principal(id).await
    }

    async fn insert_principal(&self, user: Principal, overwrite: bool) -> Result<(), Error> {
        self.inner.insert_principal(user, overwrite).await
    }

    async fn validate_password(
        &self,
        user_id: &str,
        password_input: &str,
    ) -> Result<Option<Principal>, Error> {
        self.inner.validate_password(user_id, password_input).await
    }

    async fn validate_app_token(
        &self,
        user_id: &str,
        token: &str,
    ) -> Result<Option<Principal>, Error> {
        let checked = tokens::check(
            &self.sessions,
            &self.db,
            Some(user_id),
            secret(token),
            SCOPE,
        )
        .await;
        match checked {
            Ok(Credentials::Valid(_)) => self.inner.get_principal(user_id).await,
            Ok(Credentials::Unavailable) => {
                record(Outcome::Unavailable);
                Ok(None)
            }
            Ok(Credentials::Invalid | Credentials::Missing) => {
                record(Outcome::Invalid);
                Ok(None)
            }
            Err(e) => {
                tracing::error!(error = %e, "app token check failed");
                Ok(None)
            }
        }
    }

    async fn add_app_token(
        &self,
        user_id: &str,
        name: String,
        token: String,
    ) -> Result<String, Error> {
        let name = token_name(&name).ok_or_else(|| other("invalid app token name"))?;
        let user = self.atrium_id(user_id).await?.ok_or(Error::NotFound)?;
        let state = match self.sessions.refresh_user(user).await {
            Ok(Some(s)) if !s.disabled => s,
            Ok(_) => return Err(other("account disabled or unknown to Atrium")),
            Err(e) => {
                tracing::warn!(error = %e, user, "atrium unreachable, app token refused");
                return Err(other("sign-in service unavailable"));
            }
        };
        let hash = penates_core::sha256(&token);
        let session = REQUEST.try_with(|r| r.session).ok().flatten();
        let id = self
            .db
            .write(move |c| -> penates_core::Result<Option<i64>> {
                let row = NewRow {
                    user,
                    name: &name,
                    hash: &hash,
                    scope: SCOPE,
                    created_at: penates_core::now(),
                    epoch: state.epoch,
                    // Made in a browser for another app: it outlives the phone it was made on.
                    device: None,
                };
                Ok(match session {
                    Some(s) => tokens::insert_for_session(c, &row, &s, state.revocation)?,
                    None => Some(tokens::insert(c, &row)?),
                })
            })
            .await
            .map_err(db_error)?
            .ok_or_else(|| other("session ended"))?;
        Ok(id.to_string())
    }

    async fn remove_app_token(&self, user_id: &str, token_id: &str) -> Result<(), Error> {
        let Ok(id) = token_id.parse::<i64>() else {
            return Ok(());
        };
        let Some(user) = self.atrium_id(user_id).await? else {
            return Ok(());
        };
        self.db
            .write(move |c| -> penates_core::Result<bool> { Ok(tokens::revoke(c, user, id)?) })
            .await
            .map_err(db_error)?;
        Ok(())
    }

    async fn touch_app_token(&self, _user_id: &str, _token_id: &str) -> Result<(), Error> {
        Ok(())
    }

    /// Live tokens only: revoked ones are hidden.
    async fn get_app_tokens(&self, principal: &str) -> Result<Vec<AppToken>, Error> {
        let Some(user) = self.atrium_id(principal).await? else {
            return Ok(Vec::new());
        };
        let list = self
            .db
            .read(move |c| -> penates_core::Result<Vec<tokens::TokenInfo>> {
                Ok(tokens::list_tokens(c, user)?)
            })
            .await
            .map_err(db_error)?;
        Ok(list
            .into_iter()
            .filter(|t| t.revoked_at.is_none() && t.scope == SCOPE)
            .map(|t| AppToken {
                id: t.id.to_string(),
                name: t.name,
                token: String::new().into(),
                created_at: DateTime::from_timestamp(t.created_at, 0),
                last_used: t.last_used_at.and_then(|s| DateTime::from_timestamp(s, 0)),
            })
            .collect())
    }

    async fn add_membership(&self, principal: &str, member_of: &str) -> Result<(), Error> {
        self.inner.add_membership(principal, member_of).await
    }

    async fn remove_membership(&self, principal: &str, member_of: &str) -> Result<(), Error> {
        self.inner.remove_membership(principal, member_of).await
    }

    async fn list_members(&self, principal: &str) -> Result<Vec<String>, Error> {
        self.inner.list_members(principal).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_strips_the_id_hint() {
        assert_eq!(secret("12_abc"), "abc");
        assert_eq!(secret("abc"), "abc");
    }

    #[test]
    fn names_are_capped() {
        assert_eq!(token_name(" phone\n").as_deref(), Some("phone"));
        assert_eq!(token_name(&"é".repeat(80)).map(|n| n.len()), Some(100));
        assert_eq!(token_name("\n"), None);
    }
}
