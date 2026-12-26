#![warn(clippy::all, clippy::pedantic, clippy::nursery)]
use crate::config::{Config, HttpBindConfig};
use anyhow::{Result, anyhow};
use app::make_app;
use axum::ServiceExt;
use axum::extract::Request;
use clap::{Parser, Subcommand};
use config::{DataStoreConfig, SqliteDataStoreConfig};
use provided_listeners::ProvidedListeners;
use rustical_dav_push::{DavPushService, DavPushStore, VapidStore};
use rustical_store::auth::AuthenticationProvider;
use rustical_store::{AddressbookStore, CalendarStore, CollectionOperation, PrefixedCalendarStore};
use rustical_store_sqlite::SqliteAddressbookStore;
use rustical_store_sqlite::SqliteCalendarStore;
use rustical_store_sqlite::SqlitePrincipalStore;
use rustical_store_sqlite::{SqliteDavPushStore, create_db_pool};
use setup_tracing::setup_tracing;
use std::fs;
use std::os::unix::fs::FileTypeExt;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Notify;
use tokio::sync::mpsc::Receiver;
use tower::Layer;
use tower_http::normalize_path::NormalizePathLayer;
use tracing::{info, warn};

pub mod app;
mod commands;
mod tasks;
pub use commands::*;
pub mod config;
mod setup_tracing;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
pub struct Args {
    #[arg(
        short,
        long,
        env,
        default_value = "/usr/local/etc/penates/diarium.toml"
    )]
    pub config_file: String,
    #[arg(long, env, help = "Do no run database migrations (only for sql store)")]
    pub no_migrations: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    #[command(about = "Run the RustiCal server")]
    Serve,
    GenConfig(commands::GenConfigArgs),
    #[command(
        about = "Healthcheck for running instance (Used for HEALTHCHECK in Docker container)"
    )]
    Health(HealthArgs),
    Principals(PrincipalsArgs),
    #[command(about = "Copy the database into <dir>, or to stdout with - (safe while running)")]
    Snapshot(SnapshotArgs),
}

#[derive(Debug, Parser)]
pub struct SnapshotArgs {
    pub dir: String,
}

#[allow(clippy::missing_errors_doc)]
pub fn cmd_snapshot(args: &SnapshotArgs, config: &Config, config_path: &str) -> Result<()> {
    let DataStoreConfig::Sqlite(SqliteDataStoreConfig { db_url, .. }) = &config.data_store;
    let path = rustical_penates::sqlite_path(db_url)
        .ok_or_else(|| anyhow!("data_store.sqlite.db_url is not a file"))?;
    let kept = penates_core::seal::Kept::new("diarium", Some(Path::new(config_path)));
    Ok(penates_core::db::snapshot_command(path, &args.dir, &kept)?)
}

#[allow(clippy::missing_errors_doc)]
pub async fn get_data_stores(
    migrate: bool,
    config: &DataStoreConfig,
) -> Result<(
    Arc<impl AddressbookStore + PrefixedCalendarStore>,
    Arc<impl CalendarStore>,
    Arc<impl DavPushStore>,
    Arc<impl AuthenticationProvider>,
    Receiver<CollectionOperation>,
)> {
    Ok(match &config {
        DataStoreConfig::Sqlite(SqliteDataStoreConfig {
            db_url,
            run_repairs,
            skip_broken,
        }) => {
            let db = create_db_pool(db_url, migrate).await?;

            // Channel to watch for changes (for DAV Push)
            let (send, recv) = tokio::sync::mpsc::channel(1000);

            let addressbook_store = Arc::new(SqliteAddressbookStore::new(
                db.clone(),
                send.clone(),
                *skip_broken,
            ));
            let cal_store = Arc::new(SqliteCalendarStore::new(db.clone(), send, *skip_broken));
            if *run_repairs {
                info!("Running repair tasks");
                addressbook_store.repair_orphans().await?;
                cal_store.repair_invalid_version_4_0().await?;
                cal_store.repair_orphans().await?;
            }
            let dav_push_store = Arc::new(SqliteDavPushStore::new(db.clone()));
            // Run key generation in advance to populate local cache
            dav_push_store.initialise().await?;
            let principal_store = Arc::new(SqlitePrincipalStore::new(db));

            // Validate all calendar objects
            for principal in principal_store.get_principals().await? {
                cal_store.validate_objects(&principal.id).await?;
                addressbook_store.validate_objects(&principal.id).await?;
            }

            (
                addressbook_store,
                cal_store,
                dav_push_store,
                principal_store,
                recv,
            )
        }
    })
}

#[allow(
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::too_many_lines
)]
pub async fn cmd_serve(
    args: Args,
    config: Config,
    start_notifier: Option<Arc<Notify>>,
    tracing: bool,
) -> Result<()> {
    if tracing {
        setup_tracing(&config.tracing);
    }

    let (addr_store, cal_store, dav_push_store, principal_store, update_recv) =
        get_data_stores(!args.no_migrations, &config.data_store).await?;
    let penates = start_penates(&config, principal_store.clone()).await?;

    if let Some((penates, _)) = &penates {
        penates.serve_search(addr_store.clone(), cal_store.clone());
    }

    // Clients choose the URLs, and could aim at services of this machine: in Penates mode
    // push needs a list of allowed servers.
    let dav_push = config.dav_push.enabled
        && (penates.is_none() || config.dav_push.allowed_push_servers.is_some());
    if dav_push {
        let vapid_key = dav_push_store.get_vapid_keypair().await?;
        let dav_push_service = DavPushService::new(
            config.dav_push.allowed_push_servers,
            dav_push_store.clone(),
            vapid_key.clone(),
        )?;
        // Atm we never join this task
        tokio::spawn(async move {
            dav_push_service.notifier_loop(update_recv).await;
        });
        tokio::spawn(tasks::cleanup_expired_push_subscriptions(
            dav_push_store.clone(),
            shutdown_signal(),
        ));
    }

    let mut frontend_config = config.frontend.clone();
    if penates.is_some() {
        frontend_config.allow_password_login = false;
    }

    macro_rules! app_with {
        ($auth_provider:expr) => {
            make_app(
                addr_store.clone(),
                cal_store.clone(),
                dav_push_store.clone(),
                $auth_provider,
                frontend_config,
                config.oidc.clone(),
                config.caldav,
                &config.nextcloud_login,
                dav_push,
                config.http.session_cookie_samesite_strict,
                config.http.payload_limit_mb,
            )
        };
    }
    let app = match &penates {
        Some((penates, _)) => penates.wrap(
            app_with!(penates.auth_provider())
                .layer(axum::Extension(
                    penates.agenda(addr_store.clone(), cal_store.clone()),
                ))
                .layer(axum::Extension(
                    penates.contacts(addr_store.clone(), cal_store.clone()),
                )),
            Some(penates.mcp_server(addr_store.clone(), cal_store.clone())?),
        )?,
        None => app_with!(principal_store.clone()),
    };
    let app = NormalizePathLayer::trim_trailing_slash().layer(app);

    let mut provided_listeners = ProvidedListeners::from_env()?;
    if let Some(trash_retention_days) = config.maintenance.trash_retention_days {
        tokio::spawn(tasks::cleanup_trashed_calendar_entities(
            cal_store.clone(),
            trash_retention_days,
            shutdown_signal(),
        ));
    }

    let bind_config = config.http.bind_config()?;
    if let Some(http) = penates_http(&config.http, &bind_config, penates.is_some())? {
        // Core's listeners: the loopback port, and the proxy's socket with its uid check.
        let listeners = penates_core::http::bind(&http).await?;
        info!(port = http.port, socket = ?http.socket, "RustiCal serving");
        if let Some(start_notifier) = start_notifier {
            start_notifier.notify_waiters();
        }
        let app = axum::Router::new().fallback_service(app);
        penates_core::http::serve(listeners, app, shutdown_signal()).await?;
        stop_penates(penates);
        return Ok(());
    }
    let serve_task = match bind_config {
        HttpBindConfig::Tcp(address) => {
            let listener = provided_listeners
                .tcp_tokio_resolved_or_bind(&address)
                .await?;

            tokio::spawn(async move {
                info!("RustiCal serving on http://{address}");
                if let Some(start_notifier) = start_notifier {
                    start_notifier.notify_waiters();
                }
                let app = ServiceExt::<Request>::into_make_service_with_connect_info::<
                    std::net::SocketAddr,
                >(app);
                axum::serve(listener, app)
                    .with_graceful_shutdown(shutdown_signal())
                    .await
                    .unwrap();
            })
        }

        HttpBindConfig::Unix(path) => {
            let listener = if let Some(listener) = provided_listeners.unix_tokio(path.as_path()) {
                listener?
            } else {
                if path.exists() {
                    let metadata = fs::metadata(&path)?;
                    if metadata.file_type().is_socket() {
                        // Only remove existing file if it's a socket
                        fs::remove_file(&path)?;
                    } else {
                        return Err(anyhow!(
                            "Path {path} exists and is not a socket",
                            path = path.display()
                        ));
                    }
                }

                tokio::net::UnixListener::bind(&path)?
            };

            tokio::spawn(async move {
                info!("RustiCal serving on unix://{path}", path = path.display());
                if let Some(start_notifier) = start_notifier {
                    start_notifier.notify_waiters();
                }
                axum::serve(listener, ServiceExt::<Request>::into_make_service(app))
                    .with_graceful_shutdown(shutdown_signal())
                    .await
                    .unwrap();
            })
        }
    };

    serve_task.await?;
    stop_penates(penates);

    Ok(())
}

fn stop_penates<AP: AuthenticationProvider>(penates: Option<PenatesHandle<AP>>) {
    if let Some((penates, push)) = penates {
        push.abort();
        let _ = fs::remove_file(penates.sessions().push_socket_path());
    }
}

/// Penates mode listens through `penates_core`, on a loopback port and the proxy's socket.
/// `None` outside it.
fn penates_http(
    http: &config::HttpConfig,
    bind: &HttpBindConfig,
    penates: bool,
) -> Result<Option<penates_core::http::HttpConfig>> {
    if !penates {
        if http.socket.is_some() || http.proxy_uid.is_some() {
            return Err(anyhow!("http.socket and http.proxy_uid need [atrium]"));
        }
        return Ok(None);
    }
    let address = match bind {
        HttpBindConfig::Tcp(address) => address.parse::<std::net::SocketAddr>().ok(),
        HttpBindConfig::Unix(_) => None,
    };
    let address = address
        .filter(|a| a.ip() == std::net::Ipv4Addr::LOCALHOST)
        .ok_or_else(|| {
            anyhow!("with [atrium], http.bind is 127.0.0.1:<port> and the proxy uses http.socket")
        })?;
    Ok(Some(penates_core::http::HttpConfig {
        port: address.port(),
        public_origin: http.public_origin.clone().unwrap_or_default(),
        socket: http.socket.clone(),
        proxy_uid: http.proxy_uid,
        ..penates_core::http::HttpConfig::default()
    }))
}

type PenatesHandle<AP> = (
    Arc<rustical_penates::Penates<AP>>,
    tokio::task::JoinHandle<()>,
);

/// Penates mode (`[atrium]` set): opens the sessions next to the data and starts
/// listening for Atrium's pushes.
async fn start_penates<AP: AuthenticationProvider>(
    config: &Config,
    principal_store: Arc<AP>,
) -> Result<Option<PenatesHandle<AP>>> {
    let Some(atrium) = config.atrium.clone() else {
        return Ok(None);
    };
    if config.oidc.is_some() {
        return Err(anyhow!("[atrium] replaces [oidc], remove [oidc]"));
    }
    let DataStoreConfig::Sqlite(SqliteDataStoreConfig { db_url, .. }) = &config.data_store;
    let path = rustical_penates::penates_db_path(db_url, config.storage.as_ref())
        .map_err(|e| anyhow!(e))?;
    let public_origin = config
        .http
        .public_origin
        .as_deref()
        .ok_or_else(|| anyhow!("[atrium] needs http.public_origin"))?;
    let db = rustical_penates::open_db(&path)?;
    let penates = Arc::new(
        rustical_penates::Penates::new(db, atrium, principal_store, public_origin)?
            .with_nuntium(config.nuntium.clone())
            .with_timezone(rustical_penates::host_timezone()),
    );
    let push = penates.sessions().start().await?;
    Ok(Some((penates, push)))
}

async fn shutdown_signal() -> () {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install signal handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => tracing::debug!("Received SIGINT signal"),
        () = terminate => tracing::debug!("Received SIGTERM signal"),
    }
}
