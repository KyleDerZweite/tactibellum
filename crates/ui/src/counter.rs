//! Portrait-based army editing and shared counter and simulation output.

use std::collections::BTreeMap;

use leptos::prelude::*;
use tb_analysis::CounterAction;
use tb_analysis::armory::roster;
use tb_analysis::counters::MAX_SQUADS;
use tb_analysis::live_calc::{
    LiveArmy, LiveCounter, LiveEvaluation, LiveLoadout, ReplayMatchupIndex, SIM_SQUADS_PER_SIDE,
    UnitId, evaluate_live_calculator,
};
use tb_domain::PatchData;
use tb_domain::catalog::{PatchUnit, UnitReferenceData};
use tb_domain::live::{LiveSession, LiveUnitSummary};

use crate::viewmodel::HangarLoadout;

type Army = BTreeMap<(UnitId, u8), u32>;

#[derive(Debug, Clone, Copy)]
pub struct CounterCalculator {
    pub(crate) enemy: RwSignal<Army>,
    pub(crate) own: RwSignal<Army>,
    evaluation: Memo<LiveEvaluation>,
    replays: Memo<ReplayMatchupIndex>,
}

impl CounterCalculator {
    pub fn new(
        session: Signal<LiveSession>,
        match_active: Signal<bool>,
        hangar: ReadSignal<HangarLoadout>,
        replays: Memo<ReplayMatchupIndex>,
    ) -> Self {
        let enemy = RwSignal::new(Army::new());
        let own = RwSignal::new(Army::new());
        // Clear stale armies when a live match ends or transitions to a new battle.
        Effect::new(move |previous: Option<(bool, Option<String>)>| {
            let active = match_active.get();
            let battle = session.with(|s| s.battle_id.clone());
            if let Some((was_active, prev_battle)) = previous
                && ((was_active && !active)
                    || (active && prev_battle.is_some() && prev_battle != battle))
            {
                enemy.set(Army::new());
                own.set(Army::new());
            }
            (active, battle)
        });
        // HP and round updates do not change the simulation inputs.
        let loadouts = Memo::new(move |_| {
            let (enemy_loadout, own_loadout) = session.with(|session| {
                if !match_active.get() {
                    return (None, None);
                }
                let local = session.players.iter().find(|player| player.is_local);
                let opponent = local
                    .filter(|_| session.players.len() == 2)
                    .and_then(|_| session.players.iter().find(|player| !player.is_local));
                (
                    opponent
                        .filter(|player| !player.equipped_techs.is_empty())
                        .map(|player| player.equipped_techs.clone()),
                    local
                        .filter(|player| !player.equipped_techs.is_empty())
                        .map(|player| player.equipped_techs.clone()),
                )
            });
            let own_loadout = own_loadout.or_else(|| {
                hangar.with(|hangar| {
                    let map: LiveLoadout = hangar
                        .iter()
                        .filter_map(|(id, techs)| {
                            Some((
                                id.parse().ok()?,
                                techs.iter().filter_map(|tech| tech.parse().ok()).collect(),
                            ))
                        })
                        .collect();
                    (!map.is_empty()).then_some(map)
                })
            });
            (enemy_loadout, own_loadout)
        });
        let evaluation = Memo::new(move |_| {
            let entries = |army: &Army| -> LiveArmy {
                army.iter()
                    .map(|(&(id, level), &count)| (id, count, level))
                    .collect()
            };
            let enemy = enemy.with(entries);
            let own = own.with(entries);
            loadouts.with(|(enemy_loadout, own_loadout)| {
                evaluate_live_calculator(&enemy, &own, enemy_loadout.as_ref(), own_loadout.as_ref())
            })
        });
        Self {
            enemy,
            own,
            evaluation,
            replays,
        }
    }
}

pub(crate) fn last_round_army(summaries: &[LiveUnitSummary]) -> Army {
    let mut army = Army::new();
    for squad in summaries.iter().filter(|squad| squad.count > 0) {
        let count = army
            .entry((squad.unit_id, squad.level.clamp(1, 9) as u8))
            .or_default();
        *count = count.saturating_add(squad.count);
    }
    army
}

#[component]
pub fn CounterView(
    session: Signal<LiveSession>,
    watching: Signal<bool>,
    calculator: CounterCalculator,
) -> impl IntoView {
    let my_army = RwSignal::new(false);
    let has_last_round = move || {
        watching.get()
            && session.with(|session| {
                !session.last_round_own_units.is_empty()
                    || !session.last_round_enemy_units.is_empty()
            })
    };
    let load_last_round = move |_| {
        let (own, enemy) = session.with_untracked(|session| {
            (
                last_round_army(&session.last_round_own_units),
                last_round_army(&session.last_round_enemy_units),
            )
        });
        calculator.own.set(own);
        calculator.enemy.set(enemy);
    };
    view! {
        <section class="live-stage" aria-labelledby="counter-heading">
            <div class="live-content">
                <div class="live-page-heading">
                    <h1 class="section-heading" id="counter-heading">"Counter calculator"</h1>
                    <Show when=has_last_round>
                        <button class="btn-primary" type="button"
                            title="Replace both armies with squads observed in the last round"
                            on:click=load_last_round>"Load Last Round"</button>
                    </Show>
                </div>
                <div class="live-layout">
                    <section class="live-card counter-picker" aria-label="Army editor">
                        <div class="counter-army-switch" role="group" aria-label="Army to edit">
                            {[("Enemy army", false, calculator.enemy), ("My army", true, calculator.own)]
                                .into_iter().map(|(label, own, army)| view! {
                                    <button class="live-control" type="button"
                                        aria-pressed=move || if my_army.get() == own { "true" } else { "false" }
                                        on:click=move |_| my_army.set(own)>
                                        {label}
                                        <span class="mono counter-total">{move || army.with(|army| {
                                            army.values().map(|&count| u64::from(count)).sum::<u64>()
                                        })}</span>
                                    </button>
                                }).collect_view()}
                        </div>
                        <ArmyBuilder
                            army=Signal::derive(move || if my_army.get() { calculator.own } else { calculator.enemy })
                        />
                    </section>
                    <TacticalOutput calculator=calculator />
                </div>
            </div>
        </section>
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    All,
    Chaff,
    Frontline,
    Ranged,
    Air,
    GiantTitan,
}

impl Category {
    const FILTERS: [(Self, &'static str); 6] = [
        (Self::All, "All"),
        (Self::Chaff, "Chaff"),
        (Self::Frontline, "Frontline"),
        (Self::Ranged, "Ranged"),
        (Self::Air, "Air"),
        (Self::GiantTitan, "Giant/Titan"),
    ];

    fn matches(self, unit: &PatchUnit) -> bool {
        let ground = !unit.is_air && unit.tier < 400 && !unit.has_role("chaff");
        let short_range = unit.range.unwrap_or_default() < 60.0;
        match self {
            Self::All => true,
            Self::Chaff => unit.has_role("chaff"),
            Self::Frontline => ground && short_range,
            Self::Ranged => ground && !short_range,
            Self::Air => unit.is_air,
            Self::GiantTitan => unit.tier >= 400,
        }
    }
}

fn unit_count(army: &Army, id: UnitId) -> u64 {
    army.range((id, 1)..=(id, 9))
        .map(|(_, &count)| u64::from(count))
        .sum()
}

fn remove_squad(army: &mut Army, key: (UnitId, u8)) {
    if let std::collections::btree_map::Entry::Occupied(mut entry) = army.entry(key) {
        if *entry.get() == 1 {
            entry.remove();
        } else {
            *entry.get_mut() -= 1;
        }
    }
}

#[component]
pub(crate) fn UnitPortrait(id: String) -> impl IntoView {
    view! {
        <span class="unit-portrait unit-thumb" aria-hidden="true">
            <img src=format!("art/units/{id}.webp") alt="" />
        </span>
    }
}

#[component]
fn ArmyBuilder(army: Signal<RwSignal<Army>>) -> impl IntoView {
    let patch = PatchData::bundled();
    let mut units: Vec<_> = roster(patch, UnitReferenceData::bundled())
        .into_iter()
        .filter_map(|entry| Some((entry.unit.id.parse::<UnitId>().ok()?, entry.unit)))
        .collect();
    units.sort_by_key(|(_, unit)| &unit.name);
    let units = StoredValue::new(units);
    let active = RwSignal::new(Category::All);
    view! {
        <div class="counter-selection">
            <div class="live-panel-heading">
                <h2>"Selected squads"</h2>
                <button class="live-control" type="button"
                    disabled=move || army.get().with(Army::is_empty)
                    on:click=move |_| army.get_untracked().update(Army::clear)>"Clear army"</button>
            </div>
            <div class="counter-selection-strip">
                <p class="panel-muted" hidden=move || !army.get().with(Army::is_empty)>
                    "Select a portrait to add a squad."
                </p>
                <ul class="counter-selected-units" aria-label="Selected squads"
                    hidden=move || army.get().with(Army::is_empty)>
                    <For each=move || army.get().with(|army| army.keys().copied().collect::<Vec<_>>())
                        key=|key| *key
                        children=move |key| view! { <SelectedSquads army=army squad=key /> }
                    />
                </ul>
            </div>
        </div>
        <div class="counter-filters" role="group" aria-label="Filter units">
            {Category::FILTERS.into_iter().map(|(category, label)| view! {
                <button class="live-control" type="button"
                    aria-pressed=move || if active.get() == category { "true" } else { "false" }
                    on:click=move |_| active.set(category)>{label}</button>
            }).collect_view()}
        </div>
        <ul class="counter-unit-grid">
            <For each=move || {
                    let category = active.get();
                    units.with_value(|units| units.iter().copied()
                        .filter(|(_, unit)| category.matches(unit)).collect::<Vec<_>>())
                }
                key=|(id, _)| *id
                children=move |(id, unit)| view! { <UnitTile army=army id=id unit=unit /> }
            />
        </ul>
    }
}

#[component]
fn UnitTile(army: Signal<RwSignal<Army>>, id: UnitId, unit: &'static PatchUnit) -> impl IntoView {
    let count = Memo::new(move |_| army.get().with(|army| unit_count(army, id)));
    let remove_highest_level = move || {
        army.get_untracked().update(|army| {
            if let Some((&key, _)) = army.range((id, 1)..=(id, 9)).next_back() {
                remove_squad(army, key);
            }
        })
    };
    view! {
        <li class="counter-unit"
            on:contextmenu=move |event| {
                event.prevent_default();
                remove_highest_level();
            }>
            <button type="button" class="counter-unit-tile"
                class:is-selected=move || count.get() != 0
                aria-disabled=move || (count.get() >= u64::from(MAX_SQUADS)).then_some("true")
                aria-label=format!("Add one {}", unit.name)
                title=format!("Add one {}. Right-click to remove one.", unit.name)
                on:click=move |_| army.get_untracked().update(|army| {
                    if unit_count(army, id) >= u64::from(MAX_SQUADS) {
                        return;
                    }
                    let level = army.range((id, 1)..=(id, 9)).next_back()
                        .map_or(1, |(&(_, level), _)| level);
                    *army.entry((id, level)).or_default() += 1;
                })>
                <UnitPortrait id=unit.id.clone() />
                <span class="counter-unit-name">{unit.name.as_str()}</span>
                <span class="mono counter-unit-count" hidden=move || count.get() == 0>
                    {move || count.get()}
                </span>
            </button>
            <button type="button" class="live-control counter-unit-remove"
                hidden=move || count.get() == 0
                aria-label=format!("Remove one {} at the highest selected level", unit.name)
                on:click=move |_| remove_highest_level()>"−"</button>
        </li>
    }
}

#[component]
fn SelectedSquads(army: Signal<RwSignal<Army>>, squad: (UnitId, u8)) -> impl IntoView {
    let (id, level) = squad;
    let id = id.to_string();
    let unit = PatchData::bundled().unit(&id);
    let name = unit.map_or_else(|| format!("Unknown unit #{id}"), |unit| unit.name.clone());
    let count = Memo::new(move |_| {
        army.get()
            .with(|army| army.get(&squad).copied().unwrap_or(0))
    });
    view! {
        <li class="counter-squad">
            {unit.map(|_| view! { <UnitPortrait id=id /> })}
            <span>{name.clone()}</span>
            <span class="mono" aria-live="polite">{move || format!("×{}", count.get())}</span>
            <select class="live-control"
                aria-label=format!("Change level of one {name} at L{level}")
                title="Change level of one squad"
                on:change=move |event| {
                    let select = event_target::<leptos::web_sys::HtmlSelectElement>(&event);
                    let new_level = select.value().parse::<u8>();
                    select.set_value(&level.to_string());
                    if let Ok(new_level) = new_level {
                        army.get_untracked().update(|army| {
                            if army.contains_key(&squad) {
                                remove_squad(army, squad);
                                let target = army.entry((squad.0, new_level)).or_default();
                                *target = target.saturating_add(1);
                            }
                        });
                    }
                }>
                {(1..=9).map(|option| view! {
                    <option value=option selected=option==level>{format!("L{option}")}</option>
                }).collect_view()}
            </select>
            <button class="live-control" type="button"
                aria-label=format!("Remove one {name} level {level}")
                on:click=move |_| army.get_untracked().update(|army| remove_squad(army, squad))>"−"</button>
        </li>
    }
}

#[component]
pub(crate) fn TacticalOutput(
    calculator: CounterCalculator,
    #[prop(optional)] on_open_counter: Option<Callback<()>>,
) -> impl IntoView {
    let compact = on_open_counter.is_some();
    let has_enemy = move || !calculator.enemy.with(Army::is_empty);
    let unknown_squads = Memo::new(move |_| {
        [calculator.enemy, calculator.own].into_iter().any(|army| {
            army.with(|army| {
                army.keys()
                    .any(|(id, _)| PatchData::bundled().unit(&id.to_string()).is_none())
            })
        })
    });
    let evaluation = calculator.evaluation;
    let enemy_ids = Memo::new(move |_| {
        calculator.enemy.with(|army| {
            let mut ids: Vec<UnitId> = army.keys().map(|&(id, _)| id).collect();
            ids.dedup();
            ids
        })
    });
    let avoid_id = if compact {
        "live-avoid-heading"
    } else {
        "counter-avoid-heading"
    }
    .to_owned();
    view! {
        <section class="live-card live-output" aria-label="Counter and simulation">
            <div class="live-panel-heading">
                <h2>"Counter & Sim"</h2>
                {on_open_counter.map(|open| view! {
                    <button class="btn-primary" type="button" on:click=move |_| open.run(())>
                        "Open Counter"
                    </button>
                })}
            </div>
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
                            <strong class="mono live-probability">{format!("{percentage:.0}%")}</strong>
                            <meter min="0" max="1" value=probability aria-label="Round win probability"></meter>
                            <p>{format!("Battle sim · {winner} · {value_diff:+.0} surviving value")}</p>
                            {(!compact).then(|| view! {
                                <p class="panel-muted">"Hybrid surrogate and battle sim use base stats and default formations."</p>
                            })}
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
                        <section class="live-estimate" aria-label="Round estimate">
                            <h3>"Round win probability"</h3>
                            <div role="status">{estimate}</div>
                            {move || unknown_squads.get().then(|| view! {
                                <p class="panel-muted">"Unknown unit IDs are omitted from the estimate."</p>
                            })}
                        </section>
                        {(!result.enemy_techs.is_empty()).then(|| view! {
                            <ul class="live-tech-notes">
                                {result.enemy_techs.iter().take(if compact { 2 } else { usize::MAX }).map(|tech| view! {
                                    <li class:live-tech-gap=!tech.equipped class:live-tech-key=tech.equipped>{tech.note()}</li>
                                }).collect_view()}
                            </ul>
                        })}
                        <div class="live-recommendations">
                            <h3>"Top counters"</h3>
                            {result.counters.is_empty().then(|| {
                                let hint = if has_enemy() { "No clear counter for this army." } else { "Add enemy squads to find counters." };
                                view! { <p class="panel-muted">{hint}</p> }
                            })}
                            <ul>
                                {result.counters.iter().take(if compact { 2 } else { 5 }).map(|counter| {
                                    let gaps = counter_gap_notes(counter, result);
                                    view! { <CounterCard counter=counter.clone() gaps=gaps compact=compact
                                        enemy_ids=enemy_ids replays=calculator.replays /> }
                                }).collect_view()}
                            </ul>
                        </div>
                        {(!result.avoid.is_empty()).then(|| view! {
                            <section class="live-avoid" aria-labelledby=avoid_id.clone()>
                                <h3 id=avoid_id.clone()>"Avoid"</h3>
                                <ul>
                                    {result.avoid.iter().take(if compact { 2 } else { 4 }).map(|avoid| view! {
                                        <li class="live-recommendation">
                                            <UnitPortrait id=avoid.unit_id.to_string() />
                                            <div>
                                                <strong>{avoid.unit_name.clone()}</strong>
                                                <p class="panel-muted">{avoid.reason.clone()}</p>
                                            </div>
                                        </li>
                                    }).collect_view()}
                                </ul>
                            </section>
                        })}
                        {(!result.tech_recommendations.is_empty()).then(|| view! {
                            <div class="live-recommendations">
                                <h3>"Tech upgrades"</h3>
                                <ul>
                                    {result.tech_recommendations.iter().take(if compact { 1 } else { 5 }).map(|tech| {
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
                                            <li class="live-recommendation">
                                                <UnitPortrait id=rec.unit_id.clone() />
                                                <div>
                                                    <strong>{label}" · "{rec.suggested_tech.clone()}</strong>
                                                    <span class="live-tech-status" class:live-tech-key=tech.equipped==Some(true)>{status}</span>
                                                    {(!compact).then(|| view! { <p class="panel-muted">{rec.reason.clone()}</p> })}
                                                </div>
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

/// Enemy anti-air gaps or upgrades that changed an air counter's score.
fn counter_gap_notes(counter: &LiveCounter, result: &LiveEvaluation) -> Vec<String> {
    let is_air = PatchData::bundled()
        .unit(&counter.unit_id.to_string())
        .is_some_and(|unit| unit.is_air);
    if !is_air {
        return Vec::new();
    }
    result.enemy_techs.iter().map(|tech| tech.note()).collect()
}

#[component]
fn CounterCard(
    counter: LiveCounter,
    gaps: Vec<String>,
    compact: bool,
    enemy_ids: Memo<Vec<UnitId>>,
    replays: Memo<ReplayMatchupIndex>,
) -> impl IntoView {
    let id = counter.unit_id;
    let empirical = Memo::new(move |_| {
        enemy_ids.with(|enemies| replays.with(|index| index.empirical_delta(id, enemies)))
    });
    let badges = [
        counter.placement.map(|placement| placement.label()),
        counter.timing.map(|timing| timing.label()),
    ];
    view! {
        <li class="live-recommendation">
            <UnitPortrait id=id.to_string() />
            <div class="live-counter-body">
                <div class="live-counter-title">
                    <strong>{counter.unit_name.clone()}</strong>
                    <span class="mono live-counter-stat" title="Counter efficiency against this army">
                        {format!("{:.0}% EFF", counter.eff_pct)}
                    </span>
                    <span class="mono live-counter-stat" title="Efficiency per 100 supply">
                        {format!("VAL {:.0}", counter.val_per_100)}
                    </span>
                </div>
                <div class="live-counter-badges">
                    {badges.into_iter().flatten().map(|label| view! {
                        <span class="live-badge">{label}</span>
                    }).collect_view()}
                    {move || empirical.get().map(|matchup| {
                        let positive = matchup.delta_pct >= 0.0;
                        view! {
                            <span class="live-badge live-badge-replay"
                                class:is-positive=positive class:is-negative=!positive
                                title=format!(
                                    "Your replays: {:.0}% smoothed round win rate over {} decided rounds against these units",
                                    matchup.win_rate * 100.0, matchup.rounds,
                                )>
                                <span class="visually-hidden">"Your replays: "</span>
                                {format!("{:+.0}% WR · {}r", matchup.delta_pct, matchup.rounds)}
                            </span>
                        }
                    })}
                </div>
                {(!compact).then(|| view! {
                    <p class="panel-muted">{counter.reason.clone()}</p>
                    {gaps.into_iter().map(|note| view! {
                        <p class="live-counter-gap">{note}</p>
                    }).collect_view()}
                })}
            </div>
        </li>
    }
}
