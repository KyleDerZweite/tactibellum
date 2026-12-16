//! Multiplayer (2v2 and 4-player FFA) replay tactical board layout.
//!
//! Renders every player and their squads separately, respecting recorded team
//! metadata where present without inventing missing teams or neutral AI waves.

use std::collections::HashSet;

use leptos::prelude::*;
use tb_domain::{
    ActionKind, BoardUnit, Catalog, CatalogKind, MatchMode, MatchSnapshot, PatchData, PlayerMeta,
    UnitStatus,
};

use crate::icons::{Icon, IconKind};
use crate::player_names::PlayerNames;
use crate::viewmodel::{BoardMarkerVM, BoardUnitVM, TechBadgeVM, UnitKindKey};

use super::{BoardSurface, FALLBACK_MAX_COMMANDER_HP, UnitSelection, roster_rows};

/// Returns `true` when the replay snapshot should use the multiplayer board layout.
pub(super) fn is_multiplayer_replay(snapshot: &MatchSnapshot) -> bool {
    matches!(snapshot.meta.mode, MatchMode::TwoVsTwo | MatchMode::Ffa)
        || snapshot.meta.players.len() > 2
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReplayMultiplayerKind {
    TwoVsTwo,
    Ffa,
}

pub(super) fn replay_multiplayer_kind(snapshot: &MatchSnapshot) -> ReplayMultiplayerKind {
    match snapshot.meta.mode {
        MatchMode::TwoVsTwo => ReplayMultiplayerKind::TwoVsTwo,
        MatchMode::Ffa | MatchMode::Unknown | MatchMode::OneVsOne => ReplayMultiplayerKind::Ffa,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReplaySeatRelation {
    Own,
    Ally,
    Opponent,
    Unknown,
}

impl ReplaySeatRelation {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Own => "YOU",
            Self::Ally => "ALLY",
            Self::Opponent => "OPPONENT",
            Self::Unknown => "TEAM UNKNOWN",
        }
    }

    pub(super) fn bar_class(self) -> &'static str {
        match self {
            Self::Own => "board-player-bar is-own",
            Self::Ally => "board-player-bar is-own is-ally",
            Self::Opponent => "board-player-bar is-enemy",
            Self::Unknown => "board-player-bar is-unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ReplaySeatedPlayer {
    pub index: usize,
    pub player_id: String,
    pub relation: ReplaySeatRelation,
    pub team: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TwoVsTwoReplayLayout {
    pub top_row: Vec<ReplaySeatedPlayer>,
    pub bottom_row: Vec<ReplaySeatedPlayer>,
    pub teams_confirmed: bool,
}

fn normalized_team(player: &PlayerMeta) -> Option<String> {
    player
        .team
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

/// Arrange 2v2 replay players relative to `own_player_idx`: own player + confirmed ally
/// on the bottom row, confirmed opponents (or team-unknown players) on the top row.
/// Missing team metadata is never invented.
pub(super) fn seat_two_vs_two_replay(
    players: &[PlayerMeta],
    own_player_idx: usize,
) -> TwoVsTwoReplayLayout {
    let own_team = players.get(own_player_idx).and_then(normalized_team);

    let mut bottom_row = Vec::new();
    let mut top_row = Vec::new();

    for (index, player) in players.iter().enumerate() {
        let team = normalized_team(player);
        let relation = if index == own_player_idx {
            ReplaySeatRelation::Own
        } else {
            match (&own_team, &team) {
                (Some(ot), Some(pt)) if pt == ot => ReplaySeatRelation::Ally,
                (Some(_), Some(_)) => ReplaySeatRelation::Opponent,
                _ => ReplaySeatRelation::Unknown,
            }
        };

        let seated = ReplaySeatedPlayer {
            index,
            player_id: player.id.clone(),
            relation,
            team,
        };

        match relation {
            ReplaySeatRelation::Own | ReplaySeatRelation::Ally => bottom_row.push(seated),
            ReplaySeatRelation::Opponent | ReplaySeatRelation::Unknown => top_row.push(seated),
        }
    }

    bottom_row.sort_by_key(|entry| (entry.relation != ReplaySeatRelation::Own, entry.index));
    top_row.sort_by_key(|entry| {
        (
            entry.relation == ReplaySeatRelation::Unknown,
            entry.team.is_none(),
            entry.team.clone(),
            entry.index,
        )
    });

    let teams_confirmed = own_team.is_some()
        && players
            .iter()
            .all(|player| normalized_team(player).is_some());

    TwoVsTwoReplayLayout {
        top_row,
        bottom_row,
        teams_confirmed,
    }
}

/// Arrange 4-player FFA seats independently in replay seat order with no team/ally grouping.
pub(super) fn seat_ffa_replay(
    players: &[PlayerMeta],
    own_player_idx: usize,
) -> Vec<ReplaySeatedPlayer> {
    players
        .iter()
        .enumerate()
        .map(|(index, player)| ReplaySeatedPlayer {
            index,
            player_id: player.id.clone(),
            relation: if index == own_player_idx {
                ReplaySeatRelation::Own
            } else {
                ReplaySeatRelation::Opponent
            },
            team: normalized_team(player),
        })
        .collect()
}

pub(super) fn player_units_for(units: &[BoardUnitVM], player_id: &str) -> Vec<BoardUnitVM> {
    units
        .iter()
        .filter(|u| u.player_id == player_id)
        .cloned()
        .collect()
}

pub(super) fn unpositioned_unit_count(units: &[BoardUnitVM], player_id: &str) -> usize {
    units
        .iter()
        .filter(|u| u.player_id == player_id && !u.position_known)
        .count()
}

/// Collect neutral / center AI squads present in `round.players` under IDs that are not
/// listed in `snapshot.meta.players`. Returns an empty list when no neutral AI is present.
pub(super) fn neutral_ai_entries(
    snapshot: &MatchSnapshot,
    round_index: usize,
) -> Vec<(String, Vec<BoardUnitVM>)> {
    let Some(round) = snapshot.rounds.get(round_index) else {
        return Vec::new();
    };
    let meta_ids: HashSet<&str> = snapshot
        .meta
        .players
        .iter()
        .map(|p| p.id.as_str())
        .collect();
    let catalog = Catalog::bundled();
    let patch = PatchData::bundled();

    round
        .players
        .iter()
        .filter(|(id, state)| !meta_ids.contains(id.as_str()) && !state.units.is_empty())
        .map(|(id, state)| {
            let label = format!("Neutral AI ({id})");
            let vms = state
                .units
                .iter()
                .map(|unit| to_neutral_unit_vm(unit, id, &label, catalog, patch))
                .collect();
            (id.clone(), vms)
        })
        .collect()
}

fn tech_short_code(name: &str) -> String {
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

fn to_neutral_unit_vm(
    unit: &BoardUnit,
    player_id: &str,
    player_name: &str,
    catalog: Catalog<'_>,
    patch: &PatchData,
) -> BoardUnitVM {
    let name = catalog.lookup(CatalogKind::Unit, &unit.unit_id, None).name;
    let patch_unit = patch.unit(&unit.unit_id);
    let has_art = patch_unit.is_some();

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
        is_own: false,
        name,
        level: unit.level,
        x: unit.x,
        y: unit.y,
        width_m,
        height_m,
        position_known: unit.position_known,
        is_changed_this_round: unit.status != UnitStatus::Existing,
        is_estimated: false,
        techs,
        tooltip,
        has_art,
    }
}

#[component]
pub(super) fn MultiplayerReplayBoard(
    snapshot: StoredValue<MatchSnapshot>,
    player_names: PlayerNames,
    round: ReadSignal<usize>,
    own_player_idx: Signal<usize>,
    flipped: Memo<bool>,
    manual_flip: RwSignal<bool>,
    units: Memo<Vec<BoardUnitVM>>,
    markers: Memo<Vec<BoardMarkerVM>>,
    show_changed: RwSignal<bool>,
    changed_count: Memo<usize>,
    flanks_closed: Memo<bool>,
    selected_instance: ReadSignal<Option<(String, String)>>,
    highlighted_unit: ReadSignal<Option<UnitKindKey>>,
    on_select: Callback<(UnitSelection, bool)>,
    on_inspect_unit: Callback<String>,
) -> impl IntoView {
    let changes_active = Signal::derive(move || show_changed.get() && changed_count.get() > 0);
    let kind = snapshot.with_value(replay_multiplayer_kind);
    let max_hp = snapshot.with_value(|snap| {
        snap.rounds
            .iter()
            .flat_map(|r| r.players.values())
            .filter_map(|s| s.reactor_hp)
            .max()
            .filter(|&v| v > 0)
            .map_or(FALLBACK_MAX_COMMANDER_HP, |v| v as f64)
    });

    let neutral_entries = Memo::new(move |_| {
        let r_idx = round.get();
        snapshot.with_value(|snap| neutral_ai_entries(snap, r_idx))
    });
    let selected_marker = RwSignal::new(None::<String>);
    let selected_marker_vm = Memo::new(move |_| {
        let key = selected_marker.get()?;
        markers.with(|markers| markers.iter().find(|marker| marker.key == key).cloned())
    });
    let on_select_marker = Callback::new(move |key: String| {
        selected_marker.update(|selected| {
            if selected.as_deref() == Some(key.as_str()) {
                *selected = None;
            } else {
                *selected = Some(key);
            }
        });
    });

    let render_seat_card = move |seat: ReplaySeatedPlayer| {
        let player = snapshot.with_value(|snap| snap.meta.players.get(seat.index).cloned())?;
        let id = player.id.clone();
        let name = player_names.display(&player.name);
        let player_name = name.clone();
        let role_tag = seat.relation.label();
        let bar_cls = seat.relation.bar_class();
        let team_label = seat.team.clone();

        let (hp, tags) = snapshot.with_value(|snap| {
            let Some(state) = snap
                .rounds
                .get(round.get())
                .and_then(|r| r.players.get(&id))
            else {
                return (None, Vec::new());
            };

            let specialist = state.specialist_id.as_deref().map(|spec_id| {
                let spec_name = Catalog::bundled()
                    .lookup(CatalogKind::Specialist, spec_id, None)
                    .name;
                ("Specialist", spec_name)
            });
            let picks = state
                .actions
                .iter()
                .filter(|action| action.kind == ActionKind::Reinforcement && !action.undone)
                .filter_map(|action| action.reference.as_ref())
                .filter(|reference| reference.id != "0")
                .map(|reference| ("Pick", reference.name.clone()));
            let spells = state
                .active_spells
                .iter()
                .map(|spell| ("Spell", spell.name.clone()));
            (
                state.reactor_hp,
                specialist.into_iter().chain(picks).chain(spells).collect(),
            )
        });

        let hp_pct = hp
            .map(|v| ((v.max(0) as f64 / max_hp) * 100.0).clamp(0.0, 100.0))
            .unwrap_or(0.0);

        let seat_units_id = id.clone();
        let seat_units =
            Signal::derive(move || units.with(|all| player_units_for(all, &seat_units_id)));
        let marker_id = id.clone();
        let seat_markers = Signal::derive(move || {
            markers.with(|all| {
                all.iter()
                    .filter(|marker| marker.player_id == marker_id)
                    .cloned()
                    .collect::<Vec<_>>()
            })
        });
        let unpositioned = units.with(|all| unpositioned_unit_count(all, &id));
        let roster = units.with(|all| roster_rows(all, &id, on_inspect_unit));

        let seat_aria = format!("{player_name} board");
        Some(view! {
            <section
                class="board-mp-seat"
                style="display: flex; flex-direction: column; gap: 0.45rem; min-width: 0;"
                aria-label=seat_aria
            >
                <div class=bar_cls>
                    <div class="player-bar-identity">
                        <span class="player-role-tag">{role_tag}</span>
                        <strong class="player-bar-name" title=name>{player_name}</strong>
                        {team_label.map(|t| view! { <span class="mono player-mmr">{format!("Team {t}")}</span> })}
                        {player.mmr.map(|mmr| view! { <span class="mono player-mmr">{format!("{mmr} MMR")}</span> })}
                    </div>
                    <div class="player-bar-hp" aria-label="Commander HP">
                        <div class="hp-track" aria-hidden="true">
                            <div class="hp-fill" style=format!("width: {hp_pct:.1}%")></div>
                        </div>
                        <span class="hp-value mono">
                            {hp.map_or_else(|| "n/a".to_owned(), |v| format!("{v} HP"))}
                        </span>
                    </div>
                </div>

                <div class="board-svg-wrap">
                    <BoardSurface
                        units=seat_units
                        flipped=flipped.into()
                        flanks_closed=flanks_closed.into()
                        selected_instance=selected_instance
                        highlighted_unit=highlighted_unit
                        on_select=on_select
                        changes_active=changes_active
                        markers=seat_markers
                        selected_marker=selected_marker.read_only().into()
                        on_select_marker=on_select_marker
                    />
                </div>

                <div class="board-roster">
                    <div class="board-roster-tags">
                        {tags.into_iter().map(|(kind, tag_name)| view! {
                            <span class="board-roster-tag">{format!("{kind} · {tag_name}")}</span>
                        }).collect_view()}
                        {(unpositioned > 0).then(|| view! {
                            <span class="board-roster-tag">
                                {format!("{unpositioned} unpositioned")}
                            </span>
                        })}
                    </div>
                    {roster}
                </div>
            </section>
        })
    };

    let render_neutral_section = move || {
        let entries = neutral_entries.get();
        if entries.is_empty() {
            return None;
        }
        let cards = entries
            .into_iter()
            .map(|(ai_id, ai_units)| {
                let unpositioned = ai_units.iter().filter(|u| !u.position_known).count();
                let roster = roster_rows(&ai_units, &ai_id, on_inspect_unit);
                let ai_signal = Signal::derive(move || ai_units.clone());
                view! {
                    <section
                        class="board-mp-seat board-mp-neutral"
                        style="display: flex; flex-direction: column; gap: 0.45rem; min-width: 0;"
                        aria-label="Neutral center AI board"
                    >
                        <div class="board-player-bar is-neutral">
                            <div class="player-bar-identity">
                                <span class="player-role-tag">"NEUTRAL / AI"</span>
                                <strong class="player-bar-name">{format!("Center AI ({ai_id})")}</strong>
                            </div>
                        </div>
                        <div class="board-svg-wrap">
                            <BoardSurface
                                units=ai_signal
                                flipped=flipped.into()
                                flanks_closed=flanks_closed.into()
                                selected_instance=selected_instance
                                highlighted_unit=highlighted_unit
                                on_select=on_select
                                changes_active=changes_active
                                selected_marker=selected_marker.read_only().into()
                                on_select_marker=on_select_marker
                            />
                        </div>
                        <div class="board-roster">
                            {(unpositioned > 0).then(|| view! {
                                <div class="board-roster-tags">
                                    <span class="board-roster-tag">
                                        {format!("{unpositioned} unpositioned")}
                                    </span>
                                </div>
                            })}
                            {roster}
                        </div>
                    </section>
                }
            })
            .collect_view();
        Some(view! {
            <div
                class="board-mp-neutral-row"
                style="display: grid; grid-template-columns: repeat(auto-fit, minmax(260px, 1fr)); gap: 0.75rem;"
            >
                {cards}
            </div>
        })
    };

    let mode_label = match kind {
        ReplayMultiplayerKind::TwoVsTwo => "2v2 Replay",
        ReplayMultiplayerKind::Ffa => "4-Player FFA Replay",
    };

    view! {
        <div class="tactical-board-layout board-mp-layout">
            <div class="board-top-row">
                <div class="board-controls">
                    <span class="player-role-tag">{mode_label}</span>
                    <button
                        type="button"
                        class="board-control-btn"
                        disabled=move || changed_count.get() == 0
                        aria-pressed=move || changes_active.get().to_string()
                        on:click=move |_| show_changed.update(|value| *value = !*value)
                    >{move || format!("New this round ({})", changed_count.get())}</button>
                    <button
                        type="button"
                        class="board-control-btn"
                        title="Flip Board Orientation"
                        aria-label="Flip Board Orientation"
                        on:click=move |_| manual_flip.update(|f| *f = !*f)
                    ><Icon kind=IconKind::Flip /> "Flip"</button>
                </div>
            </div>

            {move || selected_marker_vm.get().map(|marker| view! {
                <aside class="board-marker-card is-inline" role="dialog" aria-label=marker.name.clone()>
                    <header class="board-marker-card-head">
                        <div>
                            <span class="board-marker-card-kind">
                                {match marker.kind {
                                    super::BoardMarkerKind::Device => "Device",
                                    super::BoardMarkerKind::Construction => "Building",
                                    super::BoardMarkerKind::Zone => "Active area",
                                    super::BoardMarkerKind::Spell => "Spell target",
                                }}
                            </span>
                            <strong>{marker.name.clone()}</strong>
                        </div>
                        <button
                            type="button"
                            class="board-marker-card-close"
                            aria-label="Close marker details"
                            on:click=move |_| selected_marker.set(None)
                        >"×"</button>
                    </header>
                    <ul class="board-marker-card-lines">
                        {marker.details.into_iter().map(|line| view! { <li>{line}</li> }).collect_view()}
                    </ul>
                </aside>
            })}

            {move || {
                let own_idx = own_player_idx.get();
                let is_flipped = flipped.get();
                match kind {
                    ReplayMultiplayerKind::TwoVsTwo => {
                        let layout = snapshot.with_value(|snap| {
                            seat_two_vs_two_replay(&snap.meta.players, own_idx)
                        });
                        let (first_row, second_row) = if is_flipped {
                            (layout.bottom_row, layout.top_row)
                        } else {
                            (layout.top_row, layout.bottom_row)
                        };
                        let (first_heading, second_heading) = match (layout.teams_confirmed, is_flipped) {
                            (true, false) => ("Opponent team", "Your team"),
                            (true, true) => ("Your team", "Opponent team"),
                            (false, false) => ("Other players · team unconfirmed", "Your side · team unconfirmed"),
                            (false, true) => ("Your side · team unconfirmed", "Other players · team unconfirmed"),
                        };
                        let first_cards = first_row
                            .into_iter()
                            .filter_map(render_seat_card)
                            .collect_view();
                        let second_cards = second_row
                            .into_iter()
                            .filter_map(render_seat_card)
                            .collect_view();
                        view! {
                            <div
                                class="board-mp-teams"
                                style="display: flex; flex-direction: column; gap: 0.75rem;"
                            >
                                <div class="board-mp-team-group" style="display: flex; flex-direction: column; gap: 0.4rem;">
                                    <span class="player-role-tag">{first_heading}</span>
                                    <div
                                        class="board-mp-grid"
                                        style="display: grid; grid-template-columns: repeat(auto-fit, minmax(260px, 1fr)); gap: 0.75rem;"
                                    >
                                        {first_cards}
                                    </div>
                                </div>
                                {render_neutral_section()}
                                <div class="board-mp-team-group" style="display: flex; flex-direction: column; gap: 0.4rem;">
                                    <span class="player-role-tag">{second_heading}</span>
                                    <div
                                        class="board-mp-grid"
                                        style="display: grid; grid-template-columns: repeat(auto-fit, minmax(260px, 1fr)); gap: 0.75rem;"
                                    >
                                        {second_cards}
                                    </div>
                                </div>
                            </div>
                        }
                        .into_any()
                    }
                    ReplayMultiplayerKind::Ffa => {
                        let seats = snapshot.with_value(|snap| {
                            seat_ffa_replay(&snap.meta.players, own_idx)
                        });
                        let cards = seats
                            .into_iter()
                            .filter_map(render_seat_card)
                            .collect_view();
                        view! {
                            <div
                                class="board-mp-ffa"
                                style="display: flex; flex-direction: column; gap: 0.75rem;"
                            >
                                {render_neutral_section()}
                                <div
                                    class="board-mp-grid"
                                    style="display: grid; grid-template-columns: repeat(auto-fit, minmax(260px, 1fr)); gap: 0.75rem;"
                                >
                                    {cards}
                                </div>
                            </div>
                        }
                        .into_any()
                    }
                }
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use tb_domain::{
        BoardUnit, MatchMeta, MatchMode, MatchResult, MatchSnapshot, PlayerMeta, PlayerRoundState,
        RoundSnapshot, UnitStatus,
    };

    use super::*;

    fn player(id: &str, name: &str, team: Option<&str>) -> PlayerMeta {
        PlayerMeta {
            id: id.to_owned(),
            name: name.to_owned(),
            team: team.map(str::to_owned),
            mmr: None,
            mmr_delta: None,
            is_ranked: None,
        }
    }

    fn unit(instance_id: &str, unit_id: &str, x: f64, y: f64, position_known: bool) -> BoardUnit {
        BoardUnit {
            item_ids: vec![],
            sell_supply: None,
            instance_id: instance_id.to_owned(),
            unit_id: unit_id.to_owned(),
            level: 1,
            x,
            y,
            position_known,
            orientation: None,
            tech_ids: Vec::new(),
            item_id: None,
            status: UnitStatus::Existing,
        }
    }

    fn snapshot_with(
        mode: MatchMode,
        players: Vec<PlayerMeta>,
        rounds: Vec<RoundSnapshot>,
    ) -> MatchSnapshot {
        MatchSnapshot {
            schema_version: "1".to_owned(),
            meta: MatchMeta {
                file_name: "test.grbr".to_owned(),
                game_version: None,
                catalog_version: None,
                battle_id: None,
                played_at: None,
                map_id: None,
                battle_info: None,
                mode,
                players,
                result: MatchResult {
                    winner_player_ids: Vec::new(),
                    conceded_by: None,
                    settled: false,
                },
                problems: Vec::new(),
                unknown_ids: Vec::new(),
                warnings: Vec::new(),
            },
            rounds,
        }
    }

    #[test]
    fn one_vs_one_is_not_multiplayer() {
        let snap = snapshot_with(
            MatchMode::OneVsOne,
            vec![
                player("p1", "Alice", Some("1")),
                player("p2", "Bob", Some("2")),
            ],
            Vec::new(),
        );
        assert!(!is_multiplayer_replay(&snap));
    }

    #[test]
    fn two_vs_two_and_ffa_are_multiplayer() {
        let snap_2v2 = snapshot_with(
            MatchMode::TwoVsTwo,
            vec![
                player("p1", "A", Some("1")),
                player("p2", "B", Some("2")),
                player("p3", "C", Some("1")),
                player("p4", "D", Some("2")),
            ],
            Vec::new(),
        );
        assert!(is_multiplayer_replay(&snap_2v2));
        assert_eq!(
            replay_multiplayer_kind(&snap_2v2),
            ReplayMultiplayerKind::TwoVsTwo
        );

        let snap_ffa = snapshot_with(
            MatchMode::Ffa,
            vec![
                player("p1", "A", None),
                player("p2", "B", None),
                player("p3", "C", None),
                player("p4", "D", None),
            ],
            Vec::new(),
        );
        assert!(is_multiplayer_replay(&snap_ffa));
        assert_eq!(
            replay_multiplayer_kind(&snap_ffa),
            ReplayMultiplayerKind::Ffa
        );
    }

    #[test]
    fn seat_two_vs_two_respects_known_teams() {
        let players = vec![
            player("p1", "A", Some("1")),
            player("p2", "B", Some("2")),
            player("p3", "C", Some("1")),
            player("p4", "D", Some("2")),
        ];
        let layout = seat_two_vs_two_replay(&players, 2); // p3 is own
        assert!(layout.teams_confirmed);
        assert_eq!(
            layout
                .bottom_row
                .iter()
                .map(|s| (&s.player_id[..], s.relation))
                .collect::<Vec<_>>(),
            vec![
                ("p3", ReplaySeatRelation::Own),
                ("p1", ReplaySeatRelation::Ally)
            ]
        );
        assert_eq!(
            layout
                .top_row
                .iter()
                .map(|s| (&s.player_id[..], s.relation))
                .collect::<Vec<_>>(),
            vec![
                ("p2", ReplaySeatRelation::Opponent),
                ("p4", ReplaySeatRelation::Opponent)
            ]
        );
    }

    #[test]
    fn seat_two_vs_two_never_invents_missing_teams() {
        let players = vec![
            player("p1", "A", None),
            player("p2", "B", None),
            player("p3", "C", None),
            player("p4", "D", None),
        ];
        let layout = seat_two_vs_two_replay(&players, 0);
        assert!(!layout.teams_confirmed);
        assert_eq!(
            layout
                .bottom_row
                .iter()
                .map(|s| (&s.player_id[..], s.relation))
                .collect::<Vec<_>>(),
            vec![("p1", ReplaySeatRelation::Own)]
        );
        assert_eq!(
            layout
                .top_row
                .iter()
                .map(|s| (&s.player_id[..], s.relation))
                .collect::<Vec<_>>(),
            vec![
                ("p2", ReplaySeatRelation::Unknown),
                ("p3", ReplaySeatRelation::Unknown),
                ("p4", ReplaySeatRelation::Unknown),
            ]
        );
    }

    #[test]
    fn seat_ffa_preserves_all_four_seats_independently() {
        let players = vec![
            player("p1", "A", None),
            player("p2", "B", None),
            player("p3", "C", None),
            player("p4", "D", None),
        ];
        let seats = seat_ffa_replay(&players, 1);
        assert_eq!(seats.len(), 4);
        assert_eq!(
            seats
                .iter()
                .map(|s| (&s.player_id[..], s.relation))
                .collect::<Vec<_>>(),
            vec![
                ("p1", ReplaySeatRelation::Opponent),
                ("p2", ReplaySeatRelation::Own),
                ("p3", ReplaySeatRelation::Opponent),
                ("p4", ReplaySeatRelation::Opponent),
            ]
        );
    }

    #[test]
    fn neutral_ai_entries_only_reported_when_present_in_round() {
        let players = vec![
            player("p1", "A", None),
            player("p2", "B", None),
            player("p3", "C", None),
            player("p4", "D", None),
        ];
        let mut round_players = BTreeMap::new();
        round_players.insert(
            "p1".to_owned(),
            PlayerRoundState {
                checkpoint: Default::default(),
                player_id: "p1".to_owned(),
                specialist_id: None,
                active_officer_ids: Vec::new(),
                supply_spent: 0.0,
                checkpoint_supply: None,
                supply_available: None,
                estimated_army_value: 0.0,
                deployments_used: 0,
                reactor_hp: Some(4000),
                unlocked_units: Vec::new(),
                active_spells: Vec::new(),
                tower_upgrades: Vec::new(),
                devices: Vec::new(),
                units: vec![unit("u1", "1001", 0.0, -100.0, true)],
                removed_units: Vec::new(),
                actions: Vec::new(),
            },
        );
        let snap_without_ai = snapshot_with(
            MatchMode::Ffa,
            players.clone(),
            vec![RoundSnapshot {
                round_number: 1,
                players: round_players.clone(),
                outcome: None,
            }],
        );
        assert!(neutral_ai_entries(&snap_without_ai, 0).is_empty());

        round_players.insert(
            "neutral_ai".to_owned(),
            PlayerRoundState {
                checkpoint: Default::default(),
                player_id: "neutral_ai".to_owned(),
                specialist_id: None,
                active_officer_ids: Vec::new(),
                supply_spent: 0.0,
                checkpoint_supply: None,
                supply_available: None,
                estimated_army_value: 0.0,
                deployments_used: 0,
                reactor_hp: None,
                unlocked_units: Vec::new(),
                active_spells: Vec::new(),
                tower_upgrades: Vec::new(),
                devices: Vec::new(),
                units: vec![unit("ai1", "1001", 0.0, 0.0, true)],
                removed_units: Vec::new(),
                actions: Vec::new(),
            },
        );
        let snap_with_ai = snapshot_with(
            MatchMode::Ffa,
            players,
            vec![RoundSnapshot {
                round_number: 1,
                players: round_players,
                outcome: None,
            }],
        );
        let entries = neutral_ai_entries(&snap_with_ai, 0);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, "neutral_ai");
        assert_eq!(entries[0].1.len(), 1);
        assert_eq!(entries[0].1[0].instance_id, "ai1");
    }
}
