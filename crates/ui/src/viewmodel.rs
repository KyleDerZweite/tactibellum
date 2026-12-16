//! Pure ViewModel and formatting layer between `tb-domain`/`tb-analysis` and the UI.
//!
//! Enforces strict display rules: no raw `.grbr` filenames, no file sizes in KB,
//! no internal battle IDs, no "reactor HP", and no nonsensical `Win +0 HP` deltas.

use std::collections::{BTreeMap, BTreeSet};

use tb_analysis::armory::{ArmoryUnit, roster};
use tb_analysis::counter_matrix::CounterMatrix;
use tb_analysis::counters::armory_matchups;
use tb_analysis::live_calc::{CounterContext, CounterRanking, rank_counters};
use tb_analysis::{
    CounterAction, TechCounterReport, TechThreatTag, analyze_match, analyze_matchup_tech,
    mod_answer_notes,
};
use tb_board::{Side, board_side};
use tb_domain::TechNotesData;
use tb_domain::catalog::UnitReferenceData;
use tb_domain::{
    ActionKind, BoardUnit, Catalog, CatalogKind, FightResult, MatchMode, MatchSnapshot, PatchData,
    PatchUnit, PlayerMeta, RoundSnapshot, UnitStatus,
};

/// One match entry for the Dashboard list and Quick-Replay-Switcher.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchSummaryVM {
    /// Internal key (file path on desktop, or synthetic key in web/demo mode). Never rendered.
    pub key: String,
    pub player_name: String,
    pub opponent_name: String,
    pub player_mmr: Option<i32>,
    pub player_mmr_delta: Option<i32>,
    pub opponent_mmr: Option<i32>,
    pub outcome: MatchOutcome,
    pub played_label: String,
    pub played_tooltip: String,
    pub played_unix: Option<u64>,
    pub rounds_count: Option<usize>,
    pub player_end_hp: Option<i64>,
    pub opponent_end_hp: Option<i64>,
    pub player_core_units: Vec<CoreUnitBadge>,
    pub opponent_core_units: Vec<CoreUnitBadge>,
    /// All distinct unit IDs deployed across every round (for accurate filtering & KPIs).
    pub all_player_unit_ids: Vec<(String, String)>,
    pub all_opponent_unit_ids: Vec<(String, String)>,
    pub player_specialist: Option<String>,
    pub mode_label: String,
    /// Structured match mode for mode filters.
    pub mode: MatchMode,
    /// `None` when the replay and logs carry no queue type, as in older matches.
    pub is_ranked: Option<bool>,
    /// True when the configured player is not in this match (spectator perspective).
    pub is_spectated: bool,
}

/// Dashboard queue filter. Matches without a known queue show only under `All`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueFilter {
    All,
    Ranked,
    Casual,
}

impl QueueFilter {
    pub fn matches(self, is_ranked: Option<bool>) -> bool {
        match self {
            Self::All => true,
            Self::Ranked => is_ranked == Some(true),
            Self::Casual => is_ranked == Some(false),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All Queues",
            Self::Ranked => "Ranked",
            Self::Casual => "Casual",
        }
    }
}

/// Match-mode filter shared by Dashboard and the replay switcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeFilter {
    All,
    OneVsOne,
    TwoVsTwo,
    FourPlayer,
}

impl ModeFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::OneVsOne, Self::TwoVsTwo, Self::FourPlayer];

    pub fn matches(self, mode: MatchMode) -> bool {
        match self {
            Self::All => true,
            Self::OneVsOne => mode == MatchMode::OneVsOne,
            Self::TwoVsTwo => mode == MatchMode::TwoVsTwo,
            Self::FourPlayer => mode == MatchMode::Ffa,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All Modes",
            Self::OneVsOne => "1v1",
            Self::TwoVsTwo => "2v2",
            Self::FourPlayer => "4 Player",
        }
    }
}

/// Match outcome filter shared by Dashboard and the replay switcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutcomeFilter {
    All,
    Wins,
    Losses,
    Spectated,
}

impl OutcomeFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Wins, Self::Losses, Self::Spectated];

    pub fn matches(self, outcome: MatchOutcome, is_spectated: bool) -> bool {
        match self {
            Self::All => true,
            Self::Wins => outcome == MatchOutcome::Win,
            Self::Losses => outcome == MatchOutcome::Loss,
            Self::Spectated => is_spectated || outcome == MatchOutcome::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All Outcomes",
            Self::Wins => "Win",
            Self::Losses => "Loss",
            Self::Spectated => "Spectate",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MatchOutcome {
    Win,
    Loss,
    Draw,
    Unknown,
}

impl MatchOutcome {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Win => "WIN",
            Self::Loss => "LOSS",
            Self::Draw => "DRAW",
            Self::Unknown => "SPECTATE",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Self::Win => "W",
            Self::Loss => "L",
            Self::Draw => "D",
            Self::Unknown => "·",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreUnitBadge {
    pub unit_id: String,
    pub name: String,
    pub max_level: u8,
    pub count: usize,
}

/// Aggregated KPI metrics for the Dashboard header.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DashboardKpisVM {
    pub total_replays: usize,
    pub sparkline: Vec<usize>,
    pub wins: usize,
    pub losses: usize,
    pub win_rate_pct: Option<u32>,
    pub ranked_wins: usize,
    pub ranked_losses: usize,
    pub ranked_win_rate_pct: Option<u32>,
    pub casual_wins: usize,
    pub casual_losses: usize,
    pub casual_win_rate_pct: Option<u32>,
    pub current_ranked_mmr: Option<i32>,
    pub ranked_mmr_delta: Option<i32>,
    #[serde(default)]
    pub peak_ranked_mmr: Option<i32>,
    #[serde(default)]
    pub peak_ranked_mmr_7d: Option<i32>,
    pub ranked_mmr_progression: Vec<i32>,
    pub most_played_units: Vec<UnitStatVM>,
    pub chaff_stats: Vec<UnitStatVM>,
    pub chaff_pick_rate_pct: u32,
    pub recent_form: Vec<MatchOutcome>,
    pub avg_rounds: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UnitStatVM {
    pub unit_id: String,
    pub name: String,
    pub picks: usize,
    pub pick_rate_pct: u32,
    pub win_rate_pct: Option<u32>,
    pub wins: usize,
    pub decided: usize,
}

/// Formatted round pill for the Round Timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundVM {
    pub index: usize,
    pub round_number: u32,
    pub outcome: MatchOutcome,
    /// Concise delta label, e.g. `W · +340 DMG`, `L · -276 HP`, `W · 0 DMG taken`.
    pub delta_label: String,
    pub is_turning_point: bool,
    pub aria_label: String,
}

/// One resolved tech badge for a board unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TechBadgeVM {
    pub tech_id: String,
    pub name: String,
    pub short_code: String,
}

/// One unit positioned on the tactical board with proportional footprint.
#[derive(Debug, Clone, PartialEq)]
pub struct BoardUnitVM {
    pub player_id: String,
    pub instance_id: String,
    pub unit_id: String,
    pub player_name: String,
    pub is_own: bool,
    pub name: String,
    pub level: u8,
    pub x: f64,
    pub y: f64,
    /// Footprint width in replay metres (orientation-adjusted).
    pub width_m: f64,
    /// Footprint height in replay metres (orientation-adjusted).
    pub height_m: f64,
    pub position_known: bool,
    pub is_changed_this_round: bool,
    /// Live board only: placed by the default layout rather than the log or the user.
    pub is_estimated: bool,
    pub techs: Vec<TechBadgeVM>,
    pub tooltip: String,
    pub has_art: bool,
}

/// Counter recommendations and warnings for the replay drawer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TacticsVM {
    pub opponent_name: String,
    pub threats: Vec<ThreatChipVM>,
    pub counters: Vec<CounterCardVM>,
    pub pivot_risks: Vec<String>,
    pub suppressed_notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreatChipVM {
    pub label: String,
    pub summary: String,
    pub severity: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CounterCardVM {
    pub unit_id: String,
    pub unit_name: String,
    pub suggested_tech: Option<String>,
    pub action: CounterAction,
    pub reason: String,
}

/// Player's Hangar Loadout: `unit_id -> equipped tech_ids` (at most [`MAX_EQUIPPED_TECHS`]).
pub type HangarLoadout = BTreeMap<String, Vec<String>>;

/// Number of techs a unit can carry into a match.
pub const MAX_EQUIPPED_TECHS: usize = 4;

/// Toggle `tech_id` on `unit_id`. Returns `true` if the loadout changed.
/// Adding is ignored once the unit already has [`MAX_EQUIPPED_TECHS`] techs.
pub fn toggle_loadout_tech(loadout: &mut HangarLoadout, unit_id: &str, tech_id: &str) -> bool {
    let techs = loadout.entry(unit_id.to_owned()).or_default();
    let changed = if let Some(pos) = techs.iter().position(|t| t == tech_id) {
        techs.remove(pos);
        true
    } else if techs.len() < MAX_EQUIPPED_TECHS {
        techs.push(tech_id.to_owned());
        true
    } else {
        false
    };
    if techs.is_empty() {
        loadout.remove(unit_id);
    }
    changed
}

/// Whether the tech named `tech_name` may be recommended for `unit_id`.
/// Units without a configured loadout allow every tech.
pub fn is_tech_allowed(
    loadout: &HangarLoadout,
    unit_id: &str,
    tech_name: &str,
    patch: &PatchData,
) -> bool {
    match loadout.get(unit_id) {
        None => true,
        Some(equipped) if equipped.is_empty() => true,
        Some(equipped) => equipped.iter().any(|id| {
            id == tech_name || patch.tech(unit_id, id).is_some_and(|t| t.name == tech_name)
        }),
    }
}

/// Unit Library role filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitRoleFilter {
    All,
    Chaff,
    Frontline,
    Air,
    Giant,
    Titan,
    LongRange,
}

impl UnitRoleFilter {
    pub const ALL: [UnitRoleFilter; 7] = [
        Self::All,
        Self::Chaff,
        Self::Frontline,
        Self::Air,
        Self::Giant,
        Self::Titan,
        Self::LongRange,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Chaff => "Chaff",
            Self::Frontline => "Frontline",
            Self::Air => "Air",
            Self::Giant => "Giant",
            Self::Titan => "Titan",
            Self::LongRange => "Long Range",
        }
    }

    pub fn matches(self, unit: &PatchUnit) -> bool {
        match self {
            Self::All => true,
            Self::Chaff => unit.has_role("chaff"),
            Self::Frontline => {
                !unit.is_air
                    && !Self::Chaff.matches(unit)
                    && unit.range.is_some_and(|range| range <= 60.0)
            }
            Self::Air => unit.is_air,
            Self::Giant => (unit.has_role("giant") || unit.tier >= 400) && unit.tier < 800,
            Self::Titan => unit.tier >= 800,
            Self::LongRange => unit.range.is_some_and(|range| range >= 120.0),
        }
    }
}

/// Detailed unit profile for the Unit Inspector.
#[derive(Debug, Clone, PartialEq)]
pub struct UnitDetailVM {
    pub unit_id: String,
    pub name: String,
    pub cost: u32,
    pub tier: u16,
    pub class_label: String,
    pub footprint_label: String,
    pub hp: Option<u32>,
    pub attack: Option<u32>,
    pub range: Option<u32>,
    pub speed: Option<u32>,
    pub roles: Vec<String>,
    pub techs: Vec<UnitTechDetailVM>,
    /// Recommended modifications for this unit, derived from the tech-answer
    /// table, catalog roles/modifiers and the curated counter matrix.
    pub mod_recommendations: Vec<UnitModVM>,
    pub strong_against: Vec<(String, String)>,
    pub weak_against: Vec<(String, String)>,
    pub has_art: bool,
}

/// One recommended modification in the Armory's Unit Modifications section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitModVM {
    pub tech_id: Option<String>,
    pub tech_name: String,
    pub cost: Option<u32>,
    /// Short role tags, e.g. "Anti-Air", "Armor", or a threat label.
    pub tags: Vec<String>,
    pub reason: String,
    /// Enemy units this modification helps answer (matrix-backed), when known.
    pub counters: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitTechDetailVM {
    pub id: String,
    pub name: String,
    pub cost: Option<u32>,
    pub summary: String,
    pub active: bool,
    pub recommended: bool,
    pub tags: Vec<String>,
    pub counters: Vec<String>,
    pub best_when: Option<String>,
    pub tradeoff: Option<String>,
}

/// Match context summary for the collapsible accordion in Tactics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchContextVM {
    pub mode: String,
    pub map_label: String,
    pub catalog_version: String,
    pub round_count: usize,
    pub findings: Vec<FindingVM>,
    pub round_supply_summary: Option<String>,
    pub diagnostics: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingVM {
    pub round_number: u32,
    pub player_name: String,
    pub summary: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerActivityVM {
    pub heading: String,
    pub entries: Vec<RoundChangeVM>,
}

pub type UnitKindKey = (String, String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundChangeVM {
    pub kind: &'static str,
    pub badge: &'static str,
    pub label: String,
    pub unit_key: Option<UnitKindKey>,
}

/// Infer the local player's name by finding the most frequent player across matches.
/// Returns `None` if fewer than 2 matches are available or there is a tie.
pub fn infer_local_player_name<'a>(
    pairs: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Option<String> {
    let mut counts: BTreeMap<String, (String, usize)> = BTreeMap::new();
    let mut total_matches = 0usize;
    for (p1, p2) in pairs {
        total_matches += 1;
        for name in [p1, p2] {
            let trimmed = name.trim();
            if trimmed.is_empty() || trimmed == "Commander" || trimmed == "Opponent" {
                continue;
            }
            let key = trimmed.to_lowercase();
            counts
                .entry(key)
                .and_modify(|(_, c)| *c += 1)
                .or_insert_with(|| (trimmed.to_owned(), 1));
        }
    }
    if total_matches < 2 {
        return None;
    }
    let mut ranked: Vec<(String, usize)> = counts.into_values().collect();
    ranked.sort_by_key(|a| std::cmp::Reverse(a.1));
    let (top_name, top_count) = ranked.first()?;
    if *top_count < 2 {
        return None;
    }
    if ranked.get(1).is_some_and(|(_, c)| *c == *top_count) {
        return None;
    }
    Some(top_name.clone())
}

/// Summarize recorded deployment activity for each player in the selected round.
pub fn build_round_changes(
    snapshot: &MatchSnapshot,
    round_index: usize,
    own_player_idx: usize,
    display_name: impl Fn(&str) -> String,
) -> Vec<PlayerActivityVM> {
    let Some(round) = snapshot.rounds.get(round_index) else {
        return Vec::new();
    };
    let catalog = Catalog::bundled();
    let unit_name = |id: &str| catalog.lookup(CatalogKind::Unit, id, None).name;
    let players = &snapshot.meta.players;
    let mut groups = Vec::new();

    for (index, player) in players.iter().enumerate() {
        let heading = if index == own_player_idx {
            "You".to_owned()
        } else if players.len() == 2 {
            "Opponent".to_owned()
        } else {
            display_name(&player.name)
        };

        let mut entries = Vec::new();
        if let Some(state) = round.players.get(&player.id) {
            let actions = || state.actions.iter().filter(|action| !action.undone);
            let bought: BTreeSet<_> = actions()
                .filter(|action| action.kind == ActionKind::Buy)
                .filter_map(|action| action.instance_id.as_deref())
                .collect();
            let mut upgrades = BTreeMap::<_, u8>::new();
            for id in actions()
                .filter(|action| action.kind == ActionKind::Upgrade)
                .filter_map(|action| action.instance_id.as_deref())
            {
                let count = upgrades.entry(id).or_default();
                *count = count.saturating_add(1);
            }

            let mut buys = BTreeMap::new();
            let mut upgraded = BTreeMap::new();
            let mut sold = BTreeMap::new();
            for unit in state.units.iter().chain(&state.removed_units) {
                let unit_id = unit.unit_id.as_str();
                let id = unit.instance_id.as_str();
                let upgrade_count = upgrades.get(id).copied().unwrap_or_default();
                if bought.contains(id) {
                    let level = unit.level.saturating_sub(upgrade_count).max(1);
                    *buys.entry((unit_id, level)).or_insert(0) += 1;
                }
                if upgrade_count > 0 {
                    *upgraded.entry((unit_id, unit.level)).or_insert(0) += 1;
                }
            }
            for unit in &state.removed_units {
                *sold.entry((unit.unit_id.as_str(), unit.level)).or_insert(0) += 1;
            }
            for (kind, badge, counts) in [
                ("Buy", "+", buys),
                ("Upgrade", "↑", upgraded),
                ("Sell", "−", sold),
            ] {
                entries.extend(counts.into_iter().map(|((id, level), count)| {
                    let name = unit_name(id);
                    let label = if count > 1 {
                        format!("{count}× {name} L{level}")
                    } else {
                        format!("{name} L{level}")
                    };
                    RoundChangeVM {
                        kind,
                        badge,
                        label,
                        unit_key: Some((player.id.clone(), id.to_owned())),
                    }
                }));
            }

            let mut techs = BTreeSet::new();
            for action in actions() {
                let Some(reference) = &action.reference else {
                    continue;
                };
                match (action.kind, action.unit_id.as_deref()) {
                    (ActionKind::Tech, Some(id)) if techs.insert((id, &reference.id)) => {
                        entries.push(RoundChangeVM {
                            kind: "Tech unlock",
                            badge: "⚡",
                            label: format!("{} · {}", unit_name(id), reference.name),
                            unit_key: Some((player.id.clone(), id.to_owned())),
                        });
                    }
                    (ActionKind::Reinforcement, _) if reference.id != "0" => {
                        entries.push(RoundChangeVM {
                            kind: "Reinforcement",
                            badge: "Drop",
                            label: reference.name.clone(),
                            unit_key: action
                                .unit_id
                                .as_ref()
                                .map(|id| (player.id.clone(), id.clone())),
                        });
                    }
                    (ActionKind::Specialist, _) => entries.push(RoundChangeVM {
                        kind: "Specialist",
                        badge: "Specialist",
                        label: reference.name.clone(),
                        unit_key: None,
                    }),
                    _ => {}
                }
            }
            entries.extend(state.active_spells.iter().map(|spell| RoundChangeVM {
                kind: "Active spell",
                badge: "Spell",
                label: spell.name.clone(),
                unit_key: None,
            }));
        }
        groups.push(PlayerActivityVM { heading, entries });
    }
    if own_player_idx < groups.len() {
        groups[..=own_player_idx].rotate_right(1);
    }
    groups
}

/// Resolve which player index is the user's own side (prefers configured name, else player 0).
pub fn resolve_own_player_index(snapshot: &MatchSnapshot, preferred_name: &str) -> usize {
    find_own_player_index(snapshot, preferred_name).unwrap_or(0)
}

/// Index of the preferred player, or `None` when a known name is absent (a spectated match).
/// An empty name keeps the first player so single replays still show a perspective.
fn find_own_player_index(snapshot: &MatchSnapshot, preferred_name: &str) -> Option<usize> {
    let needle = preferred_name.trim().to_lowercase();
    if needle.is_empty() {
        return Some(0);
    }
    snapshot
        .meta
        .players
        .iter()
        .position(|p| p.name.to_lowercase() == needle)
}

fn normalized_team(player: &PlayerMeta) -> Option<&str> {
    player
        .team
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

/// Return opposing players for `own_player_idx`, never including confirmed allies.
///
/// In 2v2, only players with a confirmed opposing team are returned; when team
/// metadata is missing or incomplete, no player is guessed as an opponent.
/// In FFA, every other player is an opponent.
pub fn opposing_players(snapshot: &MatchSnapshot, own_player_idx: usize) -> Vec<&PlayerMeta> {
    let Some(own) = snapshot.meta.players.get(own_player_idx) else {
        return Vec::new();
    };
    let own_team = normalized_team(own);

    match snapshot.meta.mode {
        MatchMode::TwoVsTwo => {
            let Some(own_team) = own_team else {
                return Vec::new();
            };
            snapshot
                .meta
                .players
                .iter()
                .enumerate()
                .filter(|(idx, player)| {
                    *idx != own_player_idx
                        && normalized_team(player).is_some_and(|team| team != own_team)
                })
                .map(|(_, player)| player)
                .collect()
        }
        MatchMode::Ffa => snapshot
            .meta
            .players
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx != own_player_idx)
            .map(|(_, player)| player)
            .collect(),
        MatchMode::OneVsOne => snapshot
            .meta
            .players
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx != own_player_idx)
            .map(|(_, player)| player)
            .collect(),
        MatchMode::Unknown if snapshot.meta.players.len() == 2 => snapshot
            .meta
            .players
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx != own_player_idx)
            .map(|(_, player)| player)
            .collect(),
        MatchMode::Unknown => snapshot
            .meta
            .players
            .iter()
            .enumerate()
            .filter(|(idx, player)| {
                *idx != own_player_idx
                    && match (own_team, normalized_team(player)) {
                        (Some(ot), Some(pt)) => pt != ot,
                        _ => true,
                    }
            })
            .map(|(_, player)| player)
            .collect(),
    }
}

/// Compact top-bar matchup title for a replay.
///
/// 1v1 from the player's side reads `vs. Opponent`; a spectated 1v1 shows both
/// players. 2v2 groups the two teams as `A, B vs C, D`. FFA uses one initial
/// per player to keep the bar compact.
pub fn format_matchup_title(
    snapshot: &MatchSnapshot,
    preferred_player: &str,
    display_name: impl Fn(&str) -> String,
) -> String {
    let players = &snapshot.meta.players;
    if players.is_empty() {
        return "Match".to_owned();
    }
    if players.len() == 2 {
        let names: Vec<String> = players.iter().map(|p| display_name(&p.name)).collect();
        return match find_own_player_index(snapshot, preferred_player) {
            Some(own_idx) => {
                let opponents: Vec<String> = names
                    .into_iter()
                    .enumerate()
                    .filter(|(idx, _)| *idx != own_idx)
                    .map(|(_, name)| name)
                    .collect();
                if opponents.is_empty() {
                    "Match".to_owned()
                } else {
                    format!("vs. {}", opponents.join(", "))
                }
            }
            None => names.join(" vs "),
        };
    }
    if snapshot.meta.mode == MatchMode::TwoVsTwo
        || players.len() == 4 && snapshot.meta.mode != MatchMode::Ffa
    {
        let mut teams: Vec<(String, Vec<String>)> = Vec::new();
        for player in players {
            let name = display_name(&player.name);
            let key = player.team.clone().unwrap_or_else(|| name.clone());
            if let Some((_, members)) = teams.iter_mut().find(|(team, _)| *team == key) {
                members.push(name);
            } else {
                teams.push((key, vec![name]));
            }
        }
        if teams.len() == 2 {
            return format!("{} vs {}", teams[0].1.join(", "), teams[1].1.join(", "));
        }
        let first = players
            .iter()
            .take(players.len().div_ceil(2))
            .map(|p| display_name(&p.name))
            .collect::<Vec<_>>()
            .join(", ");
        let second = players
            .iter()
            .skip(players.len().div_ceil(2))
            .map(|p| display_name(&p.name))
            .collect::<Vec<_>>()
            .join(", ");
        return if second.is_empty() {
            first
        } else {
            format!("{first} vs {second}")
        };
    }
    players
        .iter()
        .map(|player| {
            display_name(&player.name)
                .chars()
                .find(|c| c.is_alphanumeric())
                .map(|c| c.to_uppercase().collect::<String>())
                .unwrap_or_else(|| "?".to_owned())
        })
        .collect::<Vec<_>>()
        .join(" vs ")
}

/// Format an opponent display label for `own_player_idx`, applying `display_name`
/// to each opposing player individually before joining so anonymization aliases
/// each player independently without leaking raw names or team groupings.
pub fn format_opponent_label(
    snapshot: &MatchSnapshot,
    own_player_idx: usize,
    display_name: impl Fn(&str) -> String,
) -> String {
    let opponents = opposing_players(snapshot, own_player_idx);
    match opponents.as_slice() {
        [] => match snapshot.meta.mode {
            MatchMode::TwoVsTwo | MatchMode::Ffa => "Opponents".to_owned(),
            MatchMode::OneVsOne | MatchMode::Unknown => "Opponent".to_owned(),
        },
        [single] => display_name(&single.name),
        many => many
            .iter()
            .map(|player| display_name(&player.name))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// Parse a raw replay filename into clean player names without ever exposing `.grbr` or IDs.
/// Handles Mechabellum format like `2379_20261203--68178406_[Kyle]VS[TheGoonGoblin].grbr`.
pub fn parse_players_from_filename(file_name: &str) -> (String, String) {
    let stem = file_name
        .strip_suffix(".grbr")
        .or_else(|| file_name.strip_suffix(".GRBR"))
        .or_else(|| file_name.strip_suffix(".xml"))
        .unwrap_or(file_name);
    if let Some((left, right)) = stem.split_once("]VS[") {
        let p1 = left.rsplit_once('[').map_or(left, |(_, name)| name).trim();
        let p2 = right.split_once(']').map_or(right, |(name, _)| name).trim();
        if !p1.is_empty() && !p2.is_empty() {
            return (p1.to_owned(), p2.to_owned());
        }
    }
    if let Some((left, right)) = stem.split_once("_vs_") {
        let p1 = left.trim();
        let p2 = right.trim();
        if !p1.is_empty() && !p2.is_empty() {
            return (p1.to_owned(), p2.to_owned());
        }
    }
    ("Commander".to_owned(), "Opponent".to_owned())
}

/// Format a unix timestamp as a relative label (`Just now`, `2h ago`, `3d ago`, etc.).
pub fn format_relative_time(modified_unix: Option<u64>, now_unix: u64) -> (String, String) {
    let Some(ts) = modified_unix else {
        return ("Recent".to_owned(), "Local replay".to_owned());
    };
    let tooltip = format!("Recorded {ts}");
    if now_unix <= ts {
        return ("Just now".to_owned(), tooltip);
    }
    let diff = now_unix - ts;
    let label = if diff < 60 {
        "Just now".to_owned()
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86_400 {
        format!("{}h ago", diff / 3600)
    } else if diff < 86_400 * 30 {
        format!("{}d ago", diff / 86_400)
    } else {
        format!("{}mo ago", diff / (86_400 * 30))
    };
    (label, tooltip)
}

impl MatchSummaryVM {
    /// Build a lightweight summary from a desktop file entry before the replay is parsed.
    pub fn from_file_entry(
        path: String,
        file_name: &str,
        modified_unix: Option<u64>,
        now_unix: u64,
        preferred_player: &str,
    ) -> Self {
        let (p1, p2) = parse_players_from_filename(file_name);
        let needle = preferred_player.trim().to_lowercase();
        let (player_name, opponent_name) = if !needle.is_empty() && p2.to_lowercase() == needle {
            (p2, p1)
        } else {
            (p1, p2)
        };
        let (played_label, played_tooltip) = format_relative_time(modified_unix, now_unix);
        Self {
            key: path,
            player_name,
            opponent_name,
            player_mmr: None,
            player_mmr_delta: None,
            opponent_mmr: None,
            outcome: MatchOutcome::Unknown,
            played_label,
            played_tooltip,
            played_unix: modified_unix,
            rounds_count: None,
            player_end_hp: None,
            opponent_end_hp: None,
            player_core_units: Vec::new(),
            opponent_core_units: Vec::new(),
            all_player_unit_ids: Vec::new(),
            all_opponent_unit_ids: Vec::new(),
            player_specialist: None,
            mode_label: "Match".to_owned(),
            mode: MatchMode::Unknown,
            is_ranked: None,
            is_spectated: false,
        }
    }

    /// Build a rich summary from a parsed `MatchSnapshot`.
    pub fn from_snapshot(
        key: String,
        snapshot: &MatchSnapshot,
        modified_unix: Option<u64>,
        now_unix: u64,
        preferred_player: &str,
    ) -> Self {
        let participant = find_own_player_index(snapshot, preferred_player);
        let own_idx = participant.unwrap_or(0);
        let own = snapshot.meta.players.get(own_idx);
        // Spectated matches keep a display perspective but never count as the user's result.
        let participant_own = own.filter(|_| participant.is_some());
        let opp = opposing_players(snapshot, own_idx).into_iter().next();

        let player_name = own.map_or_else(|| "Commander".to_owned(), |p| p.name.clone());
        let opponent_name = opp.map_or_else(|| "Opponent".to_owned(), |p| p.name.clone());

        let outcome = match participant_own {
            Some(p) if snapshot.meta.result.winner_player_ids.contains(&p.id) => MatchOutcome::Win,
            Some(_) if !snapshot.meta.result.winner_player_ids.is_empty() => MatchOutcome::Loss,
            _ => MatchOutcome::Unknown,
        };

        let (played_label, played_tooltip) = if let Some(ts) = modified_unix {
            format_relative_time(Some(ts), now_unix)
        } else if let Some(played_at) = &snapshot.meta.played_at {
            (played_at.clone(), played_at.clone())
        } else {
            ("Loaded".to_owned(), "Loaded replay".to_owned())
        };

        let last_round = snapshot.rounds.last();
        let end_hp = |player_id: &str| -> Option<i64> {
            let round = last_round?;
            round
                .outcome
                .as_ref()
                .and_then(|o| o.player(player_id))
                .and_then(|p| p.reactor_hp_after)
        };

        let player_end_hp = own.and_then(|p| end_hp(&p.id));
        let opponent_end_hp = opp.and_then(|p| end_hp(&p.id));

        let player_core_units = own
            .map(|p| extract_core_units(snapshot, &p.id, 4))
            .unwrap_or_default();
        let opponent_core_units = opp
            .map(|p| extract_core_units(snapshot, &p.id, 4))
            .unwrap_or_default();
        let all_player_unit_ids = own
            .map(|p| extract_all_unit_ids(snapshot, &p.id))
            .unwrap_or_default();
        let all_opponent_unit_ids = opp
            .map(|p| extract_all_unit_ids(snapshot, &p.id))
            .unwrap_or_default();

        let mode_label = match snapshot.meta.mode {
            MatchMode::OneVsOne => "1v1",
            MatchMode::TwoVsTwo => "2v2",
            MatchMode::Ffa => "4 Player",
            MatchMode::Unknown => "Match",
        }
        .to_owned();

        let catalog = Catalog::bundled();
        let specialist_of = |player_id: &str| -> Option<String> {
            let sid = snapshot
                .rounds
                .first()?
                .players
                .get(player_id)?
                .specialist_id
                .as_deref()?;
            Some(catalog.lookup(CatalogKind::Specialist, sid, None).name)
        };
        let player_specialist = own.and_then(|p| specialist_of(&p.id));

        let player_mmr = participant_own.and_then(|p| p.mmr);
        let player_mmr_delta = participant_own.and_then(|p| p.mmr_delta);
        let is_ranked = participant_own.and_then(|p| p.is_ranked);

        Self {
            key,
            player_name,
            opponent_name,
            player_mmr,
            player_mmr_delta,
            opponent_mmr: opp.and_then(|p| p.mmr),
            outcome,
            played_label,
            played_tooltip,
            played_unix: modified_unix,
            rounds_count: Some(snapshot.rounds.len()),
            player_end_hp,
            opponent_end_hp,
            player_core_units,
            opponent_core_units,
            all_player_unit_ids,
            all_opponent_unit_ids,
            player_specialist,
            mode_label,
            mode: snapshot.meta.mode,
            is_ranked,
            is_spectated: participant.is_none(),
        }
    }
}

fn extract_core_units(
    snapshot: &MatchSnapshot,
    player_id: &str,
    limit: usize,
) -> Vec<CoreUnitBadge> {
    let Some(last) = snapshot.rounds.last() else {
        return Vec::new();
    };
    let Some(state) = last.players.get(player_id) else {
        return Vec::new();
    };
    let catalog = Catalog::bundled();
    let mut counts: BTreeMap<String, (usize, u8)> = BTreeMap::new();
    for unit in &state.units {
        let entry = counts.entry(unit.unit_id.clone()).or_insert((0, 1));
        entry.0 += 1;
        entry.1 = entry.1.max(unit.level);
    }
    let mut items: Vec<CoreUnitBadge> = counts
        .into_iter()
        .map(|(unit_id, (count, max_level))| {
            let name = catalog.lookup(CatalogKind::Unit, &unit_id, None).name;
            CoreUnitBadge {
                unit_id,
                name,
                max_level,
                count,
            }
        })
        .collect();
    items.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| b.max_level.cmp(&a.max_level))
            .then_with(|| a.name.cmp(&b.name))
    });
    items.truncate(limit);
    items
}

fn extract_all_unit_ids(snapshot: &MatchSnapshot, player_id: &str) -> Vec<(String, String)> {
    let catalog = Catalog::bundled();
    let mut ids = BTreeSet::new();
    for round in &snapshot.rounds {
        if let Some(state) = round.players.get(player_id) {
            for unit in &state.units {
                ids.insert(unit.unit_id.clone());
            }
        }
    }
    ids.into_iter()
        .map(|id| {
            let name = catalog.lookup(CatalogKind::Unit, &id, None).name;
            (id, name)
        })
        .collect()
}

/// Heatmap grid over the whole board, seen from the South side.
/// The grid covers the full board because South flank zones lie in the North half.
pub const HEATMAP_COLS: u32 = 12;
pub const HEATMAP_ROWS: u32 = 12;
/// Last round counted as an opening round.
pub const OPENING_LAST_ROUND: u32 = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct HeatmapCellVM {
    pub col: u32,
    /// Row 0 is the top edge (North end) of the board.
    pub row: u32,
    pub count: u32,
    /// `count / max_count`, 0.0 when the map is empty.
    pub intensity: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlacementHeatmapVM {
    pub cols: u32,
    pub rows: u32,
    pub max_count: u32,
    pub total_samples: u32,
    /// Only cells with a non-zero count.
    pub cells: Vec<HeatmapCellVM>,
}

/// Units placed by any player in the opening rounds of loaded 1v1 matches, sorted by name.
pub fn opening_placement_units<'a>(
    snapshots: impl IntoIterator<Item = &'a MatchSnapshot>,
) -> Vec<(String, String)> {
    let catalog = Catalog::bundled();
    let mut ids = BTreeSet::new();
    for snapshot in snapshots.into_iter().filter(|s| s.is_one_vs_one()) {
        for round in opening_rounds(snapshot) {
            for state in round.players.values() {
                ids.extend(state.units.iter().map(|u| u.unit_id.clone()));
            }
        }
    }
    let mut units: Vec<_> = ids
        .into_iter()
        .map(|id| {
            let name = catalog.lookup(CatalogKind::Unit, &id, None).name;
            (id, name)
        })
        .collect();
    units.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    units
}

/// Where units were placed in rounds 1 to 3 of loaded 1v1 matches.
///
/// North players are mirrored onto the South side. Each unit instance counts once,
/// at its first known position.
pub fn compute_opening_heatmap<'a>(
    snapshots: impl IntoIterator<Item = &'a MatchSnapshot>,
    unit_id: Option<&str>,
    winners_only: bool,
) -> PlacementHeatmapVM {
    let bounds = tb_board::BOUNDS;
    let mut counts = vec![0u32; (HEATMAP_COLS * HEATMAP_ROWS) as usize];
    let mut total_samples = 0;
    for snapshot in snapshots.into_iter().filter(|s| s.is_one_vs_one()) {
        for player in &snapshot.meta.players {
            if winners_only && !snapshot.meta.result.winner_player_ids.contains(&player.id) {
                continue;
            }
            let mirror = board_side(snapshot, &player.id) == Side::North;
            let mut seen = BTreeSet::new();
            for round in opening_rounds(snapshot) {
                let Some(state) = round.players.get(&player.id) else {
                    continue;
                };
                for unit in &state.units {
                    if !unit.position_known
                        || unit_id.is_some_and(|id| id != unit.unit_id)
                        || !seen.insert(unit.instance_id.as_str())
                    {
                        continue;
                    }
                    let (x, y) = if mirror {
                        (-unit.x, -unit.y)
                    } else {
                        (unit.x, unit.y)
                    };
                    let fx = (x - bounds.x) / bounds.width;
                    let fy = (bounds.y + bounds.height - y) / bounds.height;
                    if !(0.0..=1.0).contains(&fx) || !(0.0..=1.0).contains(&fy) {
                        continue;
                    }
                    let col = ((fx * f64::from(HEATMAP_COLS)) as u32).min(HEATMAP_COLS - 1);
                    let row = ((fy * f64::from(HEATMAP_ROWS)) as u32).min(HEATMAP_ROWS - 1);
                    counts[(row * HEATMAP_COLS + col) as usize] += 1;
                    total_samples += 1;
                }
            }
        }
    }
    let max_count = counts.iter().copied().max().unwrap_or(0);
    let cells = counts
        .iter()
        .enumerate()
        .filter(|(_, count)| **count > 0)
        .map(|(i, &count)| HeatmapCellVM {
            col: i as u32 % HEATMAP_COLS,
            row: i as u32 / HEATMAP_COLS,
            count,
            intensity: f64::from(count) / f64::from(max_count),
        })
        .collect();
    PlacementHeatmapVM {
        cols: HEATMAP_COLS,
        rows: HEATMAP_ROWS,
        max_count,
        total_samples,
        cells,
    }
}

fn opening_rounds(snapshot: &MatchSnapshot) -> impl Iterator<Item = &RoundSnapshot> {
    snapshot
        .rounds
        .iter()
        .filter(|r| r.round_number <= OPENING_LAST_ROUND)
}

pub fn is_chaff(unit_id: &str) -> bool {
    matches!(unit_id, "10" | "9")
}

#[derive(Default)]
struct PickCounts {
    picks: usize,
    wins: usize,
    decided: usize,
}

impl PickCounts {
    fn record(&mut self, outcome: MatchOutcome) {
        self.picks += 1;
        self.wins += usize::from(outcome == MatchOutcome::Win);
        self.decided += usize::from(matches!(outcome, MatchOutcome::Win | MatchOutcome::Loss));
    }

    fn win_rate_pct(&self) -> Option<u32> {
        (self.wins * 100)
            .checked_div(self.decided)
            .map(|pct| pct as u32)
    }
}

fn pick_rate_pct(picks: usize, matches: usize) -> u32 {
    (picks * 100).checked_div(matches).unwrap_or_default() as u32
}

pub fn compute_unit_stats(matches: &[MatchSummaryVM]) -> Vec<UnitStatVM> {
    let mut unit_picks: BTreeMap<&str, (&str, PickCounts)> = BTreeMap::new();
    let mut parsed_replays = 0;
    for m in matches.iter().filter(|m| m.rounds_count.is_some()) {
        parsed_replays += 1;
        for (id, name) in &m.all_player_unit_ids {
            unit_picks
                .entry(id)
                .or_insert_with(|| (name, PickCounts::default()))
                .1
                .record(m.outcome);
        }
    }

    let mut stats: Vec<_> = unit_picks
        .into_iter()
        .map(|(id, (name, counts))| UnitStatVM {
            unit_id: id.to_owned(),
            name: name.to_owned(),
            picks: counts.picks,
            pick_rate_pct: pick_rate_pct(counts.picks, parsed_replays),
            win_rate_pct: counts.win_rate_pct(),
            wins: counts.wins,
            decided: counts.decided,
        })
        .collect();
    stats.sort_by(|a, b| b.picks.cmp(&a.picks).then_with(|| a.name.cmp(&b.name)));
    stats
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    S,
    A,
    B,
    C,
}

impl Tier {
    pub const ALL: [Tier; 4] = [Tier::S, Tier::A, Tier::B, Tier::C];

    pub fn label(self) -> &'static str {
        match self {
            Tier::S => "S",
            Tier::A => "A",
            Tier::B => "B",
            Tier::C => "C",
        }
    }
}

/// Units need at least this many decided matches to be ranked.
pub const TIER_MIN_DECIDED: usize = 2;

#[derive(Debug, Clone, PartialEq)]
pub struct TierEntryVM {
    pub unit_id: String,
    pub name: String,
    pub tier: Tier,
    pub score: f64,
}

/// Ranks units into S/A/B/C tiers. The score is the Laplace-smoothed win rate
/// `(wins + 2) / (decided + 4)` plus a small pick-rate bonus, so one lucky win
/// cannot reach S. Units below [`TIER_MIN_DECIDED`] are left out.
/// Returns entries sorted by tier, then score descending, then name.
pub fn compute_unit_tiers(stats: &[UnitStatVM]) -> Vec<TierEntryVM> {
    let mut tiers: Vec<_> = stats
        .iter()
        .filter(|unit| unit.decided >= TIER_MIN_DECIDED)
        .map(|unit| {
            let smoothed = (unit.wins as f64 + 2.0) / (unit.decided as f64 + 4.0);
            let score = smoothed + 0.1 * f64::from(unit.pick_rate_pct) / 100.0;
            let tier = match score {
                s if s >= 0.62 => Tier::S,
                s if s >= 0.54 => Tier::A,
                s if s >= 0.46 => Tier::B,
                _ => Tier::C,
            };
            TierEntryVM {
                unit_id: unit.unit_id.clone(),
                name: unit.name.clone(),
                tier,
                score,
            }
        })
        .collect();
    tiers.sort_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then_with(|| b.score.total_cmp(&a.score))
            .then_with(|| a.name.cmp(&b.name))
    });
    tiers
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecialistStatVM {
    pub name: String,
    pub picks: usize,
    pub win_rate_pct: Option<u32>,
}

pub fn compute_specialist_stats(matches: &[MatchSummaryVM]) -> Vec<SpecialistStatVM> {
    let mut picks: BTreeMap<&str, PickCounts> = BTreeMap::new();
    for m in matches {
        if let Some(name) = &m.player_specialist {
            picks.entry(name).or_default().record(m.outcome);
        }
    }
    let mut stats: Vec<_> = picks
        .into_iter()
        .map(|(name, counts)| SpecialistStatVM {
            name: name.to_owned(),
            picks: counts.picks,
            win_rate_pct: counts.win_rate_pct(),
        })
        .collect();
    stats.sort_by(|a, b| b.picks.cmp(&a.picks).then_with(|| a.name.cmp(&b.name)));
    stats
}

/// Compute Dashboard KPIs from the current list of match summaries.
pub fn compute_dashboard_kpis(matches: &[MatchSummaryVM]) -> DashboardKpisVM {
    let total_replays = matches.len();
    let mut wins = 0usize;
    let mut losses = 0usize;
    let mut ranked_wins = 0usize;
    let mut ranked_losses = 0usize;
    let mut casual_wins = 0usize;
    let mut casual_losses = 0usize;
    let mut rounds_sum = 0usize;
    let mut rounds_n = 0usize;
    let mut chaff_matches = 0;

    for m in matches {
        match m.outcome {
            MatchOutcome::Win => {
                wins += 1;
                match m.is_ranked {
                    Some(true) => ranked_wins += 1,
                    Some(false) => casual_wins += 1,
                    None => {}
                }
            }
            MatchOutcome::Loss => {
                losses += 1;
                match m.is_ranked {
                    Some(true) => ranked_losses += 1,
                    Some(false) => casual_losses += 1,
                    None => {}
                }
            }
            _ => {}
        }
        if let Some(r) = m.rounds_count {
            rounds_sum += r;
            rounds_n += 1;
            chaff_matches += usize::from(m.all_player_unit_ids.iter().any(|(id, _)| is_chaff(id)));
        }
    }

    let decided = wins + losses;
    let win_rate_pct = (decided > 0).then(|| ((wins * 100) / decided) as u32);
    let ranked_decided = ranked_wins + ranked_losses;
    let ranked_win_rate_pct =
        (ranked_decided > 0).then(|| ((ranked_wins * 100) / ranked_decided) as u32);
    let casual_decided = casual_wins + casual_losses;
    let casual_win_rate_pct =
        (casual_decided > 0).then(|| ((casual_wins * 100) / casual_decided) as u32);
    let avg_rounds = (rounds_n > 0).then(|| rounds_sum as f64 / rounds_n as f64);

    // Chronological ranked MMR progression (oldest -> newest, up to 12 points).
    let mut ranked_mmr_points: Vec<(Option<u64>, usize, i32, Option<i32>)> = matches
        .iter()
        .enumerate()
        .filter(|(_, m)| m.is_ranked == Some(true))
        .filter_map(|(idx, m)| {
            m.player_mmr
                .map(|mmr| (m.played_unix, idx, mmr, m.player_mmr_delta))
        })
        .collect();
    ranked_mmr_points.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    let ranked_mmr_progression: Vec<i32> = ranked_mmr_points
        .iter()
        .rev()
        .take(12)
        .rev()
        .map(|(_, _, mmr, _)| *mmr)
        .collect();
    let current_ranked_mmr = ranked_mmr_progression.last().copied();
    let seven_days = 7 * 86_400u64;
    let latest_ts = ranked_mmr_points.last().and_then(|(ts, _, _, _)| *ts);
    let window_7d: Vec<(i32, Option<i32>)> = ranked_mmr_points
        .iter()
        .filter(|(ts, _, _, _)| match (latest_ts, ts) {
            (Some(max_ts), Some(t)) => max_ts.saturating_sub(*t) <= seven_days,
            _ => true,
        })
        .map(|(_, _, mmr, delta)| (*mmr, *delta))
        .collect();
    let ranked_mmr_delta = match window_7d.as_slice() {
        [first, .., last] => Some(last.0 - first.0),
        [only] => only.1,
        [] => None,
    };
    let peak_ranked_mmr = ranked_mmr_points.iter().map(|(_, _, mmr, _)| *mmr).max();
    let peak_ranked_mmr_7d = window_7d.iter().map(|(mmr, _)| *mmr).max();

    let (chaff_stats, mut most_played_units): (Vec<_>, Vec<_>) = compute_unit_stats(matches)
        .into_iter()
        .partition(|unit| is_chaff(&unit.unit_id));
    most_played_units.truncate(3);

    let recent_form: Vec<MatchOutcome> = matches
        .iter()
        .filter(|m| matches!(m.outcome, MatchOutcome::Win | MatchOutcome::Loss))
        .take(8)
        .map(|m| m.outcome)
        .collect();

    // Build a 7-bucket sparkline from timestamps or fallback distribution.
    let sparkline = build_sparkline(matches);

    DashboardKpisVM {
        total_replays,
        sparkline,
        wins,
        losses,
        win_rate_pct,
        ranked_wins,
        ranked_losses,
        ranked_win_rate_pct,
        casual_wins,
        casual_losses,
        casual_win_rate_pct,
        current_ranked_mmr,
        ranked_mmr_delta,
        peak_ranked_mmr,
        peak_ranked_mmr_7d,
        ranked_mmr_progression,
        most_played_units,
        chaff_stats,
        chaff_pick_rate_pct: pick_rate_pct(chaff_matches, rounds_n),
        recent_form,
        avg_rounds,
    }
}

fn build_sparkline(matches: &[MatchSummaryVM]) -> Vec<usize> {
    const BUCKETS: usize = 7;
    let mut counts = vec![0usize; BUCKETS];
    let timestamps: Vec<u64> = matches.iter().filter_map(|m| m.played_unix).collect();
    if timestamps.is_empty() {
        if !matches.is_empty() {
            counts[BUCKETS - 1] = matches.len();
        }
        return counts;
    }
    let max_ts = *timestamps.iter().max().unwrap_or(&0);
    let day = 86_400u64;
    for ts in timestamps {
        let days_ago = max_ts.saturating_sub(ts) / day;
        if (days_ago as usize) < BUCKETS {
            let idx = BUCKETS - 1 - (days_ago as usize);
            counts[idx] += 1;
        }
    }
    counts
}

/// Build clean `RoundVM` entries for the Round Timeline, eliminating `Win +0 HP`
/// and ensuring the final round always carries a consistent outcome badge.
pub fn build_round_vms(snapshot: &MatchSnapshot, own_player_idx: usize) -> Vec<RoundVM> {
    let own_id = snapshot
        .meta
        .players
        .get(own_player_idx)
        .map(|p| p.id.as_str());
    let total = snapshot.rounds.len();
    let turning_point = (total >= 3)
        .then(|| {
            snapshot
                .rounds
                .iter()
                .rev()
                .filter_map(|round| {
                    let outcome = round.outcome.as_ref()?.player(own_id?)?;
                    let damage = outcome.damage_dealt.unwrap_or_default().unsigned_abs();
                    let hp_loss = outcome
                        .reactor_hp_after
                        .zip(outcome.reactor_hp_before)
                        .map_or(0, |(after, before)| after.abs_diff(before));
                    let swing = damage.max(hp_loss);
                    (swing > 0).then_some((round.round_number, swing))
                })
                .max_by_key(|&(_, swing)| swing)
                .map(|(round, _)| round)
        })
        .flatten();

    snapshot
        .rounds
        .iter()
        .enumerate()
        .map(|(index, round)| {
            let is_last = index + 1 == total;
            let player_outcome = own_id.and_then(|id| round.outcome.as_ref()?.player(id));

            let mut outcome = match player_outcome.and_then(|o| o.result) {
                Some(FightResult::Win) => MatchOutcome::Win,
                Some(FightResult::Lose) => MatchOutcome::Loss,
                Some(FightResult::Draw) => MatchOutcome::Draw,
                None => MatchOutcome::Unknown,
            };

            // Final round fallback: if fight result was omitted (e.g. lethal or concede),
            // infer from MatchResult so the last round always has a consistent badge.
            if outcome == MatchOutcome::Unknown
                && is_last
                && let Some(id) = own_id
            {
                if snapshot
                    .meta
                    .result
                    .winner_player_ids
                    .iter()
                    .any(|w| w == id)
                {
                    outcome = MatchOutcome::Win;
                } else if !snapshot.meta.result.winner_player_ids.is_empty() {
                    outcome = MatchOutcome::Loss;
                }
            }

            let damage_dealt = player_outcome.and_then(|o| o.damage_dealt).unwrap_or(0);
            let hp_delta =
                player_outcome.and_then(|o| Some(o.reactor_hp_after? - o.reactor_hp_before?));

            let delta_label = match outcome {
                MatchOutcome::Win => {
                    if damage_dealt > 0 {
                        format!("W · +{damage_dealt} DMG")
                    } else {
                        "W · 0 DMG taken".to_owned()
                    }
                }
                MatchOutcome::Loss => {
                    if let Some(delta) = hp_delta
                        && delta < 0
                    {
                        format!("L · {delta} HP")
                    } else if is_last && snapshot.meta.result.conceded_by.as_deref() == own_id {
                        "L · Conceded".to_owned()
                    } else {
                        "L".to_owned()
                    }
                }
                MatchOutcome::Draw => "D · Draw".to_owned(),
                MatchOutcome::Unknown => format!("R{}", round.round_number),
            };

            let is_turning_point = turning_point == Some(round.round_number);
            let mut aria_label = format!("Round {}: {}", round.round_number, delta_label);
            if is_turning_point {
                aria_label.push_str(", Key turning point");
            }

            RoundVM {
                index,
                round_number: round.round_number,
                outcome,
                delta_label,
                is_turning_point,
                aria_label,
            }
        })
        .collect()
}

/// Produce a short 2–3 character tech code for compact board badges.
pub fn tech_short_code(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.len() >= 2 {
        words
            .iter()
            .filter_map(|w| w.chars().next())
            .take(3)
            .collect::<String>()
            .to_uppercase()
    } else {
        name.chars().take(3).collect::<String>().to_uppercase()
    }
}

/// Build proportional `BoardUnitVM`s for one round.
pub fn build_board_units(
    snapshot: &MatchSnapshot,
    round_index: usize,
    own_player_idx: usize,
    display_name: impl Fn(&str) -> String,
) -> Vec<BoardUnitVM> {
    let Some(round) = snapshot.rounds.get(round_index) else {
        return Vec::new();
    };
    let catalog = Catalog::bundled();
    let patch = PatchData::bundled();
    let own_id = snapshot
        .meta
        .players
        .get(own_player_idx)
        .map(|p| p.id.as_str());

    snapshot
        .meta
        .players
        .iter()
        .flat_map(|player| {
            let is_own = own_id == Some(player.id.as_str());
            let player_name = display_name(&player.name);
            let player_id = player.id.clone();
            round
                .players
                .get(&player.id)
                .into_iter()
                .flat_map(|s| &s.units)
                .map(move |unit| {
                    to_board_unit_vm(unit, &player_id, &player_name, is_own, catalog, patch)
                })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardMarkerKind {
    Device,
    Construction,
    Zone,
    Spell,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BoardMarkerShape {
    Circle { radius: Option<f64> },
    Rect { width: f64, height: f64 },
    Line { width: f64 },
}

/// A non-unit battlefield object drawn above the tactical board.
#[derive(Debug, Clone, PartialEq)]
pub struct BoardMarkerVM {
    pub key: String,
    pub player_id: String,
    pub is_own: bool,
    pub kind: BoardMarkerKind,
    pub variant: &'static str,
    pub name: String,
    pub short: String,
    pub tooltip: String,
    pub details: Vec<String>,
    pub points: Vec<(f64, f64)>,
    pub shape: BoardMarkerShape,
}

fn fmt_stat(value: f64) -> String {
    if (value - value.round()).abs() < 0.05 {
        format!("{:.0}", value.round())
    } else {
        format!("{value:.1}")
    }
}

fn unit_hp_at_level(unit_id: &str, level: u8) -> Option<f64> {
    let patch = PatchData::bundled();
    let hp = patch.unit(unit_id)?.combat.as_ref()?.hp;
    Some(f64::from(hp) * f64::from(level.max(1)))
}

fn one_shot_labels(damage: f64, targets: &[(String, u8)]) -> Vec<String> {
    let patch = PatchData::bundled();
    let mut by_unit: BTreeMap<&str, u8> = BTreeMap::new();
    for (unit_id, level) in targets {
        let entry = by_unit.entry(unit_id.as_str()).or_insert(*level);
        *entry = (*entry).max(*level);
    }
    by_unit
        .into_iter()
        .filter_map(|(unit_id, level)| {
            let hp = unit_hp_at_level(unit_id, level)?;
            if hp > damage {
                return None;
            }
            let name = patch
                .unit(unit_id)
                .map_or_else(|| format!("Unit #{unit_id}"), |unit| unit.name.clone());
            Some(format!("{name} L{level} ({} HP)", fmt_stat(hp)))
        })
        .collect()
}

/// Human-readable effect lines shared by replay markers and live overlays.
pub fn catalog_effect_details(
    entry: &tb_domain::catalog::CatalogEntry,
    targets: &[(String, u8)],
) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(damage) = entry.damage {
        let hits = entry.hits.unwrap_or(1);
        if hits > 1 {
            lines.push(format!(
                "Damage: {} per hit × {hits} hits",
                fmt_stat(damage)
            ));
        } else {
            lines.push(format!("Damage: {}", fmt_stat(damage)));
        }
        if let Some(radius) = entry.splash_radius {
            lines.push(format!("Splash radius: {} m", fmt_stat(radius)));
        }
        let kills = one_shot_labels(damage, targets);
        if !kills.is_empty() {
            lines.push(format!("Can one-shot: {}", kills.join(", ")));
        }
    } else if let Some(radius) = entry.splash_radius {
        lines.push(format!("Splash radius: {} m", fmt_stat(radius)));
    }
    if let Some(range) = entry.trigger_range {
        lines.push(format!("Trigger range: {} m", fmt_stat(range)));
    }
    if let Some(min) = entry.range_min {
        if let Some(max) = entry.range_max {
            lines.push(format!(
                "Intercept range: {}–{} m",
                fmt_stat(min),
                fmt_stat(max)
            ));
        } else {
            lines.push(format!("Minimum range: {} m", fmt_stat(min)));
        }
    } else if let Some(max) = entry.range_max {
        lines.push(format!("Range: {} m", fmt_stat(max)));
    }
    if let Some(radius) = entry.effect_radius {
        lines.push(format!("Area radius: {} m", fmt_stat(radius)));
    }
    if let Some(energy) = entry.energy {
        lines.push(format!("Shield energy: {}", fmt_stat(energy)));
    }
    if let Some(width) = entry.line_width {
        lines.push(format!("Line width: {} m", fmt_stat(width)));
    }
    if let Some(rounds) = entry.effect_duration {
        lines.push(format!("Duration: {rounds} round(s)"));
    }
    if let Some(life) = entry.max_life {
        lines.push(format!("Max life: {}", fmt_stat(life)));
    }
    lines
}

fn marker_short(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.len() >= 2 {
        words
            .iter()
            .filter_map(|w| w.chars().next())
            .take(3)
            .collect::<String>()
            .to_uppercase()
    } else {
        name.chars().take(4).collect::<String>().to_uppercase()
    }
}

fn construction_meta(id: i32) -> (&'static str, &'static str, &'static str, f64, f64) {
    match id {
        1 | 5 | 6 => ("Defensive Wall", "wall", "WALL", 58.0, 8.0),
        2 | 7 => ("Anti-Armor Cannon", "cannon", "CANNON", 18.0, 18.0),
        3 | 8 => ("Rapid-Fire Cannon", "cannon", "CANNON", 18.0, 18.0),
        4 => ("Magnetic Barricade", "barricade", "BARR", 48.0, 8.0),
        _ => ("Building", "construction", "BLDG", 16.0, 16.0),
    }
}

fn device_meta(id: &str, fallback: &str) -> (&'static str, String, Option<f64>) {
    match id {
        "10001" => ("device-shield", "SHIELD".to_owned(), Some(70.0)),
        "20001" => ("device-missile", "MISSILE".to_owned(), Some(120.0)),
        "30001" => ("device-interceptor", "INTERCEPT".to_owned(), Some(150.0)),
        _ => ("device", marker_short(fallback), None),
    }
}

/// Visual objects for one round: buildings, devices, retained skill zones and spell targets.
pub fn build_board_markers(
    snapshot: &MatchSnapshot,
    round_index: usize,
    own_player_idx: usize,
    display_name: impl Fn(&str) -> String,
) -> Vec<BoardMarkerVM> {
    let Some(round) = snapshot.rounds.get(round_index) else {
        return Vec::new();
    };
    let own_id = snapshot
        .meta
        .players
        .get(own_player_idx)
        .map(|p| p.id.as_str());
    let catalog = Catalog::bundled();
    let patch = PatchData::bundled();
    let mut markers = Vec::new();

    for player in &snapshot.meta.players {
        let Some(state) = round.players.get(&player.id) else {
            continue;
        };
        let is_own = own_id == Some(player.id.as_str());
        let player_name = display_name(&player.name);
        let fight = round
            .outcome
            .as_ref()
            .and_then(|outcome| outcome.player(&player.id))
            .and_then(|outcome| outcome.fight.as_ref());
        let player_team = player.team.as_deref();
        let mut targets: Vec<(String, u8)> = Vec::new();
        for other in &snapshot.meta.players {
            if other.id == player.id {
                continue;
            }
            if let (Some(team), Some(other_team)) = (
                player_team.filter(|team| !team.is_empty()),
                other
                    .team
                    .as_deref()
                    .filter(|other_team| !other_team.is_empty()),
            ) && team == other_team
            {
                continue;
            }
            if let Some(state) = round.players.get(&other.id) {
                targets.extend(
                    state
                        .units
                        .iter()
                        .map(|unit| (unit.unit_id.clone(), unit.level)),
                );
            }
        }

        let constructions = fight
            .filter(|fight| !fight.constructions.is_empty())
            .map(|fight| fight.constructions.as_slice())
            .unwrap_or(&state.checkpoint.constructions);
        for construction in constructions {
            let (name, variant, short, width, height) = construction_meta(construction.id);
            let mut details = vec![format!("Structure #{}, {name}", construction.index)];
            if !construction.durability.is_empty() {
                if construction.durability.iter().all(|d| *d < 0) {
                    details.push(format!(
                        "Durability: intact ({} segments)",
                        construction.durability.len()
                    ));
                } else {
                    details.push(format!("Durability: {:?}", construction.durability));
                }
            }
            let tooltip = format!("{player_name} · {name}\n{}", details.join("\n"));
            let key = format!(
                "{}:construction:{}:{:.1}:{:.1}",
                player.id, construction.index, construction.position.x, construction.position.y
            );
            markers.push(BoardMarkerVM {
                key,
                player_id: player.id.clone(),
                is_own,
                kind: BoardMarkerKind::Construction,
                variant,
                name: name.to_owned(),
                short: short.to_owned(),
                tooltip,
                details,
                points: vec![(construction.position.x, construction.position.y)],
                shape: BoardMarkerShape::Rect { width, height },
            });
        }

        let mut device_keys = BTreeSet::new();
        let mut push_device = |id: &str, name: &str, x: f64, y: f64| {
            let dedup = format!("{id}:{x:.1}:{y:.1}");
            if !device_keys.insert(dedup) {
                return;
            }
            let (variant, short, radius) = device_meta(id, name);
            let details = patch
                .devices
                .get(id)
                .map(|entry| catalog_effect_details(entry, &targets))
                .unwrap_or_default();
            let tooltip = if details.is_empty() {
                format!("{player_name} · {name}")
            } else {
                format!("{player_name} · {name}\n{}", details.join("\n"))
            };
            let key = format!("{}:device:{id}:{x:.1}:{y:.1}", player.id);
            markers.push(BoardMarkerVM {
                key,
                player_id: player.id.clone(),
                is_own,
                kind: BoardMarkerKind::Device,
                variant,
                name: name.to_owned(),
                short,
                tooltip,
                details,
                points: vec![(x, y)],
                shape: BoardMarkerShape::Circle { radius },
            });
        };
        for device in &state.devices {
            if let Some(at) = device.position {
                push_device(&device.id, &device.name, at.x, at.y);
            }
        }
        if let Some(fight) = fight {
            for device in &fight.contraptions {
                let id = device.id.to_string();
                let name = catalog.lookup(CatalogKind::Device, &id, None).name;
                push_device(&id, &name, device.position.x, device.position.y);
            }
        }

        let mut zones = state.checkpoint.standing_zones.clone();
        if let Some(fight) = fight {
            zones.extend(fight.standing_zones.iter().cloned());
        }
        let mut zone_keys = BTreeSet::new();
        for zone in zones {
            let pts: Vec<(f64, f64)> = zone.positions.iter().map(|p| (p.x, p.y)).collect();
            let Some(first) = pts.first().copied() else {
                continue;
            };
            let key = format!(
                "{}:{:.1}:{:.1}:{:.1}:{:.1}:{}",
                zone.skill_id,
                first.0,
                first.1,
                pts.get(1).map_or(0.0, |p| p.0),
                pts.get(1).map_or(0.0, |p| p.1),
                zone.active_state
            );
            if !zone_keys.insert(key) {
                continue;
            }
            let id = zone.skill_id.to_string();
            let name = catalog.lookup(CatalogKind::Spell, &id, None).name;
            let (variant, short, shape) = if zone.skill_id == 800001 {
                (
                    "zone-shield",
                    "SHIELD".to_owned(),
                    BoardMarkerShape::Circle { radius: Some(70.0) },
                )
            } else if zone.skill_id == 400002 || pts.len() >= 2 {
                (
                    "zone-oil",
                    if zone.skill_id == 400002 {
                        "OIL".to_owned()
                    } else {
                        marker_short(&name)
                    },
                    BoardMarkerShape::Line { width: 30.0 },
                )
            } else {
                (
                    "zone",
                    marker_short(&name),
                    BoardMarkerShape::Circle { radius: None },
                )
            };
            let mut details = patch
                .spells
                .get(&id)
                .map(|entry| catalog_effect_details(entry, &targets))
                .unwrap_or_default();
            details.push(format!("{} active point(s)", pts.len()));
            details.push(format!("{} round(s) left", zone.remaining_rounds));
            let tooltip = format!("{player_name} · {name}\n{}", details.join("\n"));
            let key = format!(
                "{}:zone:{}:{:.1}:{:.1}",
                player.id, zone.skill_id, first.0, first.1
            );
            markers.push(BoardMarkerVM {
                key,
                player_id: player.id.clone(),
                is_own,
                kind: BoardMarkerKind::Zone,
                variant,
                name: name.clone(),
                short,
                tooltip,
                details,
                points: pts,
                shape,
            });
        }

        for spell in &state.active_spells {
            let mut pts: Vec<(f64, f64)> = spell.position.iter().map(|p| (p.x, p.y)).collect();
            pts.extend(spell.additional_positions.iter().map(|p| (p.x, p.y)));
            let Some(first) = pts.first().copied() else {
                continue;
            };
            let shape = if pts.len() >= 2 {
                BoardMarkerShape::Line { width: 30.0 }
            } else {
                BoardMarkerShape::Circle { radius: None }
            };
            let details = patch
                .spells
                .get(&spell.id)
                .map(|entry| catalog_effect_details(entry, &targets))
                .unwrap_or_default();
            let mut detail_lines = details;
            detail_lines.push(format!("Target: ({:.0}, {:.0})", first.0, first.1));
            let tooltip = format!(
                "{player_name} · {}\n{}",
                spell.name,
                detail_lines.join("\n")
            );
            let key = format!(
                "{}:spell:{}:{:.1}:{:.1}",
                player.id, spell.id, first.0, first.1
            );
            markers.push(BoardMarkerVM {
                key,
                player_id: player.id.clone(),
                is_own,
                kind: BoardMarkerKind::Spell,
                variant: "spell",
                name: spell.name.clone(),
                short: marker_short(&spell.name),
                tooltip,
                details: detail_lines,
                points: pts,
                shape,
            });
        }
    }
    markers
}

fn to_board_unit_vm(
    unit: &BoardUnit,
    player_id: &str,
    player_name: &str,
    is_own: bool,
    catalog: Catalog<'_>,
    patch: &PatchData,
) -> BoardUnitVM {
    let name = catalog.lookup(CatalogKind::Unit, &unit.unit_id, None).name;
    let patch_unit = patch.unit(&unit.unit_id);
    let has_art = patch_unit.is_some();

    // Use real catalog footprint in replay metres, swapping width/height if rotated 90°.
    let (raw_w, raw_h) =
        patch_unit.map_or((24.0, 20.0), |u| (u.footprint.width, u.footprint.height));
    let rotated = unit
        .orientation
        .is_some_and(|deg| ((deg.abs() % 180.0) - 90.0).abs() < 45.0);
    let (w, h) = if rotated {
        (raw_h, raw_w)
    } else {
        (raw_w, raw_h)
    };
    // Keep catalog footprint geometry intact (slightly inset from tile edges so adjacent units don't collide).
    let width_m = (w - 1.5).max(14.0);
    let height_m = (h - 1.5).max(14.0);

    let techs: Vec<TechBadgeVM> = unit
        .tech_ids
        .iter()
        .map(|tech_id| {
            let tech_name = catalog
                .lookup(CatalogKind::Tech, tech_id, Some(&unit.unit_id))
                .name;
            TechBadgeVM {
                tech_id: tech_id.clone(),
                short_code: tech_short_code(&tech_name),
                name: tech_name,
            }
        })
        .collect();

    let tech_summary = if techs.is_empty() {
        "No techs".to_owned()
    } else {
        techs
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let tooltip = format!("{player_name} · {name} L{} · {tech_summary}", unit.level);

    BoardUnitVM {
        player_id: player_id.to_owned(),
        instance_id: unit.instance_id.clone(),
        unit_id: unit.unit_id.clone(),
        player_name: player_name.to_owned(),
        is_own,
        name,
        level: unit.level,
        x: unit.x,
        y: unit.y,
        width_m,
        height_m,
        position_known: unit.position_known,
        is_changed_this_round: matches!(
            unit.status,
            UnitStatus::New | UnitStatus::Upgraded | UnitStatus::Teched | UnitStatus::Moved
        ),
        is_estimated: false,
        techs,
        tooltip,
        has_art,
    }
}

/// Determine whether the board should be flipped by default so the own player is at South.
pub fn default_flip_for_own_south(snapshot: &MatchSnapshot, own_player_idx: usize) -> bool {
    snapshot
        .meta
        .players
        .get(own_player_idx)
        .is_some_and(|p| board_side(snapshot, &p.id) == Side::North)
}

/// Build the 3-stage deduplicated `TacticsVM` for one round.
/// `inspect_own_weaknesses == false` (default) counters the opponent; `true` inspects own weaknesses.
pub fn build_tactics_vm(
    snapshot: &MatchSnapshot,
    round: &RoundSnapshot,
    own_player_idx: usize,
    inspect_own_weaknesses: bool,
    loadout: &HangarLoadout,
    display_name: impl Fn(&str) -> String,
) -> Option<TacticsVM> {
    let two_player = snapshot.meta.players.len() == 2 || snapshot.meta.mode == MatchMode::OneVsOne;
    if !two_player || round.players.len() < 2 || snapshot.meta.players.len() < 2 {
        return None;
    }
    let own = snapshot.meta.players.get(own_player_idx)?;
    let opp = opposing_players(snapshot, own_player_idx)
        .into_iter()
        .next()
        .or_else(|| snapshot.meta.players.iter().find(|p| p.id != own.id))?;

    let (defender, attacker) = if inspect_own_weaknesses {
        (opp, own)
    } else {
        (own, opp)
    };

    let defender_state = round.players.get(&defender.id)?;
    let attacker_state = round.players.get(&attacker.id)?;
    let patch = PatchData::bundled();
    let mut report = analyze_matchup_tech(defender_state, attacker_state, patch);
    if !inspect_own_weaknesses {
        // Only recommend techs the player actually brings into the match.
        report.recommendations.retain(|rec| {
            rec.suggested_tech
                .as_deref()
                .is_none_or(|tech| is_tech_allowed(loadout, &rec.unit_id, tech, patch))
        });
    }

    let suppressed: Vec<String> = report
        .suppressed_units
        .iter()
        .map(|(id, _)| id.clone())
        .collect();
    let context = CounterContext {
        own: Some(defender_state),
        round: Some(round.round_number),
        remaining_supply: None,
        unlocked_units: &[],
    };
    let ranking = rank_counters(attacker_state, &suppressed, None, &context, patch);
    Some(from_counter_report(
        &display_name(&attacker.name),
        report,
        ranking,
    ))
}

/// Most counter cards in the replay drawer.
const MAX_COUNTER_CARDS: usize = 4;

fn from_counter_report(
    opponent_name: &str,
    report: TechCounterReport,
    ranking: CounterRanking,
) -> TacticsVM {
    let threats = report
        .threats
        .into_iter()
        .map(|tag| ThreatChipVM {
            label: tag.label().to_owned(),
            summary: tag.summary().to_owned(),
            severity: match tag {
                TechThreatTag::HiddenAntiAir | TechThreatTag::DebuffHeavy => "ember",
                TechThreatTag::AntiChaffSplash | TechThreatTag::ArmorOrRegen => "oxide",
                _ => "info",
            },
        })
        .collect();

    // Deduplicate pivot warnings into Section 3 instead of repeating on every card.
    let mut seen_risks = BTreeSet::new();
    let mut pivot_risks = Vec::new();
    let mut counters = Vec::new();

    for rec in report.recommendations {
        if let Some(warning) = rec.pivot_warning
            && seen_risks.insert(warning.clone())
        {
            pivot_risks.push(warning);
        }
        if counters.len() < MAX_COUNTER_CARDS {
            counters.push(CounterCardVM {
                unit_id: rec.unit_id,
                unit_name: rec.unit_name,
                suggested_tech: rec.suggested_tech,
                action: rec.action,
                reason: rec.reason,
            });
        }
    }

    // Fill the remaining cards with the level- and tech-aware ranking shared with Live.
    for counter in ranking.counters {
        if counters.len() >= MAX_COUNTER_CARDS {
            break;
        }
        let unit_id = counter.unit_id.to_string();
        if counters.iter().any(|card| card.unit_id == unit_id) {
            continue;
        }
        counters.push(CounterCardVM {
            unit_id,
            unit_name: counter.unit_name,
            suggested_tech: None,
            action: CounterAction::Buy,
            reason: format!("Best into {}: {}", counter.target_name, counter.reason),
        });
    }
    for tech in ranking.enemy_techs.into_iter().filter(|tech| tech.bought) {
        let note = tech.note();
        if seen_risks.insert(note.clone()) {
            pivot_risks.push(note);
        }
    }

    let suppressed_notes = report
        .suppressed_units
        .into_iter()
        .map(|(_, note)| note)
        .collect();

    TacticsVM {
        opponent_name: opponent_name.to_owned(),
        threats,
        counters,
        pivot_risks,
        suppressed_notes,
    }
}

/// Build the match context shown with round activity.
pub fn build_match_context(
    snapshot: &MatchSnapshot,
    round_index: usize,
    display_name: impl Fn(&str) -> String,
) -> MatchContextVM {
    let report = analyze_match(snapshot, PatchData::bundled());
    let name_of = |id: &str| {
        snapshot
            .meta
            .players
            .iter()
            .find(|p| p.id == id)
            .map_or_else(|| display_name(id), |p| display_name(&p.name))
    };
    let mut findings: Vec<FindingVM> = report
        .findings
        .into_iter()
        .map(|f| FindingVM {
            round_number: f.round_number,
            player_name: name_of(&f.player_id),
            summary: f.title,
            detail: f.message,
        })
        .collect();
    let active_round_num = snapshot
        .rounds
        .get(round_index)
        .map(|r| r.round_number)
        .unwrap_or(0);
    findings.sort_by_key(|f| f.round_number != active_round_num);

    let round_supply_summary = snapshot.rounds.get(round_index).map(|round| {
        snapshot
            .meta
            .players
            .iter()
            .filter_map(|p| {
                let s = round.players.get(&p.id)?;
                Some(format!(
                    "{}: {} units · {:.0} supply",
                    display_name(&p.name),
                    s.units.len(),
                    s.supply_spent
                ))
            })
            .collect::<Vec<_>>()
            .join("  |  ")
    });

    let mode = match snapshot.meta.mode {
        MatchMode::OneVsOne => "1v1",
        MatchMode::TwoVsTwo => "2v2",
        MatchMode::Ffa => "4 Player",
        MatchMode::Unknown => "Standard",
    }
    .to_owned();

    let mut diagnostics: Vec<String> = snapshot
        .meta
        .problems
        .iter()
        .map(|p| format!("{}: {}", p.code, p.detail))
        .collect();
    let mut earliest_unknown: BTreeMap<(CatalogKind, String), u32> = BTreeMap::new();
    for occ in &snapshot.meta.unknown_ids {
        earliest_unknown
            .entry((occ.kind, occ.id.clone()))
            .and_modify(|r| *r = (*r).min(occ.round_number))
            .or_insert(occ.round_number);
    }
    for ((kind, id), round_num) in earliest_unknown {
        diagnostics.push(format!("Unknown {} #{id} (R{round_num})", kind.label()));
    }

    let map_label = snapshot
        .meta
        .map_id
        .as_deref()
        .map_or_else(|| "Standard".to_owned(), |id| format!("Map {id}"));

    MatchContextVM {
        mode,
        map_label,
        catalog_version: snapshot
            .meta
            .catalog_version
            .clone()
            .unwrap_or_else(|| PatchData::bundled().version.clone()),
        round_count: snapshot.rounds.len(),
        findings,
        round_supply_summary,
        diagnostics,
    }
}

/// Build a complete `UnitDetailVM` for the Unit Inspector, optionally highlighting active techs.
pub fn build_unit_detail(unit_id: &str, active_tech_ids: &[String]) -> Option<UnitDetailVM> {
    let patch = PatchData::bundled();
    let unit = patch.unit(unit_id)?;
    let refs = UnitReferenceData::bundled();
    let unit_ref = refs.units.get(unit_id);

    let active_set: BTreeSet<&str> = active_tech_ids.iter().map(String::as_str).collect();

    let class_label = if UnitRoleFilter::Titan.matches(unit) {
        "Titan"
    } else if UnitRoleFilter::Giant.matches(unit) {
        "Giant"
    } else if unit.is_air {
        "Air"
    } else if UnitRoleFilter::Chaff.matches(unit) {
        "Chaff"
    } else {
        "Ground"
    }
    .to_owned();

    let footprint_label = format!("{:.0}×{:.0}m", unit.footprint.width, unit.footprint.height);
    let hp = unit.combat.as_ref().map(|c| c.hp);
    let attack = unit
        .combat
        .as_ref()
        .and_then(|c| c.attack.as_ref().map(|a| a.damage))
        .or_else(|| unit_ref.map(|r| r.damage.round() as u32));

    let mod_recommendations = build_mod_recommendations(unit, patch);
    let rec_by_id: BTreeMap<&str, &UnitModVM> = mod_recommendations
        .iter()
        .filter_map(|m| m.tech_id.as_deref().map(|id| (id, m)))
        .collect();

    let mut techs: Vec<UnitTechDetailVM> = unit
        .techs
        .iter()
        .map(|(id, tech)| {
            let mut parts = Vec::new();
            if let Some(m) = &tech.combat_modifier {
                if let Some(hp_r) = m.hp_rate {
                    parts.push(format!("HP ×{hp_r:.2}"));
                }
                if let Some(dmg_r) = m.damage_rate {
                    parts.push(format!("ATK ×{dmg_r:.2}"));
                }
                if let Some(armor) = m.armor_per_level {
                    parts.push(format!("+{armor} armor/lvl"));
                }
            }
            for (k, v) in &tech.stat_modifiers {
                parts.push(format!("{k} {:+.0}", v));
            }
            if !tech.added_roles.is_empty() {
                parts.push(tech.added_roles.join(", "));
            }
            let summary = if parts.is_empty() {
                "Tactical upgrade".to_owned()
            } else {
                parts.join(" · ")
            };
            let note = TechNotesData::bundled().note(unit_id, id);
            let rec = rec_by_id.get(id.as_str()).copied();
            let best_when = note
                .map(|n| n.best_when.clone())
                .or_else(|| rec.map(|m| m.reason.clone()))
                .or_else(|| default_tech_guidance(&tech.name, &tech.added_roles));
            let tags = rec.map_or_else(|| tech.added_roles.clone(), |m| m.tags.clone());
            let counters = rec.map_or_else(Vec::new, |m| m.counters.clone());
            UnitTechDetailVM {
                best_when,
                tradeoff: note.map(|n| n.tradeoff.clone()),
                id: id.clone(),
                name: tech.name.clone(),
                cost: tech.cost.map(|c| c.round() as u32),
                summary,
                active: active_set.contains(id.as_str()),
                recommended: rec.is_some(),
                tags,
                counters,
            }
        })
        .collect();
    techs.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then_with(|| b.recommended.cmp(&a.recommended))
            .then_with(|| a.name.cmp(&b.name))
    });

    let inspected = ArmoryUnit {
        unit,
        reference: unit_ref,
    };
    let matchups = armory_matchups(&inspected, &roster(patch, refs), active_tech_ids);

    let mut roles = unit.roles.clone();
    if unit.is_air && !roles.iter().any(|r| r == "air") {
        roles.push("air".to_owned());
    }

    Some(UnitDetailVM {
        unit_id: unit.id.clone(),
        name: unit.name.clone(),
        cost: unit.cost.round() as u32,
        tier: unit.tier,
        class_label,
        footprint_label,
        hp,
        attack,
        range: unit.range.map(|r| r.round() as u32),
        speed: unit.speed.map(|s| s.round() as u32),
        roles,
        techs,
        mod_recommendations,
        strong_against: matchups.strong_against,
        weak_against: matchups.weak_against,
        has_art: true,
    })
}

/// Concise tactical guidance for techs that do not have a hand-written entry in `tech-notes.json`.
fn default_tech_guidance(tech_name: &str, added_roles: &[String]) -> Option<String> {
    let lower = tech_name.to_lowercase();
    if added_roles.iter().any(|r| r == "anti-air")
        || lower.contains("anti-air")
        || lower.contains("aerial")
    {
        return Some(
            "Use when enemy air units (Wasps, Phoenix, Overlord) threaten your board.".to_owned(),
        );
    }
    if lower.contains("emp") {
        return Some(
            "Use to disable enemy tech-heavy carries, shields, regen, and range upgrades."
                .to_owned(),
        );
    }
    if lower.contains("range") || lower.contains("elite marksman") {
        return Some(
            "Use to outrange enemy counters and deal damage safely from the backline.".to_owned(),
        );
    }
    if lower.contains("armor") {
        return Some(
            "Use against rapid-fire low-damage units like Mustangs, Fangs, and Crawlers."
                .to_owned(),
        );
    }
    if lower.contains("shield") || lower.contains("barrier") {
        return Some("Use to absorb opening burst from artillery, snipers, or spells.".to_owned());
    }
    if lower.contains("high-explosive")
        || lower.contains("incendiary")
        || lower.contains("napalm")
        || lower.contains("splash")
    {
        return Some("Use when the opponent floods chaff (Crawlers, Fangs, Wasps).".to_owned());
    }
    if lower.contains("maintenance")
        || lower.contains("regen")
        || lower.contains("absorption")
        || lower.contains("nanobot")
    {
        return Some(
            "Use in prolonged fights where this unit survives sustained chip damage.".to_owned(),
        );
    }
    if lower.contains("photon") {
        return Some(
            "Use against EMP, acid, fire, and status-heavy enemy compositions.".to_owned(),
        );
    }
    if lower.contains("jump drive")
        || lower.contains("mobile beacon")
        || lower.contains("underground")
    {
        return Some("Use to dodge hard counters or threaten an undefended flank.".to_owned());
    }
    if lower.contains("mechanical division")
        || lower.contains("reproduction")
        || lower.contains("production")
        || lower.contains("mothership")
    {
        return Some(
            "Use to generate extra chaff mid-fight and absorb single-target shots.".to_owned(),
        );
    }
    if lower.contains("charged")
        || lower.contains("overload")
        || lower.contains("double shot")
        || lower.contains("rapid")
    {
        return Some("Use to burst down high-HP giants and frontlines faster.".to_owned());
    }
    None
}

/// Per-tech match history `(wins, decided_matches)` for `unit_id` across the player's loaded replays.
pub fn compute_unit_tech_history<'a>(
    snapshots: impl IntoIterator<Item = &'a MatchSnapshot>,
    preferred_player: &str,
    unit_id: &str,
) -> BTreeMap<String, (u32, u32)> {
    let mut stats: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    for snap in snapshots {
        if snap.meta.players.len() != 2 {
            continue;
        }
        let own_idx = resolve_own_player_index(snap, preferred_player);
        let Some(own_player) = snap.meta.players.get(own_idx) else {
            continue;
        };
        if snap.meta.result.winner_player_ids.is_empty() {
            continue;
        }
        let won = snap.meta.result.winner_player_ids.contains(&own_player.id);
        let mut used_techs: BTreeSet<&str> = BTreeSet::new();
        for round in &snap.rounds {
            if let Some(state) = round.players.get(&own_player.id) {
                for u in &state.units {
                    if u.unit_id == unit_id {
                        for tid in &u.tech_ids {
                            used_techs.insert(tid.as_str());
                        }
                    }
                }
            }
        }
        for tid in used_techs {
            let entry = stats.entry(tid.to_owned()).or_insert((0, 0));
            if won {
                entry.0 += 1;
            }
            entry.1 += 1;
        }
    }
    stats
}

/// Recommended modifications for one unit: tech-answer table entries first,
/// then catalog-derived anti-air/armor/damage techs. Anti-air mods name the
/// air units the curated matrix says this unit answers.
fn build_mod_recommendations(unit: &PatchUnit, patch: &PatchData) -> Vec<UnitModVM> {
    let matrix = CounterMatrix::bundled();
    let mut mods: Vec<UnitModVM> = Vec::new();
    let mut seen_techs: BTreeSet<String> = BTreeSet::new();

    // Air units worth answering (the matrix lists a strong counter for them) that
    // this unit reaches once the given tech is active. The matrix itself is
    // base-stat based, so AA-tech units never appear as its air counters.
    let refs = UnitReferenceData::bundled();
    let roster_units = roster(patch, refs);
    let inspected = ArmoryUnit {
        unit,
        reference: refs.units.get(unit.id.as_str()),
    };
    let air_threats: Vec<&ArmoryUnit> = roster_units
        .iter()
        .filter(|other| {
            other.unit.is_air
                && matrix
                    .units
                    .get(other.unit.id.as_str())
                    .is_some_and(|entry| {
                        entry.countered_by.iter().any(|counter| counter.score >= 4)
                    })
        })
        .collect();
    let air_counters_for = |tech_id: &str| -> Vec<String> {
        air_threats
            .iter()
            .filter(|other| inspected.reaches_with_techs(other, &[tech_id.to_owned()]))
            .map(|other| other.unit.name.clone())
            .collect()
    };

    for note in mod_answer_notes(&unit.id) {
        let tech = note
            .tech_id
            .as_ref()
            .and_then(|tech_id| patch.tech(&unit.id, tech_id));
        if let Some(tech_id) = &note.tech_id {
            seen_techs.insert(tech_id.clone());
        }
        let mut tags = vec![note.threat_label.to_owned()];
        let mut counters = Vec::new();
        if let Some(tech) = tech {
            if tech.added_roles.iter().any(|role| role == "anti-air") {
                tags.push("Anti-Air".to_owned());
                if let Some(tech_id) = &note.tech_id {
                    counters = air_counters_for(tech_id);
                }
            }
            if tech
                .combat_modifier
                .as_ref()
                .and_then(|modifier| modifier.armor_per_level)
                .is_some()
            {
                tags.push("Armor".to_owned());
            }
        }
        mods.push(UnitModVM {
            tech_name: tech.map_or_else(|| unit.name.clone(), |tech| tech.name.clone()),
            cost: tech
                .and_then(|tech| tech.cost)
                .map(|cost| cost.round() as u32),
            tech_id: note.tech_id,
            tags,
            reason: note.reason.to_owned(),
            counters,
        });
    }

    for (tech_id, tech) in &unit.techs {
        if seen_techs.contains(tech_id) {
            continue;
        }
        let is_anti_air = tech.added_roles.iter().any(|role| role == "anti-air")
            || tech.name == "Aerial Specialization";
        let armor = tech
            .combat_modifier
            .as_ref()
            .and_then(|modifier| modifier.armor_per_level)
            .is_some();
        let damage = tech
            .combat_modifier
            .as_ref()
            .and_then(|modifier| modifier.damage_rate)
            .is_some_and(|rate| rate > 1.0);
        let durability = tech
            .combat_modifier
            .as_ref()
            .and_then(|modifier| modifier.hp_rate)
            .is_some_and(|rate| rate >= 0.3);
        let range_up = tech
            .stat_modifiers
            .get("range")
            .is_some_and(|value| *value >= 40.0);
        let missile_defense = tech
            .added_roles
            .iter()
            .any(|role| role == "missile-interception");
        let speed_up = tech
            .stat_modifiers
            .get("speed")
            .is_some_and(|value| *value >= 3.0);
        if !is_anti_air
            && !armor
            && !damage
            && !durability
            && !range_up
            && !missile_defense
            && !speed_up
        {
            continue;
        }
        let mut tags = Vec::new();
        let mut reason = String::new();
        if is_anti_air {
            tags.push("Anti-Air".to_owned());
            reason = "Lets this unit hit air targets it normally cannot reach.".to_owned();
        }
        if armor {
            tags.push("Armor".to_owned());
            if reason.is_empty() {
                reason = "Flat armor per level blunts multi-hit, low-attack fire.".to_owned();
            }
        }
        if damage {
            tags.push("Damage".to_owned());
            if reason.is_empty() {
                reason = "Raises per-hit damage.".to_owned();
            }
        }
        if durability {
            tags.push("Durability".to_owned());
            if reason.is_empty() {
                reason = "Raises HP and survivability.".to_owned();
            }
        }
        if range_up {
            tags.push("Range".to_owned());
            if reason.is_empty() {
                reason = "Extends attack range.".to_owned();
            }
        }
        if missile_defense {
            tags.push("Missile Defense".to_owned());
            if reason.is_empty() {
                reason = "Intercepts incoming missiles.".to_owned();
            }
        }
        if speed_up {
            tags.push("Speed".to_owned());
            if reason.is_empty() {
                reason = "Moves faster into position.".to_owned();
            }
        }
        mods.push(UnitModVM {
            tech_id: Some(tech_id.clone()),
            tech_name: tech.name.clone(),
            cost: tech.cost.map(|cost| cost.round() as u32),
            tags,
            reason,
            counters: if is_anti_air {
                air_counters_for(tech_id)
            } else {
                Vec::new()
            },
        });
    }

    mods.truncate(8);
    mods
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_stat(id: &str, wins: usize, decided: usize, pick_rate_pct: u32) -> UnitStatVM {
        UnitStatVM {
            unit_id: id.to_owned(),
            name: format!("Unit {id}"),
            picks: decided,
            pick_rate_pct,
            win_rate_pct: (wins * 100).checked_div(decided).map(|p| p as u32),
            wins,
            decided,
        }
    }

    #[test]
    fn tiers_use_laplace_smoothing_and_skip_low_samples() {
        let stats = [
            unit_stat("lucky", 1, 1, 10),
            unit_stat("strong", 9, 10, 80),
            unit_stat("solid", 6, 10, 40),
            unit_stat("tied_b", 5, 10, 0),
            unit_stat("tied_a", 5, 10, 0),
            unit_stat("weak", 1, 10, 50),
        ];
        let tiers = compute_unit_tiers(&stats);
        let order: Vec<_> = tiers.iter().map(|t| (t.unit_id.as_str(), t.tier)).collect();
        assert_eq!(
            order,
            [
                ("strong", Tier::S),
                ("solid", Tier::A),
                ("tied_a", Tier::B),
                ("tied_b", Tier::B),
                ("weak", Tier::C),
            ]
        );
        assert_eq!(compute_unit_tiers(&stats), tiers);
    }

    fn queued(outcome: MatchOutcome, is_ranked: Option<bool>) -> MatchSummaryVM {
        let mut summary = MatchSummaryVM::from_file_entry("a".into(), "a.grbr", None, 0, "");
        summary.outcome = outcome;
        summary.is_ranked = is_ranked;
        summary
    }

    #[test]
    fn queue_filters_keep_unknown_queues_under_all_only() {
        let cases = [Some(true), Some(false), None];
        let shown = |filter: QueueFilter| cases.map(|is_ranked| filter.matches(is_ranked));
        assert_eq!(shown(QueueFilter::All), [true, true, true]);
        assert_eq!(shown(QueueFilter::Ranked), [true, false, false]);
        assert_eq!(shown(QueueFilter::Casual), [false, true, false]);
    }

    #[test]
    fn unknown_queue_counts_in_totals_but_not_in_ranked_or_casual() {
        let kpis = compute_dashboard_kpis(&[
            queued(MatchOutcome::Win, Some(true)),
            queued(MatchOutcome::Loss, Some(false)),
            queued(MatchOutcome::Loss, None),
            queued(MatchOutcome::Win, None),
        ]);
        assert_eq!((kpis.wins, kpis.losses), (2, 2));
        assert_eq!((kpis.ranked_wins, kpis.ranked_losses), (1, 0));
        assert_eq!((kpis.casual_wins, kpis.casual_losses), (0, 1));
        assert_eq!(kpis.casual_win_rate_pct, Some(0));
    }

    #[test]
    fn dashboard_counts_chaff_separately_from_core_units() {
        let mut both = MatchSummaryVM::from_file_entry("a".into(), "a.grbr", None, 0, "");
        both.rounds_count = Some(3);
        both.outcome = MatchOutcome::Win;
        let patch = PatchData::bundled();
        both.all_player_unit_ids = ["10", "9", "6"]
            .map(|id| (id.to_owned(), patch.unit(id).unwrap().name.clone()))
            .to_vec();
        let mut one = both.clone();
        one.outcome = MatchOutcome::Loss;
        one.all_player_unit_ids.retain(|(id, _)| id == "10");
        let mut neither = one.clone();
        neither.all_player_unit_ids.clear();
        let kpis = compute_dashboard_kpis(&[both, one, neither]);

        assert_eq!(kpis.most_played_units.len(), 1);
        assert_eq!(kpis.most_played_units[0].name, "Wasp");
        assert_eq!(kpis.chaff_pick_rate_pct, 66);
        let chaff: Vec<_> = kpis
            .chaff_stats
            .iter()
            .map(|u| (u.name.as_str(), u.picks, u.pick_rate_pct, u.win_rate_pct))
            .collect();
        assert_eq!(
            chaff,
            [("Crawler", 2, 66, Some(50)), ("Fang", 1, 33, Some(100))]
        );
    }

    #[test]
    fn parses_mechabellum_replay_filenames_without_leaking_extension() {
        let (p1, p2) =
            parse_players_from_filename("2379_20261203--68178406_[Kyle]VS[TheGoonGoblin].grbr");
        assert_eq!(p1, "Kyle");
        assert_eq!(p2, "TheGoonGoblin");
    }

    #[test]
    fn opening_heatmap_mirrors_north_and_filters_winners() {
        let bytes = include_bytes!("../../../fixtures/replays/ranked-2379.grbr");
        let snapshot =
            tb_grbr::parse_replay(bytes, "ranked-2379.grbr", Some(PatchData::bundled())).unwrap();
        let all = compute_opening_heatmap([&snapshot], None, false);
        assert_eq!(
            (all.total_samples, all.max_count, all.cells.len()),
            (25, 4, 15)
        );
        assert_eq!(
            all.total_samples,
            all.cells.iter().map(|c| c.count).sum::<u32>()
        );
        assert_eq!(all, compute_opening_heatmap([&snapshot], None, false));
        assert!(all.cells.iter().any(|c| c.intensity == 1.0));

        // Mirroring puts every main-zone placement into the South half (rows 6..12).
        let flank_cols = [0, HEATMAP_COLS - 1];
        for cell in &all.cells {
            assert!(
                cell.row >= HEATMAP_ROWS / 2 || flank_cols.contains(&cell.col),
                "unmirrored cell {cell:?}"
            );
        }

        // Swapping sides must give the same map.
        let mut swapped = snapshot.clone();
        for round in &mut swapped.rounds {
            for state in round.players.values_mut() {
                for unit in state.units.iter_mut() {
                    unit.x = -unit.x;
                    unit.y = -unit.y;
                }
            }
        }
        let north_ids: Vec<_> = snapshot
            .meta
            .players
            .iter()
            .filter(|p| board_side(&snapshot, &p.id) == Side::North)
            .map(|p| p.id.clone())
            .collect();
        assert_eq!(north_ids.len(), 1);
        if board_side(&swapped, &north_ids[0]) == Side::South {
            assert_eq!(compute_opening_heatmap([&swapped], None, false), all);
        }

        let winners = compute_opening_heatmap([&snapshot], None, true);
        assert!(!snapshot.meta.result.winner_player_ids.is_empty());
        assert_eq!(winners.total_samples, 12);

        let units = opening_placement_units([&snapshot]);
        let per_unit: u32 = units
            .iter()
            .map(|(id, _)| compute_opening_heatmap([&snapshot], Some(id), false).total_samples)
            .sum();
        assert_eq!(per_unit, all.total_samples);
    }

    #[test]
    fn round_vm_never_emits_win_plus_zero_hp() {
        let bytes = include_bytes!("../../../fixtures/replays/ranked-2379.grbr");
        let snapshot =
            tb_grbr::parse_replay(bytes, "ranked-2379.grbr", Some(PatchData::bundled())).unwrap();
        let rounds = build_round_vms(&snapshot, 0);
        assert!(!rounds.is_empty());
        for r in &rounds {
            assert!(
                !r.delta_label.contains("+0 HP"),
                "forbidden +0 HP in {}",
                r.delta_label
            );
            assert!(
                !r.delta_label.to_lowercase().contains("reactor"),
                "forbidden reactor label in {}",
                r.delta_label
            );
        }
        // Final round must carry a resolved Win/Loss badge.
        let last = rounds.last().unwrap();
        assert!(matches!(
            last.outcome,
            MatchOutcome::Win | MatchOutcome::Loss
        ));
    }

    #[test]
    fn tactics_vm_deduplicates_pivot_risks_and_caps_counters() {
        let report = TechCounterReport {
            threats: vec![TechThreatTag::HiddenAntiAir],
            suppressed_units: vec![],
            recommendations: (0..6)
                .map(|i| tb_analysis::CounterRecommendation {
                    unit_id: "16".to_owned(),
                    unit_name: format!("Unit {i}"),
                    suggested_tech: None,
                    action: CounterAction::Buy,
                    tags: vec![TechThreatTag::HiddenAntiAir],
                    reason: "One line.".to_owned(),
                    pivot_warning: Some("Same AA warning".to_owned()),
                    threat_units: vec![],
                })
                .collect(),
        };
        let vm = from_counter_report("Enemy", report, CounterRanking::default());
        assert_eq!(vm.counters.len(), 4);
        assert_eq!(vm.pivot_risks, vec!["Same AA warning"]);
    }

    #[test]
    fn tactics_vm_fills_cards_from_the_shared_ranking() {
        let report = TechCounterReport {
            threats: vec![],
            suppressed_units: vec![],
            recommendations: vec![],
        };
        let ranking = CounterRanking {
            counters: vec![tb_analysis::live_calc::LiveCounter {
                unit_id: 4,
                unit_name: "Melting Point".to_owned(),
                fit: 5.0,
                eff_pct: 100.0,
                val_per_100: 25.0,
                score: 100.0,
                over_budget: false,
                placement: None,
                timing: None,
                target_name: "Fortress".to_owned(),
                reason: "Ramping beam melts Giants".to_owned(),
                answers: vec![],
                punishers: vec![],
                gap_discount_pts: 0.0,
                avoid_penalty_pts: 0.0,
                style_bonus: false,
                chaff_saturated: false,
                unit_cost: 400.0,
                unlock_cost: 0.0,
                delta_pp: None,
                prob_with: None,
            }],
            avoid: vec![],
            enemy_techs: vec![tb_analysis::live_calc::EnemyCounterTech {
                unit_name: "Mustang".to_owned(),
                tech_name: "Aerial Specialization".to_owned(),
                equipped: true,
                bought: true,
            }],
        };
        let vm = from_counter_report("Enemy", report, ranking);
        assert_eq!(
            vm.counters[0].reason,
            "Best into Fortress: Ramping beam melts Giants"
        );
        assert_eq!(
            vm.pivot_risks,
            ["Enemy Mustang bought Aerial Specialization"]
        );
    }

    #[test]
    fn loadout_toggle_enforces_max_four() {
        let mut loadout = HangarLoadout::new();
        for t in ["a", "b", "c", "d"] {
            assert!(toggle_loadout_tech(&mut loadout, "16", t));
        }
        assert!(!toggle_loadout_tech(&mut loadout, "16", "e"));
        assert_eq!(loadout["16"], vec!["a", "b", "c", "d"]);
        assert!(toggle_loadout_tech(&mut loadout, "16", "b"));
        assert_eq!(loadout["16"], vec!["a", "c", "d"]);
        for t in ["a", "c", "d"] {
            assert!(toggle_loadout_tech(&mut loadout, "16", t));
        }
        assert!(!loadout.contains_key("16"));
    }

    #[test]
    fn tech_allowed_is_open_by_default_and_filtered_when_configured() {
        let patch = PatchData::bundled();
        let (unit_id, unit) = patch
            .units
            .iter()
            .find(|(_, u)| u.techs.len() >= 2)
            .unwrap();
        let mut techs = unit.techs.iter();
        let (equipped_id, equipped) = techs.next().unwrap();
        let (_, other) = techs.find(|(_, t)| t.name != equipped.name).unwrap();

        let mut loadout = HangarLoadout::new();
        assert!(is_tech_allowed(&loadout, unit_id, &other.name, patch));
        loadout.insert(unit_id.clone(), vec![]);
        assert!(is_tech_allowed(&loadout, unit_id, &other.name, patch));

        toggle_loadout_tech(&mut loadout, unit_id, equipped_id);
        assert!(is_tech_allowed(&loadout, unit_id, &equipped.name, patch));
        assert!(!is_tech_allowed(&loadout, unit_id, &other.name, patch));
    }

    #[test]
    fn filters_cover_queue_mode_and_spectated_outcomes() {
        assert_eq!(MatchOutcome::Unknown.badge(), "SPECTATE");
        assert!(ModeFilter::OneVsOne.matches(MatchMode::OneVsOne));
        assert!(ModeFilter::TwoVsTwo.matches(MatchMode::TwoVsTwo));
        assert!(ModeFilter::FourPlayer.matches(MatchMode::Ffa));
        assert!(!ModeFilter::OneVsOne.matches(MatchMode::Ffa));
        assert!(OutcomeFilter::Spectated.matches(MatchOutcome::Unknown, true));
        assert!(OutcomeFilter::Spectated.matches(MatchOutcome::Unknown, false));
        assert!(!OutcomeFilter::Wins.matches(MatchOutcome::Unknown, true));
        assert!(OutcomeFilter::Wins.matches(MatchOutcome::Win, false));
    }

    #[test]
    fn one_v_one_tactics_ignore_stale_equal_team_values() {
        let bytes = include_bytes!("../../../fixtures/replays/ranked-2379.grbr");
        let mut snapshot =
            tb_grbr::parse_replay(bytes, "ranked-2379.grbr", Some(PatchData::bundled())).unwrap();
        for player in &mut snapshot.meta.players {
            player.team = Some("0".to_owned());
        }
        assert_eq!(opposing_players(&snapshot, 0).len(), 1);
        let tactics = build_tactics_vm(
            &snapshot,
            &snapshot.rounds[0],
            0,
            false,
            &HangarLoadout::new(),
            |name| name.to_owned(),
        );
        assert!(tactics.is_some());
    }

    #[test]
    fn matchup_title_handles_spectate_teams_and_ffa() {
        let bytes = include_bytes!("../../../fixtures/replays/ranked-2379.grbr");
        let mut snapshot =
            tb_grbr::parse_replay(bytes, "ranked.grbr", Some(PatchData::bundled())).unwrap();
        let first = snapshot.meta.players[0].name.clone();
        let second = snapshot.meta.players[1].name.clone();
        assert_eq!(
            format_matchup_title(&snapshot, &first, |name| name.to_owned()),
            format!("vs. {second}")
        );
        assert_eq!(
            format_matchup_title(&snapshot, "Not In Match", |name| name.to_owned()),
            format!("{first} vs {second}")
        );
        snapshot.meta.mode = MatchMode::TwoVsTwo;
        snapshot.meta.players = ["A", "B", "C", "D"]
            .into_iter()
            .enumerate()
            .map(|(idx, name)| PlayerMeta {
                id: format!("p{idx}"),
                name: name.to_owned(),
                team: Some(if idx < 2 { "0" } else { "1" }.to_owned()),
                mmr: None,
                mmr_delta: None,
                is_ranked: None,
            })
            .collect();
        assert_eq!(
            format_matchup_title(&snapshot, "A", |name| name.to_owned()),
            "A, B vs C, D"
        );
        snapshot.meta.mode = MatchMode::Ffa;
        assert_eq!(
            format_matchup_title(&snapshot, "A", |name| name.to_owned()),
            "A vs B vs C vs D"
        );
    }

    #[test]
    fn spectated_match_has_no_outcome_or_rating() {
        let bytes = include_bytes!("../../../fixtures/replays/ranked-2379.grbr");
        let mut snapshot =
            tb_grbr::parse_replay(bytes, "ranked-2379.grbr", Some(PatchData::bundled())).unwrap();
        snapshot.meta.result.winner_player_ids = vec![snapshot.meta.players[0].id.clone()];
        snapshot.meta.players[0].mmr = Some(2300);
        let first = snapshot.meta.players[0].name.clone();

        let own = MatchSummaryVM::from_snapshot("k".into(), &snapshot, None, 0, &first);
        assert_eq!(own.outcome, MatchOutcome::Win);
        assert_eq!(own.player_mmr, Some(2300));

        let spectated =
            MatchSummaryVM::from_snapshot("k".into(), &snapshot, None, 0, "Not In This Match");
        assert_eq!(spectated.outcome, MatchOutcome::Unknown);
        assert_eq!(spectated.outcome.badge(), "SPECTATE");
        assert!(spectated.is_spectated);
        assert_eq!(spectated.player_mmr, None);
        assert_eq!(spectated.is_ranked, None);
    }

    #[test]
    fn infers_local_player_from_majority_of_matches() {
        let pairs = [
            ("Kyle", "TheGoonGoblin"),
            ("yagogm100", "Kyle"),
            ("Kyle", "Stormlight"),
        ];
        assert_eq!(infer_local_player_name(pairs), Some("Kyle".to_owned()));
        assert_eq!(infer_local_player_name([("Kyle", "A")]), None);
    }

    #[test]
    fn armory_filters_match_the_bundled_catalog() {
        let patch = PatchData::bundled();
        for filter in UnitRoleFilter::ALL {
            let count = patch
                .units
                .values()
                .filter(|unit| filter.matches(unit))
                .count();
            assert!(count >= 3, "{} matched {count} units", filter.label());
        }
        assert!(!UnitRoleFilter::Chaff.matches(patch.unit("15").unwrap()));
    }

    #[test]
    fn fortress_weak_against_uses_the_curated_matrix() {
        let fortress = build_unit_detail("1", &[]).unwrap();
        for name in ["Melting Point", "Steel Ball"] {
            assert!(
                fortress
                    .weak_against
                    .iter()
                    .any(|(_, target)| target == name),
                "{name}"
            );
        }
    }

    #[test]
    fn arclight_matchups_respect_splash_damage_and_anti_air_tech() {
        let base = build_unit_detail("15", &[]).unwrap();
        assert_ne!(base.class_label, "Chaff");
        for name in ["Crawler", "Fang", "Mustang"] {
            assert!(
                base.strong_against.iter().any(|(_, target)| target == name),
                "{name}"
            );
        }
        assert!(
            base.weak_against
                .iter()
                .any(|(_, target)| target == "Abyss")
        );
        assert!(
            !base
                .strong_against
                .iter()
                .any(|(_, target)| target == "Wasp")
        );

        let upgraded = build_unit_detail("15", &["3115".to_owned()]).unwrap();
        assert!(
            upgraded
                .strong_against
                .iter()
                .any(|(_, target)| target == "Wasp")
        );
        assert!(
            !upgraded
                .weak_against
                .iter()
                .any(|(_, target)| target == "Wasp")
        );
    }

    #[test]
    fn titan_and_giant_classes_are_distinct() {
        let patch = PatchData::bundled();
        for (id, name, class) in [
            ("17", "War Factory", "Titan"),
            ("29", "Abyss", "Titan"),
            ("2002", "Mountain", "Titan"),
            ("2001", "Death Knell", "Titan"),
            ("1", "Fortress", "Giant"),
            ("3", "Vulcan", "Giant"),
            ("4", "Melting Point", "Giant"),
            ("11", "Overlord", "Giant"),
            ("23", "Sandworm", "Giant"),
            ("27", "Raiden", "Giant"),
        ] {
            let unit = patch.unit(id).unwrap();
            let detail = build_unit_detail(id, &[]).unwrap();
            assert_eq!(detail.name, name);
            assert_eq!(detail.class_label, class, "{name}");
            assert_eq!(
                UnitRoleFilter::Giant.matches(unit),
                class == "Giant",
                "{name}"
            );
            assert_eq!(
                UnitRoleFilter::Titan.matches(unit),
                class == "Titan",
                "{name}"
            );
        }
    }

    #[test]
    fn unit_detail_resolves_bundled_unit_with_techs() {
        let detail = build_unit_detail("16", &[]).unwrap();
        assert_eq!(detail.name, "Phoenix");
        assert_eq!(detail.class_label, "Air");
        assert!(!detail.techs.is_empty());
    }

    #[test]
    fn unit_modifications_recommend_answer_and_catalog_backed_mods() {
        // Sledgehammer: Armor-Piercing Bullets is the tech-answer table entry vs armor.
        let sledgehammer = build_unit_detail("13", &[]).unwrap();
        let ap = sledgehammer
            .mod_recommendations
            .iter()
            .find(|m| m.tech_name == "Armor-Piercing Bullets")
            .expect("AP Bullets recommended");
        assert_eq!(ap.tech_id.as_deref(), Some("10613"));
        assert!(ap.tags.iter().any(|tag| tag.contains("Armor")));

        // Fortress: Anti-Air Barrage from the catalog, naming air units it answers.
        let fortress = build_unit_detail("1", &[]).unwrap();
        let barrage = fortress
            .mod_recommendations
            .iter()
            .find(|m| m.tech_name == "Anti-Air Barrage")
            .expect("Anti-Air Barrage recommended");
        assert!(barrage.tags.iter().any(|tag| tag == "Anti-Air"));
        assert!(
            barrage.counters.iter().any(|name| name == "Wraith"),
            "{:?}",
            barrage.counters
        );

        // Every catalog unit gets at least one derived recommendation.
        for id in PatchData::bundled().units.keys() {
            let detail = build_unit_detail(id, &[]).unwrap();
            assert!(!detail.mod_recommendations.is_empty(), "unit {id}");
        }
    }

    #[test]
    fn opposing_players_excludes_allies_in_2v2_and_includes_all_others_in_ffa() {
        let player = |id: &str, name: &str, team: Option<&str>| PlayerMeta {
            id: id.to_owned(),
            name: name.to_owned(),
            team: team.map(str::to_owned),
            mmr: None,
            mmr_delta: None,
            is_ranked: None,
        };
        let base = tb_grbr::parse_replay(
            include_bytes!("../../../fixtures/replays/ranked-2379.grbr"),
            "ranked-2379.grbr",
            Some(PatchData::bundled()),
        )
        .unwrap();
        let make_snap = |mode: MatchMode, players: Vec<PlayerMeta>| {
            let mut snap = base.clone();
            snap.meta.mode = mode;
            snap.meta.map_id = None;
            snap.meta.players = players;
            snap.meta.result = tb_domain::MatchResult {
                winner_player_ids: Vec::new(),
                conceded_by: None,
                settled: false,
            };
            snap.rounds.clear();
            snap
        };

        // 2v2 with confirmed teams: ally at index 1 must never appear as opponent.
        let snap_2v2 = make_snap(
            MatchMode::TwoVsTwo,
            vec![
                player("p0", "Self", Some("A")),
                player("p1", "Ally", Some("A")),
                player("p2", "EnemyOne", Some("B")),
                player("p3", "EnemyTwo", Some("B")),
            ],
        );
        let opps: Vec<&str> = opposing_players(&snap_2v2, 0)
            .into_iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(opps, vec!["EnemyOne", "EnemyTwo"]);

        let summary = MatchSummaryVM::from_snapshot("k".to_owned(), &snap_2v2, None, 0, "Self");
        assert_eq!(summary.opponent_name, "EnemyOne");
        assert_ne!(summary.opponent_name, "Ally");

        // Anonymization is applied per opposing player before joining.
        let label = format_opponent_label(&snap_2v2, 0, |name| format!("anon:{name}"));
        assert_eq!(label, "anon:EnemyOne, anon:EnemyTwo");

        // 2v2 with missing team metadata: never guess an ally as opponent.
        let snap_2v2_unconfirmed = make_snap(
            MatchMode::TwoVsTwo,
            vec![
                player("p0", "Self", None),
                player("p1", "MaybeAlly", None),
                player("p2", "Other1", None),
                player("p3", "Other2", None),
            ],
        );
        assert!(opposing_players(&snap_2v2_unconfirmed, 0).is_empty());
        assert_eq!(
            format_opponent_label(&snap_2v2_unconfirmed, 0, |name| format!("anon:{name}")),
            "Opponents"
        );
        let unconfirmed_summary =
            MatchSummaryVM::from_snapshot("k".to_owned(), &snap_2v2_unconfirmed, None, 0, "Self");
        assert_eq!(unconfirmed_summary.opponent_name, "Opponent");

        // FFA: all other players are opponents.
        let snap_ffa = make_snap(
            MatchMode::Ffa,
            vec![
                player("p0", "Self", None),
                player("p1", "Rival1", None),
                player("p2", "Rival2", None),
                player("p3", "Rival3", None),
            ],
        );
        let ffa_opps: Vec<&str> = opposing_players(&snap_ffa, 0)
            .into_iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(ffa_opps, vec!["Rival1", "Rival2", "Rival3"]);
        assert_eq!(
            format_opponent_label(&snap_ffa, 0, |name| format!("anon:{name}")),
            "anon:Rival1, anon:Rival2, anon:Rival3"
        );
    }
    #[test]
    fn builds_replay_markers_for_buildings_devices_zones_and_spells() {
        let bytes = include_bytes!("../../../fixtures/replays/ranked-2379.grbr");
        let mut snapshot =
            tb_grbr::parse_replay(bytes, "ranked.grbr", Some(PatchData::bundled())).unwrap();
        let markers = build_board_markers(&snapshot, 0, 0, |name| name.to_owned());
        assert!(
            markers
                .iter()
                .any(|marker| marker.kind == BoardMarkerKind::Construction),
            "expected checkpoint buildings"
        );
        let state = snapshot.rounds[0]
            .players
            .get_mut(&snapshot.meta.players[0].id)
            .unwrap();
        state.devices.push(tb_domain::ActionRef {
            id: "10001".to_owned(),
            name: "Shield Generator".to_owned(),
            is_unknown: false,
            position: Some(tb_domain::Position { x: 20.0, y: -90.0 }),
            additional_positions: Vec::new(),
        });
        state
            .checkpoint
            .standing_zones
            .push(tb_domain::StandingZone {
                skill_id: 400002,
                positions: vec![
                    tb_domain::Position { x: -40.0, y: -90.0 },
                    tb_domain::Position { x: 40.0, y: -90.0 },
                ],
                active_state: 255,
                grid_info: Vec::new(),
                remaining_rounds: 1,
            });
        state.active_spells.push(tb_domain::ActionRef {
            id: "300007".to_owned(),
            name: "Orbital Javelin".to_owned(),
            is_unknown: false,
            position: Some(tb_domain::Position { x: 90.0, y: 120.0 }),
            additional_positions: Vec::new(),
        });
        let markers = build_board_markers(&snapshot, 0, 0, |name| name.to_owned());
        let shield = markers
            .iter()
            .find(|marker| marker.variant == "device-shield")
            .unwrap();
        assert_eq!(shield.kind, BoardMarkerKind::Device);
        assert_eq!(
            shield.shape,
            BoardMarkerShape::Circle { radius: Some(70.0) }
        );
        assert!(
            shield
                .details
                .iter()
                .any(|line| line.contains("Shield energy: 40000"))
        );
        let oil = markers
            .iter()
            .find(|marker| marker.variant == "zone-oil")
            .unwrap();
        assert!(matches!(oil.shape, BoardMarkerShape::Line { .. }));
        assert_eq!(oil.points.len(), 2);
        let spell = markers
            .iter()
            .find(|marker| marker.kind == BoardMarkerKind::Spell)
            .unwrap();
        assert!(
            spell.details.iter().any(|line| line == "Damage: 70000"),
            "{:?}",
            spell.details
        );
        assert!(
            spell
                .details
                .iter()
                .any(|line| line.starts_with("Can one-shot:")),
            "{:?}",
            spell.details
        );

        let patch = PatchData::bundled();
        let missile = patch.devices.get("20001").unwrap();
        let details = catalog_effect_details(missile, &[("10".to_owned(), 1), ("1".to_owned(), 1)]);
        assert!(details.iter().any(|line| line == "Damage: 5000"));
        assert!(details.iter().any(|line| line == "Splash radius: 40 m"));
        assert!(
            details
                .iter()
                .any(|line| line.contains("Crawler L1 (250 HP)")),
            "{details:?}"
        );
        assert!(
            details.iter().all(|line| !line.contains("Fortress")),
            "{details:?}"
        );
    }
}
