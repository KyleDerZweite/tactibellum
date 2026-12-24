# Tactibellum Documentation

Entry point for repository documentation. Start here after reading [AGENTS.md](../AGENTS.md).

## Repository boundary

- **`tactibellum` (this public repo):** desktop app (`apps/desktop`), public WASM web client (`apps/web`), framework-free core/combat/coach crates (`crates/`), the static tech guide generator (`crates/tb-guide-site`), and checked-in runtime models (`models/`).
- **`tactibellum-cloud` (private repo):** backend API and telemetry ingestion, ML training/surrogate/policy pipelines (`ml/`), self-play experiments, checkpoints, and the separate website/public site.

## Internals

- [Glossary](internals/00_glossary.md) — domain terms, replay formats, and coaching vocabulary.
- [Architecture](internals/01_architecture.md) — scope, roadmap, next slices, replay pipeline, and live monitoring.
- [Coaching](internals/02_coaching.md) — Mechcore counter previews, play search, evaluation, and phase 7–8 gates.
- [Mechcore](internals/03_mechcore.md) — pinned combat engine revision, build-2409 dependency, and upstream workflow.
- [Engine spec](internals/04_engine_spec.md) — combat behavior and acceptance cases.
- [Boundaries](internals/05_boundaries.md) — public vs. private repo boundaries, runtime artifacts, and reference formats.
- [GRBR coverage](internals/06_grbr.md) — replay wrapper, field registry, and fixture evidence.
- [TMF 0.4](internals/tmf.md) — corpus layout, `tb-tmf`/`tb-protocol`, and upload projection contract.
- [Board V2 pilot](internals/board-v2.md) — historical pilot benchmark results from the moved ML pipeline.

## Operations

- [Development](operations/00_development.md) — local setup, `just check-all`, self-hosting, the static tech guide, fixtures, evaluation, and tournament import.
- [Linux AppImage releases](operations/01_appimage-release.md) — signed release workflow and local updater test feed.
- [Windows support](operations/02_windows-release.md) — Windows port status, CI workflow, and hardware QA checklist.

## Research

- [Project tracker](research/README.md) — ranked external references across engines, replays, and companion apps.
