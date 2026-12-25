//! Multiplayer (2v2 and 4-player FFA) live match HUD and tactical mini-boards.

use std::collections::BTreeMap;

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_board::{BOUNDS, TOWER_FOOTPRINT, TOWERS};
use tb_domain::live::{
    LiveBoard, LiveBoardSquad, LivePhase, LivePlayerInfo, LiveRoundSupply, LiveSession,
    LiveSquadSource,
};
use tb_domain::{MatchMode, PatchData, msg};

use crate::board::{abbreviation, project_point};
use crate::components::UnitPortrait;
use crate::i18n::translate;
use crate::player_names::PlayerNames;
use crate::tr;

use super::{adjusted_reactor_hp, player_name, unit_name};

/// Returns `true` when the live session should use the multiplayer layout.
pub(super) fn is_multiplayer(session: &LiveSession) -> bool {
    matches!(session.mode, Some(MatchMode::TwoVsTwo | MatchMode::Ffa)) || session.players.len() > 2
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MultiplayerKind {
    TwoVsTwo,
    Ffa,
}

pub(super) fn multiplayer_kind(session: &LiveSession) -> MultiplayerKind {
    match session.mode {
        Some(MatchMode::TwoVsTwo) => MultiplayerKind::TwoVsTwo,
        Some(MatchMode::Ffa) | Some(MatchMode::Unknown) | None | Some(MatchMode::OneVsOne) => {
            MultiplayerKind::Ffa
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SeatRelation {
    Local,
    Ally,
    Opponent,
    Unknown,
}

impl SeatRelation {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Local => msg!("You"),
            Self::Ally => msg!("Ally"),
            Self::Opponent => msg!("Opponent"),
            Self::Unknown => msg!("Team unknown"),
        }
    }

    pub(super) fn css_class(self) -> &'static str {
        match self {
            Self::Local => "is-local",
            Self::Ally => "is-ally",
            Self::Opponent => "is-opponent",
            Self::Unknown => "is-unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SeatedPlayer {
    pub index: usize,
    pub relation: SeatRelation,
    pub team: Option<u32>,
    pub seat: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TwoVsTwoLayout {
    pub top_row: Vec<SeatedPlayer>,
    pub bottom_row: Vec<SeatedPlayer>,
    pub teams_confirmed: bool,
}

/// Arrange 2v2 players relative to the local player: local + ally on the bottom row,
/// opponents on the top row. Missing team or seat metadata is never invented.
pub(super) fn seat_two_vs_two(players: &[LivePlayerInfo]) -> TwoVsTwoLayout {
    let local_team = players
        .iter()
        .find(|player| player.is_local)
        .and_then(|player| player.team);

    let mut bottom_row = Vec::new();
    let mut top_row = Vec::new();

    for (index, player) in players.iter().enumerate() {
        let relation = if player.is_local {
            SeatRelation::Local
        } else {
            match (local_team, player.team) {
                (Some(lt), Some(pt)) if pt == lt => SeatRelation::Ally,
                (Some(_), Some(_)) => SeatRelation::Opponent,
                _ => SeatRelation::Unknown,
            }
        };

        let seated = SeatedPlayer {
            index,
            relation,
            team: player.team,
            seat: player.seat,
        };

        match relation {
            SeatRelation::Local | SeatRelation::Ally => bottom_row.push(seated),
            SeatRelation::Opponent | SeatRelation::Unknown => top_row.push(seated),
        }
    }

    bottom_row.sort_by_key(|entry| {
        (
            entry.relation != SeatRelation::Local,
            entry.seat.is_none(),
            entry.seat.unwrap_or(u32::MAX),
            entry.index,
        )
    });
    top_row.sort_by_key(|entry| {
        (
            entry.relation == SeatRelation::Unknown,
            entry.team.is_none(),
            entry.team.unwrap_or(u32::MAX),
            entry.seat.is_none(),
            entry.seat.unwrap_or(u32::MAX),
            entry.index,
        )
    });

    let teams_confirmed =
        local_team.is_some() && players.iter().all(|player| player.team.is_some());

    TwoVsTwoLayout {
        top_row,
        bottom_row,
        teams_confirmed,
    }
}

/// Arrange 4-player FFA seats independently with no team/ally grouping.
pub(super) fn seat_ffa(players: &[LivePlayerInfo]) -> Vec<SeatedPlayer> {
    let mut seated: Vec<SeatedPlayer> = players
        .iter()
        .enumerate()
        .map(|(index, player)| SeatedPlayer {
            index,
            relation: if player.is_local {
                SeatRelation::Local
            } else {
                SeatRelation::Opponent
            },
            team: player.team,
            seat: player.seat,
        })
        .collect();

    seated.sort_by_key(|entry| {
        (
            entry.seat.is_none(),
            entry.seat.unwrap_or(u32::MAX),
            entry.relation != SeatRelation::Local,
            entry.index,
        )
    });

    seated
}

/// Split active (non-sold) squads into positioned on-board squads and unplaced squads.
pub(super) fn partition_board_squads(
    board: &LiveBoard,
) -> (Vec<&LiveBoardSquad>, Vec<&LiveBoardSquad>) {
    let mut placed = Vec::new();
    let mut unplaced = Vec::new();
    for squad in &board.squads {
        if squad.sold {
            continue;
        }
        if squad.position.is_some() {
            placed.push(squad);
        } else {
            unplaced.push(squad);
        }
    }
    (placed, unplaced)
}

fn phase_label(phase: LivePhase) -> &'static str {
    match phase {
        LivePhase::Idle => msg!("Idle"),
        LivePhase::Starting => msg!("Starting"),
        LivePhase::Deploying => msg!("Deploying"),
        LivePhase::Fighting => msg!("Fighting"),
        LivePhase::Finished => msg!("Finished"),
    }
}

fn source_label(source: LiveSquadSource) -> &'static str {
    match source {
        LiveSquadSource::Starter => msg!("Starter"),
        LiveSquadSource::Bought => msg!("Bought"),
        LiveSquadSource::Reinforcement => msg!("Drop"),
        LiveSquadSource::Extra => msg!("Extra"),
    }
}

fn latest_supply_text(round_supply: &BTreeMap<u32, LiveRoundSupply>) -> Option<String> {
    let (&round, supply) = round_supply.iter().next_back()?;
    let detail = match (supply.opening, supply.remaining) {
        (Some(opening), Some(remaining)) => tr!("{}/{} supply", remaining, opening),
        (Some(opening), None) => tr!("{} opening supply", opening),
        (None, Some(remaining)) => tr!("{} supply left", remaining),
        (None, None) => return None,
    };
    Some(format!("R{round} · {detail}"))
}

fn squad_label(squad: &LiveBoardSquad) -> String {
    match squad.unit_id {
        Some(id) => unit_name(id),
        None => tr!("Unknown squad #{}", squad.card_index + 1),
    }
}

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(super) is the intended visibility"
)]
pub(super) fn MultiplayerLiveView(
    session: Signal<LiveSession>,
    player_names: PlayerNames,
    peak_hp: Memo<BTreeMap<String, u32>>,
    watching: Signal<bool>,
) -> impl IntoView {
    let kind = Memo::new(move |_| session.with(multiplayer_kind));

    view! {
        <section class="live-mp-stage" aria-label=tr!("Multiplayer live match")>
            <header class="live-card live-mp-header">
                <div class="live-mp-header-main">
                    <span class="live-mp-mode-badge mono">
                        {move || match kind.get() {
                            MultiplayerKind::TwoVsTwo => tr!("2v2 Live"),
                            MultiplayerKind::Ffa => tr!("4-Player FFA Live"),
                        }}
                    </span>
                    <span class="mono panel-muted">
                        {move || session.with(|s| {
                            let round = s.round.map_or_else(|| tr!("Round n/a").to_owned(), |r| tr!("Round {}", r));
                            format!("{round} · {}", translate(phase_label(s.phase)))
                        })}
                    </span>
                    <Show when=move || !watching.get()>
                        <span class="live-mp-unknown-pill">{tr!("Watcher paused")}</span>
                    </Show>
                </div>
                <p class="live-mp-note panel-muted">
                    {tr!("Mechcore duel checks and counter previews require a 1v1 board.")}
                </p>
            </header>

            {move || session.with(|s| {
                if s.players.is_empty() {
                    return view! {
                        <div class="live-card live-mp-empty">
                            <p class="panel-muted">{tr!("Waiting for multiplayer seats and board telemetry…")}</p>
                        </div>
                    }.into_any();
                }

                match multiplayer_kind(s) {
                    MultiplayerKind::TwoVsTwo => render_two_vs_two(s, player_names, peak_hp).into_any(),
                    MultiplayerKind::Ffa => render_ffa(s, player_names, peak_hp).into_any(),
                }
            })}
        </section>
    }
}

fn render_two_vs_two(
    session: &LiveSession,
    player_names: PlayerNames,
    peak_hp: Memo<BTreeMap<String, u32>>,
) -> impl IntoView + use<> {
    let layout = seat_two_vs_two(&session.players);
    let top_heading = if layout.teams_confirmed {
        tr!("Opponent team")
    } else {
        tr!("Other players · team unconfirmed")
    };
    let bottom_heading = if layout.teams_confirmed {
        tr!("Your team")
    } else {
        tr!("Your side · team unconfirmed")
    };

    let top_cards = layout
        .top_row
        .into_iter()
        .map(|seated| render_player_board_card(session, &seated, false, player_names, peak_hp))
        .collect_view();
    let bottom_cards = layout
        .bottom_row
        .into_iter()
        .map(|seated| render_player_board_card(session, &seated, false, player_names, peak_hp))
        .collect_view();

    view! {
        <div class="live-mp-2v2">
            <section class="live-mp-team-group" aria-label=top_heading>
                <div class="live-mp-group-heading">
                    <h2>{top_heading}</h2>
                </div>
                <div class="live-mp-grid">{top_cards}</div>
            </section>
            <section class="live-mp-team-group" aria-label=bottom_heading>
                <div class="live-mp-group-heading">
                    <h2>{bottom_heading}</h2>
                </div>
                <div class="live-mp-grid">{bottom_cards}</div>
            </section>
        </div>
    }
}

fn render_ffa(
    session: &LiveSession,
    player_names: PlayerNames,
    peak_hp: Memo<BTreeMap<String, u32>>,
) -> impl IntoView + use<> {
    let seated = seat_ffa(&session.players);
    let cards = seated
        .into_iter()
        .map(|entry| render_player_board_card(session, &entry, true, player_names, peak_hp))
        .collect_view();

    view! {
        <div class="live-mp-ffa">
            <div class="live-mp-grid live-mp-ffa-grid">{cards}</div>
            {render_center_ai_board(&session.center_board, session.round.unwrap_or(1))}
        </div>
    }
}

fn render_player_board_card(
    session: &LiveSession,
    seated: &SeatedPlayer,
    is_ffa: bool,
    player_names: PlayerNames,
    peak_hp: Memo<BTreeMap<String, u32>>,
) -> impl IntoView + use<> {
    let player = &session.players[seated.index];
    let name = player_name(player, seated.index, player_names);
    let max_hp = peak_hp.with(|hp| hp.get(&player.id).copied().unwrap_or(1));
    let (placed, unplaced) = partition_board_squads(&player.board);
    let active_count = placed.len() + unplaced.len();
    let seat_badge = seated
        .seat
        .map_or_else(|| tr!("Seat ?").to_owned(), |seat| tr!("Seat {}", seat + 1));
    let team_badge = (!is_ffa).then(|| {
        seated
            .team
            .map_or_else(|| tr!("Team ?").to_owned(), |team| tr!("Team {}", team))
    });
    let supply_text = latest_supply_text(&player.round_supply);
    let relation_class = seated.relation.css_class();
    let card_class = format!("live-card live-mp-board-card {relation_class}");

    view! {
        <article class=card_class aria-label=tr!("{} tactical board", &name)>
            <header class="live-mp-card-head">
                <div class="live-mp-player-ident">
                    <strong class="live-mp-player-name">{name.clone()}</strong>
                    <span class=format!("live-mp-role-badge {relation_class}")>
                        {translate(seated.relation.label())}
                    </span>
                    <span class="live-mp-meta-chip mono" class:is-unknown=seated.seat.is_none()>
                        {seat_badge}
                    </span>
                    {team_badge.map(|label| view! {
                        <span class="live-mp-meta-chip mono" class:is-unknown=seated.team.is_none()>
                            {label}
                        </span>
                    })}
                </div>
                <span class="mono panel-muted live-mp-mmr">
                    {player.mmr.map_or_else(|| tr!("MMR n/a").to_owned(), |mmr| format!("{mmr} MMR"))}
                </span>
            </header>

            <div class="live-mp-vitals">
                <div class="live-mp-hp">
                    {render_player_hp(player, &name, max_hp, is_ffa)}
                </div>
                <div class="live-mp-supply mono">
                    {supply_text.map_or_else(
                        || view! { <span class="panel-muted">{tr!("Supply unavailable")}</span> }.into_any(),
                        |text| view! { <span>{text}</span> }.into_any(),
                    )}
                </div>
            </div>

            {render_mini_board_svg(&placed, &player.board, session.round.unwrap_or(1), relation_class, &tr!("{} mini board", &name))}

            <footer class="live-mp-card-foot">
                <div class="live-mp-foot-summary mono panel-muted">
                    <span>{tr!("{} active", active_count)}</span>
                    <span>{tr!("{} placed", placed.len())}</span>
                    <span>{tr!("{} unplaced", unplaced.len())}</span>
                </div>
                {render_unplaced_squads(&unplaced)}
            </footer>
        </article>
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PlayerHpDisplay {
    FfaScore(u32),
    TeamHp { value: u32, estimated: bool },
    Unavailable,
}

pub(super) fn player_hp_display(player: &LivePlayerInfo, is_ffa: bool) -> PlayerHpDisplay {
    match (
        player.unadjusted_reactor_hp,
        player.reactor_hp.or(player.starting_reactor_hp),
    ) {
        (_, Some(score)) if is_ffa => PlayerHpDisplay::FfaScore(score),
        (Some(base), None) if !is_ffa => PlayerHpDisplay::TeamHp {
            value: adjusted_reactor_hp(base, 0),
            estimated: true,
        },
        (_, Some(hp)) if !is_ffa => PlayerHpDisplay::TeamHp {
            value: hp,
            estimated: false,
        },
        _ => PlayerHpDisplay::Unavailable,
    }
}

pub(super) fn hp_label_text(display: PlayerHpDisplay, is_ffa: bool) -> String {
    match display {
        PlayerHpDisplay::FfaScore(score) => tr!("{} score", score),
        PlayerHpDisplay::TeamHp {
            value,
            estimated: true,
        } => tr!("{} est. team HP", value),
        PlayerHpDisplay::TeamHp {
            value,
            estimated: false,
        } => tr!("{} team HP", value),
        PlayerHpDisplay::Unavailable => {
            if is_ffa {
                tr!("Score unavailable").to_owned()
            } else {
                tr!("Team HP unavailable").to_owned()
            }
        }
    }
}

fn render_player_hp(
    player: &LivePlayerInfo,
    name: &str,
    max_hp: u32,
    is_ffa: bool,
) -> impl IntoView + use<> {
    let display = player_hp_display(player, is_ffa);
    let label = hp_label_text(display, is_ffa);
    match display {
        PlayerHpDisplay::FfaScore(_) => view! { <span class="mono">{label}</span> }.into_any(),
        PlayerHpDisplay::TeamHp { value, estimated } => {
            let aria_label = if estimated {
                tr!("{} estimated team HP", name)
            } else {
                tr!("{} team HP", name)
            };
            view! {
                <meter
                    min="0"
                    max=max_hp.max(value).max(1)
                    value=value
                    aria-label=aria_label
                ></meter>
                <span class="mono panel-muted">{label}</span>
            }
            .into_any()
        }
        PlayerHpDisplay::Unavailable => {
            view! { <span class="panel-muted">{label}</span> }.into_any()
        }
    }
}

fn render_center_ai_board(center_board: &LiveBoard, round: u32) -> impl IntoView + use<> {
    let (placed, unplaced) = partition_board_squads(center_board);
    let empty = placed.is_empty() && unplaced.is_empty();

    view! {
        <section class="live-card live-mp-center-card" aria-label=tr!("Central AI area")>
            <header class="live-mp-card-head">
                <div class="live-mp-player-ident">
                    <strong class="live-mp-player-name">{tr!("Central AI Arena")}</strong>
                    <span class="live-mp-role-badge is-neutral">{tr!("Neutral / AI")}</span>
                </div>
                <span class="mono panel-muted">
                    {if empty {
                        tr!("No AI units observed").to_owned()
                    } else {
                        tr!("{} placed · {} unplaced", placed.len(), unplaced.len())
                    }}
                </span>
            </header>

            {if empty {
                view! {
                    <div class="live-mp-center-empty">
                        <p class="panel-muted">
                            {tr!("No central AI squads reported yet. Unknown AI waves are not estimated.")}
                        </p>
                    </div>
                }.into_any()
            } else {
                view! {
                    {render_mini_board_svg(&placed, center_board, round, "is-neutral", tr!("Central AI mini board"))}
                    {render_unplaced_squads(&unplaced)}
                }.into_any()
            }}
        </section>
    }
}

fn render_mini_board_svg(
    placed: &[&LiveBoardSquad],
    board: &LiveBoard,
    round: u32,
    tone_class: &str,
    aria_label: &str,
) -> impl IntoView + use<> {
    let w = BOUNDS.width;
    let h = BOUNDS.height;
    let view_box = format!("0 0 {w} {h}");
    let mid_y = h / 2.0;

    let v_lines = (1..18)
        .map(|i| {
            let x = (i as f64) * 40.0;
            view! { <line class="live-mp-grid-line" x1=x y1="0" x2=x y2=h /> }
        })
        .collect_view();
    let h_lines = (1..15)
        .map(|i| {
            let y = (i as f64) * 40.0;
            view! { <line class="live-mp-grid-line" x1="0" y1=y x2=w y2=y /> }
        })
        .collect_view();

    let towers = TOWERS
        .iter()
        .map(|tower| {
            let (tx, ty) = project_point(tower.at.x, tower.at.y, false);
            let tw = TOWER_FOOTPRINT;
            view! {
                <rect
                    class="live-mp-tower"
                    x=tx - tw / 2.0
                    y=ty - tw / 2.0
                    width=tw
                    height=tw
                    rx="3"
                />
            }
        })
        .collect_view();

    let mut markers = Vec::new();
    for device in &board.contraptions {
        let (variant, short, radius) = match device.id {
            10001 => ("shield", tr!("SHIELD"), Some(70.0)),
            20001 => ("missile", tr!("MISSILE"), Some(120.0)),
            30001 => ("interceptor", tr!("INTERCEPT"), Some(150.0)),
            _ => ("device", tr!("DEVICE"), None),
        };
        for at in &device.positions {
            markers.push((*at, variant, short, radius, None::<String>));
        }
    }
    for skill in board.commander_skills.get(&round).into_iter().flatten() {
        let label = tr!("Commander skill slot {}", skill.skill_index);
        for at in &skill.positions {
            markers.push((*at, "skill", tr!("SKILL"), None, Some(label.clone())));
        }
    }
    let marker_nodes = markers
        .into_iter()
        .map(|(at, variant, short, radius, label)| {
            let (cx, cy) = project_point(f64::from(at.x), f64::from(at.y), false);
            let tooltip = label.unwrap_or_else(|| short.to_owned());
            view! {
                <g class=format!("live-mp-marker live-mp-marker-{variant}")>
                    {leptos::svg::title().child(tooltip)}
                    {radius.map(|radius| view! {
                        <circle class="live-mp-marker-area" cx=cx cy=cy r=radius />
                    })}
                    <circle class="live-mp-marker-token" cx=cx cy=cy r="10" />
                    <text x=cx y=cy + 2.0>{short}</text>
                </g>
            }
        })
        .collect_view();

    let patch = PatchData::bundled();
    let tokens = placed
        .iter()
        .filter_map(|squad| {
            let pos = squad.position?;
            let (cx, cy) = project_point(f64::from(pos.x), f64::from(pos.y), false);
            let token_w = 54.0;
            let token_h = 40.0;
            let left = (cx - token_w / 2.0).clamp(2.0, w - token_w - 2.0);
            let top = (cy - token_h / 2.0).clamp(2.0, h - token_h - 2.0);
            let label = squad_label(squad);
            let tooltip = format!(
                "{label} · L{} · ({}, {}) · {}",
                squad.level,
                pos.x,
                pos.y,
                translate(source_label(squad.source))
            );
            let has_art = squad
                .unit_id
                .is_some_and(|id| patch.unit(&id.to_string()).is_some());
            let unit_id = squad.unit_id;
            let is_unknown = unit_id.is_none();

            let face = if let Some(id) = unit_id && has_art {
                let icon_size = 34.0;
                let ix = left + (token_w - icon_size) / 2.0;
                let iy = top + (token_h - icon_size) / 2.0;
                view! {
                    <svg x=ix y=iy width=icon_size height=icon_size viewBox="0 0 100 100" overflow="hidden">
                        <image
                            href=format!("art/units/{id}.webp")
                            x="-10"
                            y="-10"
                            width="120"
                            height="120"
                            preserveAspectRatio="xMidYMid slice"
                        />
                    </svg>
                }.into_any()
            } else {
                let text = if is_unknown {
                    "?".to_owned()
                } else {
                    abbreviation(&label)
                };
                view! {
                    <text
                        class="live-mp-token-abbr"
                        x=left + token_w / 2.0
                        y=top + token_h / 2.0 + 5.0
                    >
                        {text}
                    </text>
                }.into_any()
            };

            Some(view! {
                <g class=format!("live-mp-token {tone_class}") class:is-unknown=is_unknown>
                    {leptos::svg::title().child(tooltip)}
                    <rect class="live-mp-token-bg" x=left y=top width=token_w height=token_h rx="4" />
                    {face}
                    <g class="live-mp-lvl">
                        <rect x=left + token_w - 22.0 y=top - 2.0 width="24" height="14" rx="3" />
                        <text x=left + token_w - 10.0 y=top + 9.0>{format!("L{}", squad.level)}</text>
                    </g>
                </g>
            })
        })
        .collect_view();

    let empty = placed.is_empty();

    view! {
        <div class="live-mp-board-wrap">
            <svg
                class="live-mp-board-svg"
                viewBox=view_box
                role="img"
                aria-label=aria_label.to_owned()
            >
                <rect class="live-mp-board-bg" x="0" y="0" width=w height=h rx="8" />
                {v_lines}
                {h_lines}
                <line class="live-mp-centerline" x1="0" y1=mid_y x2=w y2=mid_y />
                {towers}
                {marker_nodes}
                {tokens}
                {empty.then(|| view! {
                    <text class="live-mp-empty-label" x=w / 2.0 y=h / 2.0 + 6.0>
                        {tr!("No positioned squads")}
                    </text>
                })}
            </svg>
        </div>
    }
}

fn render_unplaced_squads(unplaced: &[&LiveBoardSquad]) -> impl IntoView + use<> {
    if unplaced.is_empty() {
        return view! { <div class="live-mp-unplaced-empty panel-muted">{tr!("No unplaced squads")}</div> }
            .into_any();
    }

    let chips = unplaced
        .iter()
        .map(|squad| {
            let label = squad_label(squad);
            let is_unknown = squad.unit_id.is_none();
            view! {
                <span class="live-mp-unplaced-chip" class:is-unknown=is_unknown>
                    {squad.unit_id.map(|id| view! { <UnitPortrait id=id.to_string() /> })}
                    <span class="live-mp-unplaced-name">{label}</span>
                    <span class="mono panel-muted">{format!("L{}", squad.level)}</span>
                </span>
            }
        })
        .collect_view();

    view! {
        <div class="live-mp-unplaced" aria-label=tr!("Unplaced squads")>
            <span class="live-mp-unplaced-label panel-muted">{tr!("Unplaced")}</span>
            <div class="live-mp-unplaced-chips">{chips}</div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tb_domain::live::LivePosition;

    fn player(id: &str, is_local: bool, team: Option<u32>, seat: Option<u32>) -> LivePlayerInfo {
        LivePlayerInfo {
            id: id.to_owned(),
            name: id.to_owned(),
            is_local,
            team,
            seat,
            ..Default::default()
        }
    }

    fn squad(
        card_index: u32,
        unit_id: Option<u32>,
        pos: Option<(i32, i32)>,
        sold: bool,
    ) -> LiveBoardSquad {
        LiveBoardSquad {
            card_index,
            unit_id,
            level: 1,
            position: pos.map(|(x, y)| LivePosition { x, y }),
            direction: 0,
            source: LiveSquadSource::Bought,
            round: 1,
            equipment: Vec::new(),
            sold,
        }
    }

    #[test]
    fn detects_multiplayer_modes_and_preserves_duels() {
        let mut session = LiveSession::default();
        assert!(!is_multiplayer(&session));

        session.mode = Some(MatchMode::OneVsOne);
        session.players = vec![
            player("a", true, Some(0), Some(0)),
            player("b", false, Some(1), Some(1)),
        ];
        assert!(!is_multiplayer(&session));

        session.mode = Some(MatchMode::TwoVsTwo);
        assert!(is_multiplayer(&session));
        assert_eq!(multiplayer_kind(&session), MultiplayerKind::TwoVsTwo);

        session.mode = Some(MatchMode::Ffa);
        assert!(is_multiplayer(&session));
        assert_eq!(multiplayer_kind(&session), MultiplayerKind::Ffa);

        session.mode = None;
        session.players.push(player("c", false, None, Some(2)));
        assert!(is_multiplayer(&session));
        assert_eq!(multiplayer_kind(&session), MultiplayerKind::Ffa);
    }

    #[test]
    fn seats_two_vs_two_relative_to_local_player() {
        let players = vec![
            player("opp-b", false, Some(1), Some(3)),
            player("ally", false, Some(0), Some(1)),
            player("opp-a", false, Some(1), Some(2)),
            player("me", true, Some(0), Some(0)),
        ];

        let layout = seat_two_vs_two(&players);
        assert!(layout.teams_confirmed);

        assert_eq!(layout.bottom_row.len(), 2);
        assert_eq!(layout.bottom_row[0].index, 3);
        assert_eq!(layout.bottom_row[0].relation, SeatRelation::Local);
        assert_eq!(layout.bottom_row[1].index, 1);
        assert_eq!(layout.bottom_row[1].relation, SeatRelation::Ally);

        assert_eq!(layout.top_row.len(), 2);
        assert_eq!(layout.top_row[0].index, 2);
        assert_eq!(layout.top_row[0].relation, SeatRelation::Opponent);
        assert_eq!(layout.top_row[1].index, 0);
        assert_eq!(layout.top_row[1].relation, SeatRelation::Opponent);
    }

    #[test]
    fn two_vs_two_marks_unknown_teams_without_inventing_allies() {
        let players = vec![
            player("me", true, None, Some(0)),
            player("p2", false, None, Some(1)),
            player("p3", false, Some(1), Some(2)),
            player("p4", false, None, None),
        ];

        let layout = seat_two_vs_two(&players);
        assert!(!layout.teams_confirmed);
        assert_eq!(layout.bottom_row.len(), 1);
        assert_eq!(layout.bottom_row[0].relation, SeatRelation::Local);
        assert_eq!(layout.top_row.len(), 3);
        assert!(
            layout
                .top_row
                .iter()
                .all(|entry| entry.relation == SeatRelation::Unknown)
        );
    }

    #[test]
    fn seats_ffa_independently_by_seat_order() {
        let players = vec![
            player("p3", false, None, Some(2)),
            player("me", true, None, Some(1)),
            player("p4", false, None, None),
            player("p1", false, None, Some(0)),
        ];

        let seated = seat_ffa(&players);
        assert_eq!(seated.len(), 4);
        assert_eq!(seated[0].index, 3);
        assert_eq!(seated[0].relation, SeatRelation::Opponent);
        assert_eq!(seated[1].index, 1);
        assert_eq!(seated[1].relation, SeatRelation::Local);
        assert_eq!(seated[2].index, 0);
        assert_eq!(seated[2].relation, SeatRelation::Opponent);
        assert_eq!(seated[3].index, 2);
        assert_eq!(seated[3].seat, None);
        assert_eq!(seated[3].relation, SeatRelation::Opponent);
    }

    #[test]
    fn partitions_placed_unplaced_and_skips_sold_squads() {
        let board = LiveBoard {
            squads: vec![
                squad(0, Some(101), Some((0, -100)), false),
                squad(1, None, None, false),
                squad(2, Some(102), Some((40, -120)), true),
                squad(3, Some(103), None, false),
            ],
            ..Default::default()
        };

        let (placed, unplaced) = partition_board_squads(&board);
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].card_index, 0);
        assert_eq!(unplaced.len(), 2);
        assert_eq!(unplaced[0].card_index, 1);
        assert_eq!(unplaced[0].unit_id, None);
        assert_eq!(unplaced[1].card_index, 3);
    }

    #[test]
    fn labels_shared_two_vs_two_team_hp_and_estimated_hp() {
        let mut estimated_a = player("a", true, Some(1), Some(0));
        estimated_a.unadjusted_reactor_hp = Some(5440);
        let mut estimated_b = player("b", false, Some(1), Some(1));
        estimated_b.unadjusted_reactor_hp = Some(5440);

        let disp_a = player_hp_display(&estimated_a, false);
        let disp_b = player_hp_display(&estimated_b, false);
        assert_eq!(disp_a, disp_b);
        assert_eq!(
            disp_a,
            PlayerHpDisplay::TeamHp {
                value: 5440,
                estimated: true,
            }
        );
        assert_eq!(hp_label_text(disp_a, false), "5440 est. team HP");

        let mut confirmed = player("c", false, Some(2), Some(2));
        confirmed.reactor_hp = Some(6140);
        let disp_c = player_hp_display(&confirmed, false);
        assert_eq!(
            disp_c,
            PlayerHpDisplay::TeamHp {
                value: 6140,
                estimated: false,
            }
        );
        assert_eq!(hp_label_text(disp_c, false), "6140 team HP");

        let empty = player("d", false, Some(2), Some(3));
        assert_eq!(
            hp_label_text(player_hp_display(&empty, false), false),
            "Team HP unavailable"
        );
        assert_eq!(
            hp_label_text(player_hp_display(&empty, true), true),
            "Score unavailable"
        );
    }
}
