//! Portrait-based army editing and shared counter and simulation output.

use std::collections::BTreeMap;

use leptos::prelude::*;
use tb_analysis::CounterAction;
use tb_analysis::SurrogateModel;
use tb_analysis::armory::roster;
use tb_analysis::counters::MAX_SQUADS;
use tb_analysis::live_calc::{
    LiveArmy, LiveCounter, LiveDeviceInput, LiveEvaluation, LiveLoadout, LiveSide,
    LiveTechRecommendation, ReplayMatchupIndex, SIM_SQUADS_PER_SIDE, SimPositions, UnitId,
    evaluate_live,
};
use tb_domain::PatchData;
use tb_domain::catalog::{PatchUnit, UnitReferenceData};
use tb_domain::live::{LivePhase, LiveSession};

use crate::live::LiveBoardState;
use crate::viewmodel::HangarLoadout;

pub(crate) type Army = BTreeMap<(UnitId, u8), u32>;

#[derive(Debug, Clone, Copy)]
pub struct CounterCalculator {
    pub(crate) enemy: RwSignal<Army>,
    pub(crate) own: RwSignal<Army>,
    pub(crate) evaluation: Memo<LiveEvaluation>,
    pub(crate) live_board: Option<LiveBoardState>,
    replays: Memo<ReplayMatchupIndex>,
    /// Manual round/supply for the Counter tab (ignored while a live board is attached).
    pub(crate) manual_round: RwSignal<Option<u32>>,
    pub(crate) manual_supply: RwSignal<Option<i32>>,
}

impl CounterCalculator {
    pub fn new(
        session: Signal<LiveSession>,
        use_match_loadouts: Signal<bool>,
        hangar: ReadSignal<HangarLoadout>,
        replays: Memo<ReplayMatchupIndex>,
    ) -> Self {
        Self::build(session, use_match_loadouts, hangar, replays, None)
    }

    fn build(
        session: Signal<LiveSession>,
        use_match_loadouts: Signal<bool>,
        hangar: ReadSignal<HangarLoadout>,
        replays: Memo<ReplayMatchupIndex>,
        live_board: Option<LiveBoardState>,
    ) -> Self {
        let enemy = RwSignal::new(Army::new());
        let own = RwSignal::new(Army::new());
        let tech_context = Memo::new(move |_| {
            let (enemy_side, mut own_side) = session.with(|session| {
                if !use_match_loadouts.get() {
                    return (LiveSide::default(), LiveSide::default());
                }
                let local = session.players.iter().find(|player| player.is_local);
                let opponent = local
                    .filter(|_| session.players.len() == 2)
                    .and_then(|_| session.players.iter().find(|player| !player.is_local));
                let loadout = |player: Option<&tb_domain::live::LivePlayerInfo>| {
                    player
                        .filter(|player| !player.equipped_techs.is_empty())
                        .map(|player| player.equipped_techs.clone())
                };
                let devices = |board: &tb_domain::live::LiveBoard| {
                    let round = session.round;
                    board
                        .contraptions
                        .iter()
                        .filter(|c| round.is_none_or(|r| c.round == r))
                        .flat_map(|c| {
                            c.positions.iter().map(move |pos| LiveDeviceInput {
                                id: c.id,
                                position: (f64::from(pos.x), f64::from(pos.y)),
                            })
                        })
                        .collect()
                };
                (
                    LiveSide {
                        loadout: loadout(opponent),
                        bought_techs: session.enemy_board.bought_techs.clone(),
                        devices: devices(&session.enemy_board),
                        ..LiveSide::default()
                    },
                    LiveSide {
                        loadout: loadout(local),
                        bought_techs: session.own_board.bought_techs.clone(),
                        unlocked_units: session.own_board.unlocked_units.clone(),
                        devices: devices(&session.own_board),
                        ..LiveSide::default()
                    },
                )
            });
            if own_side.loadout.is_none() {
                own_side.loadout = hangar.with(|hangar| {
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
                });
            }
            (enemy_side, own_side)
        });
        let manual_round = RwSignal::new(None);
        let manual_supply = RwSignal::new(None);
        // Round and reactor HP feed the estimate in live mode; the Counter tab
        // falls back to the manually entered round/supply.
        let fight_context = Memo::new(move |_| {
            if live_board.is_none() {
                return Some((manual_round.get(), None, None, manual_supply.get()));
            }
            live_board.and_then(|_| {
                session.with(|session| {
                    let hp = |local: bool| {
                        session
                            .players
                            .iter()
                            .find(|player| player.is_local == local)
                            .and_then(|player| player.reactor_hp)
                            .map(i64::from)
                    };
                    let two_players = session.players.len() == 2;
                    let supply = session
                        .players
                        .iter()
                        .find(|player| player.is_local)
                        .and_then(|player| player.round_supply.get(&session.round?))
                        .and_then(|supply| supply.remaining.or(supply.opening));
                    Some((
                        session.round,
                        hp(true),
                        hp(false).filter(|_| two_players),
                        supply,
                    ))
                })
            })
        });
        let evaluation = Memo::new(move |_| {
            let (round, own_hp, enemy_hp, remaining_supply) =
                fight_context.get().unwrap_or_default();
            let (own_squads, enemy_squads) = match live_board {
                Some(board) => board.sides(),
                None => {
                    let squads = |army: &Army| {
                        let entries: LiveArmy = army
                            .iter()
                            .map(|(&(id, level), &count)| (id, count, level))
                            .collect();
                        LiveSide::from_army(&entries, None).squads
                    };
                    (own.with(squads), enemy.with(squads))
                }
            };
            tech_context.with(|(enemy_side, own_side)| {
                evaluate_live(
                    &LiveSide {
                        squads: enemy_squads,
                        reactor_hp: enemy_hp,
                        ..enemy_side.clone()
                    },
                    &LiveSide {
                        squads: own_squads,
                        reactor_hp: own_hp,
                        remaining_supply,
                        // What-if deltas cost up to twenty extra fights per
                        // evaluation; skip them while idle/waiting and only
                        // compute them for the manual Counter tab or during
                        // an actually running match.
                        compute_deltas: live_board.is_none()
                            || session.with(|s| {
                                matches!(s.phase, LivePhase::Deploying | LivePhase::Fighting)
                            }),
                        ..own_side.clone()
                    },
                    round,
                )
            })
        });
        Self {
            enemy,
            own,
            evaluation,
            live_board,
            replays,
            manual_round,
            manual_supply,
        }
    }

    pub fn new_live(
        session: Signal<LiveSession>,
        watching: Signal<bool>,
        hangar: ReadSignal<HangarLoadout>,
        replays: Memo<ReplayMatchupIndex>,
    ) -> Self {
        let has_session = Memo::new(move |_| {
            watching.get() && session.with(|session| session.phase != LivePhase::Idle)
        });
        let board = LiveBoardState::new(session, watching);
        let calculator = Self::build(session, has_session.into(), hangar, replays, Some(board));
        Effect::new(move |_| {
            let (own, enemy) = board.armies();
            batch(|| {
                if calculator.own.with_untracked(|current| *current != own) {
                    calculator.own.set(own);
                }
                if calculator.enemy.with_untracked(|current| *current != enemy) {
                    calculator.enemy.set(enemy);
                }
            });
        });
        calculator
    }
}

#[component]
pub fn CounterView(calculator: CounterCalculator) -> impl IntoView {
    view! {
        <section class="live-stage" aria-labelledby="counter-heading">
            <div class="live-content">
                <div class="live-page-heading">
                    <h1 class="section-heading" id="counter-heading">"Counter calculator"</h1>
                </div>
                <div class="live-layout">
                    <ArmyEditor calculator=calculator />
                    <TacticalOutput calculator=calculator />
                </div>
            </div>
        </section>
    }
}

#[component]
fn ArmyEditor(calculator: CounterCalculator) -> impl IntoView {
    let my_army = RwSignal::new(false);
    view! {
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
            {calculator.live_board.is_none().then(|| view! {
                <div class="counter-manual-context">
                    <label>
                        <span>"Round"</span>
                        <input type="number" min="1" max="30" placeholder="—"
                            prop:value=move || calculator.manual_round.get().map_or_else(String::new, |round| round.to_string())
                            on:input=move |ev| {
                                calculator.manual_round.set(event_target_value(&ev).parse().ok());
                            } />
                    </label>
                    <label>
                        <span>"Supply left"</span>
                        <input type="number" min="0" placeholder="—"
                            prop:value=move || calculator.manual_supply.get().map_or_else(String::new, |supply| supply.to_string())
                            on:input=move |ev| {
                                calculator.manual_supply.set(event_target_value(&ev).parse().ok());
                            } />
                    </label>
                </div>
            })}
            <ArmyBuilder
                army=Signal::derive(move || if my_army.get() { calculator.own } else { calculator.enemy })
            />
        </section>
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Category {
    All,
    Chaff,
    Frontline,
    Ranged,
    Air,
    GiantTitan,
}

impl Category {
    pub(crate) const FILTERS: [(Self, &'static str); 6] = [
        (Self::All, "All"),
        (Self::Chaff, "Chaff"),
        (Self::Frontline, "Frontline"),
        (Self::Ranged, "Ranged"),
        (Self::Air, "Air"),
        (Self::GiantTitan, "Giant/Titan"),
    ];

    pub(crate) fn matches(self, unit: &PatchUnit) -> bool {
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

pub(crate) fn picker_units() -> Vec<(UnitId, &'static PatchUnit)> {
    let patch = PatchData::bundled();
    let mut units: Vec<_> = roster(patch, UnitReferenceData::bundled())
        .into_iter()
        .filter_map(|entry| Some((entry.unit.id.parse::<UnitId>().ok()?, entry.unit)))
        .collect();
    units.sort_by_key(|(_, unit)| &unit.name);
    units
}

#[component]
fn ArmyBuilder(army: Signal<RwSignal<Army>>) -> impl IntoView {
    let units = StoredValue::new(picker_units());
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
pub(crate) fn TacticalOutput(calculator: CounterCalculator) -> impl IntoView {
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
    view! {
        <section class="live-card live-output" aria-label="Counter and simulation">
            <div class="live-panel-heading">
                <h2>"Counter & Sim"</h2>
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
                        let positions_label = match result.sim_positions {
                            SimPositions::Exact => "Exact positions",
                            SimPositions::Mixed => "Mixed / estimated positions",
                            SimPositions::DefaultFormations => "Default formation — rough estimate",
                        };
                        view! {
                            <strong class="mono live-probability">{format!("{percentage:.0}%")}</strong>
                            <meter min="0" max="1" value=probability aria-label="Round win probability"></meter>
                            <p>{format!("Battle sim · {winner} · {value_diff:+.0} surviving value")}</p>
                            <p class="panel-muted">
                                {format!(
                                    "{positions_label} · {} of {} squads placed",
                                    result.placed_squads, result.total_squads,
                                )}
                            </p>
                        }.into_any()
                    } else {
                        let hint = if result.simulation_over_limit {
                            format!("Estimate supports up to {SIM_SQUADS_PER_SIDE} squads per army.")
                        } else {
                            "Add supported squads to both armies for a round estimate.".to_owned()
                        };
                        view! { <p class="panel-muted">{hint}</p> }.into_any()
                    };
                    let checkpoint = SurrogateModel::baseline().checkpoint().clone();
                    view! {
                        <section class="live-estimate" aria-label="Round estimate">
                            <h3>"Round win probability"</h3>
                            <div role="status">{estimate}</div>
                            {move || unknown_squads.get().then(|| view! {
                                <p class="panel-muted">"Unknown unit IDs are omitted from the estimate."</p>
                            })}
                            <p class="panel-muted">
                                {format!(
                                    "Bundled model · trained on {} matches · CV accuracy {:.0}%",
                                    checkpoint.trained_matches,
                                    checkpoint.cv_accuracy.unwrap_or_default() * 100.0,
                                )}
                            </p>
                        </section>
                        {(!result.enemy_techs.is_empty()).then(|| view! {
                            <ul class="live-tech-notes">
                                {result.enemy_techs.iter().map(|tech| view! {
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
                                {result.counters.iter().take(5).enumerate().map(|(rank, counter)| view! {
                                    <CounterCard rank=rank counter=counter.clone()
                                        enemy_ids=enemy_ids replays=calculator.replays />
                                }).collect_view()}
                            </ul>
                        </div>
                        {(!result.avoid.is_empty()).then(|| view! {
                            <section class="live-avoid" aria-labelledby="counter-avoid-heading">
                                <h3 id="counter-avoid-heading">"Avoid"</h3>
                                <ul>
                                    {result.avoid.iter().take(4).map(|avoid| view! {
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
                        {(!result.tech_recommendations.is_empty()).then(|| {
                            let (buyable, hangar_change): (Vec<_>, Vec<_>) = result
                                .tech_recommendations
                                .iter()
                                .partition(|tech| tech.equipped != Some(false));
                            view! {
                                <div class="live-recommendations">
                                    <h3>"Tech upgrades"</h3>
                                    <ul>
                                        {buyable.iter().take(5).map(|tech| view! {
                                            <TechCard tech=(*tech).clone() />
                                        }).collect_view()}
                                    </ul>
                                    {(!hangar_change.is_empty()).then(|| view! {
                                        <div>
                                            <h4 class="panel-muted">"Needs a Hangar change"</h4>
                                            <ul>
                                                {hangar_change.iter().take(3).map(|tech| view! {
                                                    <TechCard tech=(*tech).clone() />
                                                }).collect_view()}
                                            </ul>
                                        </div>
                                    })}
                                </div>
                            }
                        })}
                    }
                })}
            </div>
        </section>
    }
}

#[component]
fn CounterCard(
    rank: usize,
    counter: LiveCounter,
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
    // One-line score decomposition: where the ranking score differs from raw efficiency.
    let mut breakdown = String::new();
    if counter.gap_discount_pts >= 1.0 {
        breakdown.push_str(&format!(
            "already covered −{:.0} · ",
            counter.gap_discount_pts
        ));
    }
    if counter.avoid_penalty_pts >= 1.0 {
        breakdown.push_str(&format!("punished −{:.0} · ", counter.avoid_penalty_pts));
    }
    if counter.style_bonus {
        breakdown.push_str("play-style fit +10% · ");
    }
    if counter.chaff_saturated {
        breakdown.push_str("chaff-heavy board · ");
    }
    if counter.over_budget {
        breakdown.push_str("over budget · ");
    }
    let breakdown = (!breakdown.is_empty()).then(|| {
        format!(
            "Score {:.0} · base {:.0}% EFF · {breakdown}",
            counter.score, counter.eff_pct
        )
        .trim_end()
        .trim_end_matches('·')
        .trim()
        .to_owned()
    });
    let cost_line = format!(
        "{:.0} supply{}",
        counter.unit_cost,
        if counter.unlock_cost > 0.0 {
            format!(" + {:.0} unlock", counter.unlock_cost)
        } else {
            String::new()
        }
    );
    view! {
        <li class="live-recommendation">
            <UnitPortrait id=id.to_string() />
            <div class="live-counter-body">
                <div class="live-counter-title">
                    <strong>{format!("{} · {}", rank + 1, counter.unit_name.clone())}</strong>
                    <span class="mono live-counter-stat" title="Counter efficiency against this army, before coverage/budget adjustments">
                        {format!("{:.0}% EFF", counter.eff_pct)}
                    </span>
                    <span class="mono live-counter-stat" title="Efficiency per 100 supply">
                        {format!("VAL {:.0}", counter.val_per_100)}
                    </span>
                    {counter.delta_pp.map(|delta| view! {
                        <span class="live-badge live-badge-delta" class:is-negative=delta < 0.0
                            title="Simulated win-chance change from adding one squad to your current army">
                            {format!("{delta:+.1} pp with +1")}
                        </span>
                    })}
                </div>
                <div class="live-counter-badges">
                    {badges.into_iter().flatten().map(|label| view! {
                        <span class="live-badge">{label}</span>
                    }).collect_view()}
                    {counter.over_budget.then(|| view! {
                        <span class="live-badge" title="One squad costs more than you can spend this round">
                            "Over budget"
                        </span>
                    })}
                    {move || empirical.get().map(|matchup| {
                        let positive = matchup.delta_pct >= 0.0;
                        let small_sample = matchup.rounds < 8;
                        view! {
                            <span class="live-badge live-badge-replay"
                                class:is-positive=positive class:is-negative=!positive class:is-small=small_sample
                                title=format!(
                                    "Your replays: {:.0}% smoothed round win rate (95% CI {:.0}–{:.0}%) over {} decided rounds against these units",
                                    matchup.win_rate * 100.0,
                                    matchup.win_rate_lo * 100.0,
                                    matchup.win_rate_hi * 100.0,
                                    matchup.rounds,
                                )>
                                <span class="visually-hidden">"Your replays: "</span>
                                {format!(
                                    "{:+.0}% WR · {}r{}",
                                    matchup.delta_pct,
                                    matchup.rounds,
                                    if small_sample { " · small n" } else { "" },
                                )}
                            </span>
                        }
                    })}
                </div>
                {(!counter.answers.is_empty()).then(|| view! {
                    <div class="live-counter-chips">
                        {counter.answers.iter().take(3).map(|answer| view! {
                            <span class="live-chip live-chip-good" title=answer.reason.clone()>
                                {format!("✓ {}", answer.target_name)}
                            </span>
                        }).collect_view()}
                        {counter.punishers.iter().take(2).map(|name| view! {
                            <span class="live-chip live-chip-bad">
                                {format!("⚠ punished by {name}")}
                            </span>
                        }).collect_view()}
                    </div>
                })}
                <p class="panel-muted">
                    <strong>{format!("Best into {}: ", counter.target_name)}</strong>
                    {counter.reason.clone()}
                </p>
                {breakdown.map(|text| view! {
                    <p class="live-counter-breakdown">{text}</p>
                })}
                <p class="live-counter-breakdown">{cost_line}</p>
            </div>
        </li>
    }
}

#[component]
fn TechCard(tech: LiveTechRecommendation) -> impl IntoView {
    let rec = &tech.recommendation;
    let label = if rec.action == CounterAction::OnBoardTech {
        format!("Upgrade {}", rec.unit_name)
    } else {
        rec.unit_name.clone()
    };
    let status = match tech.equipped {
        Some(true) => "In your loadout",
        Some(false) => "Outside your loadout",
        None => "Loadout unknown",
    };
    view! {
        <li class="live-recommendation">
            <UnitPortrait id=rec.unit_id.clone() />
            <div>
                <strong>{label}" · "{rec.suggested_tech.clone()}</strong>
                <span class="live-tech-status" class:live-tech-key=tech.equipped==Some(true)>{status}</span>
                <div class="live-counter-badges">
                    {tech.cost.map(|cost| view! {
                        <span class="live-badge" title="Supply for this tech (plus unit/unlock for a new purchase)">
                            {format!("{cost:.0} supply")}
                        </span>
                    })}
                    {tech.over_budget.then(|| view! {
                        <span class="live-badge">"Over budget"</span>
                    })}
                    {tech.delta_pp.map(|delta| view! {
                        <span class="live-badge live-badge-delta" class:is-negative=delta < 0.0
                            title="Simulated win-chance change from applying this tech">
                            {format!("{delta:+.1} pp")}
                        </span>
                    })}
                </div>
                {(!rec.threat_units.is_empty()).then(|| view! {
                    <p class="panel-muted">
                        <strong>"Answers: "</strong>
                        {rec.threat_units.join(", ")}
                    </p>
                })}
                <p class="panel-muted">{rec.reason.clone()}</p>
                {rec.pivot_warning.clone().map(|warning| view! {
                    <p class="live-tech-status">{warning}</p>
                })}
            </div>
        </li>
    }
}
