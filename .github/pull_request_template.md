<!--
Read CONTRIBUTING.md before opening a PR. Keep each PR focused on one underlying
problem or roadmap slice. Never commit raw personal replays. Anonymize fixtures with
`cargo run -p tb-grbr --example anonymize -- <in> <out>`.
-->

## Problem

<!-- Explain the problem or goal in a sentence or two. Include expected behavior and
reproduction steps or Mechabellum build number where relevant. -->

## Change

<!-- Explain how this change solves the problem. If it spans multiple crates or surfaces
(desktop, web, core), explain why those changes belong in the same PR. -->

## Scope

<!-- Link the related issue (e.g. Fixes #123). For a small fix without an issue,
briefly explain why no issue is needed. -->

## Verification

<!-- Document the exact commands, focused tests, or manual checks you ran and their
observed results. State anything you could not check. -->

- [ ] `just check-all` (or equivalent dependency-boundary check, `trunk build --release --locked`, `cargo fmt`, `cargo clippy --locked` native + wasm32, `cargo test --locked --workspace`)
- [ ] `just check-scripts` if I changed `.github/scripts/` release or triage automation
- [ ] Changed desktop workflows verified with keyboard input (if applicable)

## Notes

<!-- Optional context, before/after screenshots for UI changes, follow-up items,
or agent/model attribution if AI-assisted. -->
