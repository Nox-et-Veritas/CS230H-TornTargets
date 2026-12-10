#![allow(dead_code)]

use csv::{ReaderBuilder, WriterBuilder};
use serde::{de, Deserialize, Deserializer};
use std::collections::HashSet;
use std::error::Error;
use std::fs;

#[derive(Debug, Clone)]
pub struct Target {
    pub id: u32,
    pub name: String,
    pub level: u32,
    pub estimated_ff: f64,
    pub estimated_stats: u64,
    pub last_updated: u64,
}

#[derive (Debug, Deserialize)]
struct RawTargetRow {
    player_and_id: String,
    level: u32,
    estimated_ff: f64,
    #[serde(deserialize_with = "parse_stat_suffix")]
    estimated_stats: u64,
    #[serde(default)] // default 0 if no fifth column in raw file
    last_updated: u64,
}

impl Target {
    pub fn load_from_tsv(path: &str) -> Result<Vec<Target>, Box<dyn Error>> {
        let mut reader = ReaderBuilder::new()
            .delimiter(b'\t')
            .has_headers(false)
            .flexible(true) // allows for 4-column rows, rewrites to 5-column
            .from_path(path)?;

        let mut targets = Vec::with_capacity(3000);
        let mut seen_ids = HashSet::with_capacity(3000);
        for (line_index, result) in reader.deserialize::<RawTargetRow>().enumerate() {
            let raw = match result {
                Ok(row) => row,
                Err(e) => {
                    eprintln!("Skipping malformed row on line {}: {e}", line_index + 1);
                    continue;
                }
            };

            let Some((name_part, id_part)) = raw.player_and_id.rsplit_once(" [") else {
                continue;
            };

            let Ok(id) = id_part.trim_end_matches(']').parse::<u32>() else {
                continue;
            };

            // Skip duplicate player IDs (keep the first occurrence)
            if !seen_ids.insert(id) {
                continue;
            }

            targets.push(Target {
                id,
                name: name_part.to_string(),
                level: raw.level,
                estimated_ff: raw.estimated_ff,
                estimated_stats: raw.estimated_stats,
                last_updated: raw.last_updated,
            });
        }
        return Ok(targets);
    }

    pub fn save_to_tsv(path: &str, targets: &[Target]) -> Result<(), Box<dyn Error>> {
        let tmp_path = format!("{path}.tmp");
        let mut writer = WriterBuilder::new()
            .delimiter(b'\t')
            .has_headers(false)
            .from_path(&tmp_path)?;
        for t in targets {
            writer.serialize((
                format!("{} [{}]", t.name, t.id),
                t.level,
                t.estimated_ff,
                t.estimated_stats,
                t.last_updated,
            ))?;
        }
        writer.flush()?;
        fs::rename(&tmp_path, path)?;
        return Ok(());
    }

    /// Returns up to `count` indices of targets whose `last_updated` is older than `max_age_secs`,
    /// sorted from oldest to newest.
    pub fn stale_indices(
        targets: &[Target],
        now_unix_secs: u64,
        max_age_secs: u64,
        count: usize,
    ) -> Vec<usize> {
        let cutoff = now_unix_secs.saturating_sub(max_age_secs);
        let mut indices: Vec<usize> = targets
            .iter()
            .enumerate()
            .filter(|(_, t)| t.last_updated <= cutoff)
            .map(|(i, _)| i)
            .collect();

        indices.sort_by_key(|&i| targets[i].last_updated);
        indices.truncate(count);
        return indices;
    }
}

fn parse_stat_suffix<'de, D>(deserializer: D) -> Result<u64, D::Error>
where 
    D: Deserializer<'de>,
{
    let s = String::deserialize(deserializer)?.trim().to_string();
    let (number_suffix, multiplier) = match s.chars().last() {
        Some('k' | 'K') => (&s[..s.len() - 1], 1_000.0),
        Some('m' | 'M') => (&s[..s.len() - 1], 1_000_000.0),
        Some('b' | 'B') => (&s[..s.len() - 1], 1_000_000_000.0),
        Some('t' | 'T') => (&s[..s.len() - 1], 1_000_000_000_000.0),
        _ => (s.as_str(), 1.0),
    };

    let value: f64 = number_suffix.parse().map_err(de::Error::custom)?;
    return Ok((value * multiplier).round() as u64);
}

#[derive(Debug)]
struct TargetNode<T> {
    target: T,
    next: Option<Box<TargetNode<T>>>,
}

#[derive(Debug)]
pub struct LinkedTargetList<T> {
    head: Option<Box<TargetNode<T>>>,
}

#[derive(Debug)]
struct TargetList<'target_lifetime> {
    target: &'target_lifetime Target,
    next: Option<&'target_lifetime mut TargetList<'target_lifetime>>,
}

impl<T> LinkedTargetList<T> {
    pub fn new() -> Self {
        Self { 
            head: None, 
        }
    }

    pub fn add(&mut self, target: T) {
        let new_target_node = Box::new(TargetNode {
            target,
            next: None,
        });

        let mut current = &mut self.head;

        while let Some(next_target_node) = current {
            current = &mut next_target_node.next;
        }

        *current = Some(new_target_node);
    }
}

impl<T> Drop for LinkedTargetList<T> {
    fn drop(&mut self) {
        let mut current = self.head.take();

        while let Some(mut boxed_target_node) = current {
            current = boxed_target_node.next.take();
        }
    }
}