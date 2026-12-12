//! Live match HUD, placement board and opponent context.

mod board_state;
mod placement;

pub(crate) use board_state::LiveBoardState;
use placement::{BoardControls, LiveBoard, UnitSelectionPanel};

use std::collections::BTreeMap;

use leptos::prelude::*;
use tb_analysis::live_calc::is_air_counter_tech;
use tb_domain::catalog::{CatalogEntry, unit_drop};
use tb_domain::live::{LiveBoard, LivePhase, LivePlayerInfo, LiveSession};
use tb_domain::{MatchMode, PatchData};

use crate::counter::{CounterCalculator, TacticalOutput};
use crate::player_names::PlayerNames;

fn specialists_storage_key(battle_id: &str) -> String {
    format!("tactibellum:live-specialists:{battle_id}")
}

fn load_specialists(battle_id: Option<&str>) -> BTreeMap<String, String> {
    let Some(battle_id) = battle_id else {
        return BTreeMap::new();
    };
    let Some(storage) = web_sys::window().and_then(|window| window.local_storage().ok().flatten())
    else {
        return BTreeMap::new();
    };
    let Ok(Some(raw)) = storage.get_item(&specialists_storage_key(battle_id)) else {
        return BTreeMap::new();
    };
    raw.lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(player, spec)| !player.is_empty() && !spec.is_empty())
        .map(|(player, spec)| (player.to_owned(), spec.to_owned()))
        .collect()
}

fn save_specialists(battle_id: Option<&str>, map: &BTreeMap<String, String>) {
    let Some(battle_id) = battle_id else {
        return;
    };
    let Some(storage) = web_sys::window().and_then(|window| window.local_storage().ok().flatten())
    else {
        return;
    };
    let encoded: String = map
        .iter()
        .filter(|(_, spec)| !spec.is_empty())
        .map(|(player, spec)| format!("{player}={spec}\n"))
        .collect();
    let _ = storage.set_item(&specialists_storage_key(battle_id), &encoded);
}

fn sorted_specialists() -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = PatchData::bundled()
        .specialists
        .iter()
        .filter(|(_, entry)| entry.reactor_hp_modifier.is_some())
        .map(|(id, entry)| (id.clone(), entry.name.clone()))
        .collect();
    list.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    list
}

fn adjusted_reactor_hp(base: i64, modifier: i32) -> u32 {
    base.saturating_add(i64::from(modifier))
        .clamp(0, i64::from(u32::MAX)) as u32
}

/// Keep the reactor scale across Live and Counter navigation.
pub fn reactor_hp_peaks(session: Signal<LiveSession>) -> Memo<BTreeMap<String, u32>> {
    let peak_hp = Memo::new(move |previous: Option<&BTreeMap<String, u32>>| {
        session.with(|session| {
            let mut hp = BTreeMap::new();
            for player in &session.players {
                if let Some(current) =
                    player
                        .starting_reactor_hp
                        .or(player.reactor_hp)
                        .or_else(|| {
                            player
                                .unadjusted_reactor_hp
                                .map(|hp| adjusted_reactor_hp(hp, 0))
                        })
                {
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
    player_names: PlayerNames,
    peak_hp: Memo<BTreeMap<String, u32>>,
    watching: Signal<bool>,
    is_desktop: bool,
    calculator: CounterCalculator,
) -> impl IntoView {
    let board = calculator
        .live_board
        .expect("LiveView needs a live calculator");
    let controls = BoardControls::new(board, session);
    let unit_panel_open = RwSignal::new(false);
    view! {
        <section class="live-stage" aria-labelledby="live-heading">
            <div class="live-content">
                <div class="live-page-heading">
                    <h1 class="section-heading" id="live-heading">"Live battle"</h1>
                </div>
                <div class="live-board-layout" class:is-unit-panel-open=move || unit_panel_open.get()>
                    <UnitSelectionPanel controls=controls open=unit_panel_open />
                    <div class="live-board-center">
                        <LiveHud
                            session=session
                            player_names=player_names
                            peak_hp=peak_hp
                            watching=watching
                            is_desktop=is_desktop
                        />
                        <LiveBoard controls=controls session=session calculator=calculator />
                    </div>
                    <details class="live-card live-board-panel live-board-context" open>
                        <summary><h2>"Counter and opponent context"</h2></summary>
                        <TacticalOutput calculator=calculator />
                        <OpponentContext session=session player_names=player_names />
                    </details>
                </div>
            </div>
        </section>
    }
}

#[component]
fn LiveHud(
    session: Signal<LiveSession>,
    player_names: PlayerNames,
    peak_hp: Memo<BTreeMap<String, u32>>,
    watching: Signal<bool>,
    is_desktop: bool,
) -> impl IntoView {
    let has_players = Memo::new(move |_| watching.get() && session.with(|s| !s.players.is_empty()));
    let battle_id = Memo::new(move |_| session.with(|s| s.battle_id.clone()));
    let initial_battle = battle_id.get_untracked();
    let specialists = RwSignal::new((
        initial_battle.clone(),
        load_specialists(initial_battle.as_deref()),
    ));
    Effect::new(move |_| {
        let current_battle = battle_id.get();
        let current = load_specialists(current_battle.as_deref());
        specialists.set((current_battle, current));
    });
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
                                Some(phase.to_owned()), opponent.map(|name| format!("vs. {}", player_names.display(name)))]
                                .into_iter().flatten().collect::<Vec<_>>().join(" · ")
                        })
                    }}
                </div>
            </div>
            <Show when=move || has_players.get()>
                <div class="live-player-grid">
                    {move || session.with(|session| {
                        let brawl = session.mode == Some(MatchMode::Ffa);
                        let mut ordered: Vec<(usize, &LivePlayerInfo)> =
                            session.players.iter().enumerate().collect();
                        ordered.sort_by_key(|(index, player)| (!player.is_local, *index));
                        ordered.into_iter().map(|(index, player)| {
                            let name = player_name(player, index, player_names);
                            let name_for_meter = name.clone();
                            let name_for_spec = name.clone();
                            let player_id = player.id.clone();
                            let player_id_for_change = player.id.clone();
                            let default_spec = player.specialist_id.clone().unwrap_or_default();
                            let selected_battle = session.battle_id.clone();
                            let effective_specialist = Memo::new(move |_| {
                                specialists.with(|(battle, map)| {
                                    if battle == &selected_battle && let Some(id) = map.get(&player_id) {
                                        return id.clone();
                                    }
                                    default_spec.clone()
                                })
                            });
                            let max_hp = peak_hp.with(|hp| hp.get(&player.id).copied().unwrap_or(1));
                            let options = sorted_specialists();
                            view! {
                                <div class="live-player" class:live-player-own=player.is_local>
                                    <div class="live-panel-heading">
                                        <strong>{name}{player.is_local.then_some(" (you)")}</strong>
                                        <span class="mono panel-muted">
                                            {player.mmr.map(|mmr| format!("{mmr} MMR")).unwrap_or_else(|| "MMR unavailable".to_owned())}
                                        </span>
                                    </div>
                                    {match (player.unadjusted_reactor_hp, player.reactor_hp.or(player.starting_reactor_hp)) {
                                        (_, Some(score)) if brawl =>
                                            view! { <span class="mono">{format!("{score} score")}</span> }.into_any(),
                                        (Some(base), None) => {
                                            let pack_modifier = player.starter_pack.as_ref()
                                                .map(|pack| pack.pack.reactor_hp_modifier);
                                            let confirmed_specialist = player.specialist_id.clone();
                                            let estimate_label = Memo::new(move |_| {
                                                if pack_modifier.is_some() && effective_specialist.with(|id| {
                                                    confirmed_specialist.as_ref() == Some(id)
                                                        && PatchData::bundled().specialists.get(id)
                                                            .is_some_and(|entry| entry.reactor_hp_modifier.is_some())
                                                }) { "reactor HP" } else { "estimated reactor HP" }
                                            });
                                            let modifier = Memo::new(move |_| {
                                                effective_specialist.with(|id| {
                                                    PatchData::bundled().specialists.get(id)
                                                        .and_then(|entry| entry.reactor_hp_modifier)
                                                        .unwrap_or_default()
                                                }) + pack_modifier.unwrap_or_default()
                                            });
                                            view! {
                                                <meter min="0"
                                                    max=move || adjusted_reactor_hp(i64::from(max_hp), modifier.get()).max(1)
                                                    value=move || adjusted_reactor_hp(base, modifier.get())
                                                    aria-label=move || format!("{name_for_meter} {}", estimate_label.get())></meter>
                                                <span class="mono panel-muted">
                                                    {move || format!("{} {}", adjusted_reactor_hp(base, modifier.get()), estimate_label.get())}
                                                </span>
                                            }.into_any()
                                        }
                                        (_, Some(hp)) => view! {
                                            <meter min="0" max=max_hp.max(hp) value=hp
                                                aria-label=format!("{name_for_meter} reactor HP")
                                                title="Relative to highest observed reactor HP"></meter>
                                            <span class="mono panel-muted">
                                                {format!("{hp} reactor HP")}
                                                {player.starting_reactor_hp.filter(|&start| start != hp)
                                                    .map(|start| format!(" · {start} starting"))}
                                            </span>
                                        }.into_any(),
                                        (None, None) => view! { <span class="panel-muted">"Reactor HP unavailable"</span> }.into_any(),
                                    }}
                                    <small class="panel-muted">
                                        {player.starter_pack.as_ref().map_or_else(
                                            || "Starter pack unconfirmed".to_owned(),
                                            |pack| {
                                                let units = pack.pack.units.iter().copied().map(unit_name).collect::<Vec<_>>().join(", ");
                                                format!("Pack #{} · {units} · {:+} HP", pack.id, pack.pack.reactor_hp_modifier)
                                            }
                                        )}
                                    </small>
                                    <label class="live-specialist-row">
                                        <span class="panel-muted">"Specialist"</span>
                                        <select
                                            class="live-specialist-select"
                                            aria-label=format!("{name_for_spec} specialist")
                                            prop:value=move || effective_specialist.get()
                                            on:change=move |ev| {
                                                let value = event_target_value(&ev);
                                                let current_battle = battle_id.get_untracked();
                                                let (previous_battle, mut next) = specialists.get_untracked();
                                                if previous_battle != current_battle {
                                                    next = load_specialists(current_battle.as_deref());
                                                }
                                                if value.is_empty() {
                                                    next.remove(&player_id_for_change);
                                                } else {
                                                    next.insert(player_id_for_change.clone(), value);
                                                }
                                                save_specialists(current_battle.as_deref(), &next);
                                                specialists.set((current_battle, next));
                                            }
                                        >
                                            <option value="">"Unselected"</option>
                                            {options.into_iter().map(|(id, label)| {
                                                let selected = effective_specialist.with_untracked(|current| current == &id);
                                                view! { <option value=id selected=selected>{label}</option> }
                                            }).collect_view()}
                                        </select>
                                    </label>
                                </div>
                            }
                        }).collect_view()
                    })}
                </div>
            </Show>
        </section>
    }
}

fn player_name(player: &LivePlayerInfo, index: usize, player_names: PlayerNames) -> String {
    if player.name.trim().is_empty() {
        player_names.display(&format!("Player {}", index + 1))
    } else {
        player_names.display(&player.name)
    }
}

fn unit_name(id: u32) -> String {
    PatchData::bundled()
        .unit(&id.to_string())
        .map_or_else(|| format!("Unknown unit #{id}"), |unit| unit.name.clone())
}

fn entry_name(table: &BTreeMap<String, CatalogEntry>, id: u32, kind: &str) -> String {
    table
        .get(&id.to_string())
        .map_or_else(|| format!("{kind} #{id}"), |entry| entry.name.clone())
}

fn reinforcement_name(round: u32, id: u32) -> String {
    let key = id.to_string();
    if let Some((count, level, unit)) = unit_drop(&key, round) {
        let unit = unit
            .parse()
            .map_or_else(|_| format!("Unit #{unit}"), unit_name);
        return format!("{count}× {unit} L{level}");
    }
    let patch = PatchData::bundled();
    [&patch.items, &patch.spells, &patch.specialists]
        .into_iter()
        .find_map(|table| table.get(&key))
        .map_or_else(|| format!("Card #{id}"), |entry| entry.name.clone())
}

/// Labelled lists of what the opponent bought or activated, newest first.
fn opponent_purchases(board: &LiveBoard) -> Vec<(&'static str, Vec<String>)> {
    let patch = PatchData::bundled();
    let techs = board
        .bought_techs
        .iter()
        .flat_map(|(&unit, techs)| {
            techs.iter().map(move |&tech| {
                let name = patch
                    .tech(&unit.to_string(), &tech.to_string())
                    .map_or_else(|| format!("Tech #{tech}"), |tech| tech.name.clone());
                format!("{} · {name}", unit_name(unit))
            })
        })
        .collect();
    let units = board
        .unlocked_units
        .iter()
        .rev()
        .map(|&id| unit_name(id))
        .collect();
    let reinforcements = board
        .reinforcements
        .iter()
        .rev()
        .map(|pick| {
            format!(
                "R{} · {}",
                pick.round,
                reinforcement_name(pick.round, pick.id)
            )
        })
        .collect();
    let equipment = board
        .equipment
        .iter()
        .rev()
        .map(|item| {
            let target = board
                .squads
                .get(item.card_index as usize)
                .and_then(|squad| squad.unit_id)
                .map_or_else(|| format!("squad {}", item.card_index), unit_name);
            let name = entry_name(&patch.items, item.equipment_id, "Item");
            format!("R{} · {name} on {target}", item.round)
        })
        .collect();
    let devices = board
        .contraptions
        .iter()
        .rev()
        .map(|device| {
            let name = entry_name(&patch.devices, device.id, "Device");
            let at = device
                .positions
                .iter()
                .map(|at| format!("({}, {})", at.x, at.y))
                .collect::<Vec<_>>()
                .join(", ");
            format!("R{} · {name} · {at}", device.round)
        })
        .collect();
    let picks = |picks: &[tb_domain::live::LiveRoundPick], name: &dyn Fn(u32) -> String| {
        picks
            .iter()
            .rev()
            .map(|pick| format!("R{} · {}", pick.round, name(pick.id)))
            .collect::<Vec<_>>()
    };
    vec![
        ("Bought unit techs", techs),
        ("Unlocked units", units),
        ("Reinforcements", reinforcements),
        ("Equipment", equipment),
        ("Devices", devices),
        (
            "Research",
            picks(&board.research, &|id| {
                entry_name(&patch.blueprints, id, "Blueprint")
            }),
        ),
        (
            "Build skills",
            picks(&board.build_skills, &|id| {
                entry_name(&patch.towers, id, "Skill")
            }),
        ),
        (
            "Tower upgrades",
            picks(&board.tower_upgrades, &|id| format!("Tower {}", id + 1)),
        ),
    ]
}

#[component]
fn OpponentContext(session: Signal<LiveSession>, player_names: PlayerNames) -> impl IntoView {
    let skills = Memo::new(move |_| session.with(|s| s.enemy_board.commander_skills.clone()));
    let purchases = Memo::new(move |_| session.with(|s| opponent_purchases(&s.enemy_board)));
    let supply = Memo::new(move |_| {
        session.with(|s| {
            s.players
                .iter()
                .enumerate()
                .filter(|(_, player)| !player.is_local)
                .map(|(index, player)| {
                    (
                        player_name(player, index, player_names),
                        player.round_supply.clone(),
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    view! {
        <section class="live-opponent-context">
            <h3>"Opponent context"</h3>
            <details class="live-loadouts" open>
                <summary>"Opponent purchases"</summary>
                {move || purchases.with(|sections| {
                    if sections.iter().all(|(_, items)| items.is_empty()) {
                        return view! { <p class="panel-muted">"No opponent purchases observed."</p> }.into_any();
                    }
                    view! {
                        <dl class="live-purchases">
                            {sections.iter().filter(|(_, items)| !items.is_empty()).map(|(label, items)| view! {
                                <dt>{*label}</dt>
                                <dd><ul>{items.iter().map(|item| view! { <li>{item.clone()}</li> }).collect_view()}</ul></dd>
                            }).collect_view()}
                        </dl>
                    }.into_any()
                })}
            </details>
            <details class="live-loadouts">
                <summary>"Equipped unit techs"</summary>
                <LoadoutComparison session=session player_names=player_names />
            </details>
            <details class="live-loadouts" open>
                <summary>"Commander skills"</summary>
                {move || skills.with(|rounds| {
                    if rounds.is_empty() {
                        return view! { <p class="panel-muted">"No releases observed."</p> }.into_any();
                    }
                    view! {
                        <ul>
                            {rounds.iter().rev().flat_map(|(&round, skills)| skills.iter().map(move |skill| {
                                let positions = skill.positions.iter().map(|pos| format!("({}, {})", pos.x, pos.y))
                                    .collect::<Vec<_>>().join(", ");
                                let mut label = format!("R{round} · Skill slot {}", skill.skill_index);
                                if skill.card_index >= 0 {
                                    label.push_str(&format!(" · card {}", skill.card_index));
                                }
                                if skill.construction_index >= 0 {
                                    label.push_str(&format!(" · construction {}", skill.construction_index));
                                }
                                if !positions.is_empty() {
                                    label.push_str(&format!(" · {positions}"));
                                }
                                view! { <li>{label}</li> }
                            })).collect_view()}
                        </ul>
                    }.into_any()
                })}
            </details>
            <details class="live-loadouts" open>
                <summary>"Round supply"</summary>
                {move || supply.with(|players| {
                    if players.iter().all(|(_, rounds)| rounds.is_empty()) {
                        return view! { <p class="panel-muted">"No opponent supply observed."</p> }.into_any();
                    }
                    view! {
                        <ul>
                            {players.iter().flat_map(|(name, rounds)| rounds.iter().rev().map(move |(&round, supply)| {
                                let mut label = format!("{name} · R{round}");
                                if let Some(opening) = supply.opening {
                                    label.push_str(&format!(" · {opening} opening"));
                                }
                                if let Some(remaining) = supply.remaining {
                                    label.push_str(&format!(" · {remaining} remaining"));
                                }
                                if let (Some(opening), Some(remaining)) = (supply.opening, supply.remaining) {
                                    let spent = i64::from(opening) - i64::from(remaining);
                                    label.push_str(&format!(" · {spent} net spent"));
                                }
                                view! { <li>{label}</li> }
                            })).collect_view()}
                        </ul>
                    }.into_any()
                })}
            </details>
        </section>
    }
}

#[component]
fn LoadoutComparison(session: Signal<LiveSession>, player_names: PlayerNames) -> impl IntoView {
    let patch = PatchData::bundled();
    // The open comparison should stay stable while only HP or phase changes.
    let players = Memo::new(move |_| {
        session.with(|session| {
            session
                .players
                .iter()
                .enumerate()
                .filter(|(_, player)| !player.is_local)
                .map(|(index, player)| {
                    (
                        player_name(player, index, player_names),
                        player.is_local,
                        player.equipped_techs.clone(),
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    view! {
        <div class="live-player-grid">
            <p class="panel-muted" hidden=move || !players.with(Vec::is_empty)>"No opponent loadouts observed."</p>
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
