//! The guide's landing page: every unit, the techs with pick notes and the counter rules.

use maud::{Html, html};
use tb_analysis::GuideReport;

use crate::base_url::BaseUrl;
use crate::layout::{PageMeta, build_notice, data_notes, page, prose, supply};

pub(crate) fn render(report: &GuideReport<'_>, base_url: &BaseUrl) -> Html {
    let units = report.units.len();
    let techs = report.techs().count();
    let description = format!(
        "Mechabellum unit modifications for {units} units: {techs} techs with cost and effect, \
         when to pick them, and what counters each unit. Game build {}.",
        report.catalog_build
    );
    let content = html! {
        h1 { "Mechabellum unit tech guide" }
        p.lede {
            "Techs are the unit modifications you research during a match. This guide lists "
            (techs) " techs for " (units) " units with cost, effect and pick notes."
        }
        (build_notice(report))
        nav.jump aria-label="On this page" {
            a href="#units" { "Units" }
            a href="#picks" { "When to pick a tech" }
            a href="#threats" { "Techs by threat" }
            a href="#data" { "About this data" }
        }
        section #units {
            h2 { "Units" }
            ul.unit-grid {
                @for unit in &report.units {
                    li {
                        a href={ (unit.slug) "/" } {
                            img src={ "art/" (unit.slug) ".webp" } alt="" width="192" height="192"
                                loading="lazy";
                            span.unit-name { (unit.unit.name) }
                            span.unit-meta {
                                (supply(Some(unit.unit.cost))) " supply · "
                                (count(unit.techs.len(), "tech"))
                            }
                        }
                    }
                }
            }
        }
        section #picks {
            h2 { "When to pick a tech" }
            p {
                "Pick notes describe when a tech pays off. They are not a ranking. "
                "Each unit page also lists the trade-off."
            }
            div.table-scroll {
                table {
                    thead {
                        tr {
                            th scope="col" { "Tech" }
                            th.number scope="col" { "Cost" }
                            th scope="col" { "Pick note" }
                        }
                    }
                    tbody {
                        @for (unit, tech) in report.techs() {
                            tr {
                                th scope="row" {
                                    a href={ (unit.slug) "/#tech-" (tech.id) } { (tech.tech.name) }
                                    span.sub { (unit.unit.name) }
                                }
                                td.number { (supply(tech.tech.cost)) }
                                td {
                                    @if let Some(note) = tech.note {
                                        (prose(report, None, &note.best_when))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        section #threats {
            h2 { "Techs by threat" }
            p {
                "Handwritten rules the app uses to suggest tech answers when these threats "
                "appear on the enemy board."
            }
            @for (threat, answers) in report.techs_by_threat() {
                h3 { (threat) }
                ul.rules {
                    @for (unit, tech, reason) in answers {
                        li {
                            a href={ (unit.slug) "/#tech-" (tech.id) } {
                                (unit.unit.name) ": " (tech.tech.name)
                            }
                            " " (reason)
                        }
                    }
                }
            }
        }
        (data_notes(report))
    };
    page(
        &PageMeta {
            path: "guide/",
            title: "Mechabellum unit tech guide: modifications and counters | Tactibellum",
            description: &description,
            image: None,
            json_ld: None,
        },
        base_url,
        &content,
    )
}

fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}
