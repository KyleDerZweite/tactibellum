//! Historical build 2340 shares the modern full-result/EquipmentID format.

use tb_domain::FightResult;

use crate::error::ReplayError;
use crate::parser::VersionFormat;
use crate::parser::common;
use crate::raw::{RawPlayer, RawReplay};
use crate::xml::Element;

pub(super) fn parse(
    root: Element,
    file_name: &str,
    version: String,
    format: VersionFormat,
) -> Result<RawReplay, ReplayError> {
    common::parse(root, file_name, version, format)
}

pub(super) fn fight_results(player: &RawPlayer) -> Vec<Option<FightResult>> {
    super::v2379::fight_results(player)
}

pub(super) fn equipped_items(data: &Element) -> Vec<i32> {
    super::v2379::equipped_items(data)
}

pub(super) fn use_equipment_id(fields: &Element) -> Option<String> {
    super::v2379::use_equipment_id(fields)
}
