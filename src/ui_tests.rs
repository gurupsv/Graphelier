//! Tests that drive the whole window with a pointer and keys, and layout checks over every screen.

use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton, Pos2, Rect};

use crate::app::{App, Sel, Tab};
use crate::model::{Kind, NodeId};
use crate::settings_tab::Page;
use crate::settings_view::StatePage;

/// One painted line of text and the part of it that shows.
struct Painted {
    text: String,
    color: egui::Color32,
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
    /// The accessibility tree of the last frame, once `ctx.enable_accesskit()` was called.
    tree: Option<egui::accesskit::TreeUpdate>,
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
        let mut win = Self { app, ctx: egui::Context::default(), size: vec2(w, h), time: 1.0, painted: vec![], lost: vec![], boxes: vec![], copied: None, tree: None };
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
                        let own = t.galley.job.sections.first().map_or(egui::Color32::PLACEHOLDER, |s| s.format.color);
                        let color = t.override_text_color.unwrap_or(if own == egui::Color32::PLACEHOLDER { t.fallback_color } else { own });
                        into.push(Painted { text: t.galley.text().to_string(), color, shown, rows, cut: whole.right() - shown.right() });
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
        self.tree = out.platform_output.accesskit_update.take();
        out.textures_delta.clear();
    }

    /// Controls a screen reader can reach but not name, as "role at x,y".
    fn unnamed(&self) -> Vec<String> {
        use egui::accesskit::Action;
        let tree = self.tree.as_ref().expect("no accessibility tree");
        let named = |n: &egui::accesskit::Node| n.label().is_some_and(|l| !l.trim().is_empty()) || !n.labelled_by().is_empty();
        let text_field = |n: &egui::accesskit::Node| matches!(n.role(), egui::accesskit::Role::TextInput | egui::accesskit::Role::MultilineTextInput | egui::accesskit::Role::PasswordInput);
        tree.nodes
            .iter()
            .map(|(_, n)| n)
            .filter(|n| (n.supports_action(Action::Click) || n.supports_action(Action::Focus)) && !n.is_hidden())
            // an empty field with a placeholder is announced by it
            .filter(|n| !named(n) && n.placeholder().is_none_or(str::is_empty))
            // a button or list drawn with a text says that text; what is typed into a field is not its name
            .filter(|n| text_field(n) || n.value().is_none_or(|v| v.trim().is_empty()))
            // the tree's root, and egui's own scroll bars, which a screen reader knows as such
            .filter(|n| !matches!(n.role(), egui::accesskit::Role::Window | egui::accesskit::Role::ScrollBar))
            .map(|n| {
                let at = n.bounds().map_or_else(String::new, |b| format!(" at {:.0},{:.0} {:.0}x{:.0}", b.x0, b.y0, b.x1 - b.x0, b.y1 - b.y0));
                format!("{:?}{at}", n.role())
            })
            .collect()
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
    // the tab strip is the top row; the canvas's own title is below it
    let tab = |w: &Window, name: &str| {
        w.painted.iter().filter(|p| p.text == name && p.shown.center().y < crate::app::DOCTABS_H).max_by(|a, b| a.shown.center().y.total_cmp(&b.shown.center().y)).unwrap().shown.center()
    };
    let (first, third) = (tab(&w, "First"), tab(&w, "Third"));
    w.drag(first, third + vec2(40.0, 0.0), Modifiers::NONE);
    assert_eq!(titles(&w), ["Second", "Third", "First"]);
    assert_eq!(w.app.workflow_name, "Third", "the tab in front stays in front");
}

type SetUp = Box<dyn Fn(&mut App)>;

/// A finished run of the first agent, with one model and one tool call.
fn fake_run(app: &mut App) {
    let node = app.graph.nodes.iter().find(|n| n.kind == Kind::Agent).map(|n| n.ident.clone()).expect("an agent");
    app.run.reset();
    app.run.started = Some(0.0);
    app.run.status = crate::runview::RunStatus::Running;
    for line in [
        r#"{"event":"start","graph":"app"}"#.to_string(),
        format!(r#"{{"event":"node_start","node":"{node}"}}"#),
        format!(r#"{{"event":"llm_start","node":"{node}","model":"m","system":"s","user":"u"}}"#),
        format!(r#"{{"event":"llm_end","node":"{node}","model":"m","ms":1,"text":"t","input_tokens":1,"output_tokens":1,"tool_calls":["read_file"]}}"#),
        format!(r#"{{"event":"tool_start","node":"{node}","tool":"read_file","input":"i","id":"t1"}}"#),
        format!(r#"{{"event":"tool_end","node":"{node}","tool":"read_file","ms":1,"output":"o","id":"t1","chars":1}}"#),
        format!(r#"{{"event":"node_end","node":"{node}","ms":2}}"#),
        r#"{"event":"done","state":{"output":"done"}}"#.to_string(),
    ] {
        app.run.apply_event(&crate::json::parse(&line).unwrap(), 2.0);
    }
}

/// Screens with a workflow, a run and each page, for the checks that look at every control.
fn every_screen() -> Vec<(String, SetUp)> {
    let mut screens: Vec<(String, SetUp)> = vec![
        ("graph".into(), Box::new(|_| {})),
        ("node selected".into(), Box::new(|a| a.sel = Sel::Node(a.graph.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id))),
        ("edge selected".into(), Box::new(|a| a.sel = Sel::Edge(0))),
        ("run tab".into(), Box::new(|a| a.tab = Tab::RunHistory)),
        ("finished run".into(), Box::new(|a| {
            fake_run(a);
            a.tab = Tab::RunHistory;
        })),
        ("run viewer".into(), Box::new(|a| {
            fake_run(a);
            a.open_rundash();
        })),
        ("new workflow dialog".into(), Box::new(|a| a.open_new_dialog())),
        ("list of problems".into(), Box::new(|a| {
            a.graph.add_node(Kind::Agent, pos2(96.0, 640.0));
            a.issue_list = true;
        })),
    ];
    for page in Page::ALL {
        screens.push((format!("settings {}", page.title()), Box::new(move |a| a.open_settings(Some(page)))));
    }
    for page in StatePage::ALL {
        screens.push((format!("state and tools: {}", page.title()), Box::new(move |a| {
            a.tab = Tab::StateSchema;
            a.state_page = page;
        })));
    }
    screens
}

#[test]
fn every_control_has_a_name_for_screen_readers() {
    let mut problems = vec![];
    for (name, set_up) in every_screen() {
        let mut app = App::new();
        app.graph = crate::project::from_json(&std::fs::read_to_string("fixtures/authoring_demo.relay.json").unwrap()).unwrap().graph;
        set_up(&mut app);
        let mut w = Window::new(app);
        w.ctx.enable_accesskit();
        w.settle();
        problems.extend(w.unnamed().into_iter().map(|p| format!("{name}: {p}")));
    }
    assert!(problems.is_empty(), "controls without a name:\n{}", problems.join("\n"));
}

/// The count of problems opens a list; a problem in it leads to its node, or to the workflow's settings.
#[test]
fn a_problem_in_the_list_leads_to_where_it_is() {
    let (mut w, _, b) = two_agents();
    let count = |w: &Window| format!("{} issues", w.app.graph.issues().len());
    let open = |w: &mut Window| {
        let at = w.at(&count(w));
        w.click(at);
        w.settle();
    };
    open(&mut w);
    let problem = format!("{} has no incoming edge", w.app.graph.node(b).unwrap().name);
    w.app.pan += vec2(-400.0, 150.0);
    w.click(w.at(&problem));
    w.settle();
    assert_eq!(w.app.selected_node(), Some(b));
    assert!(!w.app.issue_list, "the list closes once it has led somewhere");
    assert!((w.node(b) - w.app.canvas_rect.center()).length() < 2.0, "the node is brought to the middle");

    open(&mut w);
    assert!(w.shows(&problem));
    w.key(Key::Escape, Modifiers::NONE);
    w.settle();
    assert!(!w.app.issue_list && !w.shows(&problem), "Escape closes the list");
    assert_eq!(w.app.selected_node(), Some(b), "and leaves the selection alone");

    w.app.graph.state_fields.push(("bad name".into(), "str".into()));
    w.settle();
    open(&mut w);
    w.app.state_page = StatePage::Python;
    w.click(w.at("State field “bad name” is not a valid Python name"));
    w.settle();
    assert_eq!((w.app.tab, w.app.state_page), (Tab::StateSchema, StatePage::State), "on the page where it is mended");
}

/// State & tools has a side list, and opens on what it is named after.
#[test]
fn state_and_tools_opens_on_the_state_and_has_a_list_of_its_parts() {
    let mut app = App::new();
    app.tab = Tab::StateSchema;
    let mut w = Window::new(app);
    let rows: Vec<f32> = StatePage::ALL.iter().map(|page| w.painted.iter().find(|p| p.text == page.title() && p.shown.left() < 200.0).expect("in the list").shown.center().y).collect();
    assert!(rows.windows(2).all(|pair| pair[0] < pair[1]) && StatePage::ALL[..2] == [StatePage::State, StatePage::Tools], "{rows:?}");
    assert!(w.shows("The data every node reads and updates") && !w.shows("Set for the Python process"));
    w.click(pos2(40.0, rows[5]));
    w.settle();
    assert_eq!(w.app.state_page, StatePage::Variables);
    assert!(w.shows("Set for the Python process") && !w.shows("The data every node reads and updates"));
}

/// A node with a problem says so: the mark is a shape on the card, and a screen reader hears it.
#[test]
fn a_node_with_a_problem_says_so() {
    let (mut w, ..) = two_agents();
    w.ctx.enable_accesskit();
    w.settle();
    let labels: Vec<String> = w.tree.as_ref().unwrap().nodes.iter().filter_map(|(_, n)| n.label().map(str::to_string)).collect();
    let marked = labels.iter().filter(|l| l.ends_with(", has a problem")).count();
    let nodes_with_problems = w.app.graph.nodes.iter().filter(|n| w.app.graph.located_issues().iter().any(|(at, _)| *at == crate::model::Place::Node(n.id))).count();
    assert!(marked > 0 && marked == nodes_with_problems, "{marked} of {nodes_with_problems}: {labels:?}");
}

/// A toast is at the top right of the canvas, under the buttons there: not over the graph's lowest nodes.
#[test]
fn a_toast_is_at_the_top_right_under_the_buttons() {
    let mut w = Window::new(App::new());
    let buttons = w.at("Auto-layout");
    w.app.show_toast("Saved", w.time);
    w.settle();
    let (canvas, toast) = (w.app.canvas_rect, w.at("Saved"));
    assert!(toast.y > buttons.y + 13.0 && toast.y < canvas.top() + 100.0, "under the buttons, at the top: {toast:?} in {canvas:?}");
    assert!(toast.x > canvas.right() - 80.0 && toast.x < canvas.right(), "at the right: {toast:?} in {canvas:?}");

    // the Run tab: before a run its buttons are at the top, after it the figures are
    w.app.tab = Tab::RunHistory;
    w.app.show_toast("Saved", w.time);
    w.settle();
    let (toast, log_buttons) = (w.at("Saved"), w.at("Expand all"));
    assert!(toast.y - 18.0 > log_buttons.y + 11.0, "under the buttons: {toast:?} {log_buttons:?}");
    w.app.run.status = crate::runview::RunStatus::Finished;
    w.app.show_toast("Saved", w.time);
    w.settle();
    let (toast, log_buttons) = (w.at("Saved"), w.at("Expand all"));
    assert!(toast.y + 18.0 < log_buttons.y - 11.0, "at the very top, over the figures: {toast:?} {log_buttons:?}");
}

/// The minimap is for finding what is out of sight: it is not there when everything is in view or the canvas is narrow.
#[test]
fn the_minimap_shows_only_when_something_is_out_of_sight() {
    // its title is painted letter by letter, so the card is found by its size
    let shown = |w: &Window| w.boxes.iter().any(|(r, _)| (r.size() - vec2(149.0, 101.0)).length() < 0.5);
    let (mut w, ..) = two_agents();
    w.app.zoom = 0.5;
    w.app.pan = vec2(100.0, 100.0);
    w.settle();
    assert!(!shown(&w), "all of the graph is in view");
    w.app.pan = vec2(-4000.0, 100.0);
    w.settle();
    assert!(shown(&w), "the graph is out of sight");

    let mut narrow = Window::sized(App::new(), 1100.0, 640.0);
    narrow.app.pan = vec2(-4000.0, 100.0);
    narrow.settle();
    assert!(narrow.app.canvas_rect.width() < 640.0 && !shown(&narrow), "{:?}", narrow.app.canvas_rect);
}

#[test]
fn the_run_viewer_keeps_the_workflows_tab_selected() {
    let mut app = App::new();
    app.open_rundash();
    let name = app.workflow_name.clone();
    let w = Window::new(app);
    let pale = crate::theme::pal().muted;
    let title = w.painted.iter().find(|p| p.text == name && p.shown.center().y < crate::app::DOCTABS_H).expect("the workflow's tab");
    assert_ne!(title.color, pale, "the tab looks as if another one were in front");
}

#[test]
fn tab_goes_through_the_bars_first_and_shows_where_it_is() {
    use crate::app::{DOCTABS_H, TABS_H};
    let mut w = Window::new(App::new());
    let views = w.at("State & tools");
    let row = |y: f32| if y < DOCTABS_H { 0 } else if y < DOCTABS_H + TABS_H { 1 } else { 2 };
    let mut rows = vec![];
    let reached = (1..=20).any(|press| {
        w.key(Key::Tab, Modifiers::NONE);
        let id = w.ctx.memory(|m| m.focused()).expect("nothing has the focus");
        let rect = w.ctx.read_response(id).expect("the focused control").interact_rect;
        assert!(w.boxes.iter().any(|(r, _)| *r == rect.expand(2.0)), "press {press}: no ring around {rect:?}");
        rows.push(row(rect.center().y));
        rect.contains(views)
    });
    assert!(reached, "State & tools is more than 20 presses away: {rows:?}");
    assert!(rows[0] == 0 && rows.windows(2).all(|pair| pair[0] <= pair[1]), "Tab jumps around: {rows:?}");
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(w.app.tab, Tab::StateSchema, "Return presses the focused control");
}

/// Painted in the second row of the window: the views and the run controls.
fn in_tab_row(p: &Painted) -> bool {
    let y = p.shown.center().y;
    y > crate::app::DOCTABS_H && y < crate::app::DOCTABS_H + crate::app::TABS_H
}

/// The profile chip in the tab row: a purpose label beside it and a tooltip that explains what it is for.
#[test]
fn the_profile_chip_shows_its_purpose_and_a_tooltip() {
    let mut app = App::new();
    app.run.mock = false;
    let mut w = Window::new(app);
    // The purpose label sits beside the chip in the tab row: left of it, not just anywhere on screen.
    assert!(w.shows("Runs with"), "the purpose label is missing");
    let label = w.painted.iter().filter(|p| p.text == "Runs with" && in_tab_row(p)).map(|p| p.shown.center()).min_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    let chip = w.painted.iter().filter(|p| p.text == "Default" && in_tab_row(p)).max_by(|a, b| a.shown.center().y.total_cmp(&b.shown.center().y)).unwrap().shown.center();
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
    let chip = w.painted.iter().filter(|p| p.text == "Default" && in_tab_row(p)).max_by(|a, b| a.shown.center().y.total_cmp(&b.shown.center().y)).unwrap().shown.center();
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
fn hovering_the_app_icon_names_the_app_and_its_version() {
    let mut w = Window::new(App::new());
    assert!(!w.shows(&crate::brand::version_line()));
    // near the edge of the icon, where the smaller one did not reach
    w.frame(vec![Event::PointerMoved(pos2(8.0, 8.0))], Modifiers::NONE);
    for _ in 0..10 {
        w.settle();
    }
    assert!(w.shows(&crate::brand::version_line()), "the app icon has no tooltip");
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
    // the window Graphelier opens with, at the standard size, and the design size
    let opened = (1440.0 / crate::theme::TextSize::default().zoom(), 920.0 / crate::theme::TextSize::default().zoom());
    for (w, h) in sizes.into_iter().chain([(opened.0.floor(), opened.1.floor()), (1440.0, 920.0)]) {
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
            // the title on the canvas, not the document tab above it
            let under = crate::app::DOCTABS_H + crate::app::TABS_H;
            let shown = win.painted.iter().find(|p| p.shown.center().y > under && (p.text == name || (p.text.ends_with('…') && name.starts_with(p.text.trim_end_matches('…')))));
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

/// `faint` is too pale to read: it is for decoration and for what is switched off. Anything to read is `muted` or ink.
#[test]
fn no_line_to_read_is_painted_faint() {
    // a disabled button, and the slash between the parts of a heading
    let allowed = ["Align", "Align to grid", "/"];
    let run = concat!(
        "{\"k\":\"head\",\"v\":1,\"workflow\":\"wf\",\"mock\":true,\"unix\":1000,\"input\":\"{}\"}\n",
        "{\"k\":\"ev\",\"t\":0.5,\"e\":{\"event\":\"node_start\",\"node\":\"dev_agent\"}}\n",
        "{\"k\":\"ev\",\"t\":3.0,\"e\":{\"event\":\"node_end\",\"node\":\"dev_agent\"}}\n",
    );
    let mut screens: Vec<(&str, SetUp)> = vec![
        ("Graph", Box::new(|a| a.tab = Tab::Graph)),
        ("edge", Box::new(|a| a.sel = Sel::Edge(0))),
        ("State", Box::new(|a| a.tab = Tab::StateSchema)),
        ("Run", Box::new(|a| a.tab = Tab::RunHistory)),
        ("Settings", Box::new(|a| a.open_settings(Some(Page::General)))),
        ("Run viewer, no run", Box::new(|a| a.open_rundash())),
    ];
    screens.push((
        "Run viewer",
        Box::new(move |a| {
            a.run = crate::runview::RunState::replay(run).expect("replays");
            a.open_rundash();
        }),
    ));
    let mut problems = vec![];
    for appearance in [crate::theme::Appearance::Light, crate::theme::Appearance::Dark] {
        for (name, set_up) in &screens {
            let mut app = App::new();
            app.graph = crate::project::from_json(&std::fs::read_to_string("fixtures/authoring_demo.relay.json").unwrap()).unwrap().graph;
            app.config.appearance = appearance;
            set_up(&mut app);
            let win = Window::sized(app, 1440.0, 920.0);
            let dark = appearance == crate::theme::Appearance::Dark;
            let faint = [crate::theme::pal().faint, crate::rundash::palette::Palette::new(dark, win.app.config.tint).faint];
            problems.extend(win.painted.iter().filter(|p| faint.contains(&p.color) && !allowed.contains(&p.text.as_str())).map(|p| format!("{appearance:?} {name}: {:?}", p.text)));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The inspector of every block with its sections open: every line ends inside the panel. One row that is too wide
/// used to widen the form, which cut off the fields and hints below it too.
fn inspector_forms_fit(width: f32, font: Option<&str>) {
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
        if let Some(font) = font {
            app.config.fonts.ui = font.into();
        }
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
    inspector_forms_fit(crate::app::INSPECTOR_W, None);
}

#[test]
fn inspector_forms_fit_the_narrowest_panel() {
    inspector_forms_fit(*crate::config::Panels::INSPECTOR.start(), None);
}

/// Wide fonts a user may choose. One that is not installed here (Linux) is left out.
#[test]
fn inspector_forms_fit_with_wide_fonts() {
    for font in ["Verdana", "Georgia"] {
        if crate::fonts::load(font, &[400.0]).is_ok() {
            inspector_forms_fit(*crate::config::Panels::INSPECTOR.start(), Some(font));
        }
    }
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
    let at = win.at(crate::runchat::BOX_HINT);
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

/// Gives the chat a finished run that answered with `text`.
fn finish_with(win: &mut Window, text: &str) {
    let r = &mut win.app.run;
    r.status = crate::runview::RunStatus::Finished;
    r.started = Some(0.0);
    r.finished = Some(1.0);
    r.answer_cache = Some((String::new(), vec![crate::runreport::Answer { key: "out".into(), text: text.into() }]));
    win.settle();
}

fn long_answer() -> String {
    let lines: Vec<String> = (1..=80).map(|n| format!("point number {n}")).collect();
    format!("first line of the answer\n\n{}\n\nlast line of the answer", lines.join("\n\n"))
}

#[test]
fn a_finished_answer_is_shown_from_its_start_and_stays_where_it_is_scrolled_to() {
    let mut win = chat_window();
    // as while it runs: the chat follows the end of the text
    win.app.run.status = crate::runview::RunStatus::Running;
    win.app.run.started = Some(0.0);
    win.settle();
    finish_with(&mut win, &long_answer());
    assert!(win.shows("first line of the answer") && !win.shows("last line of the answer"));
    let at = win.at("first line of the answer");
    win.wheel(at, -4000.0, 1);
    win.settle();
    win.settle();
    assert!(win.shows("last line of the answer") && !win.shows("first line of the answer"), "scrolling is not undone");
    // the next message is followed again
    win.app.run.draft = "and another thing".into();
    win.app.chat_send(win.time);
    win.app.stop_run(win.time);
    win.settle();
    assert!(win.shows("and another thing"), "the new run is scrolled to");
}

#[test]
fn a_very_long_answer_can_be_shown_whole_and_copied() {
    let mut win = chat_window();
    let answer = format!("first line of the answer\n\n{}the very end", "a sentence of the answer\n\n".repeat(300));
    finish_with(&mut win, &answer);
    let at = win.at("first line of the answer");
    win.wheel(at, -100_000.0, 1);
    win.settle();
    assert!(!win.shows("the very end"));
    // under the shown part: the whole source, not only what is shown
    let copy = win.at("Copy");
    win.click(copy);
    assert_eq!(win.copied.as_deref(), Some(answer.as_str()));
    let more = win.painted.iter().find(|p| p.text.starts_with("Show all (")).expect("Show all").shown.center();
    win.click(more);
    let below = win.painted.iter().filter(|p| p.text == "a sentence of the answer").map(|p| p.shown.center()).next().expect("the view stays where it was");
    win.wheel(below, -100_000.0, 1);
    win.settle();
    assert!(win.shows("the very end") && win.shows("Show less"));
}

#[test]
fn focus_chat_gives_the_chat_the_whole_tab_until_the_log_is_asked_for() {
    let mut win = chat_window();
    finish_with(&mut win, "the answer");
    assert!(win.shows("Model calls") && win.shows("Collapse all"));
    let send_at = win.at("Send");
    let focus = win.at("Focus chat");
    win.click(focus);
    assert!(!win.shows("Model calls") && !win.shows("Collapse all"), "no figures and no log");
    assert!(win.at("Send").x > send_at.x + 200.0, "the chat is wider");
    let log = win.at("Show log");
    win.click(log);
    assert!(!win.app.run.chat_focus && win.shows("Collapse all"));
    // a paused run is stepped from under the log
    win.app.run.chat_focus = true;
    win.app.run.status = crate::runview::RunStatus::Waiting;
    win.app.run.paused = true;
    win.settle();
    assert!(win.shows("Collapse all"));
    // and it stays while the step that follows runs
    win.app.run.status = crate::runview::RunStatus::Running;
    win.app.run.paused = false;
    win.settle();
    assert!(!win.app.run.chat_focus && win.shows("Collapse all"), "no flicker while stepping");
}

#[test]
fn chat_settings_are_chosen_in_one_menu_and_the_answer_is_labelled_plainly() {
    let mut win = chat_window();
    finish_with(&mut win, "the answer");
    assert!(win.shows("Answer · ") && !win.shows("Final output"), "it is called Answer");
    assert!(!win.shows("Sends as") && !win.shows("Memory:") && !win.shows("Shows:"));
    let settings = win.at("Chat settings");
    win.click(settings);
    for heading in ["My message goes into", "Send earlier answers with it", "Show as the answer"] {
        assert!(win.shows(heading), "{heading}");
    }
    let none = win.at("No, each message starts fresh");
    win.click(none);
    assert_eq!(win.app.graph.settings.chat_memory, crate::runreport::MEMORY_OFF);
    assert!(win.shows("Show as the answer"), "the menu stays open for the next choice");
    // with more keys the last section is still on screen: the menu takes the height the window has
    win.app.graph.state_fields.extend((1..=3).map(|n| (format!("extra_{n}"), "str".into())));
    // a number: offered only under "Show as the answer"
    win.app.graph.state_fields.push(("retry_count".into(), "int".into()));
    win.settle();
    win.settle();
    assert!(win.painted.iter().any(|p| p.text == "retry_count" && p.shown.height() > 8.0), "the choices of what to show are cut off");
}

#[test]
fn an_earlier_request_can_be_edited_recalled_or_sent_again() {
    let mut win = chat_window();
    for request in ["first thing", "second thing"] {
        win.app.run.draft = request.into();
        win.app.chat_send(win.time);
        win.app.stop_run(win.time);
    }
    win.settle();
    // Up in the empty box walks back, Down returns
    let at = win.at(crate::runchat::BOX_HINT);
    win.click(at);
    for (key, shows) in [(Key::ArrowUp, "second thing"), (Key::ArrowUp, "first thing"), (Key::ArrowUp, "first thing"), (Key::ArrowDown, "second thing"), (Key::ArrowDown, "")] {
        win.key(key, Modifiers::NONE);
        assert_eq!(win.app.run.draft, shows);
    }
    // the older turn's button fills the box
    let edit = win.painted.iter().filter(|p| p.text == "Edit request").map(|p| p.shown.center()).min_by(|a, b| a.y.total_cmp(&b.y)).expect("Edit request");
    win.click(edit);
    assert_eq!(win.app.run.draft, "first thing");
    // the last one can be sent once more, and what is half typed stays
    win.app.run.draft = "half typed".into();
    win.settle();
    let again = win.at("Send again");
    win.click(again);
    win.app.stop_run(win.time);
    assert_eq!(win.app.run.sent.as_ref().map(|s| s.1.as_str()), Some("second thing"));
    assert_eq!(win.app.run.draft, "half typed");
}

#[test]
fn a_failed_run_shows_the_whole_error_on_request() {
    let mut win = chat_window();
    let r = &mut win.app.run;
    r.status = crate::runview::RunStatus::Failed;
    r.started = Some(0.0);
    r.apply_event(&crate::json::parse(r#"{"event":"error","message":"ValueError: first line\nsecond line of the trace"}"#).unwrap(), 1.0);
    win.settle();
    assert!(win.shows("Failed: ValueError: first line"), "the first line");
    let details = win.at("Show details");
    win.click(details);
    assert!(win.shows("second line of the trace"));
    let copy = win.at("Copy error");
    win.click(copy);
    assert!(win.copied.as_deref().is_some_and(|t| t.contains("second line of the trace")));
}

#[test]
fn a_saved_run_says_what_was_asked() {
    let mut win = chat_window();
    let key = crate::runreport::input_key(&win.app.graph).expect("a key for the request");
    win.app.project_path = Some(crate::safefs::test_dir().join("ui-asked").join("flow.graphelier.json"));
    let runs = win.app.runs_dir().expect("a folder for the runs");
    let input = format!("{{\"{key}\": \"add a --json flag\\nwith tests\", \"notes\": \"other words\"}}");
    drop(crate::history::Recorder::start(&runs, "W", true, &input).unwrap());
    win.app.run.history_open = true;
    win.settle();
    assert!(win.shows("add a --json flag"));
    assert!(!win.shows("with tests"), "the first line only");
    let row = &win.app.run.past[0];
    assert!(row.input.is_empty() && row.asked.ends_with("with tests"), "read once, the input not kept: {}", row.input);
    // the rows follow the key the chat sends requests in
    win.app.graph.state_fields.push(("notes".into(), "str".into()));
    win.app.graph.settings.chat_input = "notes".into();
    win.settle();
    assert!(win.shows("other words") && !win.shows("add a --json flag"));
}

#[test]
fn a_saved_run_can_be_continued_with_its_conversation() {
    let mut win = chat_window();
    win.app.graph.settings.chat_memory = "messages".into();
    win.app.graph.state_fields.push(("messages".into(), "list".into()));
    let key = crate::runreport::input_key(&win.app.graph).unwrap();
    let earlier = vec![("the first question".to_string(), "the first reply".to_string())];
    let input = crate::runreport::with_request("{}", &key, "the second question").unwrap();
    let input = crate::runreport::with_history(&input, "messages", &earlier, key == "messages").unwrap();
    // as a saved run that was opened
    finish_with(&mut win, "the second reply");
    win.app.run.run_input = input;
    win.app.run.viewing = Some(("run-1".into(), "2 h ago · Mock".into()));
    win.settle();
    assert!(!win.shows("the first question"), "a saved run is shown alone");
    // also in the banner, so that it is in reach above a long answer
    let close = win.at("Close");
    let go_on = win.painted.iter().filter(|p| p.text == "Continue").map(|p| p.shown.center()).find(|c| (c.y - close.y).abs() < 4.0).expect("Continue beside Close");
    win.click(go_on);
    assert!(win.app.run.viewing.is_none());
    win.settle();
    for said in ["the first question", "the first reply", "the second question", "the second reply"] {
        assert!(win.shows(said), "{said}");
    }
    win.app.run.draft = "and the third".into();
    win.app.chat_send(win.time);
    win.app.stop_run(win.time);
    for said in ["the first reply", "the second reply", "and the third"] {
        assert!(win.app.run.input.contains(said), "{said}: {}", win.app.run.input);
    }
}

#[test]
fn a_continued_run_does_not_offer_to_run_again_with_another_input() {
    let mut win = chat_window();
    let key = crate::runreport::input_key(&win.app.graph).unwrap();
    let r = &mut win.app.run;
    r.status = crate::runview::RunStatus::Failed;
    r.started = Some(0.0);
    r.apply_event(&crate::json::parse(r#"{"event":"error","message":"boom"}"#).unwrap(), 1.0);
    r.run_input = format!("{{\"{key}\": \"the saved question\"}}");
    r.viewing = Some(("run-1".into(), "2 h ago · Mock".into()));
    win.settle();
    assert!(!win.shows("Run again"), "a saved run");
    let go_on = win.at("Continue");
    win.click(go_on);
    assert!(!win.shows("Run again"), "its input is not the app's");
    // the request itself can be sent once more
    let again = win.at("Send again");
    win.click(again);
    win.app.stop_run(win.time);
    assert!(win.app.run.run_input.contains("the saved question"), "{}", win.app.run.run_input);
    // a run of this session offers it again
    win.app.run.status = crate::runview::RunStatus::Failed;
    win.app.run.stopped = false;
    win.app.run.apply_event(&crate::json::parse(r#"{"event":"error","message":"boom"}"#).unwrap(), 2.0);
    win.settle();
    assert!(win.shows("Run again"));
}

#[test]
fn continue_and_undo_clear_show_the_latest_answer_not_the_oldest() {
    let mut win = chat_window();
    win.app.graph.settings.chat_memory = "messages".into();
    win.app.graph.state_fields.push(("messages".into(), "list".into()));
    let key = crate::runreport::input_key(&win.app.graph).unwrap();
    let earlier: Vec<(String, String)> = (1..=12).map(|n| (format!("question {n}"), format!("reply {n}"))).collect();
    let input = crate::runreport::with_request("{}", &key, "newest question").unwrap();
    let input = crate::runreport::with_history(&input, "messages", &earlier, key == "messages").unwrap();
    finish_with(&mut win, "the newest reply");
    win.app.run.run_input = input;
    win.app.run.viewing = Some(("run-1".into(), "2 h ago".into()));
    win.settle();
    let exactly = |win: &Window, text: &str| win.painted.iter().any(|p| p.text == text);
    let go_on = win.at("Continue");
    win.click(go_on);
    win.settle();
    assert!(win.shows("the newest reply") && !exactly(&win, "question 1"), "after Continue");
    let clear = win.at("Clear");
    win.click(clear);
    let undo = win.at("Undo clear");
    win.click(undo);
    win.settle();
    assert!(win.shows("the newest reply") && !exactly(&win, "question 1"), "after Undo clear");
}

#[test]
fn a_request_is_reused_as_the_run_on_screen_shows_it() {
    let mut win = chat_window();
    win.app.graph.env.push(crate::env::EnvVar::new("API_TOKEN", "hunter2-hunter2", true));
    let key = crate::runreport::input_key(&win.app.graph).unwrap();
    let last_edit = |win: &Window| win.painted.iter().filter(|p| p.text == "Edit request").map(|p| p.shown.center()).max_by(|a, b| a.y.total_cmp(&b.y)).expect("Edit request");
    win.app.run.draft = "use hunter2-hunter2 here".into();
    win.app.chat_send(win.time);
    win.app.stop_run(win.time);
    win.settle();
    // what was typed, not the scrubbed text of the transcript
    let at = last_edit(&win);
    win.click(at);
    assert_eq!(win.app.run.draft, "use hunter2-hunter2 here");
    // the state is edited and run: that request is the one shown, and the one to reuse
    win.app.run.draft.clear();
    win.app.run.input = format!("{{\"{key}\": \"edited in the state\"}}");
    win.app.run.input_auto = false;
    assert!(win.app.start_run(win.time));
    win.app.stop_run(win.time);
    win.settle();
    let at = last_edit(&win);
    win.click(at);
    assert_eq!(win.app.run.draft, "edited in the state");
}

#[test]
fn typing_goes_on_after_a_recalled_or_edited_request() {
    let mut win = chat_window();
    win.app.run.draft = "abc".into();
    win.app.chat_send(win.time);
    win.app.stop_run(win.time);
    win.settle();
    let at = win.at(crate::runchat::BOX_HINT);
    win.click(at);
    win.key(Key::ArrowUp, Modifiers::NONE);
    win.send(Event::Text("d".into()));
    assert_eq!(win.app.run.draft, "abcd", "after Up");
    win.app.run.draft.clear();
    win.settle();
    let edit = win.at("Edit request");
    win.click(edit);
    win.send(Event::Text("e".into()));
    assert_eq!(win.app.run.draft, "abce", "after Edit request");
}

#[test]
fn continue_leaves_the_keyboard_in_the_box() {
    // the button in the banner, then the one under the answer
    for banner in [true, false] {
        let mut win = chat_window();
        finish_with(&mut win, "the answer");
        win.app.run.viewing = Some(("run-1".into(), "2 h ago".into()));
        win.settle();
        let close = win.at("Close");
        let button = win.painted.iter().filter(|p| p.text == "Continue").map(|p| p.shown.center()).find(|c| ((c.y - close.y).abs() < 4.0) == banner).expect("Continue");
        win.click(button);
        win.settle();
        win.send(Event::Text("go on".into()));
        assert_eq!(win.app.run.draft, "go on", "banner: {banner}");
    }
}

#[test]
fn chat_settings_say_where_to_add_a_key_when_there_is_none() {
    let mut win = chat_window();
    win.app.graph = crate::model::Graph::default();
    win.settle();
    let set_up = win.at("Set up chat");
    win.click(set_up);
    assert!(win.shows("No key can take a message yet"), "the menu says what to do");
}

/// The smallest box around a text, and the area it is clipped to.
fn box_of(win: &Window, text: &str) -> (Rect, Rect) {
    let at = win.painted.iter().find(|p| p.text == text).unwrap_or_else(|| panic!("'{text}' is not on screen")).shown;
    let area = |b: &&(Rect, Rect)| b.0.width() * b.0.height();
    *win.boxes.iter().filter(|b| b.0.contains_rect(at)).min_by(|a, b| area(a).total_cmp(&area(b))).expect("a box around it")
}

#[test]
fn your_messages_sit_at_the_right_and_questions_at_the_left() {
    let mut win = chat_window();
    let long = "a longer request that goes on ".repeat(8);
    for (request, asks) in [("short one", vec![("Which file?".to_string(), Some("main.rs".to_string()))]), (long.as_str(), vec![])] {
        let end = crate::runreport::TurnEnd::Stopped;
        win.app.run.chat.push(crate::runreport::ChatTurn { request: request.into(), retried: None, nodes: vec![], asks, end, remembered: 0, live: vec![] });
    }
    win.settle();
    for mine in ["short one", "main.rs", long.as_str()] {
        let (bubble, area) = box_of(&win, mine);
        assert!(bubble.right() > area.right() - 16.0 && bubble.right() <= area.right(), "{mine}: {bubble:?} in {area:?}");
        assert!(bubble.width() <= area.width() * 0.8 + 1.0, "{mine}: {bubble:?}");
    }
    // room for the scroll bar at the right edge of the chat, which the Clear button marks
    let edge = box_of(&win, "Clear").0.right();
    let bar = win.ctx.global_style().spacing.scroll.bar_width;
    assert!(box_of(&win, "short one").0.right() <= edge - bar, "not under the scroll bar");
    let (short, area) = box_of(&win, "short one");
    assert!(short.left() > area.center().x, "as wide as its text: {short:?}");
    let (question, area) = box_of(&win, "Which file?");
    assert!(question.left() < area.left() + 16.0 && question.right() < area.center().x, "{question:?} in {area:?}");
    let rows = &win.painted.iter().find(|p| p.text == long).unwrap().rows;
    assert!(rows.len() > 1 && rows.iter().all(|r| (r.left() - rows[0].left()).abs() < 1.0), "wrapped lines start at one edge: {rows:?}");
}

#[test]
fn edit_request_is_under_your_message_on_the_right() {
    let mut win = chat_window();
    let end = crate::runreport::TurnEnd::Stopped;
    win.app.run.chat.push(crate::runreport::ChatTurn { request: "an earlier one".into(), retried: None, nodes: vec!["writer".into()], asks: vec![], end, remembered: 0, live: vec![] });
    let key = crate::runreport::input_key(&win.app.graph).unwrap();
    win.app.run.run_input = crate::runreport::with_request("{}", &key, "the last one").unwrap();
    finish_with(&mut win, "the answer");
    for request in ["an earlier one", "the last one"] {
        let (bubble, _) = box_of(&win, request);
        let under = win.painted.iter().filter(|p| p.text == "Edit request").map(|p| p.shown).filter(|r| r.top() >= bubble.bottom()).min_by(|a, b| a.top().total_cmp(&b.top())).expect("Edit request under it");
        assert!(under.top() - bubble.bottom() < 16.0 && (bubble.right() - under.right()).abs() < 16.0, "{request}: {under:?} by {bubble:?}");
    }
    let last = win.at("Send again").y;
    assert!(win.painted.iter().filter(|p| p.text == "Edit request").all(|p| p.shown.center().y < last), "not in the row of the answer's buttons");
}

#[test]
fn an_answer_is_plain_text_with_its_buttons_under_it() {
    let mut win = chat_window();
    let end = crate::runreport::TurnEnd::Finished(vec![crate::runreport::Answer { key: "out".into(), text: "an earlier answer".into() }], String::new());
    win.app.run.chat.push(crate::runreport::ChatTurn { request: "first".into(), retried: None, nodes: vec![], asks: vec![], end, remembered: 0, live: vec![] });
    let key = crate::runreport::input_key(&win.app.graph).unwrap();
    win.app.run.run_input = crate::runreport::with_request("{}", &key, "second").unwrap();
    finish_with(&mut win, "the last answer");
    let copies: Vec<Pos2> = win.painted.iter().filter(|p| p.text == "Copy").map(|p| p.shown.center()).collect();
    for text in ["an earlier answer", "the last answer"] {
        let at = win.painted.iter().find(|p| p.text == text).unwrap().shown;
        // no card around it: the only boxes that hold it are whole panes
        let (around, _) = box_of(&win, text);
        assert!(around.height() > 200.0, "{text} is in no box of its own: {around:?}");
        assert!(copies.iter().any(|c| c.y > at.bottom() && c.y - at.bottom() < 30.0), "Copy under {text}: {copies:?}");
    }
    let copy = win.painted.iter().filter(|p| p.text == "Copy").map(|p| p.shown.center()).max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    assert!((win.at("Send again").y - copy.y).abs() < 2.0 && (win.at("Show log").y - copy.y).abs() < 2.0, "one row of buttons");
    win.click(copy);
    assert_eq!(win.copied.as_deref(), Some("the last answer"));
}

#[test]
fn the_caption_between_two_runs_is_centred() {
    let mut win = chat_window();
    for (request, remembered) in [("first", 0), ("second", 1)] {
        let end = crate::runreport::TurnEnd::Stopped;
        win.app.run.chat.push(crate::runreport::ChatTurn { request: request.into(), retried: None, nodes: vec![], asks: vec![], end, remembered, live: vec![] });
    }
    win.settle();
    // your messages end at the right edge of the chat, the status lines start at its left one
    let right = box_of(&win, "second").0.right();
    let left = win.painted.iter().find(|p| p.text == "Stopped").unwrap().shown.left();
    let caption = win.painted.iter().find(|p| p.text == "New run, sent with 1 earlier answer").unwrap().shown;
    assert!((caption.center().x - (left + right) / 2.0).abs() < 8.0, "{caption:?} between {left} and {right}");
}

#[test]
fn a_short_message_stays_in_view_above_a_long_answer() {
    let tall = vec!["one line of a long request"; 20].join("\n");
    for (request, short) in [("what is it", true), (tall.as_str(), false)] {
        let mut win = chat_window();
        let end = crate::runreport::TurnEnd::Finished(vec![crate::runreport::Answer { key: "out".into(), text: long_answer() }], String::new());
        win.app.run.chat.push(crate::runreport::ChatTurn { request: "an earlier one".into(), retried: None, nodes: vec![], asks: vec![], end, remembered: 0, live: vec![] });
        let key = crate::runreport::input_key(&win.app.graph).unwrap();
        win.app.run.run_input = crate::runreport::with_request("{}", &key, request).unwrap();
        finish_with(&mut win, &format!("the answer starts here\n\n{}", long_answer()));
        assert!(win.shows("the answer starts here"), "short: {short}");
        assert_eq!(win.painted.iter().any(|p| p.text == request), short, "the message above it");
    }
}

#[test]
fn send_says_when_it_can_be_used_and_what_it_calls() {
    let mut win = chat_window();
    win.app.run.mock = false;
    win.settle();
    assert!(win.shows("Real models") && !win.shows("Mock model"));
    // an empty box: the button does nothing
    let send = win.at("Send");
    win.click(send);
    assert!(!win.app.run.active() && win.app.run.status == crate::runview::RunStatus::Idle);
    win.app.run.mock = true;
    win.settle();
    assert!(win.shows("Mock model") && !win.shows("Real models"));
    // Enter while a run is going says why nothing happens
    win.app.run.status = crate::runview::RunStatus::Running;
    win.app.run.started = Some(0.0);
    win.app.run.draft = "next".into();
    win.app.chat_send(win.time);
    win.settle();
    assert!(win.shows("A run is going"));
    assert_eq!(win.app.run.draft, "next", "what was typed stays");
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
    assert!(!win.app.run.options_open && !win.shows("Pause after each step"), "one is open at a time");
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
    let settings = win.at("Chat settings");
    win.click(settings);
    assert!(win.shows("Yes, as a conversation (messages)"), "menu");
    win.key(Key::Escape, Modifiers::NONE);
    win.settle();
    let clear = win.at("Clear");
    win.click(clear);
    assert!(!win.app.run.input.contains("the first answer"), "{}", win.app.run.input);
    assert!(!win.shows("the first answer"));
    let undo = win.at("Undo clear");
    win.click(undo);
    assert!(win.app.run.input.contains("the first answer"), "{}", win.app.run.input);
    win.settle();
    assert!(win.shows("New run, sent with 1 earlier answer") && !win.shows("Undo clear"));
    // the next run ends the chance to undo
    let clear = win.at("Clear");
    win.click(clear);
    win.app.run.draft = "third".into();
    win.app.chat_send(win.time);
    win.app.stop_run(win.time);
    win.settle();
    assert!(!win.shows("Undo clear") && !win.shows("the first answer"));
}

#[test]
fn the_composer_buttons_never_cover_each_other_in_a_narrow_pane() {
    let mut win = chat_window();
    win.app.graph.settings.chat_memory = "messages".into();
    win.app.graph.state_fields.push(("messages".into(), "list".into()));
    for split in [0.0, 420.0, 5000.0] {
        win.app.run.split = Some(split);
        win.settle();
        win.settle();
        let rect = |start: &str| win.painted.iter().find(|p| p.text.starts_with(start)).unwrap_or_else(|| panic!("{start} at {split}")).shown;
        let (settings, state, send) = (rect("Chat settings"), rect("{ } State"), rect("Send"));
        assert!(settings.right() <= state.left() && state.right() <= send.left(), "{split}: {settings:?} {state:?} {send:?}");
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
    let top = crate::app::DOCTABS_H + crate::app::TABS_H;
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
    assert_eq!(w.ctx.zoom_factor(), TextSize::default().zoom(), "the standard size is applied at the start");
    for size in [TextSize::Medium, TextSize::Small, TextSize::Large] {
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

/// A number nothing is set for says so, and where it then comes from, not 0. A prompt opens large, and the graph behind
/// does not take the keys meanwhile.
#[test]
fn unset_numbers_say_default_and_a_prompt_opens_large() {
    let (start, a, _) = two_agents();
    let mut w = Window::sized(start.app, 1440.0, 2200.0);
    w.click(w.node(a));
    assert!(w.shows("Default") && w.shows("from\u{a0}LLM_KEEP_TOOL_RESULTS, else keep all") && !w.shows("0 = ") && !w.shows("0\u{a0}="));
    assert!(!w.shows("Done"));

    w.click(w.at("Expand"));
    assert!(w.shows("Done") && crate::ui_kit::field_expanded(&w.ctx));
    let before = w.app.graph.node(a).unwrap().cfg.prompt.clone();
    w.send(Event::Text("Summarise it".into()));
    assert_eq!(w.app.graph.node(a).unwrap().cfg.prompt, format!("{before}Summarise it"), "the window edits the node's own text");
    assert!(w.app.unsaved);
    // without the keyboard in the text, a single key is still not the graph's
    w.ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
    w.key(Key::Delete, Modifiers::NONE);
    assert!(w.app.graph.node(a).is_some(), "the node behind the window stays");

    w.click(w.at("Done"));
    assert!(!w.shows("Done") && !crate::ui_kit::field_expanded(&w.ctx));
    w.click(w.at("Expand"));
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.shows("Done"), "Escape closes it");
    assert_eq!(w.app.selection(), [a], "and leaves the selection");
    w.key(Key::Delete, Modifiers::NONE);
    assert!(w.app.graph.node(a).is_none(), "the keys are the graph's again");
}

/// The code of a Python step is coloured and still typed into, in the panel's large window as well.
#[test]
fn a_python_step_is_coloured_and_still_typed_into() {
    let mut app = App::new();
    let step = app.graph.add_node(Kind::Tool, pos2(96.0, 208.0));
    app.graph.node_mut(step).unwrap().cfg.code = "return {}".into();
    let mut w = Window::sized(app, 1440.0, 2200.0);
    w.click(w.node(step));
    let colour = |w: &Window, code: &str| w.painted.iter().find(|p| p.text == code).map(|p| p.color);
    assert_eq!(colour(&w, "return {}"), Some(crate::theme::pal().blue_text), "the keyword's colour comes first");

    w.click(w.at("Expand"));
    w.send(Event::Text("  # empty".into()));
    assert_eq!(w.app.graph.node(step).unwrap().cfg.code, "return {}  # empty");
    assert!(w.app.unsaved);
    assert_eq!(colour(&w, "return {}  # empty"), Some(crate::theme::pal().blue_text));
}

/// A painted control shows that it is being pressed, and no longer once it is let go.
#[test]
fn a_painted_button_looks_pressed_while_it_is_held() {
    let mut w = Window::new(App::new());
    let at = w.at("Auto-layout");
    let over = |w: &Window| w.boxes.iter().filter(|(b, _)| b.contains(at) && b.height() < 60.0).count();
    w.send(Event::PointerMoved(at));
    let hovered = over(&w);
    w.button(at, true, Modifiers::NONE);
    w.settle();
    assert_eq!(over(&w), hovered + 1, "a shade over it");
    w.button(at, false, Modifiers::NONE);
    w.settle();
    assert_eq!(over(&w), hovered);
}
