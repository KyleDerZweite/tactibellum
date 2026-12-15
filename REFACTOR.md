# Temporary refactor handoff

See [product boundaries](docs/internals/05_boundaries.md) for the maintained design. Keep until the architecture and delivery checks below are established. Resume from git status, the workspace manifests and docs/internals/01_architecture.md after a context reset.

- Desktop first. Keep the shared Leptos client and browser replay support. A public site and research dashboard are separate future deployments.
- One monorepo. Give actions, inference, search, combat contracts and backend adapters one owner each. Keep existing replay, domain, analysis and UI owners. Preserve working features and build WASM without native simulation.
- Keep pinned Mechcore in production. Hide foreign types behind our contracts. Generate deterministic reference fixtures offline per game build. Compare future high-throughput simulation against these and recorded results before replacement. Thousands of fights per second is a research target, not a measured result.
- Separate model delivery from training now. No Lab implementation in this patch. Later use CLI first, optional TUI or shared UI, offline self-play, local or Colab training, evaluated policy promotion and a watchable public match with a frozen daily policy.
- Keep original GRBR local. Define versioned round, fight and episode data, with optional columnar datasets and binary recording after measurement. No .tbmatch extension.
- Use GPL-3.0-only for original software and CC BY 4.0 for original prose. Revisit AGPL if a hosted service becomes a product. Preserve third-party rights. Encourage upstream contributions in README, AGENTS and CONTRIBUTING, keep triage and verification easy for agents.
- Verify model parity, workspace dependency boundaries, release packaging and just check-all. For this refactor, push directly to main after local checks and a fresh upstream sync.
