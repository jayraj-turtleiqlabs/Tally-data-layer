pub mod auto_sync;
pub mod autostart;
pub mod backup;
pub mod checkpoint;
pub mod cloud_client;
pub mod device_auth;
pub mod errors;
pub mod logging;
pub mod redact;
pub mod settings;
pub mod sync;
pub mod tally_client;
pub mod tally_envelope;
pub mod tally_schema;
pub mod vault;

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::Emitter;
use tokio::sync::{Mutex, RwLock};
use tokio::time::{interval, Duration};

pub use auto_sync::{spawn_auto_sync_loop, SyncReminderState};
pub use autostart::{is_autostart_registered, set_autostart_registered, sync_autostart_with_settings};
pub use settings::{AppSettings, SettingsStore};

use crate::checkpoint::{Checkpoint, CheckpointStore, ConnectionProfile, ProfileStore};
use crate::cloud_client::{CloudClient, HeartbeatPayload};
use crate::device_auth::DeviceAuthSession;
use crate::errors::{AgentError, ApiError};
use crate::sync::{SyncOrchestrator, SyncResult};
use crate::tally_client::{TallyClient, TallyEndpoint};
use crate::tally_schema::{CompanyInfo, DiscoveredCompany};
use crate::vault::Vault;

const HEARTBEAT_INTERVAL_SECS: u64 = 45;
const DISCOVERY_INTERVAL_SECS: u64 = 45;
const AGENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceAuthPublicSession {
    pub user_code: String,
    pub verification_uri: String,
    pub browser_opened: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct CompanyItem {
    pub company_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub company_guid: Option<String>,
    pub alter_id: u64,
    pub is_active_in_tally: bool,
    pub is_connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_successful_sync: Option<String>,
    pub last_known_alter_id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub sync_in_progress: bool,
    pub backfill_complete: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct AgentStatus {
    pub paired: bool,
    pub company_name: Option<String>,
    pub tally_reachable: bool,
    pub sync_idle: bool,
    pub sync_in_progress: bool,
    pub last_successful_sync: Option<String>,
    pub last_error: Option<String>,
    pub last_known_alter_id: u64,
    pub backfill_complete: bool,
}

#[derive(Debug, Clone)]
pub struct ConnectionBackoff {
    pub consecutive_failures: u32,
    pub next_allowed_attempt: std::time::Instant,
}

impl ConnectionBackoff {
    pub const BASE_BACKOFF_SECS: u64 = 60;
    pub const MAX_BACKOFF_SECS: u64 = 300;

    pub fn new() -> Self {
        Self {
            consecutive_failures: 0,
            next_allowed_attempt: std::time::Instant::now(),
        }
    }

    pub fn is_allowed(&self) -> bool {
        std::time::Instant::now() >= self.next_allowed_attempt
    }
}

impl Default for ConnectionBackoff {
    fn default() -> Self {
        Self::new()
    }
}

impl ConnectionBackoff {

    pub fn current_backoff_duration(&self) -> Duration {
        if self.consecutive_failures == 0 {
            Duration::from_secs(0)
        } else {
            let exp_factor = 2u64.saturating_pow(self.consecutive_failures.saturating_sub(1).min(6));
            let secs = (Self::BASE_BACKOFF_SECS.saturating_mul(exp_factor)).min(Self::MAX_BACKOFF_SECS);
            Duration::from_secs(secs)
        }
    }

    pub fn record_failure(&mut self) -> Duration {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        let duration = self.current_backoff_duration();
        self.next_allowed_attempt = std::time::Instant::now() + duration;
        duration
    }

    pub fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.next_allowed_attempt = std::time::Instant::now();
    }
}

pub struct AgentState {
    pub tally_port: u16,
    pub cloud_base_url: Option<String>,
    pub status: RwLock<AgentStatus>,
    pub orchestrator: Mutex<Option<SyncOrchestrator>>,
    pub profile_store: ProfileStore,
    pub checkpoint_store: CheckpointStore,
    pub active_device_session: Mutex<Option<DeviceAuthSession>>,
    pub discovered_companies: RwLock<Vec<DiscoveredCompany>>,
    pub active_tally_company: RwLock<Option<CompanyInfo>>,
    pub per_company_errors: RwLock<HashMap<String, String>>,
    pub syncing_connections: RwLock<HashMap<String, bool>>,
    pub connection_backoffs: RwLock<HashMap<String, ConnectionBackoff>>,
    pub settings_store: SettingsStore,
    pub sync_reminder: RwLock<SyncReminderState>,
    pub app_handle: RwLock<Option<tauri::AppHandle>>,
}

pub fn matches_company(
    guid_a: Option<&str>,
    name_a: &str,
    guid_b: Option<&str>,
    name_b: &str,
) -> bool {
    if let (Some(ga), Some(gb)) = (guid_a, guid_b) {
        let ga_clean = ga.trim();
        let gb_clean = gb.trim();
        if !ga_clean.is_empty() && !gb_clean.is_empty() {
            return ga_clean.eq_ignore_ascii_case(gb_clean);
        }
    }
    name_a.trim().eq_ignore_ascii_case(name_b.trim())
}

impl AgentState {
    pub fn new(tally_port: u16) -> Result<Self, AgentError> {
        Self::with_options(tally_port, None, CheckpointStore::default_path())
    }

    pub fn with_options(
        tally_port: u16,
        cloud_base_url: Option<String>,
        checkpoint_path: std::path::PathBuf,
    ) -> Result<Self, AgentError> {
        let endpoint = TallyEndpoint::new("127.0.0.1", tally_port)?;
        let tally = TallyClient::new(endpoint)?;
        let mut cloud = match &cloud_base_url {
            Some(url) => CloudClient::from_base_url(url)?,
            None => CloudClient::new()?,
        };

        let base_dir = checkpoint_path.parent().unwrap_or_else(|| std::path::Path::new("."));
        let profile_path = if checkpoint_path.file_name().and_then(|n| n.to_str()) == Some("profiles.json") {
            checkpoint_path.clone()
        } else {
            base_dir.join("profiles.json")
        };
        let profile_store = ProfileStore::new(profile_path);
        let settings_path = base_dir.join("settings.json");
        let settings_store = SettingsStore::new(settings_path);
        if let Ok(settings) = settings_store.load() {
            let _ = autostart::sync_autostart_with_settings(settings.autostart_enabled);
        }
        let profiles = profile_store.load_all().unwrap_or_default();
        let first_profile = profiles.into_iter().next();

        let (connection_id, company_guid, company_name, paired) = if let Some(ref p) = first_profile {
            (
                Some(p.connection_id.clone()),
                p.company_guid.clone(),
                Some(p.company_name.clone()),
                true,
            )
        } else {
            (None, None, None, Vault::is_paired())
        };

        let checkpoint_store = if let Some(ref cid) = connection_id {
            let store = CheckpointStore::for_connection_in_dir(base_dir, cid);
            let _ = store.migrate_legacy_if_needed(cid);
            store
        } else {
            CheckpointStore::new(checkpoint_path)
        };

        let token = if let Some(ref cid) = connection_id {
            Vault::get_token_for(cid).ok()
        } else {
            None
        };

        if let Some(ref t) = token {
            cloud = cloud.with_token(t);
        }

        let checkpoint = checkpoint_store.load().unwrap_or_default();

        let status = AgentStatus {
            paired,
            company_name: company_name.clone(),
            tally_reachable: false,
            sync_idle: true,
            last_successful_sync: checkpoint.last_successful_sync.clone(),
            last_known_alter_id: checkpoint.last_known_alter_id,
            backfill_complete: checkpoint.backfill_complete,
            ..Default::default()
        };

        let orch = SyncOrchestrator::new(tally, cloud, checkpoint_store.clone())
            .with_expected_profile(company_name, company_guid, connection_id);

        Ok(Self {
            tally_port,
            cloud_base_url,
            status: RwLock::new(status),
            orchestrator: Mutex::new(Some(orch)),
            profile_store,
            checkpoint_store,
            active_device_session: Mutex::new(None),
            discovered_companies: RwLock::new(Vec::new()),
            active_tally_company: RwLock::new(None),
            per_company_errors: RwLock::new(HashMap::new()),
            syncing_connections: RwLock::new(HashMap::new()),
            connection_backoffs: RwLock::new(HashMap::new()),
            settings_store,
            sync_reminder: RwLock::new(SyncReminderState::default()),
            app_handle: RwLock::new(None),
        })
    }

    pub async fn set_app_handle(&self, handle: tauri::AppHandle) {
        *self.app_handle.write().await = Some(handle);
    }

    pub fn checkpoint_store_for_connection(&self, connection_id: &str) -> CheckpointStore {
        let base_dir = self.profile_store.path().parent().unwrap_or_else(|| std::path::Path::new("."));
        CheckpointStore::for_connection_in_dir(base_dir, connection_id)
    }

    pub fn new_tally_client(&self) -> Result<TallyClient, AgentError> {
        let endpoint = TallyEndpoint::new("127.0.0.1", self.tally_port)?;
        Ok(TallyClient::new(endpoint)?)
    }

    pub fn new_cloud_client(&self) -> Result<CloudClient, ApiError> {
        match &self.cloud_base_url {
            Some(url) => CloudClient::from_base_url(url),
            None => CloudClient::new(),
        }
    }

    pub async fn should_backoff_connection(&self, connection_id: &str) -> bool {
        let backoffs = self.connection_backoffs.read().await;
        if let Some(backoff) = backoffs.get(connection_id) {
            !backoff.is_allowed()
        } else {
            false
        }
    }

    pub async fn record_connection_failure(&self, connection_id: &str) -> Duration {
        let mut backoffs = self.connection_backoffs.write().await;
        let backoff = backoffs
            .entry(connection_id.to_string())
            .or_insert_with(ConnectionBackoff::new);
        backoff.record_failure()
    }

    pub async fn record_connection_success(&self, connection_id: &str) {
        let mut backoffs = self.connection_backoffs.write().await;
        if let Some(backoff) = backoffs.get_mut(connection_id) {
            backoff.record_success();
        }
    }

    pub async fn get_connection_backoff_info(&self, connection_id: &str) -> Option<(u32, Duration)> {
        let backoffs = self.connection_backoffs.read().await;
        backoffs
            .get(connection_id)
            .map(|b| (b.consecutive_failures, b.current_backoff_duration()))
    }

    pub async fn check_tally_reachable(&self) -> bool {
        if let Ok(client) = self.new_tally_client() {
            client.ping().await.is_ok()
        } else {
            false
        }
    }

    /// Reconciles the latest Tally discovery with persistent connected profiles.
    pub async fn reconcile_company_items(
        &self,
        discovered_raw: &[DiscoveredCompany],
        active_company: Option<&CompanyInfo>,
        is_tally_reachable: bool,
    ) -> Vec<CompanyItem> {
        let profiles = self.profile_store.load_all().unwrap_or_default();
        let errors = self.per_company_errors.read().await.clone();
        let syncing_map = self.syncing_connections.read().await.clone();

        let mut items: Vec<CompanyItem> = Vec::new();
        let mut processed_companies: Vec<(Option<String>, String)> = Vec::new();

        // 1. Process all persistent connected profiles
        for profile in &profiles {
            let cid = &profile.connection_id;
            let cp_store = self.checkpoint_store_for_connection(cid);
            let checkpoint = cp_store.load().unwrap_or_default();

            // Match against active Tally company
            let is_active = if is_tally_reachable {
                if let Some(active) = active_company {
                    matches_company(
                        profile.company_guid.as_deref(),
                        &profile.company_name,
                        active.company_guid.as_deref(),
                        &active.company_name,
                    )
                } else {
                    false
                }
            } else {
                false
            };

            // Check if present in latest discovery list
            let in_discovery = if is_tally_reachable {
                discovered_raw.iter().any(|d| {
                    matches_company(
                        profile.company_guid.as_deref(),
                        &profile.company_name,
                        d.company_guid.as_deref(),
                        &d.company_name,
                    )
                })
            } else {
                false
            };

            let is_syncing = syncing_map.get(cid).copied().unwrap_or(false);
            let err = errors.get(cid).cloned();

            let status = if !is_tally_reachable {
                "Offline".to_string()
            } else if is_syncing {
                "Syncing…".to_string()
            } else if let Some(ref e) = err {
                format!("Error: {}", e)
            } else if is_active {
                "Connected · Active".to_string()
            } else if in_discovery {
                "Connected · Inactive".to_string()
            } else {
                "Connected · Not currently available".to_string()
            };

            items.push(CompanyItem {
                company_name: profile.company_name.clone(),
                company_guid: profile.company_guid.clone(),
                alter_id: checkpoint.last_known_alter_id,
                is_active_in_tally: is_active,
                is_connected: true,
                connection_id: Some(cid.clone()),
                status,
                last_successful_sync: checkpoint.last_successful_sync,
                last_known_alter_id: checkpoint.last_known_alter_id,
                last_error: err,
                sync_in_progress: is_syncing,
                backfill_complete: checkpoint.backfill_complete,
            });

            processed_companies.push((profile.company_guid.clone(), profile.company_name.clone()));
        }

        // 2. Process discovered companies that are NOT yet connected
        if is_tally_reachable {
            for disc in discovered_raw {
                let already_processed = processed_companies.iter().any(|(g, n)| {
                    matches_company(
                        disc.company_guid.as_deref(),
                        &disc.company_name,
                        g.as_deref(),
                        n,
                    )
                });

                if already_processed {
                    continue;
                }

                let is_active = if let Some(active) = active_company {
                    matches_company(
                        disc.company_guid.as_deref(),
                        &disc.company_name,
                        active.company_guid.as_deref(),
                        &active.company_name,
                    )
                } else {
                    false
                };

                let status = if is_active {
                    "Available · Active".to_string()
                } else {
                    "Available · Inactive".to_string()
                };

                items.push(CompanyItem {
                    company_name: disc.company_name.clone(),
                    company_guid: disc.company_guid.clone(),
                    alter_id: disc.alter_id,
                    is_active_in_tally: is_active,
                    is_connected: false,
                    connection_id: None,
                    status,
                    last_successful_sync: None,
                    last_known_alter_id: 0,
                    last_error: None,
                    sync_in_progress: false,
                    backfill_complete: false,
                });
            }
        }

        items
    }

    /// Discovers companies from Tally and reconciles with saved connection profiles.
    pub async fn discover_and_merge_companies(&self) -> Result<Vec<CompanyItem>, AgentError> {
        let tally_client = match self.new_tally_client() {
            Ok(c) => c,
            Err(e) => return Err(e),
        };

        // Query active company and discovery list
        let active_res = tally_client.ping().await;
        let discovery_res = tally_client.discover_companies().await;

        let is_tally_reachable = active_res.is_ok() || discovery_res.is_ok();
        let active_company = active_res.ok();
        let mut discovered_raw = discovery_res.unwrap_or_default();

        if is_tally_reachable && discovered_raw.is_empty() {
            if let Some(ref active) = active_company {
                discovered_raw.push(DiscoveredCompany {
                    company_name: active.company_name.clone(),
                    company_guid: active.company_guid.clone(),
                    alter_id: active.alter_id,
                });
            }
        }

        // Update runtime caches with authoritative latest Tally discovery
        {
            let mut active_cache = self.active_tally_company.write().await;
            *active_cache = active_company.clone();
        }
        {
            let mut disc_cache = self.discovered_companies.write().await;
            *disc_cache = if is_tally_reachable {
                discovered_raw.clone()
            } else {
                Vec::new()
            };
        }

        let items = self.reconcile_company_items(
            &discovered_raw,
            active_company.as_ref(),
            is_tally_reachable,
        ).await;

        // Update overall AgentStatus
        let profiles = self.profile_store.load_all().unwrap_or_default();
        let any_paired = !profiles.is_empty();
        let mut status = self.status.write().await;
        status.paired = any_paired;
        status.tally_reachable = is_tally_reachable;
        if let Some(first) = items.iter().find(|i| i.is_connected) {
            status.company_name = Some(first.company_name.clone());
            status.last_known_alter_id = first.last_known_alter_id;
            status.last_successful_sync = first.last_successful_sync.clone();
            status.backfill_complete = first.backfill_complete;
        } else {
            status.company_name = None;
        }

        Ok(items)
    }

    /// Returns cached company list without hitting Tally (for frequent UI polling).
    pub async fn get_companies_cached(&self) -> Vec<CompanyItem> {
        let active_company = self.active_tally_company.read().await.clone();
        let discovered_raw = self.discovered_companies.read().await.clone();
        let is_tally_reachable = active_company.is_some() || !discovered_raw.is_empty();

        self.reconcile_company_items(
            &discovered_raw,
            active_company.as_ref(),
            is_tally_reachable,
        ).await
    }

    /// Refresh status on demand.
    pub async fn refresh_status(&self) {
        let _ = self.discover_and_merge_companies().await;
    }

    /// Initiates browser device login specifically for the selected company.
    /// Does NOT require that this company is currently active in Tally.
    pub async fn start_company_device_login(
        &self,
        company_name: &str,
        company_guid: Option<&str>,
    ) -> Result<DeviceAuthPublicSession, AgentError> {
        // Verify that Tally is reachable
        let tally = self.new_tally_client()?;
        let _ = tally.ping().await?;

        let cloud = self.new_cloud_client()?;
        // Check if THIS specific company already has a connection profile
        let previous_connection_id = self
            .profile_store
            .get_by_guid_or_name(company_guid, company_name)
            .ok()
            .flatten()
            .map(|p| p.connection_id)
            .or_else(|| {
                // Fallback to Vault only if there are no existing profiles stored,
                // preventing cross-company connection_id collision.
                if self.profile_store.load_all().map(|p| p.is_empty()).unwrap_or(true) {
                    Vault::get_connection_id().ok()
                } else {
                    None
                }
            });

        let session = crate::device_auth::initiate_device_auth_with_prev_cid(
            &cloud,
            company_name,
            previous_connection_id,
        )
        .await?;

        log::info!("[device_login] Opening browser to {}", session.verification_uri);
        let browser_opened = opener::open(&session.verification_uri).is_ok();

        let public_info = DeviceAuthPublicSession {
            user_code: session.user_code.clone(),
            verification_uri: session.verification_uri.clone(),
            browser_opened,
        };

        {
            let mut active_session = self.active_device_session.lock().await;
            *active_session = Some(session);
        }

        Ok(public_info)
    }

    /// Polls device login approval and completes registration for this specific company.
    pub async fn poll_company_device_login(
        &self,
        company_name: &str,
        company_guid: Option<&str>,
    ) -> Result<String, AgentError> {
        let session = {
            let active = self.active_device_session.lock().await;
            active.clone().ok_or_else(|| AgentError::Other("No active device authorization session".into()))?
        };

        let cloud = self.new_cloud_client()?;
        let status = crate::device_auth::poll_until_complete(&cloud, &session).await?;

        // Clear active session
        {
            let mut active_session = self.active_device_session.lock().await;
            *active_session = None;
        }

        match status {
            crate::device_auth::DeviceAuthStatus::Approved { agent_token, connection_id } => {
                log::info!("[device_login] Approved for company '{}'! Setting up connection...", company_name);
                let cid = if connection_id.trim().is_empty() {
                    format!("conn-{}", chrono::Utc::now().timestamp_millis())
                } else {
                    connection_id.trim().to_string()
                };

                self.complete_pairing_for_company(
                    &cid,
                    &agent_token,
                    company_name,
                    company_guid,
                )
                .await
            }
            crate::device_auth::DeviceAuthStatus::Denied => {
                Err(AgentError::Api(crate::errors::ApiError::DeviceAuthDenied))
            }
            crate::device_auth::DeviceAuthStatus::Expired => {
                Err(AgentError::Api(crate::errors::ApiError::DeviceAuthExpired))
            }
            _ => Err(AgentError::Api(crate::errors::ApiError::InvalidResponse(
                "Device authorization concluded without approval".into(),
            ))),
        }
    }

    pub async fn complete_pairing_for_company(
        &self,
        connection_id: &str,
        token: &str,
        company_name: &str,
        company_guid: Option<&str>,
    ) -> Result<String, AgentError> {
        let clean_cid = connection_id.trim();
        let clean_name = company_name.trim();

        // Check if this company already had a previous profile
        let existing_profile = self
            .profile_store
            .get_by_guid_or_name(company_guid, clean_name)
            .ok()
            .flatten();

        let profile = ConnectionProfile {
            connection_id: clean_cid.to_string(),
            company_guid: company_guid.map(|s| s.trim().to_string()),
            company_name: clean_name.to_string(),
            paired_at: chrono::Utc::now().to_rfc3339(),
        };

        log::info!(
            "[pair] Saving connection profile for company='{}', connection_id='{}', GUID={:?}",
            clean_name,
            clean_cid,
            company_guid
        );

        // If this company previously had a profile with a different connection ID, clean up old profile and obsolete vault credentials
        if let Some(ref old_prof) = existing_profile {
            if old_prof.connection_id != clean_cid {
                log::info!(
                    "[pair] Replacing previous connection {} with {} for '{}'",
                    old_prof.connection_id,
                    clean_cid,
                    clean_name
                );
                let _ = self.profile_store.delete_for_connection(&old_prof.connection_id);
                if !token.trim().is_empty() {
                    let _ = Vault::delete_token_for(&old_prof.connection_id);
                }
                self.per_company_errors.write().await.remove(&old_prof.connection_id);
            }
        }

        self.profile_store.save(&profile)?;

        if !token.trim().is_empty() {
            log::info!("[pair] Storing fresh agent token in vault for connection_id='{}'...", clean_cid);
            Vault::store_token_for(clean_cid, token)?;
        } else if let Some(ref old_prof) = existing_profile {
            if let Ok(old_tok) = Vault::get_token_for(&old_prof.connection_id) {
                log::info!(
                    "[pair] Preserving existing vault token from connection {} for connection {}...",
                    old_prof.connection_id,
                    clean_cid
                );
                let _ = Vault::store_token_for(clean_cid, &old_tok);
            }
        }
        let _ = Vault::store_connection_id(clean_cid);

        // Clear any previous cached errors for this connection
        self.per_company_errors.write().await.remove(clean_cid);

        let conn_checkpoint_store = self.checkpoint_store_for_connection(clean_cid);
        if !conn_checkpoint_store.path().exists() {
            // Check if we can preserve existing checkpoint from a previous connection for this company
            let mut cp_to_save = Checkpoint {
                connection_id: Some(clean_cid.to_string()),
                last_known_alter_id: 0,
                last_successful_sync: None,
                backfill_complete: false,
            };

            if let Some(old_prof) = existing_profile {
                if old_prof.connection_id != clean_cid {
                    let old_cp_store = self.checkpoint_store_for_connection(&old_prof.connection_id);
                    if let Ok(old_cp) = old_cp_store.load() {
                        if old_cp.last_known_alter_id > 0 || old_cp.backfill_complete {
                            log::info!(
                                "[pair] Preserving existing checkpoint (alter_id: {}) from previous connection {} for '{}'",
                                old_cp.last_known_alter_id,
                                old_prof.connection_id,
                                clean_name
                            );
                            cp_to_save = old_cp;
                            cp_to_save.connection_id = Some(clean_cid.to_string());
                        }
                    }
                }
            }

            let _ = conn_checkpoint_store.save(&cp_to_save);
        }

        // NOTE: We do NOT extract accounting data during pairing.
        // Data extraction only runs when user clicks Sync Now or during scheduled extraction,
        // after strict GUID verification against Tally's active company.

        let _ = self.discover_and_merge_companies().await;
        Ok(clean_name.to_string())
    }

    pub async fn cancel_device_login(&self) {
        let mut active = self.active_device_session.lock().await;
        *active = None;
    }

    /// Syncs ONLY the requested connected company, verifying active Tally company by GUID first.
    pub async fn sync_company(&self, connection_id: &str) -> Result<SyncResult, AgentError> {
        if self.should_backoff_connection(connection_id).await {
            return Err(AgentError::Other(format!(
                "Sync temporarily rate-limited due to repeated failures for connection {}",
                connection_id
            )));
        }

        // Prevent concurrent syncs
        {
            let mut syncing = self.syncing_connections.write().await;
            if syncing.get(connection_id).copied().unwrap_or(false) {
                return Err(AgentError::SyncInProgress);
            }
            syncing.insert(connection_id.to_string(), true);
        }

        let result = self.do_sync_company(connection_id).await;

        {
            let mut syncing = self.syncing_connections.write().await;
            syncing.remove(connection_id);
        }

        // Update error or success tracking and rate-limit backoff
        {
            let mut errors = self.per_company_errors.write().await;
            match &result {
                Ok(r) if r.success => {
                    self.record_connection_success(connection_id).await;
                    errors.remove(connection_id);
                }
                Ok(r) => {
                    self.record_connection_failure(connection_id).await;
                    if let Some(ref msg) = r.error_message {
                        errors.insert(connection_id.to_string(), msg.clone());
                    }
                }
                Err(AgentError::Api(ApiError::TokenRevoked)) => {
                    // Handled separately below
                }
                Err(AgentError::Tally(crate::errors::TallyError::CompanyMismatch { .. })) => {
                    // Company mismatch is a local Tally mismatch, not a backend failure
                }
                Err(e) => {
                    self.record_connection_failure(connection_id).await;
                    errors.insert(connection_id.to_string(), e.to_string());
                }
            }
        }

        if let Err(AgentError::Api(ApiError::TokenRevoked)) = &result {
            self.handle_token_revoked_for_connection(connection_id).await;
        }

        result
    }

    async fn do_sync_company(&self, connection_id: &str) -> Result<SyncResult, AgentError> {
        let profile = self.profile_store.get_by_connection_id(connection_id)?
            .ok_or_else(|| AgentError::Other(format!("Connection profile not found for {}", connection_id)))?;

        let token = Vault::get_token_for(connection_id)
            .map_err(|_| AgentError::Api(ApiError::NotPaired))?;

        let tally = self.new_tally_client()?;
        let cloud = self.new_cloud_client()?.with_token(&token);
        let conn_checkpoint_store = self.checkpoint_store_for_connection(connection_id);

        let backup_path = self.settings_store.load()
            .ok()
            .and_then(|s| s.backup_path)
            .map(std::path::PathBuf::from);

        let mut orch = SyncOrchestrator::new(tally, cloud, conn_checkpoint_store.clone())
            .with_expected_profile(
                Some(profile.company_name.clone()),
                profile.company_guid.clone(),
                Some(connection_id.to_string()),
            )
            .with_backup_path(backup_path);

        if let Some(handle) = self.app_handle.read().await.clone() {
            orch = orch.with_app_handle(handle);
        }

        let checkpoint = conn_checkpoint_store.load().unwrap_or_default();
        if checkpoint.backfill_complete {
            orch.run_delta_sync().await
        } else {
            orch.run_initial_backfill().await
        }
    }

    pub async fn disconnect_company(&self, connection_id: &str) -> Result<(), AgentError> {
        // Best-effort notify backend to revoke token before deleting local credentials
        if let Ok(token) = Vault::get_token_for(connection_id) {
            if let Ok(cloud) = self.new_cloud_client() {
                let cloud = cloud.with_token(&token);
                if let Err(e) = cloud.revoke_token(Some(connection_id)).await {
                    log::warn!(
                        "Best-effort token revocation failed for connection {}: {}",
                        connection_id,
                        e
                    );
                }
            }
        }

        let _ = Vault::delete_token_for(connection_id);
        self.profile_store.delete_for_connection(connection_id)?;
        {
            let mut errors = self.per_company_errors.write().await;
            errors.remove(connection_id);
        }
        {
            let mut backoffs = self.connection_backoffs.write().await;
            backoffs.remove(connection_id);
        }
        let _ = self.discover_and_merge_companies().await;
        Ok(())
    }

    /// Reset checkpoint for a connection to force a full re-sync without disconnecting.
    pub async fn reset_checkpoint_for_connection(&self, connection_id: &str) -> Result<(), AgentError> {
        let conn_checkpoint_store = self.checkpoint_store_for_connection(connection_id);
        conn_checkpoint_store.reset_for_full_resync()?;
        log::info!(
            "[sync] Checkpoint reset for connection_id='{}' (last_known_alter_id=0, backfill_complete=false)",
            connection_id
        );
        let _ = self.discover_and_merge_companies().await;
        Ok(())
    }

    /// Performs a full re-sync for a connection by resetting checkpoint and triggering initial backfill.
    pub async fn full_resync_company(&self, connection_id: &str) -> Result<SyncResult, AgentError> {
        self.reset_checkpoint_for_connection(connection_id).await?;
        self.sync_company(connection_id).await
    }


    pub async fn start_device_login(&self) -> Result<DeviceAuthPublicSession, AgentError> {
        let tally = self.new_tally_client()?;
        let company = tally.ping().await?;
        self.start_company_device_login(&company.company_name, company.company_guid.as_deref()).await
    }

    pub async fn poll_device_login(&self) -> Result<String, AgentError> {
        let tally = self.new_tally_client()?;
        let company = tally.ping().await?;
        self.poll_company_device_login(&company.company_name, company.company_guid.as_deref()).await
    }

    pub async fn login_via_browser(&self) -> Result<String, AgentError> {
        let _ = self.start_device_login().await?;
        self.poll_device_login().await
    }

    pub async fn complete_pairing_with_token(
        &self,
        token: &str,
        company_name: &str,
        company_guid: Option<&str>,
        connection_id: Option<&str>,
    ) -> Result<String, AgentError> {
        let cid = connection_id.unwrap_or("conn-default");
        self.complete_pairing_for_company(cid, token, company_name, company_guid).await
    }

    pub async fn handle_token_revoked(&self) {
        log::warn!("Agent token revoked by backend. Clearing local authentication state.");
        let _ = Vault::delete_token();
        if let Ok(profiles) = self.profile_store.load_all() {
            for p in profiles {
                let _ = Vault::delete_token_for(&p.connection_id);
            }
        }
        if let Ok(cid) = Vault::get_connection_id() {
            let _ = Vault::delete_token_for(&cid);
        }
        let _ = self.profile_store.delete();
        let mut status = self.status.write().await;
        status.paired = false;
        status.company_name = None;
        status.last_error = Some("Agent token was revoked or expired. Please re-pair your connection.".into());
    }

    pub async fn handle_token_revoked_for_connection(&self, connection_id: &str) {
        log::warn!("Agent token revoked for connection {connection_id}. Clearing local credentials.");
        let _ = Vault::delete_token_for(connection_id);
        let _ = self.profile_store.delete_for_connection(connection_id);
        let remaining_profiles = self.profile_store.load_all().unwrap_or_default();
        let mut status = self.status.write().await;
        status.paired = !remaining_profiles.is_empty();
        if remaining_profiles.is_empty() {
            status.company_name = None;
            status.last_error = Some("Agent token was revoked or expired. Please re-pair your connection.".into());
            let _ = Vault::delete_token();
            let _ = Vault::delete_connection_id();
        }
    }

    pub async fn sync_now(&self) -> Result<SyncResult, AgentError> {
        let tally = self.new_tally_client()?;
        let active = tally.ping().await?;
        let profiles = self.profile_store.load_all().unwrap_or_default();
        let matched_profile = profiles.iter().find(|p| {
            if let (Some(ref pg), Some(ref ag)) = (&p.company_guid, &active.company_guid) {
                pg.eq_ignore_ascii_case(ag)
            } else {
                p.company_name.eq_ignore_ascii_case(&active.company_name)
            }
        });

        if let Some(p) = matched_profile {
            self.sync_company(&p.connection_id).await
        } else if let Some(first) = profiles.first() {
            // Will fail closed with explicit company mismatch error
            self.sync_company(&first.connection_id).await
        } else {
            Err(AgentError::Api(ApiError::NotPaired))
        }
    }

    pub async fn disconnect(&self) -> Result<(), AgentError> {
        let profiles = self.profile_store.load_all().unwrap_or_default();
        for p in profiles {
            let _ = self.disconnect_company(&p.connection_id).await;
        }
        let _ = Vault::delete_token();
        let _ = Vault::delete_connection_id();
        let _ = self.profile_store.delete();
        Ok(())
    }

    pub async fn get_status(&self) -> AgentStatus {
        let _ = self.discover_and_merge_companies().await;
        self.status.read().await.clone()
    }

    pub async fn get_sync_reminder(&self) -> SyncReminderState {
        let settings = self.settings_store.load().unwrap_or_default();
        if self.settings_store.is_snoozed(&settings) {
            return SyncReminderState::default();
        }
        self.sync_reminder.read().await.clone()
    }

    pub async fn set_sync_reminder(&self, reminder: SyncReminderState) {
        let mut lock = self.sync_reminder.write().await;
        *lock = reminder;
    }

    pub async fn clear_sync_reminder(&self) {
        let mut lock = self.sync_reminder.write().await;
        *lock = SyncReminderState::default();
    }

    pub async fn dismiss_sync_reminder(&self, snooze_minutes: Option<i64>) -> Result<(), String> {
        if let Some(mins) = snooze_minutes {
            self.settings_store.snooze_for_minutes(mins)?;
        }
        self.clear_sync_reminder().await;
        Ok(())
    }
}

pub fn spawn_heartbeat_loop(app_handle: tauri::AppHandle, state: Arc<AgentState>) {
    tauri::async_runtime::spawn(async move {
        let mut discovery_ticker = interval(Duration::from_secs(DISCOVERY_INTERVAL_SECS));
        let mut heartbeat_ticker = interval(Duration::from_secs(HEARTBEAT_INTERVAL_SECS));

        loop {
            tokio::select! {
                _ = discovery_ticker.tick() => {
                    let _ = state.discover_and_merge_companies().await;
                }
                _ = heartbeat_ticker.tick() => {
                    let active_tally = state.active_tally_company.read().await.clone();
                    let tally_reachable = active_tally.is_some();

                    let profiles = state.profile_store.load_all().unwrap_or_default();
                    if profiles.is_empty() {
                        continue;
                    }

                    for profile in &profiles {
                        let cid = &profile.connection_id;
                        if state.should_backoff_connection(cid).await {
                            log::debug!("[heartbeat] Skipping heartbeat for connection {} due to active rate-limit backoff", cid);
                            continue;
                        }

                        let token = match Vault::get_token_for(cid) {
                            Ok(t) => t,
                            Err(_) => continue,
                        };

                        let is_active = if let Some(ref active) = active_tally {
                            if let (Some(ref pg), Some(ref ag)) = (&profile.company_guid, &active.company_guid) {
                                pg.eq_ignore_ascii_case(ag)
                            } else {
                                profile.company_name.eq_ignore_ascii_case(&active.company_name)
                            }
                        } else {
                            false
                        };

                        let cp_store = state.checkpoint_store_for_connection(cid);
                        let checkpoint = cp_store.load().unwrap_or_default();

                        let cloud = match state.new_cloud_client() {
                            Ok(c) => c.with_token(&token),
                            Err(_) => continue,
                        };

                        let payload = HeartbeatPayload {
                            tally_reachable: tally_reachable && is_active,
                            agent_version: AGENT_VERSION.to_string(),
                            last_known_alter_id: checkpoint.last_known_alter_id,
                            timestamp: chrono::Utc::now().to_rfc3339(),
                            last_successful_sync_at: checkpoint.last_successful_sync,
                        };

                        match cloud.heartbeat(&payload).await {
                            Ok(resp) => {
                                state.record_connection_success(cid).await;
                                log::debug!(
                                    "[heartbeat] Acknowledged for connection_id='{}' (company='{}', is_active={})",
                                    cid,
                                    profile.company_name,
                                    is_active
                                );
                                if resp.is_sync_requested() {
                                    if is_active {
                                        log::info!("[heartbeat] Dashboard requested sync via heartbeat for connection {}", cid);
                                        let _ = state.sync_company(cid).await;
                                    } else {
                                        log::info!("[heartbeat] Dashboard requested sync for connection {}, but company '{}' is not currently active in Tally", cid, profile.company_name);
                                    }
                                }
                            }
                            Err(ApiError::TokenRevoked) => {
                                log::warn!("[heartbeat] Confirmed token revocation from backend for connection_id='{}'. Clearing credentials.", cid);
                                state.handle_token_revoked_for_connection(cid).await;
                                let _ = app_handle.emit("connection-revoked", cid);
                            }
                            Err(e) => {
                                let backoff = state.record_connection_failure(cid).await;
                                log::warn!("[heartbeat] Transient/non-auth heartbeat error for connection {}: {:?}. Backing off for {:?}", cid, e, backoff);
                            }
                        }
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_backoff_progression_and_reset() {
        let mut backoff = ConnectionBackoff::new();
        assert_eq!(backoff.consecutive_failures, 0);
        assert_eq!(backoff.current_backoff_duration(), Duration::from_secs(0));
        assert!(backoff.is_allowed());

        // Failure 1: 60s
        let d1 = backoff.record_failure();
        assert_eq!(d1, Duration::from_secs(60));
        assert_eq!(backoff.consecutive_failures, 1);
        assert!(!backoff.is_allowed());

        // Failure 2: 120s
        let d2 = backoff.record_failure();
        assert_eq!(d2, Duration::from_secs(120));
        assert_eq!(backoff.consecutive_failures, 2);

        // Failure 3: 240s
        let d3 = backoff.record_failure();
        assert_eq!(d3, Duration::from_secs(240));
        assert_eq!(backoff.consecutive_failures, 3);

        // Failure 4: capped at 300s (5 min)
        let d4 = backoff.record_failure();
        assert_eq!(d4, Duration::from_secs(300));
        assert_eq!(backoff.consecutive_failures, 4);

        // Failure 5: stays capped at 300s
        let d5 = backoff.record_failure();
        assert_eq!(d5, Duration::from_secs(300));
        assert_eq!(backoff.consecutive_failures, 5);

        // Success resets immediately
        backoff.record_success();
        assert_eq!(backoff.consecutive_failures, 0);
        assert_eq!(backoff.current_backoff_duration(), Duration::from_secs(0));
        assert!(backoff.is_allowed());
    }
}
