//! Shared state of all requests.

use std::ops::Deref;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::http::HeaderValue;
use sqlx::PgPool;

use crate::config::Config;
use crate::crypto::Keys;
use crate::live::{self, Live};

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub struct Inner {
    pub config: Config,
    pub pool: PgPool,
    pub keys: Keys,
    pub csp: HeaderValue,
    /// Hash for login attempts with an unknown name, so that they take equally long.
    pub dummy_hash: String,
    /// For requests to Microsoft and the ticket system, with fixed timeouts.
    pub http: reqwest::Client,
    pub oidc_cache: crate::oidc::Cache,
    /// Settings that can be changed at runtime.
    live: RwLock<Arc<Live>>,
}

impl AppState {
    pub fn new(config: Config, pool: PgPool, keys: Keys, csp: HeaderValue, live: Live) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();
        Self(Arc::new(Inner {
            config,
            pool,
            keys,
            csp,
            dummy_hash: crate::crypto::hash_password(&crate::crypto::random_password()),
            http,
            oidc_cache: crate::oidc::Cache::default(),
            live: RwLock::new(Arc::new(live)),
        }))
    }

    /// Current settings (snapshot).
    pub fn live(&self) -> Arc<Live> {
        self.0.live.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Reload settings from the database.
    pub async fn reload_live(&self) {
        match live::load(&self.pool, &self.keys, &self.config).await {
            Ok(fresh) => *self.0.live.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(fresh),
            Err(err) => tracing::error!("Settings not read: {err}"),
        }
    }

    /// Other instances may change settings: re-read every 30 seconds.
    pub fn spawn_live_reload(&self) {
        let st = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                st.reload_live().await;
            }
        });
    }
}

impl Deref for AppState {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}
