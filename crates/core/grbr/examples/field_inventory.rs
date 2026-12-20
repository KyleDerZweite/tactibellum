//! Inventory structural paths without printing replay values or filenames.
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use tb_grbr::{MAX_REPLAY_BYTES, ReplayDocument, ReplayValue};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut builds = BTreeMap::<u64, BTreeSet<String>>::new();
    let mut args = std::env::args_os().skip(1).peekable();
    let audit = args.peek().is_some_and(|s| s == "--audit");
    if audit {
        args.next();
    }
    for path in args {
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_REPLAY_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        let doc = ReplayDocument::parse(&bytes)?;
        let paths = builds.entry(doc.format().build()).or_default();
        if audit {
            let envelope = if doc.wrapper().is_some() {
                "typed"
            } else if doc.bytes().starts_with(&[0, 1, 0, 0, 0]) {
                "preserved"
            } else {
                "plain or unrecognized"
            };
            paths.insert(format!("envelope\t{envelope}"));
            doc.visit_fields(|path, value| {
                let status = match value {
                    ReplayValue::Unknown(_) => "unknown",
                    ReplayValue::Invalid(_) => "invalid",
                    ReplayValue::Empty => "empty",
                    _ => "typed",
                };
                paths.insert(format!("{path}\t{status}"));
            });
        } else {
            paths.extend(doc.paths());
        }
    }
    if builds.is_empty() {
        return Err("Expected one or more GRBR files".into());
    }
    for (build, paths) in builds {
        for path in paths {
            println!("{build}\t{path}");
        }
    }
    Ok(())
}
