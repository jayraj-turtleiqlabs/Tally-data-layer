//! Sync orchestration — user-triggered only, no background sync timer.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::json;

use std::path::PathBuf;

use tauri::Emitter;

use crate::backup;
use crate::checkpoint::{Checkpoint, CheckpointStore};
use crate::cloud_client::{CloudClient, DeltaSyncPayload, SyncBatchPayload};
use crate::errors::AgentError;
use crate::redact::redact;
use crate::tally_client::TallyClient;

pub const DEFAULT_BATCH_SIZE: usize = 500;

/// Data quality issue detected during pre-push inspection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QualityIssue {
    pub entity_type: &'static str,
    pub alter_id: u64,
    pub issue: String,
}

pub fn check_voucher_quality(v: &crate::tally_schema::VoucherRecord) -> Option<QualityIssue> {
    if v.voucher_number.trim().is_empty() {
        return Some(QualityIssue {
            entity_type: "voucher",
            alter_id: v.alter_id,
            issue: "Missing or empty voucher number".to_string(),
        });
    }
    let date_str = v.date.trim();
    if date_str.is_empty() || date_str == "00000000" || date_str.len() < 8 {
        return Some(QualityIssue {
            entity_type: "voucher",
            alter_id: v.alter_id,
            issue: format!("Invalid voucher date: '{}'", v.date),
        });
    }
    let effective_type = v.base_voucher_type.as_deref().unwrap_or(&v.voucher_type);
    if let Some(amt) = v.amount {
        if amt < 0.0 && (effective_type.eq_ignore_ascii_case("Sales") || effective_type.eq_ignore_ascii_case("Receipt")) {
            return Some(QualityIssue {
                entity_type: "voucher",
                alter_id: v.alter_id,
                issue: format!("Negative amount {} for positive voucher type '{}'", amt, v.voucher_type),
            });
        }
    }
    if effective_type.eq_ignore_ascii_case("Sales") || effective_type.eq_ignore_ascii_case("Purchase")
        || effective_type.eq_ignore_ascii_case("Credit Note") || effective_type.eq_ignore_ascii_case("Debit Note") {
        if let Some(ref party) = v.party_name {
            if party.trim().is_empty() {
                return Some(QualityIssue {
                    entity_type: "voucher",
                    alter_id: v.alter_id,
                    issue: format!("Empty party name for {} voucher", effective_type),
                });
            }
        }
    }
    None
}

pub fn check_ledger_quality(l: &crate::tally_schema::LedgerRecord) -> Option<QualityIssue> {
    if l.name.trim().is_empty() {
        return Some(QualityIssue {
            entity_type: "ledger",
            alter_id: l.alter_id,
            issue: "Missing or empty ledger name".to_string(),
        });
    }
    None
}

pub struct SyncOrchestrator {
    tally: TallyClient,
    cloud: CloudClient,
    checkpoint_store: CheckpointStore,
    batch_size: usize,
    connection_id: Option<String>,
    expected_company_guid: Option<String>,
    expected_company_name: Option<String>,
    sync_in_progress: Arc<AtomicBool>,
    backup_path: Option<PathBuf>,
    app_handle: Option<tauri::AppHandle>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SyncResult {
    pub success: bool,
    pub records_pushed: usize,
    pub new_alter_id: Option<u64>,
    pub error_message: Option<String>,
}

impl SyncOrchestrator {
    pub fn new(
        tally: TallyClient,
        cloud: CloudClient,
        checkpoint_store: CheckpointStore,
    ) -> Self {
        Self {
            tally,
            cloud,
            checkpoint_store,
            batch_size: DEFAULT_BATCH_SIZE,
            connection_id: None,
            expected_company_guid: None,
            expected_company_name: None,
            sync_in_progress: Arc::new(AtomicBool::new(false)),
            backup_path: None,
            app_handle: None,
        }
    }

    pub fn with_app_handle(mut self, handle: tauri::AppHandle) -> Self {
        self.app_handle = Some(handle);
        self
    }

    fn emit_phase(&self, phase: &str, company: &str, detail: &str) {
        if let Some(ref handle) = self.app_handle {
            let _ = handle.emit("sync-phase", json!({
                "phase": phase,
                "company": company,
                "detail": detail,
            }));
        }
    }

    pub fn with_batch_size(mut self, size: usize) -> Self {
        self.batch_size = size.max(1);
        self
    }

    pub fn with_backup_path(mut self, path: Option<PathBuf>) -> Self {
        self.backup_path = path;
        self
    }

    pub fn with_expected_company(mut self, company: Option<String>) -> Self {
        self.expected_company_name = company;
        self
    }

    pub fn with_expected_profile(
        mut self,
        company_name: Option<String>,
        company_guid: Option<String>,
        connection_id: Option<String>,
    ) -> Self {
        self.expected_company_name = company_name;
        self.expected_company_guid = company_guid;
        self.connection_id = connection_id;
        self
    }

    pub fn is_sync_in_progress(&self) -> bool {
        self.sync_in_progress.load(Ordering::SeqCst)
    }

    pub fn load_checkpoint(&self) -> Result<Checkpoint, AgentError> {
        Ok(self.checkpoint_store.load()?)
    }

    /// Verifies the active Tally company against the expected profile (GUID-first, name as fallback/display).
    pub async fn verify_active_company(&self) -> Result<crate::tally_schema::CompanyInfo, AgentError> {
        let company = self.tally.ping().await?;

        // 1. If paired with an expected company GUID, verify strictly by GUID
        if let Some(ref expected_guid) = self.expected_company_guid {
            if !expected_guid.trim().is_empty() {
                match &company.company_guid {
                    Some(current_guid) if current_guid.eq_ignore_ascii_case(expected_guid) => {
                        // Match confirmed by immutable GUID
                        return Ok(company);
                    }
                    Some(current_guid) => {
                        log::warn!(
                            "Tally active company GUID '{}' does not match paired GUID '{}' (Company: '{}')",
                            current_guid,
                            expected_guid,
                            company.company_name
                        );
                        return Err(AgentError::Tally(crate::errors::TallyError::CompanyMismatch {
                            current: format!("{} (GUID: {})", company.company_name, current_guid),
                            expected: format!(
                                "{} (GUID: {})",
                                self.expected_company_name.as_deref().unwrap_or(&company.company_name),
                                expected_guid
                            ),
                        }));
                    }
                    None => {
                        // Tally did not return a GUID when expected -> fail closed
                        log::warn!(
                            "Tally active company '{}' has no GUID; refusing sync for paired GUID '{}'",
                            company.company_name,
                            expected_guid
                        );
                        return Err(AgentError::Tally(crate::errors::TallyError::CompanyMismatch {
                            current: format!("{} (No GUID)", company.company_name),
                            expected: format!(
                                "{} (GUID: {})",
                                self.expected_company_name.as_deref().unwrap_or(&company.company_name),
                                expected_guid
                            ),
                        }));
                    }
                }
            }
        }

        // 2. If expected company name is set (without GUID constraint), verify name
        if let Some(ref expected_name) = self.expected_company_name {
            if !expected_name.trim().is_empty()
                && !company.company_name.eq_ignore_ascii_case(expected_name)
            {
                return Err(AgentError::Tally(crate::errors::TallyError::CompanyMismatch {
                    current: company.company_name,
                    expected: expected_name.clone(),
                }));
            }
        }

        Ok(company)
    }

    /// Initial backfill — runs once automatically after pairing.
    pub async fn run_initial_backfill(&self) -> Result<SyncResult, AgentError> {
        if self
            .sync_in_progress
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(AgentError::SyncInProgress);
        }

        let result = self.do_initial_backfill().await;

        self.sync_in_progress.store(false, Ordering::SeqCst);
        result
    }

    async fn do_initial_backfill(&self) -> Result<SyncResult, AgentError> {
        log::info!("Starting initial backfill (two-phase, paginated)");

        let company = self.verify_active_company().await?;

        // Phase 1: Paginated fetch from Tally → local backup (Tally freed between pages)
        let page_size = self.batch_size as u64;
        log::info!("[backfill] Phase 1: Fetching from Tally with page_size={}", page_size);
        self.emit_phase("local", &company.company_name, "Fetching data from Tally...");

        let (ledgers, ledger_xml_pages) = self.tally.export_ledgers_paged(page_size).await?;
        let (vouchers, voucher_xml_pages) = self.tally.export_vouchers_paged(page_size).await?;

        log::info!(
            "[backfill] Phase 1 complete: {} ledgers ({} pages), {} vouchers ({} pages) — Tally released",
            ledgers.len(),
            ledger_xml_pages.len(),
            vouchers.len(),
            voucher_xml_pages.len()
        );

        // Write backup from collected XML pages
        if let Some(ref backup_root) = self.backup_path {
            let ledgers_xml = ledger_xml_pages.join("\n\n");
            let vouchers_xml = voucher_xml_pages.join("\n\n");
            if let Err(e) = backup::save_full_backup(
                backup_root.as_ref(),
                &company.company_name,
                &ledgers_xml,
                &vouchers_xml,
            ) {
                log::warn!("[backfill] Backup failed (non-fatal): {}", e);
            }
        }

        // Phase 2: Push collected records to cloud (Tally no longer involved)
        log::info!("[backfill] Phase 2: Pushing to cloud");
        self.emit_phase("cloud", &company.company_name, &format!(
            "Uploading {} records to cloud...", ledgers.len() + vouchers.len()
        ));

        // Guard against false completion: do not advance checkpoint if no accounting data was extracted
        if ledgers.is_empty() && vouchers.is_empty() {
            log::warn!("[backfill] Tally returned 0 ledgers and 0 vouchers. Backfill incomplete.");
            return Ok(SyncResult {
                success: false,
                records_pushed: 0,
                new_alter_id: None,
                error_message: Some(
                    "Tally returned 0 ledgers and 0 vouchers. Please ensure your active company in Tally contains accounting data.".into(),
                ),
            });
        }

        // Data quality pre-checks
        for l in &ledgers {
            if let Some(issue) = check_ledger_quality(l) {
                log::warn!("[Data Quality] Ledger warning: {}", issue.issue);
            }
        }
        for v in &vouchers {
            if let Some(issue) = check_voucher_quality(v) {
                log::warn!("[Data Quality] Voucher warning: {}", issue.issue);
            }
        }

        let mut all_records: Vec<(String, serde_json::Value, u64)> = Vec::new();

        all_records.push((
            "company".into(),
            json!({
                "name": company.company_name,
                "alter_id": company.alter_id,
                "guid": company.company_guid
            }),
            company.alter_id,
        ));

        for l in &ledgers {
            all_records.push((
                "ledger".into(),
                serde_json::to_value(l).map_err(|e| AgentError::Other(e.to_string()))?,
                l.alter_id,
            ));
        }

        for v in &vouchers {
            all_records.push((
                "voucher".into(),
                serde_json::to_value(v).map_err(|e| AgentError::Other(e.to_string()))?,
                v.alter_id,
            ));
        }

        let max_alter_id = all_records.iter().map(|(_, _, id)| *id).max().unwrap_or(0);
        let total = all_records.len();
        let total_batches = total.div_ceil(self.batch_size) as u32;
        let mut pushed = 0usize;

        log::debug!(
            "[backfill] Pushing {} total records (1 company, {} ledgers, {} vouchers, max_alter_id={}) in {} batch(es)",
            total,
            ledgers.len(),
            vouchers.len(),
            max_alter_id,
            total_batches
        );

        for (batch_index, chunk) in all_records.chunks(self.batch_size).enumerate() {
            let entity_type = chunk
                .first()
                .map(|(t, _, _)| t.clone())
                .unwrap_or_else(|| "mixed".into());

            let records: Vec<serde_json::Value> = chunk.iter().map(|(_, v, _)| v.clone()).collect();
            let batch_alter_high = chunk.iter().map(|(_, _, id)| *id).max().unwrap_or(0);

            let batch = SyncBatchPayload {
                company_name: Some(company.company_name.clone()),
                batch_index: batch_index as u32,
                total_batches,
                entity_type,
                records,
                alter_id_high: batch_alter_high,
                new_alter_id: batch_alter_high.to_string(),
            };

            let mut type_counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
            for (t, _, _) in chunk {
                *type_counts.entry(t.as_str()).or_insert(0) += 1;
            }
            let first_keys: Vec<String> = chunk
                .first()
                .and_then(|(_, v, _)| v.as_object())
                .map(|obj| obj.keys().cloned().collect())
                .unwrap_or_default();

            log::info!(
                "[push] Initial batch {}/{} (total_records: {}, counts_by_entity_type: {:?}, first_record_keys: {:?})",
                batch_index + 1,
                total_batches,
                chunk.len(),
                type_counts,
                first_keys
            );

            if let Err(e) = self.cloud.push_initial_batch(&batch).await {
                if e.is_timeout() {
                    return Err(AgentError::Api(crate::errors::ApiError::GatewayTimeout));
                }
                return Err(AgentError::Api(e));
            }
            pushed += chunk.len();
        }

        // Checkpoint advances only after final batch acknowledged (all batches returned 200)
        self.checkpoint_store
            .advance_on_ack(max_alter_id, true)?;

        log::info!(
            "[backfill] Initial backfill complete: {} records pushed ({} ledgers, {} vouchers). Checkpoint advanced to alter_id={}",
            pushed,
            ledgers.len(),
            vouchers.len(),
            max_alter_id
        );
        self.emit_phase("done", &company.company_name, &format!("{} records synced", pushed));

        Ok(SyncResult {
            success: true,
            records_pushed: pushed,
            new_alter_id: Some(max_alter_id),
            error_message: None,
        })
    }

    /// On-demand delta sync — triggered explicitly by user (or dashboard poll flag).
    pub async fn run_delta_sync(&self) -> Result<SyncResult, AgentError> {
        if self
            .sync_in_progress
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(AgentError::SyncInProgress);
        }

        let result = self.do_delta_sync().await;
        self.sync_in_progress.store(false, Ordering::SeqCst);
        result
    }

    async fn do_delta_sync(&self) -> Result<SyncResult, AgentError> {
        let checkpoint = self.checkpoint_store.load()?;
        if !checkpoint.backfill_complete {
            return Err(AgentError::BackfillRequired);
        }

        let company = self.verify_active_company().await?;

        let last_known = checkpoint.last_known_alter_id;
        log::info!("Delta sync from ALTERID > {}", last_known);
        self.emit_phase("local", &company.company_name, "Fetching changes from Tally...");

        // TODO: Handle deleted or cancelled Tally vouchers in delta sync
        let (mut deltas, delta_xml) = self.tally.export_delta_with_raw(last_known).await?;
        deltas.retain(|d| d.alter_id > last_known);

        if let Some(ref backup_root) = self.backup_path {
            if !deltas.is_empty() {
                if let Err(e) = backup::save_delta_backup(
                    backup_root.as_ref(),
                    &company.company_name,
                    &delta_xml,
                ) {
                    log::warn!("[delta_sync] Backup failed (non-fatal): {}", e);
                }
            }
        }

        if deltas.is_empty() {
            log::info!("Delta sync found 0 new records since ALTERID > {}. Pushing empty batch to acknowledge sync.", last_known);
            let empty_payload = DeltaSyncPayload {
                company_name: Some(company.company_name.clone()),
                records: vec![],
                alter_id_high: last_known,
                new_alter_id: last_known.to_string(),
            };
            match self.cloud.push_delta(&empty_payload).await {
                Ok(()) => {
                    self.checkpoint_store.advance_on_ack(last_known, false)?;
                    return Ok(SyncResult {
                        success: true,
                        records_pushed: 0,
                        new_alter_id: Some(last_known),
                        error_message: None,
                    });
                }
                Err(crate::errors::ApiError::TokenRevoked) => {
                    log::warn!("Delta sync detected revoked token during zero-delta push");
                    return Err(AgentError::Api(crate::errors::ApiError::TokenRevoked));
                }
                Err(e) => {
                    log::warn!("Zero-delta push note: {}", redact(&e.to_string()));
                    let error_message = if e.is_timeout() {
                        "Gateway is slow to respond (request timed out). Please try again.".to_string()
                    } else {
                        format!("Sync failed: {}", e)
                    };
                    return Ok(SyncResult {
                        success: false,
                        records_pushed: 0,
                        new_alter_id: None,
                        error_message: Some(error_message),
                    });
                }
            }
        }

        let records: Vec<serde_json::Value> = deltas
            .iter()
            .map(|d| {
                json!({
                    "entity_type": d.entity_type,
                    "alter_id": d.alter_id,
                    "payload": d.payload,
                })
            })
            .collect();

        let alter_id_high = deltas.iter().map(|d| d.alter_id).max().unwrap_or(last_known);

        let payload = DeltaSyncPayload {
            company_name: Some(company.company_name.clone()),
            records,
            alter_id_high,
            new_alter_id: alter_id_high.to_string(),
        };

        let mut type_counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        for d in &deltas {
            *type_counts.entry(d.entity_type.as_str()).or_insert(0) += 1;
        }
        let first_keys: Vec<String> = payload
            .records
            .first()
            .and_then(|v| v.as_object())
            .map(|obj| obj.keys().cloned().collect())
            .unwrap_or_default();

        log::info!(
            "[push] Delta batch 1/1 (total_records: {}, counts_by_entity_type: {:?}, first_record_keys: {:?})",
            deltas.len(),
            type_counts,
            first_keys
        );

        // Push to backend — checkpoint NOT advanced on failure
        self.emit_phase("cloud", &company.company_name, &format!(
            "Uploading {} changes to cloud...", deltas.len()
        ));
        match self.cloud.push_delta(&payload).await {
            Ok(()) => {
                self.checkpoint_store.advance_on_ack(alter_id_high, false)?;
                self.emit_phase("done", &company.company_name, &format!("{} records synced", deltas.len()));
                Ok(SyncResult {
                    success: true,
                    records_pushed: deltas.len(),
                    new_alter_id: Some(alter_id_high),
                    error_message: None,
                })
            }
            Err(crate::errors::ApiError::TokenRevoked) => {
                log::warn!("Delta sync detected revoked token");
                Err(AgentError::Api(crate::errors::ApiError::TokenRevoked))
            }
            Err(e) => {
                log::error!("Delta sync push failed: {}", redact(&e.to_string()));
                let error_message = if e.is_timeout() {
                    "Gateway is slow to respond (request timed out). Please try again.".to_string()
                } else {
                    "Sync failed. Please try again.".to_string()
                };
                Ok(SyncResult {
                    success: false,
                    records_pushed: 0,
                    new_alter_id: None,
                    error_message: Some(error_message),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tally_client::{TallyClient, TallyEndpoint};

    #[test]
    fn default_batch_size_is_reasonable() {
        assert_eq!(DEFAULT_BATCH_SIZE, 500);
    }

    #[tokio::test]
    async fn tally_unreachable_produces_error_no_checkpoint_change() {
        let endpoint = TallyEndpoint::new("127.0.0.1", 59999).unwrap();
        let tally = TallyClient::new(endpoint).unwrap();
        let cloud = CloudClient::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = CheckpointStore::new(dir.path().join("cp.json"));
        store.save(&Checkpoint::default()).unwrap();

        let orch = SyncOrchestrator::new(tally, cloud, store.clone());
        let cp_before = store.load().unwrap();

        let result = orch.run_delta_sync().await;
        assert!(result.is_err() || result.as_ref().map(|r| !r.success).unwrap_or(true));

        let cp_after = store.load().unwrap();
        assert_eq!(cp_before.last_known_alter_id, cp_after.last_known_alter_id);
    }

    #[test]
    fn test_data_quality_voucher_checks() {
        let valid_vch = crate::tally_schema::VoucherRecord {
            voucher_number: "INV-101".into(),
            voucher_type: "Sales".into(),
            date: "20260401".into(),
            alter_id: 100,
            amount: Some(5000.0),
            party_name: Some("Aarav Textiles".into()),
            party_ledger_name: Some("Aarav Textiles".into()),
            guid: Some("vch-guid-1".into()),
            master_id: Some("1001".into()),
            base_voucher_type: None,
            ledger_entries: vec![],
            inventory_entries: vec![],
        };
        assert_eq!(check_voucher_quality(&valid_vch), None);

        let empty_num_vch = crate::tally_schema::VoucherRecord {
            voucher_number: "   ".into(),
            voucher_type: "Sales".into(),
            date: "20260401".into(),
            alter_id: 101,
            amount: Some(5000.0),
            party_name: Some("Aarav Textiles".into()),
            party_ledger_name: Some("Aarav Textiles".into()),
            guid: None,
            master_id: None,
            base_voucher_type: None,
            ledger_entries: vec![],
            inventory_entries: vec![],
        };
        assert!(check_voucher_quality(&empty_num_vch).is_some());

        let invalid_date_vch = crate::tally_schema::VoucherRecord {
            voucher_number: "INV-102".into(),
            voucher_type: "Sales".into(),
            date: "00000000".into(),
            alter_id: 102,
            amount: Some(5000.0),
            party_name: Some("Aarav Textiles".into()),
            party_ledger_name: Some("Aarav Textiles".into()),
            guid: None,
            master_id: None,
            base_voucher_type: None,
            ledger_entries: vec![],
            inventory_entries: vec![],
        };
        assert!(check_voucher_quality(&invalid_date_vch).is_some());

        let negative_sales_vch = crate::tally_schema::VoucherRecord {
            voucher_number: "INV-103".into(),
            voucher_type: "Sales".into(),
            date: "20260401".into(),
            alter_id: 103,
            amount: Some(-5000.0),
            party_name: Some("Aarav Textiles".into()),
            party_ledger_name: Some("Aarav Textiles".into()),
            guid: None,
            master_id: None,
            base_voucher_type: None,
            ledger_entries: vec![],
            inventory_entries: vec![],
        };
        assert!(check_voucher_quality(&negative_sales_vch).is_some());

        let empty_party_sales_vch = crate::tally_schema::VoucherRecord {
            voucher_number: "INV-104".into(),
            voucher_type: "Sales".into(),
            date: "20260401".into(),
            alter_id: 104,
            amount: Some(5000.0),
            party_name: Some("   ".into()),
            party_ledger_name: Some("   ".into()),
            guid: None,
            master_id: None,
            base_voucher_type: None,
            ledger_entries: vec![],
            inventory_entries: vec![],
        };
        assert!(check_voucher_quality(&empty_party_sales_vch).is_some());

        // Custom voucher type with base_voucher_type fallback
        let custom_type_sales_vch = crate::tally_schema::VoucherRecord {
            voucher_number: "INV-105".into(),
            voucher_type: "v1tx".into(),
            date: "20260401".into(),
            alter_id: 105,
            amount: Some(-3000.0),
            party_name: Some("Aarav Textiles".into()),
            party_ledger_name: Some("Aarav Textiles".into()),
            guid: None,
            master_id: None,
            base_voucher_type: Some("Sales".into()),
            ledger_entries: vec![],
            inventory_entries: vec![],
        };
        assert!(check_voucher_quality(&custom_type_sales_vch).is_some());
    }

    #[test]
    fn test_data_quality_ledger_checks() {
        let valid_l = crate::tally_schema::LedgerRecord {
            name: "HDFC Bank".into(),
            parent: "Bank Accounts".into(),
            alter_id: 50,
            opening_balance: Some(10000.0),
            guid: Some("led-guid-1".into()),
            master_id: Some("501".into()),
        };
        assert_eq!(check_ledger_quality(&valid_l), None);

        let empty_name_l = crate::tally_schema::LedgerRecord {
            name: "  ".into(),
            parent: "Bank Accounts".into(),
            alter_id: 51,
            opening_balance: Some(10000.0),
            guid: None,
            master_id: None,
        };
        assert!(check_ledger_quality(&empty_name_l).is_some());
    }

    #[tokio::test]
    async fn test_company_mismatch_prevents_sync() {
        let server = wiremock::MockServer::start().await;
        let port = server.address().port();
        let tally_xml = r#"<ENVELOPE><BODY><DATA><COLLECTION>
        <COMPANY><NAME>Different Company Ltd</NAME><ALTERID>50</ALTERID></COMPANY>
        </COLLECTION></DATA></BODY></ENVELOPE>"#;

        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_string(tally_xml))
            .mount(&server)
            .await;

        let endpoint = TallyEndpoint::new("127.0.0.1", port).unwrap();
        let tally = TallyClient::new(endpoint).unwrap();
        let cloud = CloudClient::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = CheckpointStore::new(dir.path().join("cp.json"));
        store
            .save(&Checkpoint {
                backfill_complete: true,
                last_known_alter_id: 10,
                ..Default::default()
            })
            .unwrap();

        let orch = SyncOrchestrator::new(tally, cloud, store)
            .with_expected_company(Some("Acme Corp".into()));

        let result = orch.run_delta_sync().await;
        match result {
            Err(AgentError::Tally(crate::errors::TallyError::CompanyMismatch { current, expected })) => {
                assert_eq!(current, "Different Company Ltd");
                assert_eq!(expected, "Acme Corp");
            }
            other => panic!("Expected CompanyMismatch error, got {:?}", other),
        }
    }
}
