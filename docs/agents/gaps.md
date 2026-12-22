# Known gaps and backlog

What is missing on purpose or not yet built. Paths are relative to the repository root. Start at
[AGENTS.md](../../AGENTS.md).

* Icons and fonts are stand-ins (painter-drawn icons, egui bundled fonts with weight approximated by
  overdraw). The Figma SVGs and Inter / IBM Plex Mono could not be downloaded (network allowlist). To
  fix: put assets into `assets/`, add `egui_extras` with the `svg` feature, replace `icons::paint`.
* "Top to bottom" orientation is display only.
* Importer: edges added in `for` loops, f-string node names, and dynamically built graphs are skipped
  with a warning. Possible enhancement: expand `for x in (literal, ...)` loops.
* Export comments between wiring statements are dropped; constants become strings.
* Document tabs cannot be reordered by dragging. Closing the window or Cmd+Q asks about unsaved tabs, but Quit in the Dock (and
  logging out) does not: macOS ends the app without a close request. To get Cmd+Q, winit's default macOS menu is off
  (`main.rs`), so there is no app menu with About / Services / Hide, and no Cmd+H.
  Undo / redo covers the graph only (not the run, settings, profiles or the tool library) and is not saved with the
  project. See `docs/LANGGRAPH_CAPABILITIES.md` section 3 for what is next (guardrails and PII redaction, project
  templates,
  `max_concurrency`, long-term memory, input / output / context schemas, time travel, auto-layout).
* Agent handoffs are not drawn on the canvas (the inspector lists them; an import of the exported code shows them
  dashed).
* Only Relay's own map router form is read back as a map router; hand-written `Send` code imports as dashed dynamic
  edges (display-only, never exported).
* UI changes are covered by headless smoke tests (`app::smoke_tests`); layout has not been compared pixel-wise.
* Only the macOS/Linux build of `rfd` has been compiled in CI-like conditions here; Windows is untested.
