//! One page per unit: tech picks, all techs, matchups, placement and base stats.

use maud::{Html, html};
use serde_json::json;
use tb_analysis::counter_matrix::{AvoidEntry, CounterEntry, MAX_SCORE};
use tb_analysis::{GuideMatchup, GuideReport, TechGuide, UnitGuideReport};

use crate::base_url::BaseUrl;
use crate::layout::{PageMeta, art_path, build_notice, data_notes, page, prose, supply};

pub(crate) fn render(
    report: &GuideReport<'_>,
    unit: &UnitGuideReport<'_>,
    base_url: &BaseUrl,
) -> Html {
    let name = &unit.unit.name;
    let path = format!("guide/{}/", unit.slug);
    let text = |text: &str| prose(report, Some(&unit.slug), text);
    let description = format!(
        "Which {name} techs to pick in Mechabellum, when and against what: {} techs with cost \
         and effect, plus {name} counters. Game build {}.",
        unit.techs.len(),
        report.catalog_build
    );
    let content = html! {
        nav.breadcrumbs aria-label="Breadcrumb" {
            ol {
                li { a href="../" { "Tech guide" } }
                li aria-current="page" { (name) }
            }
        }
        div.unit-head {
            img src={ "../art/" (unit.slug) ".webp" } alt={ (name) " portrait" }
                width="192" height="192";
            div {
                h1 { (name) " techs and counters" }
                p.lede {
                    "Which " (name) " techs to pick, when they pay off and what they answer."
                }
            }
        }
        (build_notice(report))
        section #picks {
            h2 { "Which " (name) " techs to pick" }
            p {
                "The right pick depends on the enemy board, so these are in alphabetical "
                "order. Notes and rules are "
                a href="#data" { "project heuristics" }
                ", not win rates."
            }
            div.picks { @for tech in &unit.techs { (pick(unit, tech, &text)) } }
        }
        section #techs {
            h2 { "All " (name) " techs" }
            (tech_table(unit))
        }
        section #counters {
            h2 { "What counters " (name) }
            (matchup_table(&unit.countered_by, &text))
            @if !unit.poor_answers.is_empty() {
                h3 { "Weak answers to " (name) }
                (avoid_list(&unit.poor_answers, &text))
            }
        }
        section #strengths {
            h2 { "What " (name) " counters" }
            @if unit.counters.is_empty() {
                p { "The counter matrix lists no unit that " (name) " answers." }
            } @else {
                (matchup_table(&unit.counters, &text))
            }
            @if !unit.unit_rules.is_empty() {
                h3 { "Without a tech" }
                ul.rules {
                    @for rule in &unit.unit_rules {
                        li { strong { (rule.threat_label) ":" } " " (text(rule.reason)) }
                    }
                }
            }
            @if !unit.poor_into.is_empty() {
                h3 { "Avoid " (name) " against" }
                (avoid_list(&unit.poor_into, &text))
            }
        }
        @if let Some(placement) = unit.placement {
            section #placement {
                h2 { "How to place " (name) }
                p { (text(placement)) }
            }
        }
        (stats(unit))
        p.app-callout {
            "Tactibellum compares whole armies and tech loadouts in the browser. "
            a href="../../" { "Open the app" }
        }
        (data_notes(report))
        @if let Some(article) = unit.article {
            p { a href=(article) rel="external" { (name) " on the community wiki" } }
        }
    };
    page(
        &PageMeta {
            path: &path,
            title: &format!("{name} techs and counters | Mechabellum tech guide"),
            description: &description,
            image: Some(&art_path(&unit.slug)),
            json_ld: Some(&json!({
                "@context": "https://schema.org",
                "@type": "BreadcrumbList",
                "itemListElement": [
                    {
                        "@type": "ListItem",
                        "position": 1,
                        "name": "Tech guide",
                        "item": base_url.join("guide/"),
                    },
                    {
                        "@type": "ListItem",
                        "position": 2,
                        "name": name,
                        "item": base_url.join(&path),
                    },
                ],
            })),
        },
        base_url,
        &content,
    )
}

fn pick(unit: &UnitGuideReport<'_>, tech: &TechGuide<'_>, text: &impl Fn(&str) -> Html) -> Html {
    html! {
        article.pick id={ "tech-" (tech.id) } {
            h3 { (tech.tech.name) }
            p.facts {
                (supply(tech.tech.cost)) " supply"
                @for effect in &tech.effects { " · " (effect) }
            }
            dl {
                @if let Some(note) = tech.note {
                    dt { "Pick note" }
                    dd { (text(&note.best_when)) }
                    dt { "Tradeoff" }
                    dd { (text(&note.tradeoff)) }
                }
                @for rule in &tech.rules {
                    dt { "Counter rule: " (rule.threat_label) }
                    dd { (text(rule.reason)) }
                }
                @if !tech.opens_targets.is_empty() {
                    dt { "New targets" }
                    dd {
                        "Lets " (unit.unit.name) " hit "
                        @for (i, target) in tech.opens_targets.iter().enumerate() {
                            @if i > 0 { ", " }
                            a href={ "../" (target.slug) "/" } { (target.name) }
                        }
                        "."
                    }
                }
            }
        }
    }
}

fn tech_table(unit: &UnitGuideReport<'_>) -> Html {
    html! {
        div.table-scroll {
            table {
                thead {
                    tr {
                        th scope="col" { "Tech" }
                        th.number scope="col" { "Cost" }
                        th scope="col" { "Stat changes" }
                    }
                }
                tbody {
                    @for tech in &unit.techs {
                        tr {
                            th scope="row" {
                                a href={ "#tech-" (tech.id) } { (tech.tech.name) }
                            }
                            td.number { (supply(tech.tech.cost)) }
                            td {
                                @if tech.effects.is_empty() {
                                    span.muted { "No stat change" }
                                } @else {
                                    (tech.effects.join(", "))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn matchup_table(
    matchups: &[GuideMatchup<'_, CounterEntry>],
    text: &impl Fn(&str) -> Html,
) -> Html {
    html! {
        div.table-scroll {
            table {
                thead {
                    tr {
                        th scope="col" { "Unit" }
                        th.number scope="col" { "Score" }
                        th scope="col" { "Why, position and timing" }
                    }
                }
                tbody {
                    @for GuideMatchup { unit, entry } in matchups {
                        tr {
                            th scope="row" { a href={ "../" (unit.slug) "/" } { (unit.name) } }
                            td.number { (entry.score) "/" (MAX_SCORE) }
                            td {
                                (text(&entry.reason))
                                span.sub {
                                    (entry.placement.label()) ", "
                                    (entry.timing.label().to_lowercase())
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn avoid_list(matchups: &[GuideMatchup<'_, AvoidEntry>], text: &impl Fn(&str) -> Html) -> Html {
    html! {
        ul.rules {
            @for GuideMatchup { unit, entry } in matchups {
                li {
                    a href={ "../" (unit.slug) "/" } { (unit.name) }
                    ": " (text(&entry.reason))
                }
            }
        }
    }
}

fn stats(report: &UnitGuideReport<'_>) -> Html {
    let unit = report.unit;
    let combat = unit.combat.as_ref();
    let attack = combat.and_then(|combat| combat.attack.as_ref());
    let targets = match (unit.can_target_ground, unit.can_target_air) {
        (true, true) => "Ground and air",
        (true, false) => "Ground only",
        (false, true) => "Air only",
        (false, false) => "None",
    };
    let mut rows = vec![
        ("Cost", format!("{} supply", supply(Some(unit.cost)))),
        ("Unlock", format!("{} supply", supply(unit.unlock_cost))),
        (
            "Type",
            if unit.is_air { "Air" } else { "Ground" }.to_owned(),
        ),
        ("Targets", targets.to_owned()),
        ("Roles", unit.roles.join(", ")),
    ];
    if let Some(reference) = report.reference {
        rows.push(("Units per squad", reference.members.to_string()));
    }
    if let Some(combat) = combat {
        rows.push(("HP per unit", combat.hp.to_string()));
    }
    if let Some(attack) = attack {
        rows.push(("Damage per hit", attack.damage.to_string()));
        rows.push(("Attack interval", format!("{} s", attack.interval_seconds)));
    }
    if let Some(reference) = report.reference.filter(|r| r.splash_radius > 0.0) {
        rows.push(("Splash radius", format!("{} m", reference.splash_radius)));
    }
    if let Some(range) = unit.range {
        rows.push(("Range", format!("{range} m")));
    }
    if let Some(speed) = unit.speed {
        rows.push(("Speed", format!("{speed} m/s")));
    }
    html! {
        section #stats {
            h2 { (unit.name) " base stats" }
            p.muted { "Level 1, without techs." }
            dl.stats {
                @for (label, value) in rows {
                    div { dt { (label) } dd { (value) } }
                }
            }
        }
    }
}
