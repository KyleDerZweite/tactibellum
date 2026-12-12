//! Searchable unit library and detail inspector for the Armory and replay drawer.

use leptos::prelude::*;
use tb_domain::PatchData;

use crate::viewmodel::{
    HangarLoadout, MAX_EQUIPPED_TECHS, UnitRoleFilter, build_unit_detail, toggle_loadout_tech,
};

#[component]
pub fn UnitsPanel(
    selected_unit_id: RwSignal<Option<String>>,
    active_tech_ids: Signal<Vec<String>>,
    loadout: RwSignal<HangarLoadout>,
) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let role_filter = RwSignal::new(UnitRoleFilter::All);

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
                    match build_unit_detail(&unit_id, &active) {
                        Some(detail) => view! {
                            <div class="unit-inspector">
                                <button
                                    type="button"
                                    class="back-btn"
                                    on:click=move |_| selected_unit_id.set(None)
                                >"← Back to Library"</button>

                                <div class="unit-detail-header">
                                    {detail.has_art.then(|| view! {
                                        <span class="unit-portrait unit-detail-art">
                                            <img
                                                src=format!("art/units/{}.webp", detail.unit_id)
                                                alt=detail.name.clone()
                                            />
                                        </span>
                                    })}
                                    <div class="unit-detail-title">
                                        <h3>{detail.name}</h3>
                                        <div class="unit-detail-tags mono">
                                            <span>{format!("{} Supply", detail.cost)}</span>
                                            <span>{detail.class_label}</span>
                                            <span>{detail.footprint_label}</span>
                                        </div>
                                    </div>
                                </div>

                                <dl class="unit-stats-grid mono">
                                    <div class="stat-cell">
                                        <dt>"HP"</dt>
                                        <dd>{detail.hp.map_or_else(|| "—".to_owned(), |v| v.to_string())}</dd>
                                    </div>
                                    <div class="stat-cell">
                                        <dt>"ATK"</dt>
                                        <dd>{detail.attack.map_or_else(|| "—".to_owned(), |v| v.to_string())}</dd>
                                    </div>
                                    <div class="stat-cell">
                                        <dt>"RANGE"</dt>
                                        <dd>{detail.range.map_or_else(|| "—".to_owned(), |v| format!("{v}m"))}</dd>
                                    </div>
                                    <div class="stat-cell">
                                        <dt>"SPEED"</dt>
                                        <dd>{detail.speed.map_or_else(|| "—".to_owned(), |v| format!("{v}m/s"))}</dd>
                                    </div>
                                </dl>

                                {(!detail.mod_recommendations.is_empty()).then(|| view! {
                                    <section class="unit-detail-section">
                                        <h4 class="section-heading">"Unit Modifications"</h4>
                                        <p class="panel-muted small">
                                            "Recommended mods for this unit. Equip them into your Hangar loadout below."
                                        </p>
                                        <ul class="mod-rec-list">
                                            {detail.mod_recommendations.iter().map(|m| {
                                                let equip = m.tech_id.clone().map(|tech_id| {
                                                    let toggle_unit = unit_id.clone();
                                                    let click_tech = tech_id.clone();
                                                    let equipped = {
                                                        let unit_id = unit_id.clone();
                                                        Signal::derive(move || loadout.with(|l| {
                                                            l.get(&unit_id).is_some_and(|v| v.contains(&tech_id))
                                                        }))
                                                    };
                                                    let full = {
                                                        let unit_id = unit_id.clone();
                                                        Signal::derive(move || loadout.with(|l| {
                                                            l.get(&unit_id).is_some_and(|v| v.len() >= MAX_EQUIPPED_TECHS)
                                                        }))
                                                    };
                                                    view! {
                                                        <button
                                                            type="button"
                                                            class="equip-toggle"
                                                            aria-pressed=move || equipped.get().to_string()
                                                            disabled=move || full.get() && !equipped.get()
                                                            on:click=move |_| loadout.update(|l| {
                                                                toggle_loadout_tech(l, &toggle_unit, &click_tech);
                                                            })
                                                        >{move || if equipped.get() { "Equipped" } else { "Equip" }}</button>
                                                    }
                                                });
                                                view! {
                                                    <li class="mod-rec-row">
                                                        <div class="tech-detail-head">
                                                            <strong>{m.tech_name.clone()}</strong>
                                                            {m.cost.map(|c| view! { <span class="tech-cost mono">{format!("{c} supply")}</span> })}
                                                            {equip}
                                                        </div>
                                                        <div class="mod-rec-tags">
                                                            {m.tags.iter().map(|tag| view! {
                                                                <span class="filter-chip" aria-hidden="true">{tag.clone()}</span>
                                                            }).collect_view()}
                                                        </div>
                                                        <span class="tech-detail-summary">{m.reason.clone()}</span>
                                                        {(!m.counters.is_empty()).then(|| view! {
                                                            <p class="tech-note">
                                                                <span class="tech-note-label is-best">"Answers"</span>
                                                                {m.counters.join(", ")}
                                                            </p>
                                                        })}
                                                    </li>
                                                }
                                            }).collect_view()}
                                        </ul>
                                    </section>
                                })}

                                <section class="unit-detail-section">
                                    <div class="tech-upgrades-head">
                                        <h4 class="section-heading">"Tech Upgrades"</h4>
                                        <span class="loadout-count mono">
                                            {
                                                let unit_id = unit_id.clone();
                                                move || format!(
                                                    "Equipped ({}/{MAX_EQUIPPED_TECHS})",
                                                    loadout.with(|l| l.get(&unit_id).map_or(0, Vec::len)),
                                                )
                                            }
                                        </span>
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
                                                    l.get(&unit_id).is_some_and(|v| v.len() >= MAX_EQUIPPED_TECHS)
                                                }))
                                            };
                                            let (toggle_unit, toggle_tech) = (unit_id.clone(), t.id.clone());
                                            let cls = if t.active { "tech-detail-row is-active" } else { "tech-detail-row" };
                                            view! {
                                                <li class=cls>
                                                    <div class="tech-detail-head">
                                                        <strong>{t.name}</strong>
                                                        {t.active.then(|| view! { <span class="tech-active-badge">"ACTIVE"</span> })}
                                                        {t.cost.map(|c| view! { <span class="tech-cost mono">{format!("{c}")}</span> })}
                                                        <button
                                                            type="button"
                                                            class="equip-toggle"
                                                            aria-pressed=move || equipped.get().to_string()
                                                            disabled=move || full.get() && !equipped.get()
                                                            on:click=move |_| loadout.update(|l| {
                                                                toggle_loadout_tech(l, &toggle_unit, &toggle_tech);
                                                            })
                                                        >{move || if equipped.get() { "Equipped" } else { "Equip" }}</button>
                                                    </div>
                                                    <span class="tech-detail-summary">{t.summary}</span>
                                                    {t.best_when.map(|b| view! { <p class="tech-note"><span class="tech-note-label is-best">"Best when"</span>{b}</p> })}
                                                    {t.tradeoff.map(|r| view! { <p class="tech-note"><span class="tech-note-label is-tradeoff">"Trade-off"</span>{r}</p> })}
                                                </li>
                                            }
                                        }).collect_view()}
                                    </ul>
                                </section>

                                {(!detail.strong_against.is_empty()).then(|| view! {
                                    <section class="unit-detail-section">
                                        <h4 class="section-heading">"Strong Against"</h4>
                                        <div class="matchup-chips">
                                            {detail.strong_against.into_iter().map(|(id, name)| {
                                                let jump = id.clone();
                                                let title = name.clone();
                                                view! {
                                                    <button
                                                        type="button"
                                                        class="matchup-chip is-strong"
                                                        title=title
                                                        on:click=move |_| selected_unit_id.set(Some(jump.clone()))
                                                    >
                                                        <span class="unit-portrait">
                                                            <img src=format!("art/units/{id}.webp") alt="" />
                                                        </span>
                                                        <span>{name}</span>
                                                    </button>
                                                }
                                            }).collect_view()}
                                        </div>
                                    </section>
                                })}

                                {(!detail.weak_against.is_empty()).then(|| view! {
                                    <section class="unit-detail-section">
                                        <h4 class="section-heading">"Weak Against"</h4>
                                        <div class="matchup-chips">
                                            {detail.weak_against.into_iter().map(|(id, name)| {
                                                let jump = id.clone();
                                                let title = name.clone();
                                                view! {
                                                    <button
                                                        type="button"
                                                        class="matchup-chip is-weak"
                                                        title=title
                                                        on:click=move |_| selected_unit_id.set(Some(jump.clone()))
                                                    >
                                                        <span class="unit-portrait">
                                                            <img src=format!("art/units/{id}.webp") alt="" />
                                                        </span>
                                                        <span>{name}</span>
                                                    </button>
                                                }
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
                                >"← Back to Library"</button>
                                <p class="panel-muted">{format!("Unit #{unit_id} is not in the bundled catalog.")}</p>
                            </div>
                        }.into_any(),
                    }
                }
                None => {
                    let units = all_units.clone();
                    view! {
                        <div class="unit-library">
                            <input
                                type="search"
                                class="unit-search"
                                placeholder="Search units…"
                                aria-label="Search units"
                                prop:value=move || query.get()
                                on:input=move |ev| query.set(event_target_value(&ev))
                            />
                            <div class="role-filter-row" role="group" aria-label="Filter by role">
                                {UnitRoleFilter::ALL.into_iter().map(|rf| view! {
                                    <button
                                        type="button"
                                        class="filter-chip"
                                        aria-pressed=move || (role_filter.get() == rf).to_string()
                                        on:click=move |_| role_filter.set(rf)
                                    >{rf.label()}</button>
                                }).collect_view()}
                            </div>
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
                                                        <span class="unit-portrait unit-lib-art">
                                                            <img
                                                                src=format!("art/units/{id}.webp")
                                                                alt=""
                                                            />
                                                        </span>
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
