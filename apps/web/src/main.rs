//! Browser build. Replays are read with the shared core in WebAssembly and never leave the page.
//!
//! This page checks the ported replay core in a browser. The full interface follows in the
//! shared UI crate.

use std::collections::BTreeMap;

use leptos::prelude::*;
use leptos::task::spawn_local;
use tb_domain::catalog::UnitReferenceData;
use tb_domain::{Catalog, CatalogKind, FightResult, MatchSnapshot, PatchData, RoundSnapshot};
use tb_grbr::{MAX_REPLAY_BYTES, ReplayError};

const SAMPLE_NAME: &str = "ranked-2379.grbr";
const SAMPLE: &[u8] = include_bytes!("../../../fixtures/replays/ranked-2379.grbr");

type Loaded = Result<MatchSnapshot, String>;

fn parse(bytes: &[u8], name: &str) -> Loaded {
    tb_grbr::parse_replay(bytes, name, Some(PatchData::bundled())).map_err(|e| e.to_string())
}

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let (loaded, set_loaded) = signal(None::<Loaded>);
    let on_file = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|files| files.get(0)) else {
            return;
        };
        if file.size() > MAX_REPLAY_BYTES as f64 {
            set_loaded.set(Some(Err(ReplayError::TooLarge.to_string())));
            return;
        }
        spawn_local(async move {
            let result = match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                Ok(buffer) => parse(&js_sys::Uint8Array::new(&buffer).to_vec(), &file.name()),
                Err(_) => Err("The file could not be read.".to_owned()),
            };
            set_loaded.set(Some(result));
        });
    };

    view! {
        <main>
            <header class="hero">
                <div class="hero-copy">
                    <p class="brand">"Tactibellum"</p>
                    <h1>"Replay analyzer"</h1>
                    <p>"Open a Mechabellum replay to inspect each round. The file stays in your browser."</p>
                    <div class="controls">
                        <label class="file-control">
                            "Replay file"
                            <input type="file" accept=".grbr,.xml" on:change=on_file />
                        </label>
                        <button type="button" on:click=move |_| set_loaded.set(Some(parse(SAMPLE, SAMPLE_NAME)))>
                            "Load sample replay"
                        </button>
                    </div>
                </div>
            </header>
            {move || {
                loaded
                    .get()
                    .map(|result| match result {
                        Ok(snapshot) => view! { <Summary snapshot /> }.into_any(),
                        Err(message) => view! { <p role="alert" class="error">{message}</p> }.into_any(),
                    })
            }}
        </main>
    }
}

fn result_label(result: Option<FightResult>) -> (&'static str, &'static str) {
    match result {
        Some(FightResult::Win) => ("Win", "win"),
        Some(FightResult::Lose) => ("Loss", "lose"),
        Some(FightResult::Draw) => ("Draw", ""),
        None => ("Unknown", ""),
    }
}

fn or_dash<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(|| "–".to_owned(), |v| v.to_string())
}

fn round_roster(round: &RoundSnapshot, snapshot: &MatchSnapshot) -> impl IntoView + use<> {
    let catalog = Catalog::bundled();
    let reference = UnitReferenceData::bundled();

    snapshot
        .meta
        .players
        .iter()
        .map(|player| {
            let state = round.players.get(&player.id);
            let mut squads = BTreeMap::<&str, usize>::new();
            for unit in state.into_iter().flat_map(|state| &state.units) {
                *squads.entry(&unit.unit_id).or_default() += 1;
            }
            let empty = squads.is_empty();
            let units = squads
                .into_iter()
                .map(|(id, count)| {
                    let unit = catalog.lookup(CatalogKind::Unit, id, None);
                    let formation = reference.units.get(id).map(|data| {
                        let portraits = (0..data.members.min(3))
                            .map(|_| view! { <img src=format!("art/units/{id}.webp") alt="" /> })
                            .collect_view();
                        let members = format!("{} per squad", data.members);
                        view! {
                            <div class="formation" aria-hidden="true">{portraits}</div>
                            <span>{members}</span>
                        }
                    });
                    let squads_label = if count == 1 {
                        "1 squad".to_owned()
                    } else {
                        format!("{count} squads")
                    };
                    view! {
                        <li class="unit-card">
                            <strong>{unit.name}</strong>
                            <span>{squads_label}</span>
                            {formation}
                        </li>
                    }
                })
                .collect_view();
            view! {
                <div class="army">
                    <h3>{player.name.clone()}</h3>
                    {if state.is_none() {
                        view! { <p>"Round data unavailable."</p> }.into_any()
                    } else if empty {
                        view! { <p>"No units deployed."</p> }.into_any()
                    } else {
                        view! { <ul class="roster">{units}</ul> }.into_any()
                    }}
                </div>
            }
        })
        .collect_view()
}

#[component]
fn ReplayRoster(snapshot: MatchSnapshot) -> impl IntoView {
    let (selected, set_selected) = signal(0_usize);
    let rounds = snapshot.rounds.iter().enumerate().map(|(index, round)| {
        view! { <option value=index.to_string()>{format!("Round {}", round.round_number)}</option> }
    }).collect_view();

    view! {
        <section aria-labelledby="roster-heading">
            <div class="section-header">
                <h2 id="roster-heading">"Deployment roster"</h2>
                <label>
                    "Round "
                    <select on:change=move |ev| {
                        if let Ok(index) = event_target_value(&ev).parse() {
                            set_selected.set(index);
                        }
                    }>{rounds}</select>
                </label>
            </div>
            <div class="armies">
                {move || snapshot.rounds.get(selected.get()).map(|round| round_roster(round, &snapshot))}
            </div>
        </section>
    }
}

#[component]
fn Summary(snapshot: MatchSnapshot) -> impl IntoView {
    let meta = &snapshot.meta;
    let name = |id: &str| {
        meta.players
            .iter()
            .find(|p| p.id == id)
            .map_or(id, |p| p.name.as_str())
            .to_owned()
    };
    let winners = if meta.result.winner_player_ids.is_empty() {
        "Not recorded".to_owned()
    } else {
        meta.result
            .winner_player_ids
            .iter()
            .map(|id| name(id))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let rows: Vec<_> = snapshot
        .rounds
        .iter()
        .flat_map(|round| {
            meta.players.iter().filter_map(move |player| {
                let state = round.players.get(&player.id)?;
                let outcome = round.outcome.as_ref().and_then(|o| o.player(&player.id));
                let (label, class) = result_label(outcome.and_then(|o| o.result));
                let hp = match (
                    outcome.and_then(|o| o.reactor_hp_before),
                    outcome.and_then(|o| o.reactor_hp_after),
                ) {
                    (Some(before), Some(after)) => format!("{before} → {after}"),
                    (before, _) => or_dash(before.or(state.reactor_hp)),
                };
                Some(view! {
                    <tr>
                        <td>{round.round_number}</td>
                        <td>{player.name.clone()}</td>
                        <td class=class>{label}</td>
                        <td>{hp}</td>
                        <td>{or_dash(outcome.and_then(|o| o.damage_dealt))}</td>
                        <td>{state.units.len()}</td>
                        <td>{state.supply_spent}</td>
                    </tr>
                })
            })
        })
        .collect();
    let problems: Vec<_> = meta
        .problems
        .iter()
        .map(|p| view! { <li>{format!("{}: {}", p.code, p.detail)}</li> })
        .collect();
    let analysis = tb_analysis::analyze_match(&snapshot, PatchData::bundled());
    let findings: Vec<_> = analysis
        .findings
        .iter()
        .map(|f| {
            let player = name(&f.player_id);
            view! {
                <li>
                    <strong>{format!("Round {}, {player}: {}", f.round_number, f.title)}</strong>
                    " "
                    {f.message.clone()}
                </li>
            }
        })
        .collect();
    let no_findings = findings.is_empty();
    let report = snapshot.unknown_id_report();
    let unknown = (!report.is_empty()).then(|| view! { <pre>{report.to_string()}</pre> });

    view! {
        <section aria-labelledby="match-heading">
            <h2 id="match-heading">{meta.file_name.clone()}</h2>
            <dl>
                <dt>"Game build"</dt>
                <dd>{or_dash(meta.game_version.clone())}</dd>
                <dt>"Map"</dt>
                <dd>{or_dash(meta.map_id.clone())}</dd>
                <dt>"Rounds"</dt>
                <dd>{snapshot.rounds.len()}</dd>
                <dt>"Winner"</dt>
                <dd>{winners}</dd>
                <dt>"Consistency"</dt>
                <dd>{if meta.problems.is_empty() { "No problems found".to_owned() } else { format!("{} problem(s)", meta.problems.len()) }}</dd>
                <dt>"Reader warnings"</dt>
                <dd>{meta.warnings.len()}</dd>
            </dl>
            {(!problems.is_empty()).then(|| view! { <ul>{problems}</ul> })}
        </section>
        {(!snapshot.rounds.is_empty()).then(|| view! { <ReplayRoster snapshot=snapshot /> })}
        <section aria-labelledby="rounds-heading">
            <h2 id="rounds-heading">"Rounds"</h2>
            <div class="table" tabindex="0" role="region" aria-labelledby="rounds-heading">
                <table>
                    <thead>
                        <tr>
                            <th scope="col">"Round"</th>
                            <th scope="col">"Player"</th>
                            <th scope="col">"Fight"</th>
                            <th scope="col">"Reactor HP"</th>
                            <th scope="col">"Damage dealt"</th>
                            <th scope="col">"Units"</th>
                            <th scope="col">"Supply spent"</th>
                        </tr>
                    </thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
        </section>
        <section aria-labelledby="findings-heading">
            <h2 id="findings-heading">"Findings"</h2>
            {if no_findings {
                view! { <p>"No rule findings for this match."</p> }.into_any()
            } else {
                view! { <ul>{findings}</ul> }.into_any()
            }}
        </section>
        <section aria-labelledby="unknown-heading">
            <h2 id="unknown-heading">"IDs missing from the catalog"</h2>
            {unknown.map_or_else(|| view! { <p>"None"</p> }.into_any(), IntoAny::into_any)}
        </section>
    }
}
