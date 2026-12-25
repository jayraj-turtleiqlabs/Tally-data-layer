//! Local XML backup of Tally data — raw XML preserved as-is for disaster recovery.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupMeta {
    pub company_name: String,
    pub last_backup_at: String,
    pub last_full_backup_at: Option<String>,
    pub delta_count: u32,
    pub total_size_bytes: u64,
}

fn company_dir(backup_root: &Path, company_name: &str) -> PathBuf {
    let safe_name: String = company_name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' })
        .collect();
    backup_root.join(safe_name.trim())
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create backup directory: {e}"))?;
    }
    let temp_name = format!(
        ".{}.tmp.{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("backup"),
        std::process::id()
    );
    let temp_path = path.with_file_name(temp_name);
    fs::write(&temp_path, data).map_err(|e| format!("Failed to write backup temp file: {e}"))?;
    fs::rename(&temp_path, path).map_err(|e| format!("Failed to commit backup file: {e}"))?;
    Ok(())
}

fn load_meta(dir: &Path) -> Option<BackupMeta> {
    let meta_path = dir.join("backup-meta.json");
    let contents = fs::read_to_string(&meta_path).ok()?;
    serde_json::from_str(&contents).ok()
}

fn save_meta(dir: &Path, meta: &BackupMeta) -> Result<(), String> {
    let json = serde_json::to_string_pretty(meta)
        .map_err(|e| format!("Failed to serialize backup meta: {e}"))?;
    write_atomic(&dir.join("backup-meta.json"), json.as_bytes())
}

/// Save a full backup (initial backfill / full resync). Overwrites previous full backup.
pub fn save_full_backup(
    backup_root: &Path,
    company_name: &str,
    ledgers_xml: &str,
    vouchers_xml: &str,
) -> Result<(), String> {
    let dir = company_dir(backup_root, company_name);
    let now = Utc::now();

    let combined = format!(
        "<!-- VeeBooks Full Backup — {} — {} -->\n\n<!-- === LEDGERS === -->\n{}\n\n<!-- === VOUCHERS === -->\n{}",
        company_name,
        now.to_rfc3339(),
        ledgers_xml,
        vouchers_xml
    );

    write_atomic(&dir.join("full_backup.xml"), combined.as_bytes())?;

    let total_size = compute_dir_size(&dir);
    let mut meta = load_meta(&dir).unwrap_or(BackupMeta {
        company_name: company_name.to_string(),
        last_backup_at: now.to_rfc3339(),
        last_full_backup_at: None,
        delta_count: 0,
        total_size_bytes: 0,
    });
    meta.last_backup_at = now.to_rfc3339();
    meta.last_full_backup_at = Some(now.to_rfc3339());
    meta.total_size_bytes = total_size;
    save_meta(&dir, &meta)?;

    log::info!(
        "[backup] Full backup saved for '{}' ({} bytes total)",
        company_name,
        combined.len()
    );
    Ok(())
}

/// Save a delta sync's raw XML as a timestamped file.
pub fn save_delta_backup(
    backup_root: &Path,
    company_name: &str,
    delta_xml: &str,
) -> Result<(), String> {
    if delta_xml.trim().is_empty() {
        return Ok(());
    }

    let dir = company_dir(backup_root, company_name);
    let deltas_dir = dir.join("deltas");
    let now = Utc::now();
    let filename = format!("{}.xml", now.format("%Y-%m-%dT%H-%M-%S"));

    write_atomic(&deltas_dir.join(&filename), delta_xml.as_bytes())?;

    let total_size = compute_dir_size(&dir);
    let mut meta = load_meta(&dir).unwrap_or(BackupMeta {
        company_name: company_name.to_string(),
        last_backup_at: now.to_rfc3339(),
        last_full_backup_at: None,
        delta_count: 0,
        total_size_bytes: 0,
    });
    meta.last_backup_at = now.to_rfc3339();
    meta.delta_count += 1;
    meta.total_size_bytes = total_size;
    save_meta(&dir, &meta)?;

    log::info!(
        "[backup] Delta backup saved for '{}': {} ({} bytes)",
        company_name,
        filename,
        delta_xml.len()
    );
    Ok(())
}

fn compute_dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let meta = entry.metadata();
            if let Ok(m) = meta {
                if m.is_file() {
                    total += m.len();
                } else if m.is_dir() {
                    total += compute_dir_size(&entry.path());
                }
            }
        }
    }
    total
}

/// Clean up delta files older than the given number of days.
pub fn cleanup_old_deltas(backup_root: &Path, company_name: &str, max_age_days: i64) -> Result<u32, String> {
    let dir = company_dir(backup_root, company_name);
    let deltas_dir = dir.join("deltas");
    if !deltas_dir.exists() {
        return Ok(0);
    }

    let cutoff = Utc::now() - chrono::Duration::days(max_age_days);
    let mut removed = 0u32;

    if let Ok(entries) = fs::read_dir(&deltas_dir) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if let Ok(modified) = meta.modified() {
                    let modified_dt: chrono::DateTime<Utc> = modified.into();
                    if modified_dt < cutoff {
                        let _ = fs::remove_file(entry.path());
                        removed += 1;
                    }
                }
            }
        }
    }

    if removed > 0 {
        let total_size = compute_dir_size(&dir);
        if let Some(mut m) = load_meta(&dir) {
            m.delta_count = m.delta_count.saturating_sub(removed);
            m.total_size_bytes = total_size;
            let _ = save_meta(&dir, &m);
        }
        log::info!("[backup] Cleaned up {} old delta files for '{}'", removed, company_name);
    }

    Ok(removed)
}
