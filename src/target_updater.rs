use crate::targets::Target;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const CALLS_PER_MINUTE: u64 = 5;
const CALL_INTERVAL: Duration = Duration::from_secs(60 / CALLS_PER_MINUTE); // 12 seconds
const MAX_BATCH_SIZE: usize = 205; // FFScouter /api/v1/get-stats max targets per call
const CACHE_TTL_SECS: u64 = 6 * 60 * 60; // 6 hours (21,600 seconds)

#[derive(Debug, Deserialize)]
struct FfScouterStatEntry {
    player_id: u32,
    fair_fight: Option<f64>,
    bs_estimate: Option<u64>,
    last_updated: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct FfScouterErrorResponse {
    error: String,
    #[serde(default)]
    code: Option<u32>,
}

/// updates data file if it has passed 6 hours since last update
pub fn run_updater_loop(
    shared_targets: Arc<Mutex<Vec<Target>>>,
    shared_api_key: Arc<Mutex<Option<String>>>,
    file_path: String,
) {
    loop {
        // 0. Check if a client has supplied an API key yet
        let api_key = match shared_api_key.lock().unwrap().clone() {
            Some(key) => key,
            None => {
                thread::sleep(Duration::from_secs(2));
                continue;
            }
        };

        let now = current_unix_secs();

        // 1. Briefly lock to grab up to 205 stale targets (and find the oldest timestamp)
        let (batch_ids, oldest_ts) = {
            let targets = shared_targets.lock().unwrap();
            let ids: HashSet<u32> = Target::stale_indices(&targets, now, CACHE_TTL_SECS, MAX_BATCH_SIZE)
                .into_iter()
                .map(|idx| targets[idx].id)
                .collect();

            let oldest = targets.iter().map(|t| t.last_updated).min();
            (ids, oldest)
        };

        if batch_ids.is_empty() {
            let sleep_duration = match oldest_ts {
                Some(ts) => {
                    let expires_at = ts.saturating_add(CACHE_TTL_SECS);
                    let secs_left = expires_at.saturating_sub(now);
                    Duration::from_secs(secs_left).max(CALL_INTERVAL)
                }
                None => Duration::from_secs(CACHE_TTL_SECS),
            };

            println!(
                "[LOG] All targets are within the 6-hour cache window. Sleeping for {}m {}s...",
                sleep_duration.as_secs() / 60,
                sleep_duration.as_secs() % 60
            );
            thread::sleep(sleep_duration);
            continue;
        }

        let id_list: Vec<u32> = batch_ids.iter().copied().collect();

        match fetch_ffscouter_stats(&api_key, &id_list) {
            Ok(entries) => {
                let updated_now = current_unix_secs();
                let by_id: HashMap<u32, FfScouterStatEntry> = entries
                    .into_iter()
                    .map(|e| (e.player_id, e))
                    .collect();

                let mut targets = shared_targets.lock().unwrap();
                let mut updated_count = 0;

                for target in targets.iter_mut() {
                    if batch_ids.contains(&target.id) {
                        target.last_updated = updated_now;

                        if let Some(entry) = by_id.get(&target.id) {
                            if let Some(ff) = entry.fair_fight {
                                target.estimated_ff = ff;
                            }
                            if let Some(bs) = entry.bs_estimate {
                                target.estimated_stats = bs;
                            }
                            updated_count += 1;
                        }
                    }
                }

                println!(
                    "[LOG] Batch complete: refreshed {updated_count}/{} stale targets.",
                    batch_ids.len()
                );

                if let Err(e) = Target::save_to_tsv(&file_path, &targets) {
                    eprintln!("Failed to save targets TSV: {e}");
                }
            }
            Err(e) => {
                eprintln!("FFScouter API error: {e}");
            }
        }

        thread::sleep(CALL_INTERVAL);
    }
}

/// does a batched API call to get stats from FFScouter
fn fetch_ffscouter_stats(
    api_key: &str,
    target_ids: &[u32],
) -> Result<Vec<FfScouterStatEntry>, Box<dyn Error>> {
    let ids_csv = target_ids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");

    let url = format!(
        concat!("https://", "ffscouter.com", "/api/v1/get-stats?key={}&targets={}"),
        api_key,
        ids_csv
    );

    let body_text = ureq::get(&url)
        .call()?
        .body_mut()
        .read_to_string()?;

    if let Ok(entries) = serde_json::from_str::<Vec<FfScouterStatEntry>>(&body_text) {
        return Ok(entries);
    }

    if let Ok(err_obj) = serde_json::from_str::<FfScouterErrorResponse>(&body_text) {
        return Err(format!("FFScouter Error ({:?}): {}", err_obj.code, err_obj.error).into());
    }

    Err(format!("Unexpected FFScouter response: {body_text}").into())
}

/// returns current unix seconds
fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}