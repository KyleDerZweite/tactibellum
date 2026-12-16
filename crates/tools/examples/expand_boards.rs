//! Replay schema-v2 JSONL on stdin, verifying damage and emitting expanded labels.
use serde::Deserialize;
use std::io::{self, BufRead};

#[derive(Deserialize)]
struct Input {
    schema: u8,
    engine: String,
    layout: tb_combat::Deployment,
    index: u64,
    damage: [i32; 2],
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for line in io::stdin().lock().lines() {
        let row: Input = serde_json::from_str(&line?)?;
        if row.schema != 2 || row.engine != tb_combat::REVISION {
            return Err("unsupported schema or engine".into());
        }
        let mut labels = tb_combat::research_labels(&row.layout)?;
        for (side, damage) in ["blue", "red"].into_iter().zip(row.damage) {
            if labels["outcome"][side]["core_damage"] != damage {
                return Err(format!("damage mismatch at {}", row.index).into());
            }
        }
        labels["index"] = row.index.into();
        println!("{labels}");
    }
    Ok(())
}
