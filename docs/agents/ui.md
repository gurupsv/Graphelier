# UI conventions

Read before changing anything drawn on screen. Paths are relative to the repository root. Start at
[AGENTS.md](../../AGENTS.md).

## UI conventions and egui 0.38 gotchas

* Layout constants are in `app.rs`: `DOCTABS_H=46`, `TABS_H=46`, `STATUS_H=28`, `LIBRARY_W=248`,
  `INSPECTOR_W=306`. Regions are positioned from the Figma coordinates; keep pixel values
  from the design unless the task says otherwise (colours/radii/fonts come from `theme.rs`). The header does not follow
  Figma, which has three bars: it is two rows, to leave the graph more room.
* **Headings and lines**: section headings come from `ui_kit::section` (or `ui_kit::heading` for a folding section):
  14 pt, `ink`, sentence case. Lines between sections and panels use `pal().divider`; boxes and fields use
  `pal().border`.
* **Light and dark**: never write a colour outside `theme.rs`, `tints.rs` and `rundash/palette.rs`. Draw with `pal().ink`,
  `pal().panel` and so on, read in the frame that paints (never stored). `primary` / `danger` are for text, icons and
  lines; a fill under white text is `accent_fill` / `danger_fill` with `ON_ACCENT`. A new token needs a value in both
  `LIGHT` and `DARK`, and in `tints.rs` when it carries the tint. Look at a change in both appearances.
* Panels are drawn with `Painter` calls at computed rects, with `button(ui, rect, id, name)` (in `app.rs`) for
  hit areas, or `tab_button` / `toggle_button`. Use `ui.scope_id().with(..)` for widget ids, `Id::unique(..)` for stable
  global ids. Those helpers give a pressed control its shade (`app::pressed_shade`, after everything else).
* **Heights**: egui's own widgets are at least `theme::CONTROL_H` (24); a painted control is 28 where there is room, and
  never under 20.
* A workflow nobody has changed (`Doc::untouched`) shows the start card (`canvas::start_card_ui`) and no node problems.
* **Names, focus, Tab.** egui cannot see painted text, so every control says its name: the helpers above, `describe` for
  one with a `Sense` of its own, `labelled_by(caption.id)` for a field under a caption, and `kit::line`'s `spoken` for
  one without. `app::focus_ring` draws the ring for whatever has the keyboard, painted or not; do not draw another. `Tab`
  follows the order widgets are created in, so create the bars first, from the top. A new screen goes into
  `ui_tests::every_screen`, where `every_control_has_a_name_for_screen_readers` checks it.
* **Problems** are `(model::Place, message)` pairs: `Graph::located_issues`, plus what `App::problems` adds from outside
  the graph. The status bar's count opens `issue_list_ui`, `go_to_problem` follows a row (a `Place::Workflow(Part)` to its
  `StatePage`), and the canvas marks the node. A new check says where it is.
* The canvas works in "world" coordinates; `to_screen = origin + w * zoom`, `origin = canvas.min + pan`.
  `App::pending_fit = Some(max_zoom)` requests a one-shot fit-to-view on the next canvas frame
  (used after import).
* Edges: `route.rs` gives the corner points (world coordinates, cached in `App::routes` until a card or edge
  changes) and `canvas::rounded` draws them. A line keeps the plain shape (one step between the ports, or a loop
  round the right side with its own height per loop) when that hits no card; otherwise it takes the cheapest
  orthogonal path round the cards (A* over lines from the card edges). Unrelated lines left on one track are moved
  apart; lines from one port or into one port may share a trunk. `canvas::elbow` is now only the line being dragged
  from a port. "asks" and handoff lines are straight and not routed. Dynamic edges use `Shape::dashed_line`; one that lies on
  a solid line (same port) is moved beside it when drawn (`canvas::clear_of_solid`), as the router lets such lines share.
  `fit_to_view` fits `drawn_bounds`: the cards and every line but the far returns.
* Grid (`model.rs`: `GRID` 16, `HALF_GRID` 8): a card is on the grid when its **centre** is, as the ports are in the
  middle of its sides; `Kind::on_grid` moves a corner accordingly. Place new or moved cards through `App::place`, which
  respects `Config::snap`; a group moves by one shift, so it keeps its shape. `layout.rs` always ends on the grid. Ports
  (`port_offsets`) and lines (`route.rs`) are on the half grid whatever the switch says; only 8 branches left to right
  have no room for it, and a line through a gap too narrow for the half grid is searched again off it.
* *Align to grid* is `layout::align` (all nodes, or the selection when it has two or more). Cards joined by a nearly
  straight line are rounded as one, or rounding would push them 16 px apart.
* The workflow name in the canvas corner is cut short with an ellipsis before the buttons on its right
  (`canvas_overlays`, `shorten`); their widths are worked out there before they are placed. The name is measured in bold,
  as it is drawn. Test: `ui_tests::canvas_name_is_cut_short_before_the_buttons`.
* With two or more nodes selected, the *Auto-layout* button is *Arrange selection* (`arrange_selected`): no refit and
  no direction offer.
* Below `SIMPLE_BELOW` (60%) a card draws only its tile and name (`draw_simple_face`), the name at least 11 px. A name
  that does not fit beside the tile takes its room, with a stripe in the tile's colour instead (`simple_mark`). Run
  badges and ports stay. Fit-to-view leaves 160 px of height and 64 px of width for the overlays.
* A name or code name too long for its card ends in an ellipsis (`shorten`); `draw_node` returns whether it cut one, and
  the card then has a tooltip with both in full (not over the run badge, which has its own).
* Arrowheads: `plan_edges` gives each edge a `head` (`port_arrow`), which points into the input port and stops at its
  ring; a far return draws it only with its line. A handoff line runs behind its target to reach the far side when
  the target is above or below, so its arrowhead stands where the line first meets the card (`entry`). "asks" lines end
  in a dot.
* After the *Auto-layout* button (not the direction button) `direction_offer` lays the graph out the other way, puts it
  back, and suggests turning when it would fit `WORTH_TURNING` (1.15×) larger. The offer goes when a card moves. Fit
  zoom is capped at 100% and 25%, so graphs that hit a cap both ways get no offer.
* A far return (`far_returns`: the target is before the source and `FAR_BACK` or more edges lead from it round to the
  source) is drawn as a "back to X" tag beside its port (`place_tag`). The line shows while its tag or one of its blocks
  is pointed at or selected; clicking the tag selects the edge. The router still routes it.
* `canvas::plan_edges` routes every edge first, then `place_label` puts each label on its own line, clear of cards,
  other labels, arrowheads and other lines where a spot exists. Labels are painted after the cards. A hovered block (else the one
  selected block) has its lines drawn on top and the rest faded (`Graph::has_lines` skips a block with none).
* The inspector rules section is drawn in a clipped child `Ui` and scrolled by `App::insp_scroll`.
  `MAX_RULES` (inspector.rs) is 8.
* Scrolling a painted panel with egui's `ScrollArea` (the node library, `library.rs`, is the example):
  * Put it in `ui.new_child(UiBuilder::new().max_rect(body))`, with `set_clip_rect(body.intersect(ui.clip_rect()))`.
    `spacing_mut().scroll = egui::style::ScrollStyle::solid()` gives the bar its own gutter; give the area an `id_salt`.
  * Painted shapes take no space, so add up the content height and `allocate_exact_size` it inside `show`, or there is
    nothing to scroll. A new row or block must be counted there.
  * Inside `show`, take the painter from that `ui` (`ui.painter()`) and place everything from the allocated rect, so it
    moves and clips with the scroll.
  * `vertical_scroll_offset(0.0)` jumps to the top (set it only on the frame that needs it). The position now is
    `output.state.clamped_offset().y`; the library copies it to `App::lib_scroll` for tests.
  * Tests (`ui_tests.rs`, `Window::wheel`): send `Event::PointerMoved` over the panel, then `Event::MouseWheel`, and
    let frames pass, as egui smooths the delta. A negative `y` scrolls down.
  * The source is `containers/scroll_area.rs` in the egui crate.
* `App.unsaved` becomes true on edits (`mark_dirty`, node drags) and is cleared by Save (and by a reload from
  disk); **Export never clears it**, as the exported module is not the workflow. Closing a tab or the window with it set asks first,
  and
  the folder / file watcher asks instead of reloading. `last_edit` drives the fake autosave label and groups edits for undo.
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

App state, top-level frame layout, shortcuts, toast (at the top right of the canvas, under its buttons; ordinary ones
expire after 3.5 s; a sticky one, with a ×, stays until closed, such as the tools-updated tip after an Open), unsaved-close
and open-error modals,
import notes card, drag-and-drop, Import entry points

### `src/theme.rs`

colour tokens: `Colors` with a `LIGHT` (from Figma) and a `DARK` table, read through `pal()`. `Appearance` (Auto /
Light / Dark, `Config::appearance`, saved as `appearance`, absent = Auto) is resolved by `theme::apply`, which
`App::app_ui` calls first in every frame: it gives egui both sets of `Visuals`, sets its `ThemePreference` (so Auto
follows the system live, and the window's title bar matches) and sets the thread-local flag behind `pal()` /
`is_dark()`. A frame drawn without `app_ui` (some tests) is light and Violet.
`Tint` (`Config::tint`, saved as `tint`, absent = Violet) picks the pair of tables: Violet is `LIGHT` / `DARK`, the others are
in `src/tints.rs`, written as differences from Violet. In Apricot and Rose the error (and, in Apricot, warning) colours are moved
away from the accent. `theme::tests` checks the contrast of every table. A field to type or choose in is outlined with
`field_border` (3:1); `border` stays faint, for cards and separators. Also text helpers: text(), measure(), cr(), rgb(),
W weights

`Look` (`Config::look`) is everything `theme::apply` needs: appearance, tint, `TextWeight` (egui's `color_transfer_function`) and
`crisp` (`subpixel_binning` off). egui always smooths text, in grey only.

### `src/fonts.rs`, `src/fontpage.rs`

`fonts::apply` (from `App::apply_fonts`, every frame, works only when `Config::fonts` changed) loads the chosen families with
`fontique` and gives them to `theme::install_fonts`, which puts them **before** the bundled fonts of each family. **egui panics on a font
it cannot parse**: `fonts::load` tries each face on its own under `catch_unwind` first, so never hand egui an unchecked file. A
font that fails leaves the bundled one, a toast and a line on the page; the choice stays saved. `BUILT_IN` / `BUILT_IN_MONO` are
always the bundled fonts. `fonts::families` lists what can be chosen, found on a thread. `fontpage.rs` draws that part of the
Appearance page. Keep the `fontique` version equal to eframe's.

Check a layout with another font: `GRAPHLR_TEST_UI_FONT="Avenir Next" GRAPHLR_TEST_CODE_FONT=Menlo cargo test inspector_forms_fit`
(also `ui_tests::no_screen_paints_text_over_text`). `ui_tests::inspector_forms_fit_with_wide_fonts` checks Verdana and Georgia when
they are installed. A folding section comes from `ui_kit::fold`, which wraps its title.

### `src/appicon.rs`

the app icon in the current appearance. `sync` (from `App::app_ui`, after `theme::apply`) sends `ViewportCommand::Icon`
(Windows, X11) and, on macOS, sets the Dock tile's content view (safe API; `setApplicationIconImage` is `unsafe`, so
the app switcher keeps the dark launch icon). `logo` is the texture at the top left (34 pt, its tooltip is `brand::version_line`). The PNGs and `AppIcon.icns` (bundle, dark
only, copied by `build_production.sh`) are generated: change `assets/icon/make.py`, never the images.

### Window title

`app::sync_title`, at the end of `App::app_ui`, names the workflow in front ("Dev pipeline · Graphelier"). It sends
`ViewportCommand::Title` only when the text changed, because every viewport command asks for another frame. Test:
`app::smoke_tests::the_window_title_names_the_workflow_in_front`.

### `src/icons.rs`

painter-drawn icons (stand-ins for the Figma SVGs), 16x16 grid scaled at draw time

### `src/canvas.rs`

canvas: dot grid, edges (elbow + loop routing, dashed), nodes, ports, problem marks, minimap, zoom/pan, fit_to_view,
State-schema tab view. The minimap is drawn only while a node is out of sight and the canvas is at least
`MINIMAP_FROM_WIDTH` wide

Flow direction is `Settings::left_to_right` (saved as `settings.layout`): `Graph::out_port` / `in_port` pick the card
sides, routing reuses the top-to-bottom code with the axes swapped, and `layout::auto_layout` does the same.

### `src/select.rs`

`App::sel` is the node in the inspector; `App::group` is the whole selection and counts only while it contains `sel`, so
read it through `App::selection()`. Copy, cut and paste arrive as `egui::Event::Copy` / `Cut` / `Paste`, not as keys.

### `src/library.rs`

left "Node library" panel + drag-from-library logic

### `src/inspector.rs`

right "Node inspector" panel (name, routing rules, connections, scrolling rules view)

Side panels: `Config::panels` holds shown/hidden and width of the library and the inspector (`App::library_open`,
`inspector_open`; change them with `App::set_panel`). `App::panel_divider` is drawn after the canvas and the panels so it
wins the pointer; `app_ui` narrows both for one frame when the canvas would get less than `CANVAS_MIN_W`. `LIBRARY_W` /
`INSPECTOR_W` are only the usual widths.

### `src/chrome.rs`

two rows: document tabs with New / Open / Save / Export / Settings at the right (icons only below
`ICON_BUTTONS_BELOW`), then the views (Graph, State & tools, Run, Run viewer) with the run controls at their right end
("Needs your reply" notice, Mock | Live switch, Run / Stop: on every tab; the Run tab button carries the run's dot; words
give way one step at a time when the row is narrow). Then the status bar and the list of problems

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

"State & tools" tab: a side list (`settings_tab::side_nav`, shared with Settings) and one page at a time
(`StatePage`, `App::state_page`, the state schema first); a tool card folds to one line
(`App::tools_folded`, by name, `built-in:<name>` for built-ins; UI only, not saved)

### `src/highlight.rs`

Python colours for text fields (design: `docs/SYNTAX_HIGHLIGHT_DESIGN.md`). A code field is a `kit::code_area` or
`kit::long_code_area`; `area` / `long_area` stay plain (monospace does not mean Python: lists use it too). `classify`
works on `pysrc::lex` spans and takes comments from the gaps between them. `layouter` must lay text out exactly as egui's
default one does, or the cursor drifts from the text: change colour and slant only, never weight or size. The classes are
cached by text and colours are read every frame. Code
that is only shown (a Python block of the final output, `markdown.rs`) is a `Label` of `highlight::label_job`. Above `LIMIT` (1,000,000 bytes) text is plain; generated modules pass
300,000, so do not lower it without measuring.

### `src/ui_kit.rs`

plain-egui form widgets used by inspector / settings / run (the canvas stays painter-drawn)

**Rows must fit the panel.** egui widens a whole form to its widest row, which then cuts off everything below it as well. A
row that ends in a hint uses `ui.horizontal_wrapped`; a text field with something after it uses `line_before`, which leaves
that much room (`REMOVE_W` for a *Remove* button). A row that clips and holds a `button` is at least `BUTTON_H` high.
`ui_tests::inspector_forms_fit_*` checks every block's form at the usual and the narrowest width.

**Unset numbers.** A node's number where 0 means "not set here" is a `kit::unset_number` (it reads *Default*, *Off* and
so on) with `kit::source_hint` naming the variable; never a "0 = …" hint.

**Long fields.** A prompt or code field of the inspector is a `kit::long_area`: its *Expand* window edits the same string.
It counts as a dialog (`kit::field_expanded`), so the graph behind gets no keys, and it closes by itself when its field is
no longer drawn.

**Text size.** `theme::TextSize` (Settings > Appearance, `Config::text_size`) is egui's zoom factor, so it scales
everything; painted panels need no code for it. The standard size is Large (1.15). A larger size leaves fewer points in
the window (the 1100 × 640 minimum is 956 × 556 points at Large): `ui_tests::no_screen_paints_text_over_text` covers the
smallest window at each size. A test that lays out the whole window and computes positions divides its size by
`ctx.zoom_factor()`, as eframe does.

**Widget text.** `theme::install` sets egui's Body and Button text to 12, the size of `ui_kit`'s fields and checkboxes, so
menus, radio buttons and number boxes need no size of their own.

**Fonts.** Inter and IBM Plex Mono (`assets/fonts`) lead the two egui families; heavier weights are named families.
Painted text takes a `W`; widget text takes `.medium(ui)`, `.semi(ui)` or `.semi_mono(ui)` (`theme::Weighted`), as
`RichText::strong` changes only the colour. Never name a `FontFamily::Name` directly: `theme::family` falls back to
the regular face in a context without the fonts, where egui would panic. `main.rs` installs them before the first
frame.

**Symbols.** egui's proportional fonts lack arrows, `●`, `○`, `↻` and more; `theme::install_fonts` adds the bundled Hack
font as their last fallback. `⌘`, `✓` and `✕` are in no bundled font: write `Cmd+`, a word or `×`.
`ui_tests::every_symbol_in_the_code_has_a_glyph` scans the sources.
