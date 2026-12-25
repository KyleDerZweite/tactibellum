//! Versioned replay parsing and normalization into the common [`RawReplay`] IR.

use std::collections::BTreeMap;

use serde::Serialize;
use tb_domain::FightResult;

use crate::envelope;
use crate::error::ReplayError;
use crate::raw::{RawPlayer, RawReplay};
use crate::xml::{Element, index, parse_document};

mod common;
mod v2379;
mod v2409;

/// Builds whose format the reader supports, oldest first.
/// Builds before [`CURRENT_BUILD`] are deprecated: they stay readable, but their fights are
/// judged by current rules.
pub const SUPPORTED_BUILDS: &[u64] = &[2340, 2367, 2379, 2386, CURRENT_BUILD];

/// The build of the bundled catalog and simulator.
pub const CURRENT_BUILD: u64 = 2409;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum BuildFamily {
    /// Full result lists and item IDs in `EquipmentID`, builds 2340 to 2386.
    Modern2379,
    /// Cumulative results and equipment indices, game 2.2.
    Build2409,
}

impl BuildFamily {
    pub fn from_build(build: u64) -> Option<Self> {
        match build {
            2340 | 2367 | 2379 | 2386 => Some(Self::Modern2379),
            2409 => Some(Self::Build2409),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct VersionFormat {
    build: u64,
    family: BuildFamily,
}

impl VersionFormat {
    pub fn from_build(build: u64) -> Option<Self> {
        BuildFamily::from_build(build).map(|family| Self { build, family })
    }

    pub fn build(self) -> u64 {
        self.build
    }

    pub fn family(self) -> BuildFamily {
        self.family
    }

    fn parse_root(
        self,
        root: Element,
        file_name: &str,
        version: String,
    ) -> Result<RawReplay, ReplayError> {
        match self.family {
            BuildFamily::Modern2379 => common::parse(root, file_name, version, self),
            BuildFamily::Build2409 => v2409::parse(root, file_name, version, self),
        }
    }

    /// One result per fight, indexed from round 1, including match-end results where available.
    pub fn fight_results(self, raw: &RawReplay, player: &RawPlayer) -> Vec<Option<FightResult>> {
        match self.family {
            BuildFamily::Modern2379 => v2379::fight_results(player),
            BuildFamily::Build2409 => v2409::fight_results(raw, player),
        }
    }

    /// EquipmentData.index -> item ID map for one checkpoint (2409 only).
    pub fn equipment_map(self, checkpoint: Option<&Element>) -> BTreeMap<u64, i32> {
        match self.family {
            BuildFamily::Modern2379 => BTreeMap::new(),
            BuildFamily::Build2409 => v2409::equipment_map(checkpoint),
        }
    }

    /// Fitted item IDs from a `NewUnitData` element.
    pub fn equipped_items(self, data: &Element, equipment: &BTreeMap<u64, i32>) -> Vec<i32> {
        match self.family {
            BuildFamily::Modern2379 => v2379::equipped_items(data),
            BuildFamily::Build2409 => v2409::equipped_items(data, equipment),
        }
    }

    /// Resolve `PAD_UseEquipment` to an item ID (or typed unknown fallback).
    pub fn use_equipment_id(
        self,
        fields: &Element,
        current: &BTreeMap<u64, i32>,
        next: &BTreeMap<u64, i32>,
    ) -> Option<String> {
        match self.family {
            BuildFamily::Modern2379 => v2379::use_equipment_id(fields),
            BuildFamily::Build2409 => v2409::use_equipment_id(fields, current, next),
        }
    }
}

/// File name prefix of boards exported for the game.
pub const BOARD_FILE_PREFIX: &str = "tactibellum-board-";

/// Normalize without keeping a second copy of the source tree. Refuses boards written for the
/// game, so that they never count as played matches. Use [`ReplayDocument`] to inspect one.
pub fn parse_raw_replay(input: &[u8], file_name: &str) -> Result<RawReplay, ReplayError> {
    let document = ReplayDocument::parse(input)?;
    if document.is_generated() {
        return Err(ReplayError::Generated);
    }
    document.into_normalized(file_name)
}

/// Local-only source. Deliberately neither serializable nor part of the upload identity.
pub struct ReplayDocument<'a> {
    input: &'a [u8],
    xml: &'a str,
    root: Element,
    version: String,
    format: VersionFormat,
}

impl<'a> ReplayDocument<'a> {
    pub fn parse(input: &'a [u8]) -> Result<Self, ReplayError> {
        let xml = envelope::xml_text(input)?;
        if xml.is_empty() {
            return Err(ReplayError::Empty);
        }
        let root = parse_document(xml)?;
        if root.name != "BattleRecord" {
            return Err(ReplayError::NotBattleRecord);
        }
        // Read Version before interpreting players, checkpoints or actions.
        let version = root.field("Version").map(str::to_owned);
        let build = version
            .as_deref()
            .and_then(|v| index(v.rsplit('.').next()))
            .ok_or(ReplayError::MissingVersion)?;
        let format =
            VersionFormat::from_build(build).ok_or(ReplayError::UnsupportedBuild(build))?;
        Ok(Self {
            input,
            xml,
            root,
            version: version.unwrap_or_default(),
            format,
        })
    }

    pub fn bytes(&self) -> &'a [u8] {
        self.input
    }
    pub fn xml(&self) -> &'a str {
        self.xml
    }
    pub fn root(&self) -> &Element {
        &self.root
    }
    pub fn format(&self) -> VersionFormat {
        self.format
    }
    /// Whether a program wrote this file instead of the game: the engine's fixed battle IDs, or
    /// a placeholder player, which remains if the game saves a continued board under a new ID.
    pub fn is_generated(&self) -> bool {
        let battle_id = self
            .root
            .child("BattleInfo")
            .and_then(|info| info.field("BattleID"));
        matches!(battle_id, Some("layout" | "battle"))
            || self.players().any(|player| {
                matches!(
                    (player.field("id"), player.field("name")),
                    (Some("1"), Some("blue")) | (Some("2"), Some("red"))
                )
            })
    }
    pub fn seat(&self) -> Result<Option<u32>, std::num::ParseIntError> {
        self.root
            .child("Seat")
            .map(|v| v.text.trim().parse())
            .transpose()
    }
    pub fn players(&self) -> impl Iterator<Item = &Element> {
        self.root
            .children_named("playerRecords")
            .flat_map(|p| p.children_named("PlayerRecord"))
    }
    pub fn normalize(&self, file_name: &str) -> Result<RawReplay, ReplayError> {
        self.format
            .parse_root(self.root.clone(), file_name, self.version.clone())
    }
    pub fn into_normalized(self, file_name: &str) -> Result<RawReplay, ReplayError> {
        self.format.parse_root(self.root, file_name, self.version)
    }
}
impl std::fmt::Debug for ReplayDocument<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReplayDocument")
            .field("format", &self.format)
            .field("size", &self.input.len())
            .finish_non_exhaustive()
    }
}
