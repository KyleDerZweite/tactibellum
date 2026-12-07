//! Live match HUD and compact tactical summary.

use std::collections::BTreeMap;

use leptos::prelude::*;
use tb_analysis::live_calc::is_air_counter_tech;
use tb_domain::live::{LivePhase, LivePlayerInfo, LiveSession, LiveUnitSummary};
use tb_domain::{MatchMode, PatchData};

use crate::counter::{CounterCalculator, TacticalOutput, UnitPortrait};

/// Keep the reactor scale across Live and Counter navigation.
pub fn reactor_hp_peaks(session: Signal<LiveSession>) -> Memo<BTreeMap<String, u32>> {
    let peak_hp = Memo::new(move |previous: Option<&BTreeMap<String, u32>>| {
        session.with(|session| {
            let mut hp = BTreeMap::new();
            for player in &session.players {
                if let Some(current) = player.reactor_hp {
                    let previous = previous
                        .filter(|_| session.phase != LivePhase::Starting)
                        .and_then(|values| values.get(&player.id))
                        .copied()
                        .unwrap_or_default();
                    hp.insert(player.id.clone(), current.max(previous).max(1));
                }
            }
            hp
        })
    });
    Effect::new(move |_| peak_hp.with(|_| ()));
    peak_hp
}

#[component]
pub fn LiveView(
    session: Signal<LiveSession>,
    peak_hp: Memo<BTreeMap<String, u32>>,
    watching: Signal<bool>,
    is_desktop: bool,
    calculator: CounterCalculator,
    on_open_counter: Callback<()>,
) -> impl IntoView {
    view! {
        <section class="live-stage" aria-labelledby="live-heading">
            <div class="live-content">
                <div class="live-page-heading">
                    <h1 class="section-heading" id="live-heading">"Live battle"</h1>
                </div>
                <div class="live-layout">
                    <LiveHud session=session peak_hp=peak_hp watching=watching is_desktop=is_desktop />
                    <TacticalOutput calculator=calculator on_open_counter=on_open_counter />
                </div>
            </div>
        </section>
    }
}

#[component]
fn LiveHud(
    session: Signal<LiveSession>,
    peak_hp: Memo<BTreeMap<String, u32>>,
    watching: Signal<bool>,
    is_desktop: bool,
) -> impl IntoView {
    let has_players = Memo::new(move |_| watching.get() && session.with(|s| !s.players.is_empty()));
    view! {
        <section class="live-card live-hud" aria-label="Live session">
            <div class="live-panel-heading">
                <h2>"Match status"</h2>
                <div class="live-session-status" role="status">
                    {move || {
                        if !is_desktop {
                            return "Live monitoring is available in the desktop app.".to_owned();
                        }
                        if !watching.get() {
                            return "Monitoring paused".to_owned();
                        }
                        session.with(|session| {
                            let phase = match session.phase {
                                LivePhase::Idle => "Waiting for a match",
                                LivePhase::Starting => "Match starting",
                                LivePhase::Deploying => "Deployment",
                                LivePhase::Fighting => "Combat",
                                LivePhase::Finished => "Match finished",
                            };
                            let mode = match session.mode {
                                Some(MatchMode::OneVsOne) => Some("1v1"),
                                Some(MatchMode::TwoVsTwo) => Some("2v2"),
                                Some(MatchMode::Ffa) => Some("Brawl"),
                                _ => None,
                            };
                            let opponent = session.opponent.as_deref().filter(|_| session.players.is_empty());
                            [mode.map(str::to_owned), session.round.map(|round| format!("Round {round}")),
                                Some(phase.to_owned()), opponent.map(|name| format!("vs. {name}"))]
                                .into_iter().flatten().collect::<Vec<_>>().join(" · ")
                        })
                    }}
                </div>
            </div>
            <Show when=move || has_players.get()>
                <div class="live-player-grid">
                    {move || session.with(|session| {
                        let brawl = session.mode == Some(MatchMode::Ffa);
                        session.players.iter().enumerate().map(|(index, player)| {
                            let name = player_name(player, index);
                            let name_for_meter = name.clone();
                            let max_hp = peak_hp.with(|hp| hp.get(&player.id).copied().unwrap_or(1));
                            view! {
                                <div class="live-player" class:live-player-own=player.is_local>
                                    <div class="live-panel-heading">
                                        <strong>{name}</strong>
                                        <span class="mono panel-muted">
                                            {player.mmr.map(|mmr| format!("{mmr} MMR")).unwrap_or_else(|| "MMR unavailable".to_owned())}
                                        </span>
                                    </div>
                                    {match player.reactor_hp {
                                        Some(score) if brawl => view! { <span class="mono">{format!("{score} score")}</span> }.into_any(),
                                        Some(hp) => view! {
                                            <meter min="0" max=max_hp value=hp
                                                aria-label=format!("{name_for_meter} reactor HP")
                                                title="Relative to highest observed reactor HP"></meter>
                                            <span class="mono panel-muted">{format!("{hp} reactor HP")}</span>
                                        }.into_any(),
                                        None => view! { <span class="panel-muted">"Reactor HP unavailable"</span> }.into_any(),
                                    }}
                                </div>
                            }
                        }).collect_view()
                    })}
                </div>
                <ObservedArmies session=session />
                <details class="live-loadouts">
                    <summary>"Equipped unit techs"</summary>
                    <LoadoutComparison session=session />
                </details>
            </Show>
        </section>
    }
}

fn player_name(player: &LivePlayerInfo, index: usize) -> String {
    if player.name.trim().is_empty() {
        format!("Player {}", index + 1)
    } else {
        player.name.clone()
    }
}

#[component]
fn LoadoutComparison(session: Signal<LiveSession>) -> impl IntoView {
    let patch = PatchData::bundled();
    // The open comparison should stay stable while only HP or phase changes.
    let players = Memo::new(move |_| {
        session.with(|session| {
            session
                .players
                .iter()
                .enumerate()
                .map(|(index, player)| {
                    (
                        player_name(player, index),
                        player.is_local,
                        player.equipped_techs.clone(),
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    view! {
        <div class="live-player-grid">
            {move || players.with(|players| players.iter().map(|(name, local, techs)| {
                view! {
                    <div class="live-loadout-player">
                        <h3>{name.clone()}{local.then_some(" (you)")}</h3>
                        {techs.is_empty().then(|| view! { <p class="panel-muted">"Loadout unavailable"</p> })}
                        <dl>
                            {techs.iter().map(|(id, equipped)| {
                                let key = id.to_string();
                                let unit = patch.unit(&key);
                                let unit_name = unit.map_or_else(|| format!("Unknown unit #{id}"), |u| u.name.clone());
                                let mut labels: Vec<_> = equipped.iter().map(|id| {
                                    let tech = patch.tech(&key, &id.to_string());
                                    let key_tech = !local && tech.is_some_and(is_air_counter_tech);
                                    (tech.map_or_else(|| format!("Unknown tech #{id}"), |t| t.name.clone()), key_tech, false)
                                }).collect();
                                if !local && let Some(unit) = unit {
                                    labels.extend(unit.techs.iter().filter(|(id, tech)| {
                                        is_air_counter_tech(tech) && id.parse().is_ok_and(|id| !equipped.contains(&id))
                                    }).map(|(_, tech)| (format!("Missing {}", tech.name), false, true)));
                                }
                                view! {
                                    <dt>{unit_name}</dt>
                                    <dd>
                                        {labels.is_empty().then_some("No equipped techs")}
                                        {labels.into_iter().map(|(label, key_tech, missing)| view! {
                                            <span class:live-tech-key=key_tech class:live-tech-gap=missing>{label}</span>
                                        }).collect_view()}
                                    </dd>
                                }
                            }).collect_view()}
                        </dl>
                    </div>
                }
            }).collect_view())}
        </div>
    }
}

#[component]
fn ObservedArmies(session: Signal<LiveSession>) -> impl IntoView {
    let armies = Memo::new(move |_| {
        session.with(|session| {
            (
                session.last_round_own_units.clone(),
                session.last_round_enemy_units.clone(),
            )
        })
    });
    view! {
        <section class="live-observed">
            <h3>"Last round observed"</h3>
            <div class="live-player-grid">
                {move || armies.with(|(own, enemy)| view! {
                    <ObservedArmy label="My army" squads=own.clone() />
                    <ObservedArmy label="Enemy purchases" squads=enemy.clone() />
                })}
            </div>
        </section>
    }
}

#[component]
fn ObservedArmy(label: &'static str, squads: Vec<LiveUnitSummary>) -> impl IntoView {
    let patch = PatchData::bundled();
    view! {
        <div>
            <h4>{label}</h4>
            {squads.is_empty().then(|| view! { <p class="panel-muted">"No squads observed."</p> })}
            <ul class="live-observed-units">
                {squads.into_iter().map(|squad| {
                    let id = squad.unit_id.to_string();
                    let unit = patch.unit(&id);
                    let name = unit.map_or_else(|| format!("Unknown unit #{id}"), |unit| unit.name.clone());
                    view! {
                        <li>
                            {unit.map(|_| view! { <UnitPortrait id=id /> })}
                            <span>{name}</span>
                            <small class="mono panel-muted">{format!("{} × L{}", squad.count, squad.level)}</small>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </div>
    }
}
