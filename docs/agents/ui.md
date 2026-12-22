# UI conventions

Read before changing anything drawn on screen. Paths are relative to the repository root. Start at
[AGENTS.md](../../AGENTS.md).

## UI conventions and egui 0.38 gotchas

* Layout constants are in `app.rs`: `TOPBAR_H=64`, `TABS_H=54`, `STATUS_H=34`, `DOCTABS_H=38`, `LIBRARY_W=248`,
  `INSPECTOR_W=306`, `GRID=16`. Regions are positioned from the Figma coordinates; keep pixel values
  from the design unless the task says otherwise (colours/radii/fonts come from `theme.rs`).
* Panels are drawn with `Painter` calls at computed rects, with `button(ui, rect, id)` (in `app.rs`) for
  hit areas. Use `ui.scope_id().with(..)` for widget ids, `Id::unique(..)` for stable global ids.
* The canvas works in "world" coordinates; `to_screen = origin + w * zoom`, `origin = canvas.min + pan`.
  `App::pending_fit = Some(max_zoom)` requests a one-shot fit-to-view on the next canvas frame
  (used after import).
* Edges: `elbow` for downward connections, `back_edge` + `rounded` for edges that point up (loops go
  out of the bottom, around the right side, into the target's top). Dynamic edges use
  `Shape::dashed_line`.
* The inspector rules section is drawn in a clipped child `Ui` and scrolled by `App::insp_scroll`.
  `MAX_RULES` (inspector.rs) is 8.
* `App.unsaved` becomes true on edits (`mark_dirty`, node drags) and is cleared by Save (and by a reload from
  disk); **Export never clears it**, as the exported module is not the workflow. Closing a tab or the window with it set asks first,
  and
  the folder watcher asks instead of reloading. `last_edit` drives the fake autosave label and groups edits for undo.
* API specifics of egui 0.38 that differ from older tutorials: `App::ui(&mut self, ui, frame)`;
  `TextEdit::frame(egui::Frame::NONE)`; `ui.scope_id()` instead of `ui.id()`; `Id::unique` instead of
  `Id::new` (but `LayerId::new` is still right); `Panel` replaced `SidePanel`; `.align()` replaced
  `.vertical_align()`; `ctx.global_style()` / `set_global_style`; `DroppedFile::path()` is a method;
  `Shape::dashed_line(&pts, stroke, dash, gap) -> Vec<Shape>`; `Shadow { offset: [i8;2], blur: u8, .. }`.
  When unsure, read the source in `~/.cargo/registry/src/*/egui-0.38.1/`.

## Modules

### `src/main.rs`

entry point, window options, CLI modes (--dump, --export, --export-project, --validate-project, --show-settings,
--check-tools / --update-tools, <file.py>)

### `src/app.rs`

App state, top-level frame layout, shortcuts, toast, unsaved-close and open-error modals, import notes card,
drag-and-drop, Import entry points

### `src/theme.rs`

colour tokens (from Figma), text helpers: text(), measure(), cr(), rgb(), W weights

### `src/icons.rs`

painter-drawn icons (stand-ins for the Figma SVGs), 16x16 grid scaled at draw time

### `src/canvas.rs`

canvas: dot grid, edges (elbow + loop routing, dashed), nodes, ports, minimap, zoom/pan, fit_to_view, State-schema tab
view

Flow direction is `Settings::left_to_right` (saved as `settings.layout`): `Graph::out_port` / `in_port` pick the card
sides, routing reuses the top-to-bottom code with the axes swapped, and `layout::auto_layout` does the same.

### `src/select.rs`

`App::sel` is the node in the inspector; `App::group` is the whole selection and counts only while it contains `sel`, so
read it through `App::selection()`. Copy, cut and paste arrive as `egui::Event::Copy` / `Cut` / `Paste`, not as keys.

### `src/library.rs`

left "Node library" panel + drag-from-library logic

### `src/inspector.rs`

right "Node inspector" panel (name, routing rules, connections, scrolling rules view)

### `src/chrome.rs`

top bar (New / Open / Save / Export), document tabs, the tab row with the run controls at its right end (run status
pill, Mock | Live switch, Run / Stop: on every tab), status bar

### `src/undo.rs`

undo / redo, pure logic: `History` (one per tab, `Doc::history` / `App::history`) keeps `model::Snapshot`s (everything
an edit can change; **not** `provenance`). `App::app_ui` calls `observe` once per frame **after** the panels ran: a
graph that differs from the last recorded state opens an edit group, which becomes one step once edits pause `SETTLE`
(0.6 s, from `App::last_edit` or the group's start) with no mouse button held, so a drag or a burst of typing is one
step and **no edit path needs to report itself**. `undo` / `redo` close an open group first; a new edit drops redo;
`LIMIT` 100 steps; `Graph::restore` never lowers `next_id` (ids are not reused). Keys: Cmd/Ctrl+Z, Cmd/Ctrl+Shift+Z,
Ctrl+Y (not while a text field has focus: it keeps its own undo), buttons next to the zoom card (`canvas.rs`).
`App::after_history` drops a selection that points at what is gone and marks the tab unsaved

### `src/settings_view.rs`

"State & tools" tab (state fields, tools, settings, generated-code preview); a tool card folds to one line
(`App::tools_folded`, by name, `built-in:<name>` for built-ins; UI only, not saved)

### `src/ui_kit.rs`

plain-egui form widgets used by inspector / settings / run (the canvas stays painter-drawn)
