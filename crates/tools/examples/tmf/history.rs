//! Preserve historical observations separately from their 2386 projections.
use super::*;

pub(super) fn project(bytes: &[u8], build: u64) -> Result<tb_combat::Deployments> {
    if build == 2379 && tb_combat::game_build() == "2.1.0.3.2386" {
        let xml = tb_grbr::envelope::xml_text(bytes)?.replacen(
            "<Version>2379</Version>",
            "<Version>2386</Version>",
            1,
        );
        Ok(tb_combat::replay(xml.as_bytes())?)
    } else {
        Ok(tb_combat::replay(bytes)?)
    }
}

pub(super) fn tournaments(dir: &Path) -> Result<()> {
    let mut t = Tables::default();
    let mut previous = String::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut shard = 0;
    for line in io::stdin().lock().lines() {
        let line = line?;
        let r: V = serde_json::from_str(&line)?;
        if r["build"] != "2.0.0.5.2340" || r["simulator_build"] != tb_combat::game_build() {
            return Err("unexpected build".into());
        }
        let id = hash(r["battle"].as_str().ok_or("missing battle")?.as_bytes());
        let round = u32::try_from(r["round"].as_u64().ok_or("round")?)?;
        if id != previous {
            if !seen.insert(id.clone()) {
                return Err("non-contiguous tournament match".into());
            }
            if t[0].len() == 1000 {
                write(&dir.join(format!("build=2340/shard_{shard:04}")), &t)?;
                t = Tables::default();
                shard += 1;
            }
            let mut m = meta(&id, 2340, "tournament_archive");
            m["mode"] = json!("1v1");
            m["event"] = r["event"].clone();
            m["match_seed"] = r["layout"]["seed"].clone();
            t[0].push(m);
            previous = id.clone();
        }
        t[0].last_mut().unwrap()["total_rounds"] = json!(round);
        t[2].push(
            json!({"match_id":id,"round":round,"key":"tournament_round","value":hex::encode(line)}),
        );
        let loss = |i: usize| {
            r["hp"][i]
                .as_i64()
                .zip(r["next_hp"][i].as_i64())
                .map(|(a, b)| a - b)
        };
        if let (Some(b), Some(a)) = (loss(0), loss(1))
            && b.min(a) == 0
            && b.max(a) > 0
        {
            t[4].push(outcome(&id, round, "tournament_hp", a - b));
        }
        if r["layout"].is_null() {
            continue;
        }
        let layout: tb_combat::Deployment = serde_json::from_value(r["layout"].clone())?;
        if layout.round() != i32::try_from(round)? {
            return Err("round mismatch".into());
        }
        let rows = pilot::recorded(&id, &layout, &mut t)?;
        t[3].extend(rows);
        let features = features::extract_features(&layout.snapshot()?, PatchData::bundled())?;
        println!("{}", json!({"id":id,"round":round,"features":features}));
    }
    if !t[0].is_empty() {
        write(&dir.join(format!("build=2340/shard_{shard:04}")), &t)?;
    }
    Ok(())
}

pub(super) fn measure(fidelity: bool) -> Result<()> {
    for line in io::stdin().lock().lines() {
        let bytes = fs::read(line?)?;
        let raw = tb_grbr::parse_raw_replay(&bytes, "private.grbr")?;
        let Some(build @ (2379 | 2386)) = raw.build() else {
            continue;
        };
        if raw.players.len() != 2 {
            continue;
        }
        let id = hash(&bytes);
        let Ok(rounds) = project(&bytes, build) else {
            continue;
        };
        for (round, layout) in rounds {
            let Ok(layout) = layout else { continue };
            if fidelity {
                match tb_combat::fight(layout, &std::sync::atomic::AtomicBool::new(false)) {
                    Ok([b, r]) => println!(
                        "{}",
                        json!({"id":id,"round":round,"delta":r-b,"build":build})
                    ),
                    Err(_) => eprintln!("unsettled round {round}"),
                }
            } else {
                let features =
                    features::extract_features(&layout.snapshot()?, PatchData::bundled())?;
                println!("{}", json!({"id":id,"round":round,"features":features}));
            }
        }
    }
    Ok(())
}
