//! Preserve historical observations separately from their 2386 projections.
use serde_json::{Value as V, json};
use std::{
    fs,
    io::{self, BufRead, Read},
    path::Path,
};
use tb_domain::PatchData;

use crate::{
    corpus, decisions,
    error::Result,
    features, pilot,
    schema::{Tables, hash, meta, outcome},
};

pub(crate) fn project(bytes: &[u8], build: u64) -> Result<tb_combat::Deployments> {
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

pub fn tournaments(dir: &Path, source: Option<&Path>, overwrite: bool) -> Result<()> {
    let mut archive = source
        .map(fs::File::open)
        .transpose()?
        .map(|file| tar::Archive::new(flate2::read::GzDecoder::new(file).take(512 * 1024 * 1024)));
    let mut entries = archive
        .as_mut()
        .map(|a| a.entries())
        .transpose()?
        .into_iter()
        .flatten();
    let mut decisions = None;
    let mut original = Vec::new();
    let mut cursor = 0;

    let mut staging = corpus::Staging::new(dir, overwrite)?;
    let mut t = Tables::default();
    let mut previous = String::new();
    let mut seen = std::collections::BTreeSet::new();
    for line in io::stdin().lock().lines() {
        let line = line?;
        let r: V = serde_json::from_str(&line)?;
        if r["build"] != "2.0.0.5.2340" || r["simulator_build"] != tb_combat::game_build() {
            return Err("unexpected build".into());
        }
        let id = hash(r["battle"].as_str().ok_or("missing battle")?.as_bytes());
        let round = u32::try_from(r["round"].as_u64().ok_or("round")?)?;
        if id != previous {
            if !t[0].is_empty() {
                corpus::annotate(&mut t, "tournament", 2340);
                staging.add(&t)?;
                t = Tables::default();
            }
            if !seen.insert(id.clone()) {
                return Err("non-contiguous tournament match".into());
            }
            if source.is_some() {
                if cursor != original.len() {
                    return Err("incomplete previous match".into());
                }
                let bytes = loop {
                    let mut entry = entries.next().ok_or("short tournament source")??;
                    if !entry.header().entry_type().is_file() {
                        continue;
                    }
                    let path = entry.path()?;
                    let parts: Vec<_> = path
                        .iter()
                        .map(|s| s.to_str().unwrap_or_default())
                        .collect();
                    let [_, "tournaments", event, filename] = parts.as_slice() else {
                        continue;
                    };
                    if !filename.ends_with(".yaml") {
                        continue;
                    }
                    if r["event"] != *event || entry.size() > 2 * 1024 * 1024 {
                        return Err("invalid tournament source".into());
                    }
                    let mut buf = Vec::new();
                    entry.read_to_end(&mut buf)?;
                    break buf;
                };
                original = tb_grbr::tournament::parse(&bytes)?;
                let game = tb_combat::planning::historical(&bytes)?;
                if game.turns.len() != original.len() {
                    return Err("missing native turn".into());
                }
                decisions::opening(&mut t, &id, &game);
                decisions = Some(game);
                cursor = 0;
            }
            let mut m = meta(&id, 2340, "tournament");
            m["mode"] = json!("1v1");
            m["event"] = r["event"].clone();
            m["match_seed"] = r["layout"]["seed"].clone();
            t[0].push(m);
            previous = id.clone();
        }
        if let Some(game) = &decisions {
            let expected =
                serde_json::to_value(original.get(cursor).ok_or("extra archived turn")?)?;
            if !expected
                .as_object()
                .expect("serialized turn is a JSON object")
                .iter()
                .all(|(k, v)| r[k] == *v)
            {
                return Err(format!("archive mismatch {} round {round}", seen.len()).into());
            }
            let turn = &game.turns[cursor];
            if turn.round != i32::try_from(round)? {
                return Err("turn number mismatch".into());
            }
            decisions::append(&mut t, &id, game, turn, Some(&r))
                .map_err(|e| format!("match {} round {round}: {e}", seen.len()))?;
            cursor += 1;
        }
        t[0].last_mut().expect("match row exists")["total_rounds"] = json!(round);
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
    if cursor != original.len() {
        return Err("incomplete final match".into());
    }
    if !t[0].is_empty() {
        corpus::annotate(&mut t, "tournament", 2340);
        staging.add(&t)?;
    }
    staging.finish()
}

pub fn measure(fidelity: bool) -> Result<()> {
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
