//! Desktop-only coaching panel for replay analysis.
//!
//! Invokes the native desktop `coach` / `cancel_coach` commands through callbacks
//! supplied by `apps/web`. Never displays win probabilities; shows estimated
//! cost, location, mean/worst-case margin, downside notes and elapsed time on a
//! projected board.

use std::collections::BTreeMap;

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_actions::{AREA_SKILLS, Availability, Decision};
use tb_analysis::live_calc::LiveSquadInput;
use tb_analysis::live_calc::{LiveDeviceInput, LiveSide};
use tb_domain::live::LiveSession;
use tb_domain::{PatchData, msg};
use tb_search::{Recommendation, Report};

use crate::board_export::{BoardExport, BoardExportCallbacks, ExportBoard};
use crate::components::{DropdownOption, ThemeSelect};
use crate::i18n::{render, translate};
use crate::tr;

/// Request to run the native desktop coach on a sanitized decision snapshot.
#[derive(Debug, Clone)]
pub struct CoachRequest {
    pub decision: Decision,
    pub on_complete: Callback<Result<Report, String>>,
}

/// Desktop IPC callbacks for running and cancelling coaching.
#[derive(Debug, Clone, Copy)]
pub struct CoachCallbacks {
    pub on_coach: Callback<CoachRequest>,
    pub on_cancel: Callback<()>,
}

#[derive(Debug, Clone, PartialEq, Default)]
enum CoachState {
    #[default]
    Idle,
    Running,
    Done(Report),
    Error(String),
}

/// Strip recorded round outcomes and replace player identities with fixed
/// `"blue"` / `"red"` keys before crossing the Tauri IPC boundary.
pub(crate) fn sanitize_decision(mut decision: Decision) -> Decision {
    decision.round.outcome = None;
    let orig_blue = decision.blue;
    let orig_red = decision.red;

    let mut players = BTreeMap::new();
    if let Some(mut blue_state) = decision.round.players.remove(&orig_blue) {
        blue_state.actions.clear();
        blue_state.removed_units.clear();
        blue_state.player_id = "blue".to_owned();
        players.insert("blue".to_owned(), blue_state);
    }
    if let Some(mut red_state) = decision.round.players.remove(&orig_red) {
        red_state.actions.clear();
        red_state.removed_units.clear();
        red_state.player_id = "red".to_owned();
        players.insert("red".to_owned(), red_state);
    }

    decision.round.players = players;
    decision.blue = "blue".to_owned();
    decision.red = "red".to_owned();
    decision
}

/// Build a sanitized [`Decision`] from the Live view's current editable armies.
pub(crate) fn build_live_decision(
    own_squads: &[LiveSquadInput],
    enemy_squads: &[LiveSquadInput],
    own_is_blue: bool,
    session: &LiveSession,
    supply: u32,
    slots: u8,
) -> Option<Decision> {
    if own_squads.is_empty()
        || enemy_squads.is_empty()
        || session
            .mode
            .is_some_and(|mode| mode != tb_domain::MatchMode::OneVsOne)
    {
        return None;
    }
    let round = session.round.unwrap_or(1);
    let side = |local: bool, squads: &[LiveSquadInput]| {
        let board = if local {
            &session.own_board
        } else {
            &session.enemy_board
        };
        let player = session
            .players
            .iter()
            .find(|p| p.is_local == local)
            .or_else(|| {
                session
                    .is_spectating
                    .then(|| session.players.get(usize::from(!local)))
                    .flatten()
            });
        let is_blue = local == own_is_blue;
        let fallback_y = if is_blue { -150.0 } else { 150.0 };
        let mut fallback_idx = 0usize;
        let squads: Vec<LiveSquadInput> = squads
            .iter()
            .cloned()
            .map(|mut squad| {
                if squad.position.is_none() {
                    let col = (fallback_idx % 7) as f64 - 3.0;
                    let row = (fallback_idx / 7) as f64;
                    let y = if is_blue {
                        (fallback_y - row * 35.0).max(-260.0)
                    } else {
                        (fallback_y + row * 35.0).min(260.0)
                    };
                    squad.position = Some((col * 60.0, y));
                    squad.estimated = true;
                    fallback_idx += 1;
                }
                squad
            })
            .collect();
        LiveSide {
            squads,
            bought_techs: board.bought_techs.clone(),
            unlocked_units: board.unlocked_units.clone(),
            reactor_hp: player.and_then(|p| p.reactor_hp).map(i64::from),
            loadout: player.map(|p| p.equipped_techs.clone()),
            remaining_supply: if local {
                i32::try_from(supply).ok()
            } else {
                player.and_then(|p| p.round_supply.get(&round)?.remaining)
            },
            devices: board
                .contraptions
                .iter()
                .filter(|c| c.round == round)
                .flat_map(|c| {
                    c.positions.iter().map(move |p| LiveDeviceInput {
                        id: c.id,
                        position: (f64::from(p.x), f64::from(p.y)),
                    })
                })
                .collect(),
        }
    };
    let own = side(true, own_squads);
    let enemy = side(false, enemy_squads);
    let (blue, red) = if own_is_blue {
        (&own, &enemy)
    } else {
        (&enemy, &own)
    };
    let mut d =
        Decision::from_live(blue, red, round, None, Some(slots), PatchData::bundled()).ok()?;
    d.own_blue = own_is_blue;
    for player in &session.players {
        let key = if player.is_local == own_is_blue {
            "blue"
        } else {
            "red"
        };
        d.round.players.get_mut(key)?.specialist_id = player.specialist_id.clone();
    }
    let patch = PatchData::bundled();
    for (key, state) in &mut d.round.players {
        let board = if (key == "blue") == own_is_blue {
            &session.own_board
        } else {
            &session.enemy_board
        };
        let mut add = |id: String, name: String| {
            state.tower_upgrades.push(tb_domain::ActionRef {
                id,
                name,
                is_unknown: false,
                position: None,
                additional_positions: Vec::new(),
            })
        };
        for pick in board.build_skills.iter().filter(|p| p.round == round) {
            let id = pick.id.to_string();
            if let Some(entry) = patch.towers.get(&id) {
                add(id, entry.name.clone());
            }
        }
        for pick in board.research.iter().filter(|p| p.round <= round) {
            let id = pick.id.to_string();
            if let Some(entry) = patch.blueprints.get(&id) {
                add(id, entry.name.clone());
            }
        }
        for pick in board
            .tower_upgrades
            .iter()
            .filter(|p| p.round <= round && p.id < 2)
        {
            add(
                format!("strengthen:{}", pick.id),
                format!("Strengthen tower {}", pick.id + 1),
            );
        }
    }
    d.supply = supply;
    d.inferred = true;
    tb_actions::project_positions(&mut d, patch).ok()?;
    Some(d)
}

#[component]
pub(crate) fn CoachPanel(
    callbacks: CoachCallbacks,
    build_decision: Callback<(u32, u8), Option<Decision>>,
    invalidate_key: Signal<u64>,
    default_supply: Signal<u32>,
    #[prop(optional_no_strip)] on_export: Option<BoardExportCallbacks>,
    #[prop(default = 2)] default_slots: u8,
    #[prop(default = msg!("Add units on the board to run coaching."))] empty_hint: &'static str,
    #[prop(default = msg!("Projected board · Estimates only"))] projected_label: &'static str,
) -> impl IntoView {
    let supply = RwSignal::new(default_supply.get_untracked());
    let slots = RwSignal::new(default_slots.min(6));
    let ready = RwSignal::new(String::new());
    let target = RwSignal::new(None::<usize>);
    let refund = RwSignal::new(None::<u32>);
    let unlocks = RwSignal::new(1u8);
    let xp = RwSignal::new(Vec::<usize>::new());
    let hypothetical = RwSignal::new(false);
    let squads = Memo::new(move |_| {
        invalidate_key.get();
        let Some(d) = build_decision.run((0, 0)) else {
            return Vec::new();
        };
        d.round.players[d.own_id()]
            .units
            .iter()
            .enumerate()
            .map(|(i, u)| {
                let name = PatchData::bundled()
                    .unit(&u.unit_id)
                    .map_or(u.unit_id.as_str(), |p| p.name.as_str());
                tr!("#{} {} Lv {} ({}, {})", i + 1, name, u.level, u.x, u.y)
            })
            .collect::<Vec<_>>()
    });
    Effect::new(move |_| {
        invalidate_key.get();
        ready.set(String::new());
        target.set(None);
        refund.set(None);
        unlocks.set(1);
        xp.set(Vec::new());
        hypothetical.set(false);
    });
    let coach_seq = RwSignal::new(0u64);
    let state = RwSignal::new(CoachState::Idle);

    // Sync supply when the underlying round/session supply changes.
    Effect::new(move |_| {
        supply.set(default_supply.get());
    });

    // Invalidate in-flight or displayed results on any board/round/control edit,
    // cancelling the native coach job if one is currently running.
    Effect::new(move |_| {
        let _ = invalidate_key.get();
        let _ = supply.get();
        let _ = slots.get();
        ready.with(|_| ());
        target.get();
        refund.get();
        unlocks.get();
        xp.with(|_| ());
        hypothetical.get();
        coach_seq.update(|seq| *seq += 1);
        if matches!(state.get_untracked(), CoachState::Running) {
            callbacks.on_cancel.run(());
        }
        state.set(CoachState::Idle);
    });

    on_cleanup(move || {
        if matches!(state.try_get_untracked(), Some(CoachState::Running)) {
            let _ = callbacks.on_cancel.try_run(());
        }
    });

    let cancel_coach = move |_| {
        coach_seq.update(|seq| *seq += 1);
        if matches!(state.get_untracked(), CoachState::Running) {
            callbacks.on_cancel.run(());
        }
        state.set(CoachState::Idle);
    };

    let run_coach = move |_| {
        let current_supply = supply.get_untracked();
        let current_slots = slots.get_untracked().min(6);
        let Some(raw_decision) = build_decision.run((current_supply, current_slots)) else {
            state.set(CoachState::Error(empty_hint.to_owned()));
            return;
        };
        let mut decision = sanitize_decision(raw_decision);
        let skill = ready.get_untracked();
        let mut availability = Availability {
            unlocks: Some(unlocks.get_untracked()),
            full_xp: (!hypothetical.get_untracked()).then(|| xp.get_untracked()),
            ..Default::default()
        };
        match skill.as_str() {
            "900001" => {
                let Some(pair) = target.get_untracked().zip(refund.get_untracked()) else {
                    state.set(CoachState::Error(
                        msg!("Choose a squad and enter its recovery refund.").into(),
                    ));
                    return;
                };
                availability.recovery = Some(pair);
            }
            "1000001" => {
                let Some(index) = target.get_untracked() else {
                    state.set(CoachState::Error(
                        msg!("Choose a squad to redeploy.").into(),
                    ));
                    return;
                };
                availability.redeploy = Some(index);
            }
            "" => {}
            _ => availability.ready_skill = Some(skill),
        }
        decision.availability = availability;
        if !hypothetical.get_untracked() && decision.loadouts.is_none() {
            decision.loadouts = Some(Default::default());
        }
        coach_seq.update(|seq| *seq += 1);
        let seq = coach_seq.get_untracked();
        state.set(CoachState::Running);
        let on_complete = Callback::new(move |result: Result<Report, String>| {
            if coach_seq.try_get_untracked() != Some(seq) {
                return;
            }
            let next = match result {
                Ok(report) => CoachState::Done(report),
                Err(message) => CoachState::Error(message),
            };
            let _ = state.try_set(next);
        });
        callbacks.on_coach.run(CoachRequest {
            decision,
            on_complete,
        });
    };

    view! {
        <section class="coach-panel" aria-label=tr!("Coaching estimates")>
            <div class="live-panel-heading">
                <h3>{tr!("Coach")}</h3>
                <span class="coach-badge">{translate(projected_label)}</span>
            </div>
            <details class="coach-availability">
                <summary>{tr!("Available actions")}</summary>
                <label class="coach-field">{tr!("Remaining unlocks")}
                    <ThemeSelect
                        value=Signal::derive(move || unlocks.get().to_string())
                        options=Signal::derive(|| (0..=2u8).map(|value| {
                            DropdownOption::new(value.to_string(), value.to_string())
                        }).collect())
                        on_change=Callback::new(move |value: String| {
                            unlocks.set(value.parse().unwrap_or(0));
                        })
                        aria_label=tr!("Remaining unlocks").to_owned()
                        class="live-control".to_owned()
                    />
                </label>
                <label class="coach-field">{tr!("Ready commander skill")}
                    <ThemeSelect
                        value=Signal::derive(move || ready.get())
                        options=Signal::derive(|| {
                            let mut list = vec![DropdownOption::new("", tr!("None confirmed"))];
                            for id in ["900001", "1000001"].into_iter().chain(AREA_SKILLS.iter().copied()) {
                                let Some(entry) = PatchData::bundled().spells.get(id) else { continue };
                                let label = match id {
                                    "1500001" => tr!("Mobile Beacon (blueprint)"),
                                    "1500002" => tr!("Mobile Beacon (card)"),
                                    _ => entry.name.as_str(),
                                };
                                list.push(DropdownOption::new(id, label));
                            }
                            list
                        })
                        on_change=Callback::new(move |value: String| {
                            ready.set(value);
                            target.set(None);
                            refund.set(None);
                        })
                        aria_label=tr!("Ready commander skill").to_owned()
                        class="live-control".to_owned()
                    />
                </label>
                {move ||matches!(ready.get().as_str(),"900001"|"1000001").then(||view!{
                    <label class="coach-field">{tr!("Target squad")}
                        <ThemeSelect
                            value=Signal::derive(move || target.get().map(|i| i.to_string()).unwrap_or_default())
                            options=Signal::derive(move || {
                                let mut list = vec![DropdownOption::new("", tr!("Choose squad"))];
                                list.extend(
                                    squads.get().into_iter().enumerate().map(|(i, label)| {
                                        DropdownOption::new(i.to_string(), label)
                                    }),
                                );
                                list
                            })
                            on_change=Callback::new(move |value: String| {
                                target.set(value.parse().ok());
                                refund.set(None);
                            })
                            aria_label=tr!("Target squad").to_owned()
                            class="live-control".to_owned()
                        />
                    </label>
                })}
                {move ||(ready.get()=="900001").then(||view!{
                    <label class="coach-field">{tr!("Displayed refund")}
                        <input type="number" min="0" max="10000" class="live-control"
                            prop:value=move ||refund.get().map(|n|n.to_string()).unwrap_or_default()
                            on:input=move |ev|refund.set(event_target_value(&ev).parse().ok().filter(|n|*n<=10000))/>
                    </label>
                })}
                <label><input type="checkbox" prop:checked=move ||hypothetical.get()
                    on:change=move |ev|hypothetical.set(event_target_checked(&ev))/>" "{tr!("Allow hypothetical XP and unknown replay techs")}</label>
                <details><summary>{tr!("Squads with full XP")}</summary>
                    {move ||squads.get().into_iter().enumerate().map(|(i,label)|view!{
                        <label><input type="checkbox" prop:checked=move ||xp.with(|v|v.contains(&i))
                            on:change=move |ev|xp.update(|v|{v.retain(|n|*n!=i);if event_target_checked(&ev){v.push(i);}})/>{label}</label>
                    }).collect_view()}
                </details>
            </details>
            <div class="coach-controls">
                <label class="coach-field">
                    <span>{tr!("Extra supply")}</span>
                    <input
                        class="live-control mono"
                        type="number"
                        min="0"
                        step="50"
                        prop:value=move || supply.get().to_string()
                        on:input=move |ev| {
                            if let Ok(value) = event_target_value(&ev).trim().parse::<u32>() {
                                supply.set(value);
                            }
                        }
                    />
                </label>
                <label class="coach-field">
                    <span>{tr!("Slots")}</span>
                    <ThemeSelect
                        value=Signal::derive(move || slots.get().to_string())
                        options=Signal::derive(|| (0..=6u8).map(|count| {
                            DropdownOption::new(count.to_string(), count.to_string())
                        }).collect())
                        on_change=Callback::new(move |value: String| {
                            if let Ok(value) = value.parse::<u8>() {
                                slots.set(value.min(6));
                            }
                        })
                        aria_label=tr!("Coach slots").to_owned()
                        class="live-control mono".to_owned()
                    />
                </label>
                <div class="coach-actions">
                    <button
                        class="live-control coach-run"
                        type="button"
                        disabled=move || matches!(state.get(), CoachState::Running)
                        aria-busy=move || matches!(state.get(), CoachState::Running).to_string()
                        on:click=run_coach
                    >
                        {move || if matches!(state.get(), CoachState::Running) {
                            tr!("Coaching…")
                        } else {
                            tr!("Coach")
                        }}
                    </button>
                    {move || matches!(state.get(), CoachState::Running).then(|| view! {
                        <button
                            class="live-control coach-cancel"
                            type="button"
                            on:click=cancel_coach
                        >
                            {tr!("Cancel")}
                        </button>
                    })}
                </div>
            </div>
            {move || match state.get() {
                CoachState::Idle => view! {
                    <p class="panel-muted small">
                        {tr!("Compare extra plays against saving. Set the extra supply and slots to test on this recorded board.")}
                    </p>
                }.into_any(),
                CoachState::Running => view! {
                    <p class="panel-muted small" role="status" aria-live="polite">
                        {tr!("Evaluating candidate plays on the projected board…")}
                    </p>
                }.into_any(),
                CoachState::Error(message) => view! {
                    <p class="coach-error" role="alert">
                        {tr!("Coach unavailable: {}", translate(&message))}
                    </p>
                }.into_any(),
                CoachState::Done(report) => {
                    let map_id = build_decision.run((0, 0)).and_then(|d| d.map_id);
                    let meta = if report.refused > 0 {
                        tr!(
                            "{} ms · {} evaluated · {} refused",
                            report.elapsed_ms, report.evaluated, report.refused
                        )
                    } else {
                        tr!("{} ms · {} evaluated", report.elapsed_ms, report.evaluated)
                    };
                    view! {
                        <div class="coach-results" role="status" aria-live="polite">
                            <div class="coach-meta">
                                <span class="mono panel-muted">{meta}</span>
                                {(report.cache_hits>0).then(||view!{<span class="coach-flag">{tr!("{} cached", report.cache_hits)}</span>})}
                                {report.refusal.map(|reason|view!{<p class="coach-downside">{translate(&reason).to_owned()}</p>})}
                                {report.inferred.then(|| view! {
                                    <span class="coach-flag">{tr!("Inferred board")}</span>
                                })}
                                {report.timed_out.then(|| view! {
                                    <span class="coach-flag coach-flag-warn">{tr!("Timed out")}</span>
                                })}
                            </div>
                            {if report.rows.is_empty() {
                                view! {
                                    <p class="panel-muted small">
                                        {tr!("No paired fights completed. Check the board or try again.")}
                                    </p>
                                }.into_any()
                            } else {
                                view! {
                                    <ul class="coach-list">
                                        {report.rows.into_iter().enumerate().map(|(index, row)| render_row(index == 0, row, on_export, map_id)).collect_view()}
                                    </ul>
                                }.into_any()
                            }}
                        </div>
                    }.into_any()
                }
            }}
        </section>
    }
}

fn render_row(
    top: bool,
    row: Recommendation,
    on_export: Option<BoardExportCallbacks>,
    map_id: Option<i32>,
) -> impl IntoView {
    let board = StoredValue::new(row.board);
    let alternative = !row.is_save;
    let worst_positive = row.worst_margin > 0;
    let worst_negative = row.worst_margin < 0;
    view! {
        <li class="coach-row" class:is-top=top>
            <div class="coach-row-head">
                <span class="coach-row-label">
                    {render(&row.label)}
                    {top.then(|| view! { <span class="coach-flag coach-top-flag">{tr!("Top pick")}</span> })}
                </span>
                <span class="mono coach-row-cost">{tr!("{} supply", row.cost)}</span>
            </div>
            <div class="coach-row-metrics mono">
                <span class="coach-metric">
                    {tr!("Avg margin {}", format!("{:+.0}", row.mean_margin))}
                </span>
                <span
                    class="coach-metric coach-worst"
                    class:is-positive=worst_positive
                    class:is-negative=worst_negative
                >
                    {tr!("Worst {}", format!("{:+.0}", row.worst_margin))}
                </span>
                <span class="panel-muted">
                    {tr!("{} of {} fights won", row.wins, row.trials)}
                </span>
            </div>
            {alternative.then(|| view! {
                <p class="coach-downside">{tr!(
                    "Vs saving · average {} · worst {}",
                    format!("{:+.1}", row.gain_vs_save),
                    format!("{:+}", row.worst_gain_vs_save)
                )}</p>
            })}
            {row.matchup.map(|text| view! {
                <p class="coach-downside">
                    <span class="coach-note-kind">{tr!("Matchup")}</span>{render(&text)}
                </p>
            })}
            <p class="coach-downside">
                <span class="coach-note-kind">{tr!("Worst opposing response")}</span>{render(&row.downside)}
            </p>
            {on_export.map(|callbacks| view! {
                <BoardExport callbacks=callbacks board=Callback::new(move |()| Some(ExportBoard {
                    round: board.get_value(),
                    blue: "blue".to_owned(),
                    red: "red".to_owned(),
                    map_id,
                })) />
            })}
        </li>
    }
}

#[component]
pub(crate) fn ReplayCoach(
    callbacks: CoachCallbacks,
    snapshot: StoredValue<tb_domain::MatchSnapshot>,
    round: ReadSignal<usize>,
    player: Memo<usize>,
    on_export: Option<BoardExportCallbacks>,
) -> impl IntoView {
    let key = Signal::derive(move || (round.get() as u64) << 32 | player.get() as u64);
    let decision = move |supply, slots| {
        snapshot.with_value(|s| {
            let id = &s.meta.players.get(player.get_untracked())?.id;
            let number = s.rounds.get(round.get_untracked())?.round_number;
            Decision::from_replay_round(s, number, id, supply, slots).ok()
        })
    };
    let default_supply = Signal::derive(move || {
        key.get();
        decision(None, None).map_or(0, |d| d.supply)
    });
    let build = Callback::new(move |(supply, slots)| decision(Some(supply), Some(slots)));
    view! {
        <CoachPanel callbacks=callbacks build_decision=build invalidate_key=key default_supply=default_supply
            on_export=on_export
            empty_hint=msg!("This round has no usable 1v1 decision. Check the board and supply.")
            projected_label=msg!("Recorded deployment · What-if estimates") />
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tb_domain::live::{LivePlayerInfo, LiveRoundPick};

    #[test]
    fn manual_counter_positions_are_projected_for_combat() {
        let squad = |unit_id, y| LiveSquadInput {
            unit_id,
            level: 1,
            position: Some((13., y)),
            estimated: false,
            item_id: None,
        };
        let decision = build_live_decision(
            &[squad(20, -151.)],
            &[squad(2, 151.)],
            true,
            &LiveSession::default(),
            0,
            0,
        )
        .unwrap();
        assert!(decision.inferred);
        assert!(
            decision
                .round
                .players
                .values()
                .all(|side| side.units[0].position_known)
        );
    }

    #[test]
    fn live_prices_follow_the_selected_seat_and_current_round() {
        let mut session = LiveSession {
            round: Some(3),
            players: vec![LivePlayerInfo {
                is_local: true,
                specialist_id: Some("20021".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        session.own_board.build_skills = vec![
            LiveRoundPick { round: 2, id: 5 },
            LiveRoundPick { round: 3, id: 4 },
        ];
        session
            .own_board
            .research
            .push(LiveRoundPick { round: 1, id: 4 });
        let army = LiveSide::from_army(&[(2, 1, 1)], None);
        let d = build_live_decision(&army.squads, &army.squads, false, &session, 300, 1).unwrap();
        let own = &d.round.players["red"];
        assert_eq!(own.specialist_id.as_deref(), Some("20021"));
        assert_eq!(
            own.tower_upgrades
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>(),
            ["Elite Recruitment", "Attack Enhancement"]
        );
        assert!(d.round.players["blue"].tower_upgrades.is_empty());
    }
}
