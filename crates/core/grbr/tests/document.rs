use tb_grbr::ReplayDocument;

#[test]
fn source_survives_normalization() {
    let source = include_str!("../../../../fixtures/replays/2409/match-clean-2409.grbr");
    let xml = source.replace(
        "</BattleRecord>",
        "<future xmlns:q='urn:test' q:id='x'>42</future></BattleRecord>",
    );
    let bytes = [b"\x00header".as_slice(), xml.as_bytes(), b"\x00tail"].concat();
    let doc = ReplayDocument::parse(&bytes).unwrap();
    let raw = doc.normalize("local").unwrap();
    assert_eq!(raw.build(), Some(2409));
    assert_eq!(doc.bytes(), bytes);
    assert_eq!(doc.root().field("future"), Some("42"));
    assert!(doc.root().child("Seat").is_some());
    assert!(doc.root().child("CreateTime").is_some());
    assert!(doc.root().child("reinforceItems").is_some());
    assert!(doc.paths().contains("/BattleRecord/future/@{urn:test}id"));
}

#[test]
fn every_fixture_path_is_in_the_inventory() {
    use std::collections::BTreeSet;
    let mut observed = BTreeSet::new();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/replays");
    for folder in [dir.clone(), dir.join("2409")] {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|ext| ext != "grbr") {
                continue;
            }
            let bytes = std::fs::read(path).unwrap();
            let doc = ReplayDocument::parse(&bytes).unwrap();
            let build = doc.format().build();
            doc.visit_fields(|path, value| {
                assert!(
                    !matches!(
                        value,
                        tb_grbr::ReplayValue::Invalid(_) | tb_grbr::ReplayValue::Unknown(_)
                    ),
                    "{build} {path}"
                )
            });
            let raw = doc.normalize("").unwrap();
            assert_eq!(doc.players().count(), raw.players.len());
            assert!(doc.seat().unwrap().is_some());
            observed.extend(
                doc.paths()
                    .into_iter()
                    .map(|path| format!("{build}\t{path}")),
            );
        }
    }
    let registry: BTreeSet<_> = include_str!("../src/fields.tsv")
        .lines()
        .map(|line| line.split_once('\t').unwrap().0)
        .collect();
    let covered: BTreeSet<_> = observed
        .iter()
        .map(|line| line.split_once('\t').unwrap().1)
        .collect();
    assert_eq!(covered, registry);
    assert_eq!(
        observed,
        include_str!("../../../../fixtures/grbr-fields.tsv")
            .lines()
            .map(str::to_owned)
            .collect()
    );
}

#[test]
fn native_metadata_is_available_without_deserializing_objects() {
    let bytes = include_bytes!("wrapped.bin");
    let doc = ReplayDocument::parse(bytes).unwrap();
    let wrapper = doc.wrapper().unwrap();
    assert_eq!(wrapper.battle_id, "20260101--00000001");
    assert_eq!(
        (wrapper.version, wrapper.seat, wrapper.map_id),
        (2367, 0, 1011)
    );
    assert_eq!(wrapper.creation_time, 12345678);
    assert_eq!(
        wrapper.players,
        [(900101, "Player A"), (900102, "Player B")]
    );
    let truncated = ReplayDocument::parse(&bytes[..bytes.len() - 1]).unwrap();
    assert!(truncated.wrapper().is_none());
}

#[test]
fn malformed_and_unknown_fields_stay_distinguishable() {
    let bytes = b"<BattleRecord><Version>2409</Version><Seat>bad</Seat><future>09</future><future>10</future></BattleRecord>";
    let doc = ReplayDocument::parse(bytes).unwrap();
    assert!(doc.seat().is_err());
    let mut unexpected = Vec::new();
    doc.visit_fields(|_, value| match value {
        tb_grbr::ReplayValue::Invalid(v) => unexpected.push(("invalid", v.to_owned())),
        tb_grbr::ReplayValue::Unknown(v) => unexpected.push(("unknown", v.to_owned())),
        _ => {}
    });
    assert_eq!(
        unexpected,
        [
            ("invalid", "bad".into()),
            ("unknown", "09".into()),
            ("unknown", "10".into())
        ]
    );
}

#[test]
fn shared_wrapper_names_resolve_only_existing_records() {
    let source = include_bytes!("wrapped.bin");
    let mut bytes = source[..source.len() - 15].to_vec();
    bytes.extend_from_slice(&[9, 9, 0, 0, 0, 11]);
    let doc = ReplayDocument::parse(&bytes).unwrap();
    assert_eq!(doc.wrapper().unwrap().players[1], (900102, "Player A"));
    let index = bytes.len() - 5;
    bytes[index] = 42;
    assert!(ReplayDocument::parse(&bytes).unwrap().wrapper().is_none());
}
