# GRBR source and field coverage

Local analysis starts with GRBR. Web and desktop call `tb_grbr::parse_replay` to normalize and reconstruct a snapshot. Call `ReplayDocument::parse` to inspect the source before that conversion. It borrows the input bytes and exposes the original envelope, exact extracted XML and an ordered element tree. The element tree uses local names. Use `visit_fields` for namespace-qualified attribute and element paths. Repeated occurrences are visited separately. Only the inventory deduplicates paths.

`normalize` preserves the document for further inspection. `into_normalized` consumes it to save memory. Normalization assigns default teams, orders rounds and resolves version-specific results and equipment. Derived values belong to the normalized view. Source visitors retain unfamiliar paths as `Unknown`, malformed scalar values as `Invalid` and empty fields as `Empty`. The binary wrapper is retained verbatim. `wrapper()` reads the observed GameRiver.Replay binary layout, including the battle ID, version, seat, map, .NET creation time and player IDs and names. The bounded reader accepts only the expected record types. Other layouts remain available as bytes.

## Fixture evidence

| Build | Format family | Files | Observed paths |
| --- | --- | ---: | ---: |
| 2340 | Historical | 1 | 254 |
| 2367 | Modern 2379 | 1 | 266 |
| 2379 | Modern 2379 | 4 | 254 |
| 2386 | Modern 2379 | 1 | 245 |
| 2409 | Cumulative results and equipment indices | 3 | 297 |

The [type registry](../../crates/core/grbr/src/fields.tsv) covers 417 distinct XML paths. The checked-in fixtures exercise 300. A bounded local audit of 153 files also exposed nested snapshot and command fields. A scalar type describes the wire value. Game semantics such as the meaning of an undocumented numeric flag still require evidence. The inventory covers the checked-in fixtures. A new mechanic may introduce more paths even within a known build.

Run the inventory from the repository root with the following command.

```sh
cargo run -p tb-grbr --example field_inventory -- fixtures/replays/*.grbr fixtures/replays/2409/*.grbr
cargo test -p tb-grbr --test document
```

Pass `--audit` before the filenames to include wire type coverage and wrapper status. Compare the default output with [the build inventory](../../fixtures/grbr-fields.tsv). Check new paths against anonymized samples, add their types and update the inventory together. The integration test checks every occurrence for unknown and invalid values. Keep untrusted namespace URIs and private path names local when investigating external files. Add no new upload field without reviewing [TMF projection](tmf.md).
