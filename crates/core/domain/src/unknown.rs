//! Aggregated report of game IDs the bundled catalog does not know.
//!
//! Collect it across one or many replays to see which IDs a catalog update must add. The report
//! carries no player identifiers.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::catalog::CatalogKind;
use crate::snapshot::MatchSnapshot;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnknownIdEntry {
    pub kind: CatalogKind,
    pub id: String,
    /// Occurrences across all added matches (player-rounds).
    pub occurrences: u32,
    /// Distinct matches that contained the ID.
    pub matches: u32,
    /// Replay builds the ID appeared in.
    pub game_versions: BTreeSet<String>,
    /// For techs: the unit IDs the tech was researched on, if known.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub context: BTreeSet<String>,
}

impl UnknownIdEntry {
    fn new(kind: CatalogKind, id: &str) -> Self {
        Self {
            kind,
            id: id.to_owned(),
            occurrences: 0,
            matches: 0,
            game_versions: BTreeSet::new(),
            context: BTreeSet::new(),
        }
    }
}

fn key(kind: CatalogKind, id: &str) -> String {
    format!("{}:{id}", kind.label())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnknownIdReport {
    /// Catalog builds the matches were resolved against.
    pub catalog_versions: BTreeSet<String>,
    pub matches_scanned: u32,
    /// Keyed by `"<Kind>:<id>"`.
    entries: BTreeMap<String, UnknownIdEntry>,
}

impl UnknownIdReport {
    pub fn add_match(&mut self, snapshot: &MatchSnapshot) {
        self.matches_scanned += 1;
        if let Some(v) = &snapshot.meta.catalog_version {
            self.catalog_versions.insert(v.clone());
        }
        let version = snapshot
            .meta
            .game_version
            .clone()
            .unwrap_or_else(|| "unknown".into());
        let mut seen = BTreeSet::new();
        for occ in &snapshot.meta.unknown_ids {
            let key = key(occ.kind, &occ.id);
            let entry = self
                .entries
                .entry(key.clone())
                .or_insert_with(|| UnknownIdEntry::new(occ.kind, &occ.id));
            entry.occurrences += 1;
            entry.game_versions.insert(version.clone());
            if seen.insert(key) {
                entry.matches += 1;
            }
        }
        // Attach the unit a tech was researched on, so a catalog update knows where it belongs.
        for round in &snapshot.rounds {
            for state in round.players.values() {
                for unit in &state.units {
                    for tech in &unit.tech_ids {
                        if let Some(e) = self.entries.get_mut(&key(CatalogKind::Tech, tech)) {
                            e.context.insert(unit.unit_id.clone());
                        }
                    }
                }
            }
        }
    }

    pub fn merge(&mut self, other: &UnknownIdReport) {
        self.matches_scanned += other.matches_scanned;
        self.catalog_versions
            .extend(other.catalog_versions.iter().cloned());
        for (key, entry) in &other.entries {
            let target = self
                .entries
                .entry(key.clone())
                .or_insert_with(|| UnknownIdEntry::new(entry.kind, &entry.id));
            target.occurrences += entry.occurrences;
            target.matches += entry.matches;
            target
                .game_versions
                .extend(entry.game_versions.iter().cloned());
            target.context.extend(entry.context.iter().cloned());
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Entries ordered by kind, then numeric ID.
    pub fn entries(&self) -> Vec<&UnknownIdEntry> {
        let mut list: Vec<_> = self.entries.values().collect();
        list.sort_by(|a, b| {
            a.kind.cmp(&b.kind).then_with(|| {
                let (x, y) = (a.id.parse::<u64>().ok(), b.id.parse::<u64>().ok());
                x.cmp(&y).then_with(|| a.id.cmp(&b.id))
            })
        });
        list
    }

    pub fn count_by_kind(&self) -> BTreeMap<CatalogKind, usize> {
        let mut counts = BTreeMap::new();
        for entry in self.entries.values() {
            *counts.entry(entry.kind).or_default() += 1;
        }
        counts
    }
}

impl fmt::Display for UnknownIdReport {
    /// A plain-text table for logs and the catalog-maintenance workflow.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let catalogs: Vec<_> = self.catalog_versions.iter().map(String::as_str).collect();
        writeln!(
            f,
            "Unknown IDs: {} across {} match(es), catalog {}",
            self.len(),
            self.matches_scanned,
            if catalogs.is_empty() {
                "none".to_owned()
            } else {
                catalogs.join(", ")
            }
        )?;
        for e in self.entries() {
            let builds: Vec<_> = e.game_versions.iter().map(String::as_str).collect();
            write!(
                f,
                "  {:<13} {:>10}  x{:<4} in {} match(es), build {}",
                e.kind.label(),
                e.id,
                e.occurrences,
                e.matches,
                builds.join("/")
            )?;
            if !e.context.is_empty() {
                let units: Vec<_> = e.context.iter().map(String::as_str).collect();
                write!(f, ", on unit {}", units.join("/"))?;
            }
            writeln!(f)?;
        }
        Ok(())
    }
}
