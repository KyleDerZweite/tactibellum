//! Settle only selected Board V2 proposals. Preserve expanded labels for TMF.
use serde_json::{Value, json};
use std::io::{self, BufRead};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    for line in io::stdin().lock().lines() {
        let mut r: Value = serde_json::from_str(&line?)?;
        if r["schema"] != 2
            || r["engine"] != tb_combat::REVISION
            || r.get("winner").is_some()
            || r.get("damage").is_some()
        {
            return Err("expected unlabelled V2 proposal".into());
        }
        let layout = serde_json::from_value(r["layout"].clone())?;
        let mut labels = tb_combat::research_labels(&layout)?;
        let damage = |side: &str| {
            labels["outcome"][side]["core_damage"]
                .as_i64()
                .ok_or("missing damage")
        };
        let (blue, red) = (damage("blue")?, damage("red")?);
        labels["index"] = r["index"].clone();
        r["damage"] = json!([blue, red]);
        r["winner"] = json!((red - blue).signum());
        println!("{}", json!({"board":r,"labels":labels}));
    }
    Ok(())
}
