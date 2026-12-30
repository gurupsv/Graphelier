//! Tests that drive the whole window with a pointer and keys, and layout checks over every screen.

use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton, Pos2, Rect};

use crate::app::{App, Sel, Tab};
use crate::model::{Kind, NodeId};
use crate::settings_tab::Page;

/// One painted line of text and the part of it that shows.
struct Painted {
    text: String,
    shown: Rect,
    /// The same, one area for each row of a text that is broken into several.
    rows: Vec<Rect>,
    /// How much of the line is cut off at its right end, in points.
    cut: f32,
}

struct Window {
    app: App,
    ctx: egui::Context,
    size: egui::Vec2,
    time: f64,
    painted: Vec<Painted>,
    /// Lines that are completely past the right edge of the area they belong to.
    lost: Vec<String>,
    /// Every filled or outlined box, with the area it is clipped to.
    boxes: Vec<(Rect, Rect)>,
    copied: Option<String>,
}

impl Window {
    fn new(app: App) -> Self {
        Self::sized(app, 1440.0, 920.0)
    }

    /// `GRAPHLR_TEST_UI_FONT` and `GRAPHLR_TEST_CODE_FONT` name fonts of this computer to check the layout with.
    fn sized(mut app: App, w: f32, h: f32) -> Self {
        for (var, font) in [("GRAPHLR_TEST_UI_FONT", &mut app.config.fonts.ui), ("GRAPHLR_TEST_CODE_FONT", &mut app.config.fonts.code)] {
            if let Ok(name) = std::env::var(var) {
                *font = name;
            }
        }
        let mut win = Self { app, ctx: egui::Context::default(), size: vec2(w, h), time: 1.0, painted: vec![], lost: vec![], boxes: vec![], copied: None };
        win.settle();
        win
    }

    fn frame(&mut self, events: Vec<Event>, modifiers: Modifiers) {
        self.time += 0.1;
        let events = std::iter::once(Event::ModifiersChanged(modifiers)).chain(events).collect();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.time), events, ..Default::default() };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| app.app_ui(ui));
        fn walk(shape: &egui::Shape, clip: Rect, into: &mut Vec<Painted>, lost: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => {
                    let whole = t.galley.rect.translate(t.pos.to_vec2());
                    let shown = whole.intersect(clip);
                    if whole.left() >= clip.right() && whole.y_range().intersects(clip.y_range()) && !t.galley.text().trim().is_empty() {
                        lost.push(t.galley.text().to_string());
                    }
                    if shown.width() > 0.0 && shown.height() > 0.0 && !t.galley.text().trim().is_empty() {
                        // in a wrapping row egui indents the first row past what stands before it: measure from the first letter
                        let row = |r: &egui::epaint::text::PlacedRow| {
                            let mut area = r.rect();
                            area.min.x = r.glyphs.first().map_or(area.min.x, |g| r.pos.x + g.pos.x);
                            area.translate(t.pos.to_vec2()).intersect(clip)
                        };
                        let rows = t.galley.rows.iter().map(row).filter(|r| r.is_positive()).collect();
                        into.push(Painted { text: t.galley.text().to_string(), shown, rows, cut: whole.right() - shown.right() });
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, into, lost)),
                _ => {}
            }
        }
        self.painted.clear();
        self.lost.clear();
        self.boxes = out.shapes.iter().filter_map(|s| if let egui::Shape::Rect(r) = &s.shape { Some((r.rect, s.clip_rect)) } else { None }).collect();
        for s in &out.shapes {
            walk(&s.shape, s.clip_rect, &mut self.painted, &mut self.lost);
        }
        for c in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                self.copied = Some(t.clone());
            }
        }
        out.textures_delta.clear();
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(vec![], Modifiers::NONE);
        }
    }

    fn at(&self, text: &str) -> Pos2 {
        self.painted.iter().find(|p| p.text == text).unwrap_or_else(|| panic!("'{text}' is not on screen")).shown.center()
    }

    fn shows(&self, text: &str) -> bool {
        self.painted.iter().any(|p| p.text.contains(text))
    }

    fn button(&mut self, pos: Pos2, pressed: bool, m: Modifiers) {
        self.frame(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: m }], m);
    }

    fn click_with(&mut self, pos: Pos2, m: Modifiers) {
        self.frame(vec![Event::PointerMoved(pos)], m);
        self.button(pos, true, m);
        self.button(pos, false, m);
        self.settle();
    }

    fn click(&mut self, pos: Pos2) {
        self.click_with(pos, Modifiers::NONE);
    }

    fn drag(&mut self, from: Pos2, to: Pos2, m: Modifiers) {
        self.frame(vec![Event::PointerMoved(from)], m);
        self.button(from, true, m);
        for i in 1..=4 {
            self.frame(vec![Event::PointerMoved(from + (to - from) * (i as f32 / 4.0))], m);
        }
        self.button(to, false, m);
        self.settle();
    }

    fn key(&mut self, key: Key, m: Modifiers) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: m }], m);
        self.frame(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: m }], m);
        self.settle();
    }

    fn send(&mut self, e: Event) {
        self.frame(vec![e], Modifiers::NONE);
        self.settle();
    }

    /// Scroll the wheel over a point, `steps` times: negative `dy` moves the content up, i.e. shows
    /// what is below (egui's sign). egui smooths the wheel, so the frames have to advance for the delta
    /// to land.
    fn wheel(&mut self, pos: Pos2, dy: f32, steps: usize) {
        for _ in 0..steps {
            self.frame(
                vec![
                    Event::PointerMoved(pos),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, dy),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                        modifiers: Modifiers::NONE,
                    },
                ],
                Modifiers::NONE,
            );
            self.settle();
        }
    }

    /// How far the node library's list is scrolled down, in points (0.0 when it is at the top).
    fn lib_scroll(&self) -> f32 {
        self.app.lib_scroll
    }

    /// The middle of a node's card on screen.
    fn node(&self, id: NodeId) -> Pos2 {
        let n = self.app.graph.node(id).unwrap();
        let origin = self.app.canvas_rect.min + self.app.pan;
        origin + (n.pos.to_vec2() + n.kind.size() / 2.0) * self.app.zoom
    }
}

/// A blank workflow with two agents in open canvas space.
fn two_agents() -> (Window, NodeId, NodeId) {
    let mut app = App::new();
    let a = app.graph.add_node(Kind::Agent, pos2(96.0, 208.0));
    let b = app.graph.add_node(Kind::Agent, pos2(400.0, 208.0));
    (Window::new(app), a, b)
}

/// A wheel notch that shows what is further down.
const DOWN: f32 = -100.0;

#[test]
fn the_node_library_scrolls_so_a_short_window_reaches_the_last_cards() {
    let mut app = App::new();
    app.workflow_name = "Scroll".into();
    let mut w = Window::sized(app, 1440.0, 640.0);
    // the panel is 640 - 64 - 54 - 38 - 34 = 450 px tall, the list ~900 px: the last cards start off-screen
    assert!(!w.shows("Subgraph"), "the card is below the panel before scrolling");
    let over = pos2(124.0, 400.0);
    w.wheel(over, DOWN, 20);
    assert!(w.lib_scroll() > 0.0, "the wheel over the panel scrolls it");
    assert!(w.shows("Subgraph"), "the last card is reachable after scrolling");
    // and it is clickable where it now shows
    w.click(w.at("Subgraph"));
    let kinds: Vec<Kind> = w.app.graph.nodes.iter().map(|n| n.kind).collect();
    assert!(kinds.contains(&Kind::Subgraph), "clicking a scrolled-to card adds it: {kinds:?}");
}

#[test]
fn the_node_library_scrolls_to_the_hint_and_back() {
    let mut app = App::new();
    app.workflow_name = "Scroll".into();
    let mut w = Window::sized(app, 1440.0, 640.0);
    let over = pos2(124.0, 400.0);
    w.wheel(over, DOWN, 20);
    assert!(w.shows("Connect nodes"), "the hint card is the last thing in the list");
    w.wheel(over, -DOWN, 20);
    assert!(w.shows("Node library"), "the heading is back at the top");
    assert!(!w.shows("Connect nodes"), "the hint is scrolled away again");
}

#[test]
fn dragging_a_library_card_from_a_scrolled_position_adds_the_node() {
    let mut app = App::new();
    app.workflow_name = "Scroll".into();
    let mut w = Window::sized(app, 1440.0, 640.0);
    let over = pos2(124.0, 400.0);
    w.wheel(over, DOWN, 20);
    let from = w.at("Subgraph");
    let to = w.app.canvas_rect.center();
    w.drag(from, to, Modifiers::NONE);
    let kinds: Vec<Kind> = w.app.graph.nodes.iter().map(|n| n.kind).collect();
    assert!(kinds.contains(&Kind::Subgraph), "the drop lands on the canvas: {kinds:?}");
}

#[test]
fn a_new_library_search_starts_at_the_top_of_its_results() {
    let mut app = App::new();
    app.workflow_name = "Scroll".into();
    let mut w = Window::sized(app, 1440.0, 640.0);
    w.wheel(pos2(124.0, 400.0), DOWN, 20);
    assert!(w.lib_scroll() > 0.0);
    // every card matches "e" or nearly so: the list is still long, but it starts at its first card
    w.app.search = "e".into();
    w.settle();
    assert_eq!(w.lib_scroll(), 0.0);
}

#[test]
fn library_cards_keep_the_panel_margin() {
    let mut app = App::new();
    app.workflow_name = "Scroll".into();
    let w = Window::new(app);
    // section titles are painted letter by letter in the list: they start where the heading does
    let left = |text: &str| w.painted.iter().find(|p| p.text == text && p.shown.left() < 248.0).unwrap().shown.left();
    let (heading, section) = (left("Node library"), left("F"));
    assert!((heading - section).abs() < 2.0, "heading at {heading}, list at {section}");
}

#[test]
fn clicks_select_one_node_or_several_and_a_drag_moves_them_together() {
    let (mut w, a, b) = two_agents();
    w.click(w.node(a));
    assert_eq!(w.app.selection(), [a]);
    w.click_with(w.node(b), Modifiers::SHIFT);
    assert_eq!(w.app.selection(), [a, b]);
    assert!(w.shows("2 nodes selected"));
    let before = [a, b].map(|id| w.app.graph.node(id).unwrap().pos);
    let from = w.node(a);
    w.drag(from, from + vec2(64.0, 48.0), Modifiers::NONE);
    let after = [a, b].map(|id| w.app.graph.node(id).unwrap().pos);
    assert!(after[0] != before[0] && after[0] - before[0] == after[1] - before[1], "{before:?} -> {after:?}");
    assert_eq!(w.app.selection().len(), 2);
    w.click(w.node(b));
    assert_eq!(w.app.selection(), [b]);
}

#[test]
fn a_shift_drag_selects_everything_in_the_box() {
    let (mut w, a, b) = two_agents();
    let pan = w.app.pan;
    let (from, to) = (w.node(a) - vec2(150.0, 70.0), w.node(b) + vec2(20.0, 20.0));
    w.drag(from, to, Modifiers::SHIFT);
    let chosen = w.app.selection();
    assert!(chosen.contains(&a) && chosen.contains(&b), "{chosen:?}");
    assert_eq!(w.app.pan, pan, "it did not pan");
}

#[test]
fn copy_cut_paste_duplicate_and_delete_from_the_keyboard() {
    let (mut w, a, _) = two_agents();
    w.click(w.node(a));
    w.send(Event::Copy);
    let marker = w.copied.clone().expect("something went on the clipboard");
    let count = w.app.graph.nodes.len();
    w.send(Event::Paste("some other text".into()));
    assert_eq!(w.app.graph.nodes.len(), count, "only Graphelier's own copy pastes nodes");
    w.send(Event::Paste(marker.clone()));
    assert_eq!(w.app.graph.nodes.len(), count + 1);
    w.key(Key::D, Modifiers::COMMAND);
    assert_eq!(w.app.graph.nodes.len(), count + 2);
    w.send(Event::Cut);
    assert_eq!(w.app.graph.nodes.len(), count + 1);
    w.key(Key::A, Modifiers::COMMAND);
    assert_eq!(w.app.selection().len(), w.app.graph.nodes.len());
    w.key(Key::Delete, Modifiers::NONE);
    assert!(w.app.graph.nodes.is_empty());
}

#[test]
fn find_opens_from_the_keyboard_and_goes_to_the_node() {
    let (mut w, _, b) = two_agents();
    let name = w.app.graph.node(b).unwrap().name.clone();
    w.key(Key::F, Modifiers::COMMAND);
    assert!(w.app.find.is_some());
    w.send(Event::Text(name));
    assert!(w.shows("1 match"));
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(w.app.sel, Sel::Node(b));
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.find.is_none());
}

#[test]
fn the_canvas_buttons_arrange_the_graph_and_turn_it_sideways() {
    let (mut w, a, b) = two_agents();
    let (start, end) = (w.app.graph.nodes[0].id, w.app.graph.nodes[1].id);
    w.app.graph.connect(start, 0, a, 0);
    w.app.graph.connect(a, 0, b, 0);
    w.app.graph.connect(b, 0, end, 0);
    w.settle();
    let y = |w: &Window, id| w.app.graph.node(id).unwrap().pos.y;
    let x = |w: &Window, id| w.app.graph.node(id).unwrap().pos.x;
    w.click(w.at("Auto-layout"));
    assert!(y(&w, start) < y(&w, a) && y(&w, a) < y(&w, b) && y(&w, b) < y(&w, end));
    w.click(w.at("Top to bottom"));
    assert!(w.app.graph.settings.left_to_right && w.app.unsaved);
    assert!(x(&w, start) < x(&w, a) && x(&w, a) < x(&w, b) && x(&w, b) < x(&w, end));
    assert!(w.shows("Left to right"));
}

#[test]
fn auto_layout_offers_the_direction_that_fits_larger() {
    let mut app = App::new();
    app.open_graph(crate::docs::blank_graph(), "Chain".into(), false);
    let mut last = app.graph.nodes[0].id;
    for i in 0..8 {
        let id = app.graph.add_node(Kind::Agent, pos2(0.0, 100.0 * i as f32));
        app.graph.connect(last, 0, id, 0);
        last = id;
    }
    let end = app.graph.nodes[1].id;
    app.graph.connect(last, 0, end, 0);
    // a long chain running sideways in a window that is not that wide
    app.graph.settings.left_to_right = true;
    let mut w = Window::new(app);
    w.settle();
    w.click(w.at("Auto-layout"));
    assert!(w.app.graph.settings.left_to_right, "only offered");
    let offer = w.painted.iter().find(|p| p.text.starts_with("Try top to bottom")).expect("the offer").shown.center();
    w.click(offer);
    assert!(!w.app.graph.settings.left_to_right);
    assert!(w.app.direction_offer.is_none() && !w.shows("Try left to right"));
}

#[test]
fn a_dragged_block_lands_on_the_grid_and_takes_its_group_along() {
    let (mut w, a, b) = two_agents();
    let at = |w: &Window, id| w.app.graph.node(id).unwrap().pos;
    let on_screen = |w: &Window, id| w.app.canvas_rect.min + w.app.pan + (at(w, id).to_vec2() + vec2(109.0, 37.0)) * w.app.zoom;
    w.app.graph.node_mut(a).unwrap().pos = pos2(101.0, 203.0); // off the grid
    w.app.set_selection(vec![a, b]);
    w.settle();
    let apart = at(&w, b) - at(&w, a);
    let from = on_screen(&w, a);
    w.drag(from, from + vec2(45.0, 60.0), Modifiers::NONE);
    assert!(crate::layout::aligned(&w.app.graph, &[a]), "{:?}", at(&w, a));
    assert!((at(&w, a) - pos2(101.0, 203.0)).length() > 40.0);
    assert_eq!(at(&w, b) - at(&w, a), apart);
    // switched off in the status bar, a block goes where it is dropped
    w.click(w.at("Snap on"));
    assert!(!w.app.config.snap && w.shows("Snap off"));
    let (from, start) = (on_screen(&w, a), at(&w, a));
    w.drag(from, from + vec2(0.0, 53.0), Modifiers::NONE);
    assert!(!crate::layout::aligned(&w.app.graph, &[a]) && at(&w, a) != start);
}

#[test]
fn align_to_grid_moves_all_blocks_or_the_selected_ones_and_can_be_undone() {
    let mut app = App::new();
    app.open_graph(crate::docs::blank_graph(), "Grid".into(), false);
    let a = app.graph.add_node(Kind::Agent, pos2(301.0, 303.0));
    let b = app.graph.add_node(Kind::Tool, pos2(305.0, 501.0));
    let c = app.graph.add_node(Kind::Agent, pos2(603.0, 503.0));
    app.graph.connect(a, 0, b, 0);
    let mut w = Window::new(app);
    w.settle();
    let all: Vec<NodeId> = w.app.graph.nodes.iter().map(|n| n.id).collect();
    let places = |w: &Window| w.app.graph.nodes.iter().map(|n| n.pos).collect::<Vec<_>>();
    let before = places(&w);
    w.app.set_selection(vec![a, b]);
    w.settle();
    w.click(w.at("Align to grid"));
    assert!(crate::layout::aligned(&w.app.graph, &[a, b]) && w.app.unsaved);
    assert_eq!(w.app.graph.node(c).unwrap().pos, pos2(603.0, 503.0), "not selected");
    w.app.set_selection(vec![]);
    for _ in 0..10 {
        w.settle(); // the edit becomes an undo step
    }
    let part = places(&w);
    let (pan, zoom) = (w.app.pan, w.app.zoom);
    w.click(w.at("Align to grid"));
    assert!(crate::layout::aligned(&w.app.graph, &all));
    assert_eq!((w.app.pan, w.app.zoom), (pan, zoom), "the view stays");
    let done = places(&w);
    w.click(w.at("Align to grid"));
    assert_eq!(places(&w), done, "nothing left to do");
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(places(&w), part);
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(places(&w), before);
}

#[test]
fn arrange_selection_leaves_the_other_blocks_alone() {
    let mut app = App::new();
    app.open_graph(crate::docs::blank_graph(), "Part".into(), false);
    let a = app.graph.add_node(Kind::Agent, pos2(500.0, 300.0));
    let b = app.graph.add_node(Kind::Tool, pos2(520.0, 320.0));
    app.graph.connect(a, 0, b, 0);
    let mut w = Window::new(app);
    w.settle();
    let at = |w: &Window, id| w.app.graph.node(id).unwrap().pos;
    let ends = [w.app.graph.nodes[0].id, w.app.graph.nodes[1].id];
    let before = ends.map(|id| at(&w, id));
    w.app.set_selection(vec![a, b]);
    w.settle();
    assert!(!w.shows("Auto-layout"));
    w.click(w.at("Arrange selection"));
    assert_eq!(ends.map(|id| at(&w, id)), before);
    assert!(at(&w, a).y < at(&w, b).y && w.app.unsaved);
    assert_eq!(w.app.selection(), [a, b], "still selected");
    w.app.set_selection(vec![]);
    w.settle();
    assert!(w.shows("Auto-layout"));
}

#[test]
fn clicking_a_back_to_tag_selects_its_edge() {
    let mut app = App::new();
    app.open_graph(crate::docs::blank_graph(), "Loop".into(), false);
    let mut ids = vec![app.graph.nodes[0].id];
    for _ in 0..5 {
        let id = app.graph.add_node(Kind::Agent, pos2(0.0, 0.0));
        app.graph.connect(*ids.last().unwrap(), 0, id, 0);
        ids.push(id);
    }
    app.graph.edges.push(crate::model::Edge { from: ids[5], port: 0, to: ids[1], to_port: 0, kind: crate::model::EdgeKind::Static });
    let first = app.graph.node(ids[1]).unwrap().name.clone();
    crate::layout::auto_layout(&mut app.graph);
    app.pending_fit = Some(1.0);
    let mut w = Window::new(app);
    w.settle();
    w.click(w.at(&format!("back to {first}")));
    assert_eq!(w.app.sel, Sel::Edge(w.app.graph.edges.len() - 1));
}

#[test]
fn dragging_a_tab_reorders_the_tabs() {
    let mut app = App::new();
    app.workflow_name = "First".into();
    app.open_graph(crate::docs::blank_graph(), "Second".into(), false);
    app.open_graph(crate::docs::blank_graph(), "Third".into(), false);
    let mut w = Window::new(app);
    let titles = |w: &Window| (0..w.app.doc_count()).map(|i| w.app.doc_title(i).0).collect::<Vec<_>>();
    // the tab strip is the first place each name is painted from the top after the top bar
    let tab = |w: &Window, name: &str| {
        w.painted.iter().filter(|p| p.text == name && p.shown.center().y < 110.0).max_by(|a, b| a.shown.center().y.total_cmp(&b.shown.center().y)).unwrap().shown.center()
    };
    let (first, third) = (tab(&w, "First"), tab(&w, "Third"));
    w.drag(first, third + vec2(40.0, 0.0), Modifiers::NONE);
    assert_eq!(titles(&w), ["Second", "Third", "First"]);
    assert_eq!(w.app.workflow_name, "Third", "the tab in front stays in front");
}

type SetUp = Box<dyn Fn(&mut App)>;

/// The profile chip in the tab row: a purpose label beside it and a tooltip that explains what it is for.
#[test]
fn the_profile_chip_shows_its_purpose_and_a_tooltip() {
    let mut app = App::new();
    app.run.mock = false;
    let mut w = Window::new(app);
    // The purpose label sits beside the chip in the tab row: left of it, not just anywhere on screen.
    assert!(w.shows("Runs with"), "the purpose label is missing");
    let label = w.painted.iter().filter(|p| p.text == "Runs with" && p.shown.center().y > 110.0 && p.shown.center().y < 150.0).map(|p| p.shown.center()).min_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    let chip = w.painted.iter().filter(|p| p.text == "Default" && p.shown.center().y > 110.0 && p.shown.center().y < 150.0).max_by(|a, b| a.shown.center().y.total_cmp(&b.shown.center().y)).unwrap().shown.center();
    assert!(chip.x > label.x, "the purpose label should sit beside (left of) the chip");
    // Hovering the chip shows the tooltip that explains what the dropdown is for. egui shows a tooltip
    // only after the pointer has been still for a moment, so the frames have to advance.
    w.frame(vec![Event::PointerMoved(chip)], Modifiers::NONE);
    for _ in 0..10 {
        w.settle();
    }
    assert!(w.shows("The profile this tab runs with"), "the profile chip has no tooltip");
    // The tooltip explains the "n not set" count the chip may show.
    assert!(w.shows("not set"), "the tooltip does not explain the \"n not set\" count");
}

/// The tooltip belongs to the chip: a still pointer elsewhere shows nothing.
#[test]
fn the_profile_chip_tooltip_is_not_shown_when_the_pointer_is_elsewhere() {
    let mut app = App::new();
    app.run.mock = false;
    let mut w = Window::new(app);
    let chip = w.painted.iter().filter(|p| p.text == "Default" && p.shown.center().y > 110.0 && p.shown.center().y < 150.0).max_by(|a, b| a.shown.center().y.total_cmp(&b.shown.center().y)).unwrap().shown.center();
    // Move away from the chip (empty canvas) and let the hover delay pass.
    w.frame(vec![Event::PointerMoved(pos2(chip.x, 500.0))], Modifiers::NONE);
    for _ in 0..10 {
        w.settle();
    }
    assert!(!w.shows("The profile this tab runs with"), "the chip tooltip is shown without hovering the chip");
}

#[test]
fn a_recent_row_stays_inside_the_open_menu_and_shows_its_path_on_hover() {
    let dir = crate::safefs::test_dir().join("recent-menu");
    let name = "a-workflow-folder-with-a-name-much-too-long-for-the-menu";
    std::fs::create_dir_all(dir.join(name)).unwrap();
    let path = dir.join(name).display().to_string();
    let mut app = App::new();
    app.config.projects = vec![path.clone()];
    let mut w = Window::new(app);
    w.click(w.at("Open"));
    let row = w.painted.iter().find(|p| p.text == name).expect("the recent row").shown;
    let heading = w.painted.iter().find(|p| p.text == "Folder…").expect("the menu").shown;
    // the menu is 300 px wide and the label starts 44 px from its left edge
    assert!(row.right() <= heading.left() - 44.0 + 300.0, "the name spills out of the menu: {row:?}");
    assert!(!w.shows(&path), "the path is only in the tooltip");
    w.frame(vec![Event::PointerMoved(row.center())], Modifiers::NONE);
    for _ in 0..10 {
        w.settle();
    }
    assert!(w.shows(&path), "hovering the row shows where the workflow is");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hovering_the_run_tab_says_how_the_run_went() {
    let mut app = App::new();
    app.run.status = crate::runview::RunStatus::Finished;
    app.run.started = Some(0.0);
    app.run.finished = Some(4.0);
    let mut w = Window::new(app);
    assert!(!w.shows("Finished"), "the tab row no longer spells the status out");
    let tab = w.at("Run");
    w.frame(vec![Event::PointerMoved(tab)], Modifiers::NONE);
    for _ in 0..10 {
        w.settle();
    }
    assert!(w.shows("Finished in 4.0s"), "the Run tab has no tooltip");
}

/// A project with many files that name the old ones: the list scrolls, the buttons stay in the window and work.
#[test]
fn the_convert_dialog_fits_the_smallest_window() {
    let (w, h) = ((1100.0 / crate::theme::TextSize::Large.zoom()).floor(), (640.0 / crate::theme::TextSize::Large.zoom()).floor());
    for (done, button) in [(false, "Cancel"), (true, "Close")] {
        let mut app = App::new();
        app.convert = Some(crate::folder::ConvertDialog { plan: crate::convert::sample_plan(), done });
        let mut win = Window::sized(app, w, h);
        // no line of the dialog runs into another or into the buttons
        let own: Vec<&Painted> = win.painted.iter().filter(|p| ["relay.", "relay_run", "Convert", "Cancel", "Close"].iter().any(|t| p.text.contains(t))).collect();
        assert!(own.len() > 5, "{}", own.len());
        for (i, a) in own.iter().enumerate() {
            for b in &own[i + 1..] {
                let both = a.shown.intersect(b.shown);
                let same = a.text == b.text && (a.shown.min - b.shown.min).length() < 2.0;
                assert!(same || both.width() <= 2.0 || both.height() <= 3.0, "{:?} over {:?}", a.text, b.text);
            }
        }
        let b = win.painted.iter().find(|p| p.text == button).unwrap_or_else(|| panic!("no {button} button")).shown;
        assert!(Rect::from_min_size(Pos2::ZERO, vec2(w, h)).contains_rect(b), "{b:?}");
        win.click(b.center());
        assert!(win.app.convert.is_none(), "{button} closes it");
    }
}

#[test]
fn the_general_settings_page_shows_the_app_version() {
    let mut app = App::new();
    app.open_settings(Some(Page::General));
    let win = Window::new(app);
    assert!(win.shows(&crate::brand::version_line()), "the app version is not on the General page");
}

#[test]
fn a_new_version_is_announced_and_leads_to_the_settings_page() {
    let mut app = App::new();
    app.config.update_latest = "999.0.0".into();
    app.config.update_checked = 1;
    let mut win = Window::new(app);
    let notice = win.painted.iter().find(|p| p.text == "Graphelier 999.0.0 is available").expect("no notice in the status bar").shown;
    win.click(notice.center());
    assert!(win.app.settings_tab.active);
    assert!(win.shows("Version 999.0.0 is available.") && win.shows("Open the release page") && win.shows("Check now"));
    assert!(!win.shows("Update to 999.0.0…"), "a test program is not an installed app");
    let check = win.painted.iter().find(|p| p.text == "Check now").unwrap().shown;
    win.click(check.center());
    assert!(win.shows("Checking for a new version…"));
}

/// Every screen at the smallest window and at the design size: no line of text is painted across another one.
#[test]
fn no_screen_paints_text_over_text() {
    let demo = || {
        let mut app = App::new();
        let text = std::fs::read_to_string("fixtures/authoring_demo.relay.json").unwrap();
        app.graph = crate::project::from_json(&text).unwrap().graph;
        app.graph.settings.version = "2026.12.28-rc1".into(); // the longest line of the top bar
        app.config.update_latest = "9999.10.10".into(); // the notice in the status bar
        app.config.update_checked = 1;
        app
    };
    let mut screens: Vec<(String, SetUp)> = vec![];
    for tab in [Tab::Graph, Tab::StateSchema, Tab::RunHistory] {
        screens.push((format!("{tab:?}"), Box::new(move |a| a.tab = tab)));
    }
    for kind in [Kind::Agent, Kind::Tool, Kind::Conditional] {
        screens.push((
            format!("inspector {kind:?}"),
            Box::new(move |a| {
                if let Some(n) = a.graph.nodes.iter().find(|n| n.kind == kind) {
                    a.sel = Sel::Node(n.id);
                }
            }),
        ));
    }
    for page in [Page::General, Page::Appearance, Page::Profiles, Page::Tools, Page::Share, Page::Python, Page::Run, Page::NewWorkflows, Page::Files] {
        screens.push((format!("settings {page:?}"), Box::new(move |a| a.open_settings(Some(page)))));
    }
    let mut problems = vec![];
    let sizes = crate::theme::TextSize::ALL.map(|t| ((1100.0 / t.zoom()).floor(), (640.0 / t.zoom()).floor()));
    for (w, h) in sizes.into_iter().chain([(1440.0, 920.0)]) {
        for (name, set_up) in &screens {
            let mut app = demo();
            set_up(&mut app);
            let win = Window::sized(app, w, h);
            // canvas cards may sit under each other or under the floating panels: that is the user's arrangement
            let canvas = if name.starts_with("inspector") || name == "Graph" { win.app.canvas_rect } else { Rect::NOTHING };
            let lines: Vec<&Painted> = win.painted.iter().filter(|p| !canvas.contains(p.shown.center())).collect();
            for (i, a) in lines.iter().enumerate() {
                for b in &lines[i + 1..] {
                    // heavier weights are drawn by painting the same line again a fraction of a pixel along
                    let same = a.text == b.text && (a.shown.min - b.shown.min).length() < 2.0;
                    let over = a.rows.iter().flat_map(|x| b.rows.iter().map(|y| x.intersect(*y))).find(|both| both.width() > 2.0 && both.height() > 3.0);
                    if let (false, Some(both)) = (same, over) {
                        problems.push(format!("{w}x{h} {name}: {:?} over {:?} at {:?}", a.text, b.text, both.min));
                    }
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The workflow name at the top of the canvas is cut short before the buttons beside it, at every width: a long name
/// used to run under *Align to grid*. Only the canvas is exempt from the text-over-text check above, so this
/// test looks at the name and the buttons directly.
#[test]
fn canvas_name_is_cut_short_before_the_buttons() {
    let buttons = ["Align to grid", "Align", "Auto-layout", "Arrange selection", "Left to right", "Top to bottom"];
    let mut problems = vec![];
    for name in ["Dev pipeline", "A fairly long workflow name that goes on and on past the title block"] {
        for w in [640.0, 700.0, 900.0, 1100.0, 1440.0] {
            let mut app = App::new();
            app.graph = crate::project::from_json(&std::fs::read_to_string("fixtures/authoring_demo.relay.json").unwrap()).unwrap().graph;
            app.workflow_name = name.into();
            let win = Window::sized(app, w, 920.0);
            let shown = win.painted.iter().find(|p| p.text == name || (p.text.ends_with('…') && name.starts_with(p.text.trim_end_matches('…'))));
            let Some(title) = shown else {
                problems.push(format!("{w}: no name painted for {name:?}"));
                continue;
            };
            if title.text != name && !title.text.ends_with('…') {
                problems.push(format!("{w}: {:?} is cut without an ellipsis", title.text));
            }
            for other in win.painted.iter().filter(|p| buttons.contains(&p.text.as_str())) {
                let both = title.rows.iter().flat_map(|x| other.rows.iter().map(|y| x.intersect(*y))).find(|both| both.width() > 2.0 && both.height() > 3.0);
                if let Some(both) = both {
                    problems.push(format!("{w}: {:?} runs under {:?} at {:?}", title.text, other.text, both.min));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The inspector of every block with its sections open: every line ends inside the panel. One row that is too wide
/// used to widen the form, which cut off the fields and hints below it too.
fn inspector_forms_fit(width: f32) {
    let mut problems = vec![];
    let kinds = [Kind::Agent, Kind::Model, Kind::ToolNode, Kind::Tool, Kind::Human, Kind::Subgraph, Kind::UpdateState, Kind::Conditional, Kind::Merge];
    for kind in kinds {
        let mut app = App::new();
        app.graph = crate::project::from_json(&std::fs::read_to_string("fixtures/authoring_demo.relay.json").unwrap()).unwrap().graph;
        let id = app.graph.add_node(kind, pos2(96.0, 208.0));
        let tools = app.graph.available_tools();
        let c = &mut app.graph.nodes.iter_mut().find(|n| n.id == id).unwrap().cfg;
        (c.retry, c.cache, c.timeout, c.use_history, c.resume) = (1, true, 1.0, true, true);
        if kind.takes_tools() {
            c.tools = tools;
        }
        c.fallback_models = vec!["openai:mini".into()];
        c.answer_fields = vec![("verdict".into(), "enum:approve|reject".into(), "What to do".into())];
        (c.top_p, c.seed, c.llm_max_retries, c.max_model_calls) = (Some(1.0), Some(7), Some(2), 5);
        app.config.panels.inspector_w = width;
        app.sel = Sel::Node(id);
        // tall enough to show the whole form without scrolling
        let mut win = Window::sized(app, 1440.0, 5000.0);
        // the sections that start closed; the others are open because the block above fills them in
        for section in ["Guardrails", "System prompt", "Tools the agent may call", "Agents it may ask", "Can hand off to"] {
            if let Some(header) = win.painted.iter().find(|p| p.text.starts_with(section) && p.shown.left() > 1440.0 - width).map(|p| p.shown.center()) {
                win.click(header);
            }
        }
        if kind == Kind::Agent {
            for inside in ["Personal data the model", "The agent's role", "“ask first”", "Each one is a tool ask_", "Each one is a tool transfer_to_", "Remove", "At the model-call limit"] {
                assert!(win.shows(inside), "a section is not open: {inside}");
            }
        }
        problems.extend(win.lost.iter().map(|t| format!("{kind:?} at {width}: {t:?} is outside the panel")));
        problems.extend(win.painted.iter().filter(|p| p.shown.left() > 1440.0 - width && p.cut > 0.5).map(|p| format!("{kind:?} at {width}: {:?} loses {:.0} points", p.text, p.cut)));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn inspector_forms_fit_the_usual_panel() {
    inspector_forms_fit(crate::app::INSPECTOR_W);
}

#[test]
fn inspector_forms_fit_the_narrowest_panel() {
    inspector_forms_fit(*crate::config::Panels::INSPECTOR.start());
}

fn chat_window() -> Window {
    let mut app = App::new();
    app.config.set_default_vars(&[]);
    app.graph = crate::model::Graph::sample();
    app.tab = Tab::RunHistory;
    Window::new(app)
}

/// An approval of tool calls has buttons: one call is answered at once, several each get their own choice and are
/// sent together, with the typed text as the reason for the rejected ones.
#[test]
fn approvals_are_answered_with_buttons() {
    let ask = |win: &mut Window, calls: &str| {
        let line = format!(r#"{{"event":"interrupt","value":["Approve the tool call?"],"next":["worker"],"calls":{calls}}}"#);
        win.app.run.status = crate::runview::RunStatus::Running;
        win.app.run.apply_event(&crate::json::parse(&line).unwrap(), 1.0);
        win.settle();
    };
    let note = |win: &Window| win.app.run.lines.iter().rev().find(|l| l.title == "You replied").map(|l| format!("{} {}", l.body, l.detail)).unwrap_or_default();
    let mut win = chat_window();
    ask(&mut win, r#"[{"name":"lookup","args":{"query":"cats"}}]"#);
    let approve = win.at("Approve");
    win.click(approve);
    assert!(note(&win).contains("approved lookup"), "{}", note(&win));
    assert!(win.app.run.calls.is_empty() && !win.shows("Reject"), "the buttons are gone once answered");

    ask(&mut win, r#"[{"name":"lookup","args":{}},{"name":"delete","args":{"id":7}}]"#);
    let send = win.at("Send choices");
    win.click(send);
    assert_eq!(win.app.run.calls.len(), 2, "nothing is sent until every call has a choice");
    let chips = |win: &Window, text: &str| win.painted.iter().filter(|p| p.text == text).map(|p| p.shown.center()).collect::<Vec<_>>();
    let (yes, no) = (chips(&win, "Approve"), chips(&win, "Reject"));
    assert_eq!((yes.len(), no.len()), (2, 2));
    win.click(yes[0]);
    win.click(no[1]);
    win.app.run.reply = "keep that one".into();
    let send = win.at("Send choices");
    win.click(send);
    assert!(note(&win).contains("approved lookup, rejected delete (keep that one)"), "{}", note(&win));
}

#[test]
fn a_request_typed_into_the_chat_starts_a_run_with_it() {
    let mut win = chat_window();
    win.app.graph.env.push(crate::env::EnvVar::new("API_TOKEN", "hunter2-hunter2", true));
    let at = win.at("Describe what you want done");
    win.click(at);
    win.send(Event::Text("add a flag with hunter2-hunter2".into()));
    let send = win.at("Send");
    win.click(send);
    let (key, request) = win.app.run.sent.clone().expect("nothing was sent");
    assert_eq!(request, "add a flag with hunter2-hunter2");
    assert!(win.app.run.input.contains("add a flag"), "{key}: {}", win.app.run.input);
    assert!(win.app.run.draft.is_empty(), "the box is empty again");
    assert!(win.shows("add a flag with ••••••") && !win.shows("hunter2"), "the transcript is scrubbed");
    win.app.stop_run(win.time);
    win.settle();
    assert!(win.shows("Stopped"));
    // The next run keeps this one above it.
    win.app.run.draft = "and test it".into();
    win.app.chat_send(win.time);
    win.app.stop_run(win.time);
    win.settle();
    assert_eq!(win.app.run.chat.len(), 1);
    assert!(win.shows("and test it") && win.shows("New run, no memory of the earlier one"));
    let clear = win.at("Clear");
    win.click(clear);
    assert!(!win.shows("and test it") && win.app.run.chat.is_empty());
}

#[test]
fn a_question_of_the_run_is_answered_in_the_chat() {
    let mut win = chat_window();
    win.app.run.status = crate::runview::RunStatus::Waiting;
    win.app.run.started = Some(0.0);
    win.app.run.prompt = "Approve?".into();
    win.settle();
    let at = win.at("Type your reply…");
    win.click(at);
    win.send(Event::Text("yes".into()));
    win.key(Key::Enter, Modifiers::NONE);
    assert_eq!(win.app.run.status, crate::runview::RunStatus::Running);
    assert!(win.app.run.lines.iter().any(|l| l.title == "You replied" && l.body == "yes"));
}

#[test]
fn history_and_run_options_are_folded_until_clicked() {
    let mut win = chat_window();
    assert!(!win.shows("Pause after each step") && !win.shows("Refresh"));
    let options = win.at("Run options");
    win.click(options);
    assert!(win.shows("Pause after each step"));
    let history = win.at("History (0)");
    win.click(history);
    assert!(win.app.run.history_open && win.shows("Every run is saved here"));
}

#[test]
fn a_second_message_is_sent_with_the_first_answer_until_cleared() {
    let mut win = chat_window();
    win.app.graph.settings.chat_memory = "messages".into();
    win.app.graph.state_fields.push(("messages".into(), "list".into()));
    assert_eq!(crate::runreport::memory_key(&win.app.graph).as_deref(), Some("messages"), "request goes to {:?}", crate::runreport::input_key(&win.app.graph));
    win.app.run.draft = "first".into();
    win.app.chat_send(win.time);
    win.app.stop_run(win.time);
    // as if it had answered
    win.app.run.stopped = false;
    win.app.run.status = crate::runview::RunStatus::Finished;
    win.app.run.answer_cache = Some((String::new(), vec![crate::runreport::Answer { key: "out".into(), text: "the first answer".into() }]));
    win.app.run.draft = "second".into();
    win.app.chat_send(win.time);
    win.app.stop_run(win.time);
    win.settle();
    assert!(win.app.run.input.contains("the first answer"), "{}", win.app.run.input);
    assert!(win.shows("New run, sent with 1 earlier answer"), "separator");
    assert!(win.shows("Memory: messages"), "menu");
    let clear = win.at("Clear");
    win.click(clear);
    assert!(!win.app.run.input.contains("the first answer"), "{}", win.app.run.input);
}

#[test]
fn the_composer_menus_never_cover_the_buttons_in_a_narrow_pane() {
    let mut win = chat_window();
    win.app.graph.settings.chat_memory = "messages".into();
    win.app.graph.state_fields.push(("messages".into(), "list".into()));
    for split in [0.0, 420.0, 5000.0] {
        win.app.run.split = split;
        win.settle();
        win.settle();
        let rect = |start: &str| win.painted.iter().find(|p| p.text.starts_with(start)).unwrap_or_else(|| panic!("{start} at {split}")).shown;
        let (sends, memory, state, send) = (rect("Sends as"), rect("Memory:"), rect("{ } State"), rect("Send"));
        let send = if send == sends { win.painted.iter().find(|p| p.text == "Send").expect("Send button").shown } else { send };
        assert!(sends.right() <= memory.left() && memory.right() <= state.left() && state.right() <= send.left(), "{split}: {sends:?} {memory:?} {state:?} {send:?}");
    }
}

/// egui's own widgets name no text size; theirs is that of the fields and checkboxes beside them.
#[test]
fn menus_and_radio_buttons_have_the_text_size_of_the_form() {
    let mut app = App::new();
    app.graph = crate::project::from_json(&std::fs::read_to_string("fixtures/authoring_demo.relay.json").unwrap()).unwrap().graph;
    let id = app.graph.nodes.iter().find(|n| n.kind == Kind::Conditional && n.name == "Triage").expect("the router").id;
    app.sel = Sel::Node(id);
    let win = Window::sized(app, 1440.0, 5000.0);
    let height = |text: &str| win.painted.iter().find(|p| p.text == text).unwrap_or_else(|| panic!("no {text}")).shown.height();
    let checkbox = height("Set temperature");
    for text in ["By asking a model", "Pick a suggestion…", "From environment"] {
        assert!((height(text) - checkbox).abs() < 0.6, "{text} is {} high, a checkbox's text {checkbox}", height(text));
    }
}

/// The bar under the request box clips what is in it, so it has to be as high as its buttons.
#[test]
fn the_chat_buttons_are_drawn_whole() {
    let whole = |win: &Window, label: &str| {
        let at = win.at(label);
        let (shape, clip) = win.boxes.iter().filter(|(b, _)| b.contains(at)).min_by(|a, b| a.0.area().total_cmp(&b.0.area())).expect("the button's box");
        assert!(shape.height() < 40.0, "{label}: found {shape:?}, not a button");
        assert!(clip.expand(0.1).contains_rect(*shape), "{label}: {shape:?} is cut off by {clip:?}");
    };
    let mut win = chat_window();
    whole(&win, "Send");
    win.app.run.status = crate::runview::RunStatus::Running;
    let line = r#"{"event":"interrupt","value":["Approve the tool call?"],"next":["worker"],"calls":[{"name":"lookup","args":{}}]}"#;
    win.app.run.apply_event(&crate::json::parse(line).unwrap(), 1.0);
    win.settle();
    whole(&win, "Approve");
    whole(&win, "Reject");
}

/// egui's bundled fonts have no glyph for many symbols, which then draw as empty boxes. Every non-ASCII character the
/// app's own code can put on screen has to be in the proportional font and in the monospace one.
#[test]
fn every_symbol_in_the_code_has_a_glyph() {
    let ctx = egui::Context::default();
    ctx.run_ui(Default::default(), |ui| crate::theme::apply(ui, Default::default())).textures_delta.clear();
    ctx.run_ui(Default::default(), |_| {}).textures_delta.clear(); // fonts take effect the frame after
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut missing = std::collections::BTreeMap::new();
    for dir in [src.clone(), src.join("rundash")] {
        for file in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "rs")) {
            let text = std::fs::read_to_string(&file).unwrap();
            let code = text.split("#[cfg(test)]\nmod ").next().unwrap();
            for (n, line) in code.lines().enumerate().filter(|(_, l)| !l.trim_start().starts_with("//")) {
                let line = line.split(" // ").next().unwrap();
                let escaped = line.split("\\u{").skip(1).filter_map(|p| u32::from_str_radix(p.split('}').next()?, 16).ok()).filter_map(char::from_u32);
                for c in line.chars().chain(escaped).filter(|c| !c.is_ascii() && !c.is_control()) {
                    let (p, m) = ctx.fonts_mut(|f| (f.has_glyph(&egui::FontId::proportional(12.0), c), f.has_glyph(&egui::FontId::monospace(12.0), c)));
                    // U+FFFD is what a broken escape decodes to (`json.rs`), not a symbol Graphelier chose
                    if !(p && m) && c != '\u{fffd}' {
                        missing.entry(c).or_insert_with(Vec::new).push(format!("{}:{}", file.file_name().unwrap().to_string_lossy(), n + 1));
                    }
                }
            }
        }
    }
    assert!(missing.is_empty(), "symbols without a glyph: {missing:#?}");

}

#[test]
fn the_library_and_inspector_resize_by_their_edge_and_hide_and_come_back() {
    use crate::app::{INSPECTOR_W, LIBRARY_W};
    let mut app = App::new();
    app.sel = Sel::None;
    let mut w = Window::new(app);
    let x_of = |w: &Window, text: &str| w.painted.iter().find(|p| p.text == text).map(|p| p.shown.center().x);
    let screen = w.size.x;
    // the panels start under the tab row
    let top = crate::app::TOPBAR_H + crate::app::DOCTABS_H + crate::app::TABS_H;
    // the inspector centres this line, so it tells how wide the panel is
    let middle = |w: &Window, width: f32| x_of(w, "Nothing selected").is_some_and(|x| (x - (screen - width / 2.0)).abs() < 1.0);
    assert!(middle(&w, INSPECTOR_W));

    w.drag(pos2(LIBRARY_W, 500.0), pos2(330.0, 500.0), Modifiers::NONE);
    assert_eq!(w.app.config.panels.library_w, 330.0);
    w.drag(pos2(screen - INSPECTOR_W, 500.0), pos2(screen - 420.0, 500.0), Modifiers::NONE);
    assert_eq!(w.app.config.panels.inspector_w, 420.0);
    assert!(middle(&w, 420.0));
    // never narrower than the panel can show
    w.drag(pos2(330.0, 500.0), pos2(20.0, 500.0), Modifiers::NONE);
    assert_eq!(w.app.config.panels.library_w, *crate::config::Panels::LIBRARY.start());

    let library_w = w.app.config.panels.library_w;
    w.click(pos2(library_w - 26.0, top + 29.0));
    assert!(!w.app.library_open && !w.app.config.panels.library);
    assert_eq!(x_of(&w, "Node library"), None);
    w.click(pos2(35.0, top + 41.0));
    assert!(w.app.library_open && x_of(&w, "Node library").is_some());

    w.click(pos2(screen - 26.0, top + 26.0));
    assert!(!w.app.inspector_open && x_of(&w, "Nothing selected").is_none());
}

#[test]
fn heavier_text_has_faces_of_its_own_once_the_fonts_are_in() {
    use crate::theme::{family, W};
    use egui::FontFamily;
    let ctx = egui::Context::default();
    ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
    assert_eq!(family(&ctx, W::Semi, false), FontFamily::Proportional, "a context without the fonts must not ask for them");
    crate::theme::install_fonts(&ctx, Default::default());
    ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
    for (w, mono, want) in [(W::Medium, false, "medium"), (W::Semi, false, "semibold"), (W::Bold, false, "bold"), (W::Medium, true, "mono-medium"), (W::Bold, true, "mono-semibold")] {
        assert_eq!(family(&ctx, w, mono), FontFamily::Name(want.into()));
    }
    let width = |f| ctx.fonts_mut(|fonts| fonts.layout_no_wrap("Shared instructions".into(), egui::FontId::new(14.0, f), egui::Color32::WHITE)).size().x;
    assert!(width(family(&ctx, W::Bold, false)) > width(family(&ctx, W::Regular, false)), "bold is a face of its own");
}

#[test]
fn a_text_size_scales_the_interface_when_it_is_chosen() {
    use crate::theme::TextSize;
    let mut w = Window::new(App::new());
    assert_eq!(w.ctx.zoom_factor(), 1.0);
    for size in [TextSize::Large, TextSize::Small, TextSize::Medium] {
        w.app.config.text_size = size;
        w.settle();
        assert_eq!(w.ctx.zoom_factor(), size.zoom());
    }
}

#[test]
fn a_click_on_a_tint_colours_the_window_and_is_kept() {
    use crate::theme::{pal, Tint};
    let mut app = App::new();
    app.open_settings(Some(crate::settings_tab::Page::Appearance));
    let mut w = Window::new(app);
    for tint in [Tint::Apricot, Tint::Graphite, Tint::Violet] {
        w.click(w.at(tint.label()));
        assert_eq!(w.app.config.tint, tint);
        assert_eq!(pal().primary, tint.colors(crate::theme::is_dark()).primary, "{tint:?} is drawn at once");
    }
}

#[test]
fn text_choices_are_made_on_the_appearance_page_and_reset_there() {
    use crate::theme::TextWeight;
    let mut app = App::new();
    app.config.fonts.ui = "No Such Font 123".into();
    app.open_settings(Some(Page::Appearance));
    // tall enough to show the whole page
    let mut w = Window::sized(app, 1440.0, 2000.0);
    assert!(w.shows("“No Such Font 123” is not in use: it is not installed. Graphelier uses Inter."));
    assert_eq!(w.app.config.fonts.ui, "No Such Font 123", "it is used again once it is installed");
    w.click(w.at("Stronger"));
    w.click(w.at("Crisp"));
    assert_eq!((w.app.config.text_weight, w.app.config.crisp_text), (TextWeight::Stronger, true));
    assert!(!w.ctx.global_style().visuals.text_options.subpixel_binning);
    w.click(w.at("Reset fonts and text"));
    assert_eq!((&w.app.config.fonts, w.app.config.text_weight, w.app.config.crisp_text), (&Default::default(), TextWeight::Standard, false));
    assert!(!w.shows("Reset fonts and text") && !w.shows("is not in use"));
}

/// The list appears once the fonts are found, narrows down while typing, and a click puts the font in use.
#[test]
fn a_font_is_found_by_name_and_used() {
    let ctx = egui::Context::default();
    let start = std::time::Instant::now();
    let list = loop {
        match crate::fonts::families(&ctx) {
            Some(list) => break list,
            None if start.elapsed().as_secs() > 60 => panic!("the fonts were not found"),
            None => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    };
    // a computer without fonts (a bare Linux container) has nothing to choose
    let Some(font) = list.iter().find(|f| f.mono && f.name.is_ascii()) else { return };
    let mut app = App::new();
    app.open_settings(Some(Page::Appearance));
    let mut w = Window::sized(app, 1440.0, 2000.0);
    let other = w.painted.iter().filter(|p| p.text == "Other font…").map(|p| p.shown.center()).max_by(|a, b| a.y.total_cmp(&b.y)).expect("the code font can be chosen");
    w.click(other);
    w.click(w.at("Find a font"));
    w.send(Event::Text(font.name.clone()));
    // the search field shows the name as well, above the list
    let row = w.painted.iter().filter(|p| p.text == font.name).map(|p| p.shown.center()).max_by(|a, b| a.y.total_cmp(&b.y)).expect("the font is listed");
    w.click(row);
    assert_eq!(w.app.config.fonts.code, font.name);
    let first = w.ctx.fonts(|f| f.definitions().families[&egui::FontFamily::Monospace][0].clone());
    assert_eq!(first, "chosen-code-0");
}

#[test]
fn a_card_that_cuts_its_name_says_it_in_full_when_pointed_at() {
    let long = "Summarise the research findings for the reviewer";
    let mut app = App::new();
    let a = app.graph.add_node(Kind::Agent, pos2(96.0, 208.0));
    let b = app.graph.add_node(Kind::Agent, pos2(400.0, 208.0));
    app.graph.node_mut(a).unwrap().name = long.into();
    app.graph.node_mut(b).unwrap().name = "Short".into();
    let mut w = Window::new(app);
    w.app.zoom = 1.0;
    w.settle();
    let on_canvas = |w: &Window, id| w.painted.iter().any(|p| p.shown.center().distance(w.node(id)) < 110.0 && p.text.ends_with('…'));
    assert!(on_canvas(&w, a), "the long name ends in an ellipsis");
    assert!(!on_canvas(&w, b));
    assert!(!w.painted.iter().any(|p| p.text == long));
    // a tooltip waits for the pointer to rest
    w.send(Event::PointerMoved(w.node(a)));
    w.settle();
    w.settle();
    assert!(w.painted.iter().any(|p| p.text == long), "the full name shows");
    w.send(Event::PointerMoved(w.node(b)));
    w.settle();
    w.settle();
    assert!(!w.painted.iter().any(|p| p.text == long));
}
