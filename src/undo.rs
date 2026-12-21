//! Undo / redo of graph edits, one `History` per document tab (`Doc::history`). Pure logic, no egui.
//!
//! Rather than hook every place that edits the graph (canvas, inspector, library, State & tools, tool library, folder
//! reloads...), the app shows the history the graph once per frame (`observe`). The first frame that differs from the
//! last recorded state opens an *edit group*; the group becomes one undo step once the edits pause (`SETTLE` seconds
//! since the last edit, no mouse button held). A burst of typing or one node drag is one step. `undo` / `redo` close an
//! open group first, so an edit made a moment ago is undone, not lost.

use crate::model::{Graph, Snapshot};

/// Seconds without an edit after which an open group becomes an undo step.
pub const SETTLE: f64 = 0.6;
/// Undo steps kept per tab; the oldest go first.
pub const LIMIT: usize = 100;

#[derive(Default)]
pub struct History {
    /// The graph as of the last recorded step (`None` until the first `observe`).
    base: Option<Snapshot>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// When the open group started, if the graph differs from `base`.
    open_since: Option<f64>,
}

impl History {
    /// Called once per frame after the UI ran. `last_edit` is when the app last marked an edit (`App::last_edit`), `busy`
    /// whether a gesture is still going on (a mouse button is held). Returns true while a group is open (the caller then
    /// asks for a repaint so the group can settle without further input).
    pub fn observe(&mut self, g: &Graph, now: f64, last_edit: Option<f64>, busy: bool) -> bool {
        let Some(base) = &self.base else {
            self.base = Some(g.snapshot());
            return false;
        };
        if g.matches(base) {
            self.open_since = None; // changed and changed back: nothing to record
            return false;
        }
        let since = *self.open_since.get_or_insert(now);
        let last = last_edit.map_or(since, |t| t.max(since));
        if !busy && now - last >= SETTLE {
            self.close(g);
            return false;
        }
        true
    }

    /// Records the open group (if any) as an undo step.
    fn close(&mut self, g: &Graph) {
        let Some(base) = &self.base else { return };
        if g.matches(base) {
            self.open_since = None;
            return;
        }
        let before = self.base.replace(g.snapshot()).expect("checked above");
        self.undo.push(before);
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.open_since = None;
    }

    pub fn can_undo(&self, g: &Graph) -> bool {
        !self.undo.is_empty() || self.base.as_ref().is_some_and(|b| !g.matches(b))
    }

    pub fn can_redo(&self, g: &Graph) -> bool {
        !self.redo.is_empty() && self.base.as_ref().is_none_or(|b| g.matches(b))
    }

    /// Steps back once. False when there is nothing to undo.
    pub fn undo(&mut self, g: &mut Graph) -> bool {
        self.close(g);
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(g.snapshot());
        g.restore(prev.clone());
        self.base = Some(prev);
        true
    }

    /// Steps forward once after an undo. False when there is nothing to redo (also after a new edit, which drops redo).
    pub fn redo(&mut self, g: &mut Graph) -> bool {
        self.close(g);
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(g.snapshot());
        g.restore(next.clone());
        self.base = Some(next);
        true
    }

    /// (undo steps, redo steps).
    #[cfg(test)]
    pub fn depth(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;
    use egui::pos2;

    fn graph() -> Graph {
        crate::docs::blank_graph()
    }

    /// Runs frames from `t` to `t + secs` at 60 fps with nothing changing.
    fn idle(h: &mut History, g: &Graph, t: &mut f64, secs: f64) {
        let end = *t + secs;
        while *t < end {
            *t += 1.0 / 60.0;
            h.observe(g, *t, None, false);
        }
    }

    #[test]
    fn edits_that_settle_become_steps_that_undo_and_redo() {
        let (mut g, mut h, mut t) = (graph(), History::default(), 0.0);
        h.observe(&g, t, None, false);
        assert!(!h.can_undo(&g));
        let a = g.add_node(Kind::Agent, pos2(0.0, 0.0));
        let first_name = g.node(a).unwrap().name.clone();
        idle(&mut h, &g, &mut t, 1.0);
        g.node_mut(a).unwrap().name = "Writer".into();
        idle(&mut h, &g, &mut t, 1.0);
        assert_eq!(h.depth(), (2, 0));

        assert!(h.undo(&mut g));
        assert_eq!(g.node(a).unwrap().name, first_name, "the rename is undone, the node stays");
        assert!(h.undo(&mut g));
        assert!(g.node(a).is_none());
        assert!(!h.undo(&mut g), "nothing older");
        assert!(h.can_redo(&g));
        assert!(h.redo(&mut g) && h.redo(&mut g));
        assert_eq!(g.node(a).unwrap().name, "Writer");
        assert!(!h.redo(&mut g));
    }

    #[test]
    fn a_burst_of_edits_is_one_step_and_a_held_button_keeps_the_group_open() {
        let (mut g, mut h, mut t) = (graph(), History::default(), 0.0);
        h.observe(&g, t, None, false);
        let start = g.nodes[0].id;
        // dragging: the button is held for two seconds, the node moves every frame
        for i in 0..120 {
            t += 1.0 / 60.0;
            g.node_mut(start).unwrap().pos.x += 1.0;
            h.observe(&g, t, Some(t), i < 119);
        }
        // typing with short pauses, reported through last_edit
        for _ in 0..5 {
            g.settings.description.push('x');
            t += 0.3;
            h.observe(&g, t, Some(t), false);
        }
        idle(&mut h, &g, &mut t, 1.0);
        assert_eq!(h.depth(), (1, 0), "drag and typing settled into one step: they were never 0.6 s apart");
        assert!(h.undo(&mut g));
        assert_eq!(g.settings.description, "");
        assert_eq!(g.nodes[0].pos.x, 368.0);
    }

    #[test]
    fn an_edit_made_just_now_is_undone_and_a_new_edit_drops_redo() {
        let (mut g, mut h, mut t) = (graph(), History::default(), 0.0);
        h.observe(&g, t, None, false);
        g.settings.description = "one".into();
        t += 0.1;
        assert!(h.observe(&g, t, Some(t), false), "the group is open: ask for a repaint");
        assert!(h.can_undo(&g));
        assert!(h.undo(&mut g), "undo closes the open group first");
        assert_eq!(g.settings.description, "");
        g.settings.description = "two".into();
        idle(&mut h, &g, &mut t, 1.0);
        assert!(!h.can_redo(&g) && !h.redo(&mut g), "a new edit drops what could be redone");
        assert_eq!(g.settings.description, "two");
    }

    #[test]
    fn a_change_that_is_reverted_records_nothing_and_the_history_is_capped() {
        let (mut g, mut h, mut t) = (graph(), History::default(), 0.0);
        h.observe(&g, t, None, false);
        g.settings.description = "x".into();
        h.observe(&g, t + 0.1, None, false);
        g.settings.description.clear();
        idle(&mut h, &g, &mut t, 1.0);
        assert_eq!(h.depth(), (0, 0));
        for i in 0..LIMIT + 5 {
            g.settings.description = i.to_string();
            idle(&mut h, &g, &mut t, 1.0);
        }
        assert_eq!(h.depth(), (LIMIT, 0));
    }

    #[test]
    fn node_ids_are_not_reused_after_an_undo() {
        let (mut g, mut h, mut t) = (graph(), History::default(), 0.0);
        h.observe(&g, t, None, false);
        let a = g.add_node(Kind::Agent, pos2(0.0, 0.0));
        idle(&mut h, &g, &mut t, 1.0);
        assert!(h.undo(&mut g));
        let b = g.add_node(Kind::Agent, pos2(0.0, 0.0));
        assert_ne!(a, b, "the undone node's id is not handed out again");
    }
}
