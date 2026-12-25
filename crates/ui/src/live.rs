//! Live match HUD, placement board and opponent context.

mod board_state;
mod duel_check;
mod insights;
mod multiplayer;
mod placement;

pub(crate) use board_state::LiveBoardState;
use duel_check::LiveDuelCheck;
use insights::LiveInsightsPanel;
use multiplayer::{MultiplayerLiveView, is_multiplayer};
use placement::{BoardControls, LiveBoard, UnitSelectionPanel};

use std::collections::BTreeMap;

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_analysis::live_calc::is_air_counter_tech;
use tb_board::Side;
use tb_domain::catalog::{CatalogEntry, unit_drop};
use tb_domain::live::{LiveBoard, LivePhase, LivePlayerInfo, LiveSession};
use tb_domain::{MatchMode, PatchData, RoundSnapshot};

use crate::coach::build_live_decision;
use crate::components::{DropdownOption, ThemeSelect, UnitPortrait};
use crate::counter::{CounterCalculator, TacticalOutput};
use crate::player_names::PlayerNames;
use crate::tr;

/// Request to run the native desktop detailed combat simulator on a round's board.
#[derive(Debug, Clone)]
pub struct DetailedFightRequest {
    pub round: RoundSnapshot,
    pub blue_id: String,
    pub red_id: String,
    pub map_id: Option<i32>,
    pub on_complete: Callback<Result<([i32; 2], bool), String>>,
}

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
    #[prop(optional_no_strip)] on_detailed_fight: Option<Callback<DetailedFightRequest>>,
) -> impl IntoView {
    let board = calculator
        .live_board
        .expect("LiveView needs a live calculator");
    let controls = BoardControls::new(board, session);
    let unit_panel_open = RwSignal::new(false);
    let insights_panel_open = RwSignal::new(false);
    let board_revision = RwSignal::new(0u64);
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

    // Invalidate the duel cross-check whenever editable armies, side, or live session change.
    Effect::new(move |_| {
        specialists.with(|_| ());
        board.squads.with(|_| ());
        let _ = board.own_side.get();
        session.with(|_| ());
        board_revision.update(|rev| *rev += 1);
    });

    let build_duel_decision = Callback::new(move |(supply, slots): (u32, u8)| {
        let (own_squads, enemy_squads) = board.sides();
        let own_is_blue = board.own_side.get_untracked() == Side::South;
        session.with_untracked(|s| {
            let mut d =
                build_live_decision(&own_squads, &enemy_squads, own_is_blue, s, supply, slots)?;
            let (battle, overrides) = specialists.get_untracked();
            if battle == s.battle_id {
                for player in &s.players {
                    if let Some(id) = overrides.get(&player.id) {
                        let seat = if player.is_local == own_is_blue {
                            "blue"
                        } else {
                            "red"
                        };
                        d.round.players.get_mut(seat)?.specialist_id = Some(id.clone());
                    }
                }
            }
            // sides() preserves the board's BTreeMap order within each seat.
            board.squads.with_untracked(|squads| {
                for (key, state) in &mut d.round.players {
                    let local = (key == "blue") == own_is_blue;
                    for (unit, source) in state
                        .units
                        .iter_mut()
                        .zip(squads.values().filter(|u| u.own == local))
                    {
                        if source.source.is_some()
                            && source.round.unwrap_or(1) == d.round.round_number
                        {
                            unit.status = tb_domain::UnitStatus::New;
                        }
                    }
                }
            });
            Some(d)
        })
    });
    let multiplayer = Memo::new(move |_| session.with(is_multiplayer));
    view! {
        <section class="live-stage" aria-labelledby="live-heading">
            <div class="live-content">
                <div class="live-page-heading">
                    <h1 class="section-heading" id="live-heading">{tr!("Live battle")}</h1>
                </div>
                <Show
                    when=move || multiplayer.get()
                    fallback=move || {
                        view! {
                            <div
                                class="live-board-layout"
                                class:is-unit-panel-open=move || unit_panel_open.get() || insights_panel_open.get()
                            >
                                <div class="live-left-rail">
                                    <UnitSelectionPanel controls=controls open=unit_panel_open />
                                    <LiveInsightsPanel
                                        build_decision=build_duel_decision
                                        revision=board_revision.read_only()
                                        board=board
                                        session=session
                                        player_names=player_names
                                        open=insights_panel_open
                                    />
                                </div>
                                <div class="live-board-center">
                                    <LiveHud
                                        specialists=specialists
                                        session=session
                                        player_names=player_names
                                        peak_hp=peak_hp
                                        watching=watching
                                        is_desktop=is_desktop
                                    />
                                    <LiveBoard controls=controls session=session calculator=calculator />
                                </div>
                                <details class="live-card live-board-panel live-board-context" open>
                                    <summary><h2>{tr!("Counter and opponent context")}</h2></summary>
                                    {on_detailed_fight.map(|callback| view! {
                                        <LiveDuelCheck
                                            on_detailed_fight=callback
                                            build_decision=build_duel_decision
                                            invalidate_key=board_revision.read_only().into()
                                            round_key=Signal::derive(move || session.with(|s| (s.battle_id.clone(),s.round,board.own_side.get()==Side::South)))
                                        />
                                    })}
                                    <p class="panel-muted small">{move || {
                                        let (own, enemy) = board.sides();
                                        let estimated = own.iter().chain(&enemy).filter(|unit| unit.estimated).count();
                                        let budget = session.with(|s| {
                                            let player = s.players.iter().find(|p| p.is_local)?;
                                            let supply = player.round_supply.get(&s.round?)?;
                                            supply.remaining.map(|n| tr!("{} remaining", n)).or_else(|| supply.opening.map(|n| tr!("{} opening · remaining unknown", n)))
                                        }).unwrap_or_else(|| tr!("unknown").to_owned());
                                        tr!("Supply: {} · Estimated positions: {} of {}", budget, estimated, own.len() + enemy.len())
                                    }}</p>
                                    <TacticalOutput calculator=calculator on_preview=Callback::new(move |id| controls.preview_counter(id)) />
                                    <OpponentContext session=session player_names=player_names />
                                </details>
                            </div>
                        }
                    }
                >
                    <MultiplayerLiveView
                        session=session
                        player_names=player_names
                        peak_hp=peak_hp
                        watching=watching
                    />
                </Show>
            </div>
        </section>
    }
}

#[component]
fn LiveHud(
    specialists: RwSignal<(Option<String>, BTreeMap<String, String>)>,
    session: Signal<LiveSession>,
    player_names: PlayerNames,
    peak_hp: Memo<BTreeMap<String, u32>>,
    watching: Signal<bool>,
    is_desktop: bool,
) -> impl IntoView {
    let _ = is_desktop;
    let has_players = Memo::new(move |_| watching.get() && session.with(|s| !s.players.is_empty()));
    let battle_id = Memo::new(move |_| session.with(|s| s.battle_id.clone()));
    // The HUD only renders once players are known: the nav-bar live indicator
    // already signals watching state, so the board sits directly at the top
    // while waiting for a match.
    view! {
        <Show when=move || has_players.get()>
        <section class="live-card live-hud" aria-label=tr!("Players")>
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
                                        <strong>{if player.is_local { tr!("{} (you)", name) } else { name }}</strong>
                                        <span class="mono panel-muted">
                                            {player.mmr.map(|mmr| format!("{mmr} MMR")).unwrap_or_else(|| tr!("MMR unavailable").to_owned())}
                                        </span>
                                    </div>
                                    {match (player.unadjusted_reactor_hp, player.reactor_hp.or(player.starting_reactor_hp)) {
                                        (_, Some(score)) if brawl =>
                                            view! { <span class="mono">{tr!("{} score", score)}</span> }.into_any(),
                                        (Some(base), None) => {
                                            let pack_modifier = player.starter_pack.as_ref()
                                                .map(|pack| pack.pack.reactor_hp_modifier);
                                            let confirmed_specialist = player.specialist_id.clone();
                                            let confirmed = Memo::new(move |_| {
                                                pack_modifier.is_some() && effective_specialist.with(|id| {
                                                    confirmed_specialist.as_ref() == Some(id)
                                                        && PatchData::bundled().specialists.get(id)
                                                            .is_some_and(|entry| entry.reactor_hp_modifier.is_some())
                                                })
                                            });
                                            let modifier = Memo::new(move |_| {
                                                effective_specialist.with(|id| {
                                                    PatchData::bundled().specialists.get(id)
                                                        .and_then(|entry| entry.reactor_hp_modifier)
                                                        .unwrap_or_default()
                                                }) + pack_modifier.unwrap_or_default()
                                            });
                                            let hp_label = move |subject: &str| {
                                                if confirmed.get() {
                                                    tr!("{} reactor HP", subject)
                                                } else {
                                                    tr!("{} estimated reactor HP", subject)
                                                }
                                            };
                                            view! {
                                                <meter min="0"
                                                    max=move || adjusted_reactor_hp(i64::from(max_hp), modifier.get()).max(1)
                                                    value=move || adjusted_reactor_hp(base, modifier.get())
                                                    aria-label=move || hp_label(&name_for_meter)></meter>
                                                <span class="mono panel-muted">
                                                    {move || hp_label(&adjusted_reactor_hp(base, modifier.get()).to_string())}
                                                </span>
                                            }.into_any()
                                        }
                                        (_, Some(hp)) => view! {
                                            <meter min="0" max=max_hp.max(hp) value=hp
                                                aria-label=tr!("{} reactor HP", name_for_meter)
                                                title=tr!("Relative to highest observed reactor HP")></meter>
                                            <span class="mono panel-muted">
                                                {match player.starting_reactor_hp.filter(|&start| start != hp) {
                                                    Some(start) => tr!("{} reactor HP · {} starting", hp, start),
                                                    None => tr!("{} reactor HP", hp),
                                                }}
                                            </span>
                                        }.into_any(),
                                        (None, None) => view! { <span class="panel-muted">{tr!("Reactor HP unavailable")}</span> }.into_any(),
                                    }}
                                    <small class="panel-muted">
                                        {player.starter_pack.as_ref().map_or_else(
                                            || tr!("Starter pack unconfirmed").to_owned(),
                                            |pack| {
                                                let units = pack.pack.units.iter().copied().map(unit_name).collect::<Vec<_>>().join(", ");
                                                tr!("Pack #{} · {} · {} HP", pack.id, units, format!("{:+}", pack.pack.reactor_hp_modifier))
                                            }
                                        )}
                                    </small>
                                    <label class="live-specialist-row">
                                        <span class="panel-muted">{tr!("Specialist")}</span>
                                        <ThemeSelect
                                            value=Signal::derive(move || effective_specialist.get())
                                            options=Signal::derive(move || {
                                                let mut list = vec![DropdownOption::new("", tr!("Unselected"))];
                                                list.extend(
                                                    options
                                                        .iter()
                                                        .map(|(id, label)| DropdownOption::new(id.clone(), label.clone())),
                                                );
                                                list
                                            })
                                            on_change=Callback::new(move |value: String| {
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
                                            })
                                            aria_label=tr!("{} specialist", name_for_spec)
                                            class="live-specialist-select".to_owned()
                                        />
                                    </label>
                                </div>
                            }
                        }).collect_view()
                    })}
                </div>
        </section>
        </Show>
    }
}

fn player_name(player: &LivePlayerInfo, index: usize, player_names: PlayerNames) -> String {
    if player.name.trim().is_empty() {
        player_names.display(&tr!("Player {}", index + 1))
    } else {
        player_names.display(&player.name)
    }
}

fn unit_name(id: u32) -> String {
    PatchData::bundled()
        .unit(&id.to_string())
        .map_or_else(|| tr!("Unknown unit #{}", id), |unit| unit.name.clone())
}

fn entry_name(table: &BTreeMap<String, CatalogEntry>, id: u32, fallback: String) -> String {
    table
        .get(&id.to_string())
        .map_or(fallback, |entry| entry.name.clone())
}

fn reinforcement_name(round: u32, id: u32) -> String {
    let key = id.to_string();
    if let Some((count, level, unit)) = unit_drop(&key, round) {
        let unit = unit
            .parse()
            .map_or_else(|_| tr!("Unit #{}", unit), unit_name);
        return format!("{count}× {unit} L{level}");
    }
    let patch = PatchData::bundled();
    [&patch.items, &patch.spells, &patch.specialists]
        .into_iter()
        .find_map(|table| table.get(&key))
        .map_or_else(|| tr!("Card #{}", id), |entry| entry.name.clone())
}

/// One opponent purchase as a chip: text plus the portrait unit when known.
#[derive(Debug, Clone, PartialEq)]
struct PurchaseChip {
    text: String,
    unit_id: Option<u32>,
}

impl PurchaseChip {
    fn text(text: String) -> Self {
        Self {
            text,
            unit_id: None,
        }
    }
}

/// Labelled purchases of what the opponent bought or activated, newest first.
fn opponent_purchases(board: &LiveBoard) -> Vec<(&'static str, Vec<PurchaseChip>)> {
    let patch = PatchData::bundled();
    let techs = board
        .bought_techs
        .iter()
        .flat_map(|(&unit, techs)| {
            techs.iter().map(move |&tech| {
                let name = patch
                    .tech(&unit.to_string(), &tech.to_string())
                    .map_or_else(|| tr!("Tech #{}", tech), |tech| tech.name.clone());
                PurchaseChip {
                    text: format!("{} · {name}", unit_name(unit)),
                    unit_id: Some(unit),
                }
            })
        })
        .collect();
    let units = board
        .unlocked_units
        .iter()
        .rev()
        .map(|&id| PurchaseChip {
            text: unit_name(id),
            unit_id: Some(id),
        })
        .collect();
    let reinforcements = board
        .reinforcements
        .iter()
        .rev()
        .map(|pick| {
            PurchaseChip::text(format!(
                "R{} · {}",
                pick.round,
                reinforcement_name(pick.round, pick.id)
            ))
        })
        .collect();
    let equipment = board
        .equipment
        .iter()
        .rev()
        .map(|item| {
            let target_id = board
                .squads
                .get(item.card_index as usize)
                .and_then(|squad| squad.unit_id);
            let target = target_id.map_or_else(|| tr!("squad {}", item.card_index), unit_name);
            let name = entry_name(
                &patch.items,
                item.equipment_id,
                tr!("Item #{}", item.equipment_id),
            );
            PurchaseChip {
                text: tr!("R{} · {} on {}", item.round, name, target),
                unit_id: target_id,
            }
        })
        .collect();
    let devices = board
        .contraptions
        .iter()
        .rev()
        .map(|device| {
            let name = entry_name(&patch.devices, device.id, tr!("Device #{}", device.id));
            let at = device
                .positions
                .iter()
                .map(|at| format!("({}, {})", at.x, at.y))
                .collect::<Vec<_>>()
                .join(", ");
            PurchaseChip::text(format!("R{} · {name} · {at}", device.round))
        })
        .collect();
    let picks = |picks: &[tb_domain::live::LiveRoundPick], name: &dyn Fn(u32) -> String| {
        picks
            .iter()
            .rev()
            .map(|pick| PurchaseChip::text(format!("R{} · {}", pick.round, name(pick.id))))
            .collect::<Vec<_>>()
    };
    vec![
        (tr!("Bought unit techs"), techs),
        (tr!("Unlocked units"), units),
        (tr!("Reinforcements"), reinforcements),
        (tr!("Equipment"), equipment),
        (tr!("Devices"), devices),
        (
            tr!("Research"),
            picks(&board.research, &|id| {
                entry_name(&patch.blueprints, id, tr!("Blueprint #{}", id))
            }),
        ),
        (
            tr!("Build skills"),
            picks(&board.build_skills, &|id| {
                entry_name(&patch.towers, id, tr!("Skill #{}", id))
            }),
        ),
        (
            tr!("Tower upgrades"),
            picks(&board.tower_upgrades, &|id| tr!("Tower {}", id + 1)),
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
            <h3>{tr!("Opponent context")}</h3>
            <div class="op-block">
                <h4>{tr!("Opponent purchases")}</h4>
                {move || purchases.with(|sections| {
                    if sections.iter().all(|(_, items)| items.is_empty()) {
                        return view! { <p class="panel-muted">{tr!("No opponent purchases observed.")}</p> }.into_any();
                    }
                    view! {
                        <div class="op-purchases">
                            {sections.iter().filter(|(_, items)| !items.is_empty()).map(|(label, items)| view! {
                                <div class="op-sub">
                                    <span class="op-sub-label">{*label}" "</span>
                                    <span class="op-count mono">{items.len()}</span>
                                    <span class="op-chips">
                                        {items.iter().map(|item| view! {
                                            <span class="op-chip">
                                                {item.unit_id.map(|id| view! { <UnitPortrait id=id.to_string() /> })}
                                                <span>{item.text.clone()}</span>
                                            </span>
                                        }).collect_view()}
                                    </span>
                                </div>
                            }).collect_view()}
                        </div>
                    }.into_any()
                })}
            </div>
            <div class="op-block">
                <h4>{tr!("Equipped unit techs")}</h4>
                <LoadoutComparison session=session player_names=player_names />
            </div>
            <div class="op-block">
                <h4>{tr!("Commander skills")}</h4>
                {move || skills.with(|rounds| {
                    if rounds.is_empty() {
                        return view! { <p class="panel-muted">{tr!("No releases observed.")}</p> }.into_any();
                    }
                    view! {
                        <div class="op-rows">
                            {rounds.iter().rev().flat_map(|(&round, skills)| skills.iter().map(move |skill| {
                                let positions = skill.positions.iter().map(|pos| format!("({}, {})", pos.x, pos.y))
                                    .collect::<Vec<_>>().join(", ");
                                let mut label = tr!("Skill slot {}", skill.skill_index);
                                if skill.card_index >= 0 {
                                    label.push_str(" · ");
                                    label.push_str(&tr!("card {}", skill.card_index));
                                }
                                if skill.construction_index >= 0 {
                                    label.push_str(" · ");
                                    label.push_str(&tr!("construction {}", skill.construction_index));
                                }
                                view! {
                                    <div class="op-row">
                                        <span class="op-round mono">{format!("R{round}")}</span>
                                        <span>{label}</span>
                                        {(!positions.is_empty()).then(|| view! {
                                            <span class="mono panel-muted">{positions}</span>
                                        })}
                                    </div>
                                }
                            })).collect_view()}
                        </div>
                    }.into_any()
                })}
            </div>
            <div class="op-block">
                <h4>{tr!("Round supply")}</h4>
                {move || supply.with(|players| {
                    if players.iter().all(|(_, rounds)| rounds.is_empty()) {
                        return view! { <p class="panel-muted">{tr!("No opponent supply observed.")}</p> }.into_any();
                    }
                    view! {
                        <div class="op-rows">
                            {players.iter().flat_map(|(name, rounds)| rounds.iter().rev().take(8).map(move |(&round, supply)| {
                                let flow = match (supply.opening, supply.remaining) {
                                    (Some(opening), Some(remaining)) => {
                                        format!("{opening} → {remaining}")
                                    }
                                    (Some(opening), None) => tr!("{} opening", opening),
                                    (None, Some(remaining)) => tr!("{} left", remaining),
                                    (None, None) => tr!("n/a").to_owned(),
                                };
                                let spent = match (supply.opening, supply.remaining) {
                                    (Some(opening), Some(remaining)) => {
                                        Some(i64::from(opening) - i64::from(remaining))
                                    }
                                    _ => None,
                                };
                                view! {
                                    <div class="op-row">
                                        <span class="op-round mono">{format!("R{round}")}</span>
                                        <span class="panel-muted">{name.clone()}</span>
                                        <span class="mono op-supply-flow">{flow}</span>
                                        {spent.map(|value| view! {
                                            <span class="mono op-spent">{format!("−{value}")}</span>
                                        })}
                                    </div>
                                }
                            })).collect_view()}
                        </div>
                    }.into_any()
                })}
            </div>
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
        <div class="op-loadouts">
            <p class="panel-muted" hidden=move || !players.with(Vec::is_empty)>{tr!("No opponent loadouts observed.")}</p>
            {move || players.with(|players| players.iter().map(|(name, local, techs)| {
                view! {
                    <div class="live-loadout-player">
                        <h4>{if *local { tr!("{} (you)", name) } else { name.clone() }}</h4>
                        {techs.is_empty().then(|| view! { <p class="panel-muted">{tr!("Loadout unavailable")}</p> })}
                        <ul class="op-loadout-rows">
                            {techs.iter().map(|(id, equipped)| {
                                let key = id.to_string();
                                let unit = patch.unit(&key);
                                let unit_name = unit.map_or_else(|| tr!("Unknown unit #{}", *id), |u| u.name.clone());
                                let mut labels: Vec<_> = equipped.iter().map(|tid| {
                                    let tech = patch.tech(&key, &tid.to_string());
                                    let key_tech = !local && tech.is_some_and(is_air_counter_tech);
                                    (tech.map_or_else(|| tr!("Unknown tech #{}", *tid), |t| t.name.clone()), key_tech, false)
                                }).collect();
                                if !local && let Some(unit) = unit {
                                    labels.extend(unit.techs.iter().filter(|(tid, tech)| {
                                        is_air_counter_tech(tech) && tid.parse().is_ok_and(|tid| !equipped.contains(&tid))
                                    }).map(|(_, tech)| (tr!("Missing {}", &tech.name), false, true)));
                                }
                                view! {
                                    <li class="op-loadout-row">
                                        <UnitPortrait id=key.clone() />
                                        <span class="op-loadout-unit">{unit_name}</span>
                                        <span class="op-chips">
                                            {labels.is_empty().then_some(view! { <span class="panel-muted">{tr!("No equipped techs")}</span> })}
                                            {labels.into_iter().map(|(label, key_tech, missing)| view! {
                                                <span class="op-tech-chip" class:live-tech-key=key_tech class:live-tech-gap=missing>{label}</span>
                                            }).collect_view()}
                                        </span>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    </div>
                }
            }).collect_view())}
        </div>
    }
}
