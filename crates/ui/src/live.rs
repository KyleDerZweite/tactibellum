//! Live match status and standalone counter calculator.

use std::collections::BTreeMap;

use leptos::prelude::*;
use tb_analysis::CounterAction;
use tb_analysis::armory::roster;
use tb_analysis::counters::MAX_SQUADS;
use tb_analysis::live_calc::{
    LiveArmy, LiveEvaluation, LiveLoadout, SIM_SQUADS_PER_SIDE, UnitId, evaluate_live_calculator,
    is_air_counter_tech,
};
use tb_domain::catalog::UnitReferenceData;
use tb_domain::live::{LivePhase, LivePlayerInfo, LiveSession, LiveUnitSummary};
use tb_domain::{MatchMode, PatchData};

use crate::viewmodel::HangarLoadout;

pub type CalculatorArmy = BTreeMap<(UnitId, u8), u32>;

#[component]
pub fn LiveView(
    session: Signal<LiveSession>,
    watching: Signal<bool>,
    is_desktop: bool,
    hangar: ReadSignal<HangarLoadout>,
    enemy: RwSignal<CalculatorArmy>,
    own: RwSignal<CalculatorArmy>,
) -> impl IntoView {
    // Match status can change without altering either loadout. Keep the simulation independent
    // of reactor damage and phase updates.
    let loadouts = Memo::new(move |_| {
        session.with(|session| {
            let from_player = |player: &LivePlayerInfo| {
                (!player.equipped_techs.is_empty()).then(|| player.equipped_techs.clone())
            };
            let local = session.players.iter().find(|player| player.is_local);
            let opponent = local
                .filter(|_| session.players.len() == 2)
                .and_then(|_| session.players.iter().find(|player| !player.is_local));
            (
                opponent.and_then(from_player),
                local.and_then(from_player).or_else(|| {
                    hangar.with(|hangar| {
                        let map: LiveLoadout = hangar
                            .iter()
                            .filter_map(|(id, techs)| {
                                Some((
                                    id.parse().ok()?,
                                    techs.iter().filter_map(|t| t.parse().ok()).collect(),
                                ))
                            })
                            .collect();
                        (!map.is_empty()).then_some(map)
                    })
                }),
            )
        })
    });
    let evaluate = Memo::new(move |_| {
        let as_entries = |army: &CalculatorArmy| -> LiveArmy {
            army.iter()
                .map(|(&(id, level), &count)| (id, count, level))
                .collect()
        };
        let enemy = enemy.with(as_entries);
        let own = own.with(as_entries);
        loadouts.with(|(enemy_loadout, own_loadout)| {
            evaluate_live_calculator(&enemy, &own, enemy_loadout.as_ref(), own_loadout.as_ref())
        })
    });
    let skipped_unknown = move || {
        let patch = PatchData::bundled();
        [enemy, own].iter().any(|army| {
            army.with(|army| {
                army.keys()
                    .any(|(id, _)| patch.unit(&id.to_string()).is_none())
            })
        })
    };
    view! {
        <section class="live-stage" aria-labelledby="live-heading">
            <LiveHud session=session watching=watching is_desktop=is_desktop own=own enemy=enemy />
            <div class="live-calculator">
                <h1 class="section-heading" id="live-heading">"Live counter calculator"</h1>
                <div class="live-calculator-grid">
                    <ArmyBuilder label="Enemy army" army=enemy />
                    <ArmyBuilder label="My army" army=own />
                    <TacticalOutput evaluation=evaluate has_enemy=Signal::derive(move || !enemy.with(BTreeMap::is_empty)) />
                </div>
                {move || skipped_unknown().then(|| view! {
                    <p class="panel-muted">"The estimate omits squads with unknown catalog IDs."</p>
                })}
            </div>
        </section>
    }
}

fn last_round_army(summaries: &[LiveUnitSummary]) -> CalculatorArmy {
    summaries
        .iter()
        .filter(|squad| squad.count > 0)
        .map(|squad| ((squad.unit_id, squad.level.clamp(1, 9) as u8), squad.count))
        .collect()
}

#[component]
fn LiveHud(
    session: Signal<LiveSession>,
    watching: Signal<bool>,
    is_desktop: bool,
    own: RwSignal<CalculatorArmy>,
    enemy: RwSignal<CalculatorArmy>,
) -> impl IntoView {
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
    let has_players = Memo::new(move |_| watching.get() && session.with(|s| !s.players.is_empty()));
    let has_last_round = move || {
        watching.get()
            && session.with(|s| {
                !s.last_round_enemy_units.is_empty() || !s.last_round_own_units.is_empty()
            })
    };
    let load_last_round = move |_| {
        let (last_own, last_enemy) = session.with_untracked(|session| {
            (
                last_round_army(&session.last_round_own_units),
                last_round_army(&session.last_round_enemy_units),
            )
        });
        own.set(last_own);
        enemy.set(last_enemy);
    };
    view! {
        <section class="live-card live-hud" aria-label="Live session">
            <div class="live-panel-heading">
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
                <Show when=has_last_round>
                    <button class="btn-primary" type="button"
                        title="Replace both armies with squads observed in the last round"
                        on:click=load_last_round>"Load Last Round"</button>
                </Show>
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
                <details class="live-loadouts">
                    <summary>"Unit modifications"</summary>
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

fn add_squad(army: &mut CalculatorArmy, id: UnitId, level: u8) {
    if unit_count(army, id) < MAX_SQUADS {
        *army.entry((id, level)).or_default() += 1;
    }
}

fn unit_count(army: &CalculatorArmy, id: UnitId) -> u32 {
    army.range((id, 1)..=(id, 9)).map(|(_, count)| count).sum()
}

#[component]
fn ArmyBuilder(label: &'static str, army: RwSignal<CalculatorArmy>) -> impl IntoView {
    let patch = PatchData::bundled();
    let mut units: Vec<_> = roster(patch, UnitReferenceData::bundled())
        .into_iter()
        .filter_map(|entry| {
            Some((
                entry.unit.id.parse::<UnitId>().ok()?,
                entry.unit.name.as_str(),
            ))
        })
        .collect();
    units.sort_by_key(|(_, name)| *name);
    let units = StoredValue::new(units);
    let query = RwSignal::new(String::new());
    let picked = RwSignal::new(None::<UnitId>);
    let level = RwSignal::new(1u8);
    let matches = Memo::new(move |_| {
        let text = query.get().trim().to_lowercase();
        units.with_value(|units| {
            units
                .iter()
                .copied()
                .filter(|(_, name)| name.to_lowercase().contains(&text))
                .collect::<Vec<_>>()
        })
    });
    let selected = Memo::new(move |_| {
        matches.with(|matches| {
            let picked = picked.get();
            picked
                .filter(|id| matches.iter().any(|(candidate, _)| candidate == id))
                .or_else(|| matches.first().map(|(id, _)| *id))
        })
    });
    let can_add = move || {
        selected
            .get()
            .is_some_and(|id| army.with(|army| unit_count(army, id) < MAX_SQUADS))
    };
    let search_label = format!("Search {label}");
    let unit_label = format!("Unit for {label}");
    let level_label = format!("Level for {label}");
    view! {
        <section class="live-card live-panel" aria-label=label>
            <div class="live-panel-heading">
                <h2>{label}</h2>
                <button class="live-control" type="button" aria-label=format!("Clear {label}")
                    disabled=move || army.with(BTreeMap::is_empty)
                    on:click=move |_| army.update(BTreeMap::clear)>"Clear"</button>
            </div>
            <form class="live-picker" on:submit=move |ev| {
                ev.prevent_default();
                if let Some(id) = selected.get_untracked() {
                    army.update(|army| add_squad(army, id, level.get_untracked()));
                }
            }>
                <input type="search" aria-label=search_label placeholder="Search units"
                    on:input=move |ev| {
                        picked.set(None);
                        query.set(event_target_value(&ev));
                    } />
                <div class="live-picker-controls">
                    <select aria-label=unit_label disabled=move || selected.get().is_none()
                        on:change=move |ev| picked.set(event_target_value(&ev).parse().ok())>
                        {move || matches.with(|items| {
                            if items.is_empty() {
                                return view! { <option>"No matching units"</option> }.into_any();
                            }
                            items.iter().map(|&(id, name)| view! {
                                <option value=id prop:selected=move || selected.get() == Some(id)>{name}</option>
                            }).collect_view().into_any()
                        })}
                    </select>
                    <select aria-label=level_label on:change=move |ev| {
                        if let Ok(value) = event_target_value(&ev).parse() {
                            level.set(value);
                        }
                    }>
                        {(1..=9).map(|level| view! { <option value=level>{format!("Lv {level}")}</option> }).collect_view()}
                    </select>
                    <button class="btn-primary" type="submit" disabled=move || !can_add()>"Add"</button>
                </div>
            </form>
            <p class="panel-muted live-empty-army" hidden=move || !army.with(BTreeMap::is_empty)>"No squads added."</p>
            <ul class="live-army-list">
                <For each=move || army.with(|army| army.keys().copied().collect::<Vec<_>>())
                    key=|key| *key
                    children=move |key @ (id, level)| {
                        let name = patch.unit(&id.to_string()).map_or_else(|| format!("Unknown unit #{id}"), |unit| unit.name.clone());
                        let label = format!("{name}, level {level}, {label}");
                        let count = Memo::new(move |_| army.with(|army| army.get(&key).copied().unwrap_or(0)));
                        view! {
                            <li>
                                <span class="live-army-name">{name}<small class="mono panel-muted">{format!("Lv {level}")}</small></span>
                                <div class="live-count-controls">
                                    <button type="button" class="live-control" aria-label=format!("Remove one {label}")
                                        on:click=move |_| army.update(|army| {
                                            if let Some(count) = army.get_mut(&key) {
                                                *count -= 1;
                                                if *count == 0 {
                                                    army.remove(&key);
                                                }
                                            }
                                        })>"−"</button>
                                    <span class="mono" aria-live="polite">{move || count.get()}</span>
                                    <button type="button" class="live-control" aria-label=format!("Add one {label}")
                                        disabled=move || army.with(|army| unit_count(army, id) >= MAX_SQUADS)
                                        on:click=move |_| army.update(|army| add_squad(army, id, level))>"+"</button>
                                </div>
                            </li>
                        }
                    }
                />
            </ul>
        </section>
    }
}

#[component]
fn TacticalOutput(evaluation: Memo<LiveEvaluation>, has_enemy: Signal<bool>) -> impl IntoView {
    view! {
        <section class="live-card live-panel live-output" aria-label="Tactical analysis">
            <h2>"Tactical analysis"</h2>
            <div>
                {move || evaluation.with(|result| {
                    let estimate = if let (Some(probability), Some(value_diff)) = (result.round_win_prob, result.sim_value_diff) {
                        let percentage = probability * 100.0;
                        let winner = match result.sim_winner {
                            Some(0) => "Your army wins",
                            Some(_) => "Enemy army wins",
                            None => "Fight unresolved",
                        };
                        view! {
                            <div class="live-panel-heading">
                                <h3>"Round win probability"</h3>
                                <strong class="mono live-probability">{format!("{percentage:.0}%")}</strong>
                            </div>
                            <meter min="0" max="1" value=probability aria-label="Round win probability"></meter>
                            <p>{format!("Battle sim · {winner} · {value_diff:+.0} surviving value")}</p>
                            <p class="panel-muted">"Estimate uses base stats and default formations."</p>
                        }.into_any()
                    } else {
                        let hint = if result.simulation_over_limit {
                            format!("Estimate supports up to {SIM_SQUADS_PER_SIDE} squads per army.")
                        } else {
                            "Add supported squads to both armies for a round estimate.".to_owned()
                        };
                        view! { <p class="panel-muted">{hint}</p> }.into_any()
                    };
                    view! {
                        <div class="live-estimate" role="status">{estimate}</div>
                        {(!result.enemy_techs.is_empty()).then(|| view! {
                            <ul class="live-tech-notes">
                                {result.enemy_techs.iter().map(|tech| view! {
                                    <li class:live-tech-gap=!tech.equipped class:live-tech-key=tech.equipped>{tech.note()}</li>
                                }).collect_view()}
                            </ul>
                        })}
                        <div class="live-recommendations">
                            <h3>"Recommended counters"</h3>
                            {result.counters.is_empty().then(|| {
                                let hint = if has_enemy.get() { "No clear counter for this army." } else { "Add enemy squads to find counters." };
                                view! { <p class="panel-muted">{hint}</p> }
                            })}
                            <ul>
                                {result.counters.iter().take(5).map(|counter| view! {
                                    <li><strong>{counter.unit_name.clone()}</strong><p class="panel-muted">{counter.reason.clone()}</p></li>
                                }).collect_view()}
                            </ul>
                        </div>
                        {(!result.tech_recommendations.is_empty()).then(|| view! {
                            <div class="live-recommendations">
                                <h3>"Tech upgrades"</h3>
                                <ul>
                                    {result.tech_recommendations.iter().map(|tech| {
                                        let rec = &tech.recommendation;
                                        let label = if rec.action == CounterAction::OnBoardTech {
                                            format!("Upgrade {}", rec.unit_name)
                                        } else {
                                            rec.unit_name.clone()
                                        };
                                        let status = match tech.equipped {
                                            Some(true) => "Equipped",
                                            Some(false) => "Outside your loadout",
                                            None => "Loadout unknown",
                                        };
                                        view! {
                                            <li>
                                                <strong>{label}" · "{rec.suggested_tech.clone()}</strong>
                                                <span class="live-tech-status" class:live-tech-key=tech.equipped==Some(true)>{status}</span>
                                                <p class="panel-muted">{rec.reason.clone()}</p>
                                            </li>
                                        }
                                    }).collect_view()}
                                </ul>
                            </div>
                        })}
                    }
                })}
            </div>
        </section>
    }
}
