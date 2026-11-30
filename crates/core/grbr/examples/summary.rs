//! Print a replay summary: `cargo run -p tb-grbr --example summary -- <file.grbr>...`

fn main() {
    for path in std::env::args().skip(1) {
        let bytes = std::fs::read(&path).expect("readable file");
        match tb_grbr::parse_replay(&bytes, &path, Some(tb_domain::PatchData::bundled())) {
            Err(e) => println!("{path}: {e}"),
            Ok(m) => {
                println!(
                    "{path}: build {:?}, mode {:?}, map {:?}, played {:?}",
                    m.meta.game_version, m.meta.mode, m.meta.map_id, m.meta.played_at
                );
                println!("  result {:?}", m.meta.result);
                println!("  problems {:?}", m.meta.problems);
                println!(
                    "  {} warnings, {} unknown IDs",
                    m.meta.warnings.len(),
                    m.meta.unknown_ids.len()
                );
                for w in m.meta.warnings.iter().take(6) {
                    println!("    warn {w:?}");
                }
                for r in &m.rounds {
                    let o = r.outcome.as_ref().map(|o| {
                        let p: Vec<String> = o
                            .players
                            .iter()
                            .map(|p| {
                                format!(
                                    "{:?} hp {:?}->{:?} dmg {:?} alive {:?}",
                                    p.result,
                                    p.reactor_hp_before,
                                    p.reactor_hp_after,
                                    p.damage_dealt,
                                    p.alive_mech_count
                                )
                            })
                            .collect();
                        format!("{:?} {}", o.source, p.join(" | "))
                    });
                    let u: Vec<usize> = r.players.values().map(|s| s.units.len()).collect();
                    println!(
                        "  r{} units {u:?} {}",
                        r.round_number,
                        o.unwrap_or_default()
                    );
                }
                print!("{}", m.unknown_id_report());
            }
        }
    }
}
