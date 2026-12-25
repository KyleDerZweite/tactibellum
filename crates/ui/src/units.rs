//! Searchable unit library and detail inspector for the Armory and replay drawer.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_domain::{MatchSnapshot, PatchData};

use crate::components::{PortraitSize, SegmentedFilter, UnitChip, UnitPortrait};
use crate::loadout_checklist::{LoadoutChecklist, LoadoutChecklistView};
use crate::loadout_compare::{GameLoadout, LoadoutCompare, UnitLoadoutCompare};
use crate::loadout_share::LoadoutShare;
use crate::tr;
use crate::viewmodel::{
    HangarLoadout, UnitRoleFilter, build_unit_detail, compute_unit_tech_history, tech_slots,
    toggle_loadout_tech,
};

#[component]
pub fn UnitsPanel(
    selected_unit_id: RwSignal<Option<String>>,
    active_tech_ids: Signal<Vec<String>>,
    loadout: RwSignal<HangarLoadout>,
    #[prop(optional)] last_match_equipped: Option<Signal<BTreeMap<String, Vec<String>>>>,
    #[prop(optional)] snapshots: Option<Signal<Vec<Arc<MatchSnapshot>>>>,
    #[prop(optional)] preferred_player: Option<Signal<String>>,
    /// Techs equipped in the game, where a log is available.
    #[prop(optional_no_strip)]
    game: Option<GameLoadout>,
    /// Only where a game log can confirm changes.
    #[prop(optional_no_strip)]
    checklist: Option<LoadoutChecklist>,
    /// Text in the paste field for shared loadouts. Without it, sharing is hidden.
    #[prop(optional)]
    shared_loadout: Option<RwSignal<String>>,
) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let role_filter = RwSignal::new(UnitRoleFilter::All);
    let on_select = Callback::new(move |id| selected_unit_id.set(Some(id)));

    let all_units: Vec<(String, String, u16, u32)> = {
        let mut units: Vec<_> = PatchData::bundled()
            .units
            .values()
            .map(|u| (u.id.clone(), u.name.clone(), u.tier, u.cost.round() as u32))
            .collect();
        units.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.1.cmp(&b.1)));
        units
    };

    view! {
        <div class="units-panel">
            {move || match selected_unit_id.get() {
                Some(unit_id) => {
                    let active = active_tech_ids.get();
                    let last_match_set: BTreeSet<String> = last_match_equipped
                        .map(|sig| {
                            sig.with(|map| {
                                map.get(&unit_id)
                                    .into_iter()
                                    .flatten()
                                    .cloned()
                                    .collect()
                            })
                        })
                        .unwrap_or_default();
                    let tech_history: BTreeMap<String, (u32, u32)> = snapshots
                        .map(|snaps| {
                            let pref = preferred_player
                                .map(|p| p.get())
                                .unwrap_or_default();
                            snaps.with(|list| {
                                compute_unit_tech_history(
                                    list.iter().map(Arc::as_ref),
                                    &pref,
                                    &unit_id,
                                )
                            })
                        })
                        .unwrap_or_default();
                    match build_unit_detail(&unit_id, &active) {
                        Some(detail) => view! {
                            <div class="unit-inspector">
                                <button
                                    type="button"
                                    class="back-btn"
                                    on:click=move |_| selected_unit_id.set(None)
                                >{tr!("← Back to Library")}</button>

                                <div class="unit-detail-header">
                                    {detail.has_art.then(|| view! {
                                        <UnitPortrait
                                            id=detail.unit_id.clone()
                                            size=PortraitSize::Detail
                                            alt=detail.name.clone()
                                        />
                                    })}
                                    <div class="unit-detail-title">
                                        <h3>{detail.name}</h3>
                                        <div class="unit-detail-tags mono">
                                            <span>{tr!("{} Supply", detail.cost)}</span>
                                            <span>{detail.class_label}</span>
                                            <span>{detail.footprint_label}</span>
                                        </div>
                                    </div>
                                </div>

                                <dl class="unit-stats-grid mono">
                                    <div class="stat-cell">
                                        <dt>{tr!("HP")}</dt>
                                        <dd>{detail.hp.map_or_else(|| tr!("n/a").to_owned(), |v| v.to_string())}</dd>
                                    </div>
                                    <div class="stat-cell">
                                        <dt>{tr!("ATK")}</dt>
                                        <dd>{detail.attack.map_or_else(|| tr!("n/a").to_owned(), |v| v.to_string())}</dd>
                                    </div>
                                    <div class="stat-cell">
                                        <dt>{tr!("RANGE")}</dt>
                                        <dd>{detail.range.map_or_else(|| tr!("n/a").to_owned(), |v| format!("{v}m"))}</dd>
                                    </div>
                                    <div class="stat-cell">
                                        <dt>{tr!("SPEED")}</dt>
                                        <dd>{detail.speed.map_or_else(|| tr!("n/a").to_owned(), |v| format!("{v}m/s"))}</dd>
                                    </div>
                                </dl>

                                {game.map(|game| view! {
                                    <UnitLoadoutCompare unit_id=unit_id.clone() game=game loadout=loadout />
                                })}

                                <section class="unit-detail-section">
                                    <div class="tech-upgrades-head">
                                        <h4 class="section-heading">{tr!("Tech Loadout & Upgrades")}</h4>
                                        <div class="tech-detail-right">
                                            <span class="tech-record mono">{tr!("Personal Record")}</span>
                                            <span class="loadout-count mono">
                                                {
                                                    let unit_id = unit_id.clone();
                                                    move || tr!(
                                                        "Equipped ({}/{})",
                                                        loadout.with(|l| l.get(&unit_id).map_or(0, Vec::len)),
                                                        tech_slots(&unit_id),
                                                    )
                                                }
                                            </span>
                                        </div>
                                    </div>
                                    <ul class="tech-detail-list">
                                        {detail.techs.into_iter().map(|t| {
                                            let equipped = {
                                                let (unit_id, tech_id) = (unit_id.clone(), t.id.clone());
                                                Signal::derive(move || loadout.with(|l| {
                                                    l.get(&unit_id).is_some_and(|v| v.contains(&tech_id))
                                                }))
                                            };
                                            let full = {
                                                let unit_id = unit_id.clone();
                                                Signal::derive(move || loadout.with(|l| {
                                                    l.get(&unit_id).is_some_and(|v| v.len() >= tech_slots(&unit_id))
                                                }))
                                            };
                                            let in_last_match = last_match_set.contains(&t.id);
                                            let record_text = tech_history.get(&t.id).map_or_else(
                                                || tr!("n/a").to_owned(),
                                                |&(wins, total)| {
                                                    let losses = total.saturating_sub(wins);
                                                    let pct = (wins * 100).checked_div(total).unwrap_or(0);
                                                    tr!("{}W–{}L ({}%)", wins, losses, pct)
                                                },
                                            );
                                            let (toggle_unit, toggle_tech) = (unit_id.clone(), t.id.clone());
                                            let cls = if t.active { "tech-detail-row is-active" } else { "tech-detail-row" };
                                            view! {
                                                <li class=cls>
                                                    <div class="tech-detail-head">
                                                        <strong>{t.name}</strong>
                                                        {t.active.then(|| view! { <span class="tech-active-badge">{tr!("ACTIVE")}</span> })}
                                                        {t.recommended.then(|| view! { <span class="filter-chip">{tr!("Recommended")}</span> })}
                                                        {in_last_match.then(|| view! { <span class="filter-chip">{tr!("Used Recently")}</span> })}
                                                        {t.cost.map(|c| view! { <span class="tech-cost mono">{format!("{c}")}</span> })}
                                                        <div class="tech-detail-right">
                                                            <span class="tech-record mono">{record_text}</span>
                                                            <button
                                                                type="button"
                                                                class="equip-toggle"
                                                                aria-pressed=move || equipped.get().to_string()
                                                                disabled=move || full.get() && !equipped.get()
                                                                on:click=move |_| loadout.update(|l| {
                                                                    toggle_loadout_tech(l, &toggle_unit, &toggle_tech);
                                                                })
                                                            >{move || if equipped.get() { tr!("Equipped") } else { tr!("Equip") }}</button>
                                                        </div>
                                                    </div>
                                                    {(!t.tags.is_empty()).then(|| view! {
                                                        <div class="mod-rec-tags">
                                                            {t.tags.iter().map(|tag| view! {
                                                                <span class="filter-chip" aria-hidden="true">{tag.clone()}</span>
                                                            }).collect_view()}
                                                        </div>
                                                    })}
                                                    <span class="tech-detail-summary">{t.summary}</span>
                                                    {t.best_when.map(|b| view! { <p class="tech-note"><span class="tech-note-label is-best">{tr!("Pick")}</span>{b}</p> })}
                                                    {(!t.counters.is_empty()).then(|| view! {
                                                        <p class="tech-note">
                                                            <span class="tech-note-label is-best">{tr!("Answers")}</span>
                                                            {t.counters.join(", ")}
                                                        </p>
                                                    })}
                                                    {t.tradeoff.map(|r| view! { <p class="tech-note"><span class="tech-note-label is-tradeoff">{tr!("Trade-off")}</span>{r}</p> })}
                                                </li>
                                            }
                                        }).collect_view()}
                                    </ul>
                                </section>

                                {(!detail.strong_against.is_empty()).then(|| view! {
                                    <section class="unit-detail-section">
                                        <h4 class="section-heading">{tr!("Strong Against")}</h4>
                                        <div class="matchup-chips">
                                            {detail.strong_against.into_iter().map(|(id, name)| view! {
                                                <UnitChip
                                                    id=id
                                                    label=name.clone()
                                                    title=name
                                                    class="is-strong"
                                                    on_select=on_select
                                                />
                                            }).collect_view()}
                                        </div>
                                    </section>
                                })}

                                {(!detail.weak_against.is_empty()).then(|| view! {
                                    <section class="unit-detail-section">
                                        <h4 class="section-heading">{tr!("Weak Against")}</h4>
                                        <div class="matchup-chips">
                                            {detail.weak_against.into_iter().map(|(id, name)| view! {
                                                <UnitChip
                                                    id=id
                                                    label=name.clone()
                                                    title=name
                                                    class="is-weak"
                                                    on_select=on_select
                                                />
                                            }).collect_view()}
                                        </div>
                                    </section>
                                })}
                            </div>
                        }.into_any(),
                        None => view! {
                            <div class="unit-inspector">
                                <button
                                    type="button"
                                    class="back-btn"
                                    on:click=move |_| selected_unit_id.set(None)
                                >{tr!("← Back to Library")}</button>
                                <p class="panel-muted">{tr!("Unit #{} is not in the bundled catalog.", &unit_id)}</p>
                            </div>
                        }.into_any(),
                    }
                }
                None if let Some(checklist) = checklist.filter(|c| c.is_open()) => {
                    view! { <LoadoutChecklistView checklist=checklist /> }.into_any()
                }
                None => {
                    let units = all_units.clone();
                    view! {
                        <div class="unit-library">
                            {game.map(|game| view! {
                                <LoadoutCompare game=game loadout=loadout on_select=on_select checklist=checklist />
                            })}
                            {shared_loadout.map(|shared| view! {
                                <LoadoutShare loadout=loadout shared=shared />
                            })}
                            <input
                                type="search"
                                class="unit-search"
                                placeholder=tr!("Search units…")
                                aria-label=tr!("Search units")
                                prop:value=move || query.get()
                                on:input=move |ev| query.set(event_target_value(&ev))
                            />
                            <SegmentedFilter
                                label=tr!("Filter by role")
                                options=UnitRoleFilter::ALL.map(|role| (role, role.label()))
                                selected=role_filter
                            />
                            <ul class="unit-library-grid">
                                {move || {
                                    let q = query.with(|s| s.trim().to_lowercase());
                                    let rf = role_filter.get();
                                    let patch = PatchData::bundled();
                                    units
                                        .iter()
                                        .filter(|(id, name, _, _)| {
                                            let matches_q = q.is_empty() || name.to_lowercase().contains(&q);
                                            let matches_role = patch
                                                .unit(id)
                                                .is_some_and(|u| rf.matches(u));
                                            matches_q && matches_role
                                        })
                                        .map(|(id, name, _, cost)| {
                                            let open_id = id.clone();
                                            view! {
                                                <li>
                                                    <button
                                                        type="button"
                                                        class="unit-lib-card"
                                                        on:click=move |_| selected_unit_id.set(Some(open_id.clone()))
                                                    >
                                                        <UnitPortrait id=id.clone() size=PortraitSize::Library />
                                                        <span class="unit-lib-name">{name.clone()}</span>
                                                        <span class="unit-lib-cost mono">{*cost}</span>
                                                    </button>
                                                </li>
                                            }
                                        })
                                        .collect_view()
                                }}
                            </ul>
                        </div>
                    }.into_any()
                }
            }}
        </div>
    }
}
