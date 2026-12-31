//! Three-way merge of a project folder: what Graphelier holds now ("mine"), what is on disk now ("theirs") and what
//! both started from (the baseline: the files as Graphelier last read or wrote them).
//!
//! Pure text logic, no UI. `Merge::new` splits every file that differs into **chunks** (diff3): a run of lines that
//! is the same on all three sides, or a change. A change is `OnlyMine` / `OnlyTheirs` when one side kept the
//! baseline text (its choice is made already), `Same` when both made the same edit, and `Conflict` when both
//! changed the same place differently: that one has no choice until the user makes it. `Merge::result` joins the
//! chosen sides back into files.
//!
//! Lines keep their line ending (`split_inclusive`), so joining chunks gives the exact text back.

use std::collections::BTreeSet;

use crate::projectdir::Files;

/// Matching table cells above which a file is compared as one big change instead of line by line (memory cap).
const MAX_CELLS: usize = 6_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Mine,
    Theirs,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Only this tab changed it.
    OnlyMine,
    /// Only the file on disk changed it.
    OnlyTheirs,
    /// Both made the same edit.
    Same,
    /// Both changed it, differently.
    Conflict,
}

#[derive(Clone, Debug)]
pub struct Hunk {
    pub kind: Kind,
    pub base: Vec<String>,
    pub mine: Vec<String>,
    pub theirs: Vec<String>,
    /// 1-based line of this change in this tab's version of the file.
    pub line: usize,
    pub choice: Option<Side>,
}

impl Hunk {
    fn new(base: &[String], mine: &[String], theirs: &[String], line: usize) -> Hunk {
        let kind = if mine == theirs {
            Kind::Same
        } else if mine == base {
            Kind::OnlyTheirs
        } else if theirs == base {
            Kind::OnlyMine
        } else {
            Kind::Conflict
        };
        let choice = match kind {
            Kind::OnlyMine | Kind::Same => Some(Side::Mine),
            Kind::OnlyTheirs => Some(Side::Theirs),
            Kind::Conflict => None,
        };
        Hunk { kind, base: base.to_vec(), mine: mine.to_vec(), theirs: theirs.to_vec(), line, choice }
    }

    pub fn lines(&self, side: Side) -> &[String] {
        match side {
            Side::Mine => &self.mine,
            Side::Theirs => &self.theirs,
        }
    }

    /// Is this one worth showing (both made the same edit: nothing to decide)?
    pub fn visible(&self) -> bool {
        self.kind != Kind::Same
    }
}

#[derive(Clone, Debug)]
pub enum Chunk {
    /// Lines that are the same on all three sides.
    Same(Vec<String>),
    Change(Hunk),
}

#[derive(Clone, Debug)]
pub struct FileMerge {
    pub path: String,
    pub chunks: Vec<Chunk>,
}

impl FileMerge {
    pub fn hunks(&self) -> impl Iterator<Item = &Hunk> {
        self.chunks.iter().filter_map(|c| if let Chunk::Change(h) = c { Some(h) } else { None })
    }

    pub fn hunks_mut(&mut self) -> impl Iterator<Item = &mut Hunk> {
        self.chunks.iter_mut().filter_map(|c| if let Chunk::Change(h) = c { Some(h) } else { None })
    }

    /// Changes the user can see (identical edits on both sides are left out).
    pub fn shown(&self) -> usize {
        self.hunks().filter(|h| h.visible()).count()
    }

    pub fn conflicts(&self) -> usize {
        self.hunks().filter(|h| h.kind == Kind::Conflict).count()
    }

    pub fn unresolved(&self) -> usize {
        self.hunks().filter(|h| h.choice.is_none()).count()
    }

    pub fn set_all(&mut self, side: Side) {
        for h in self.hunks_mut() {
            h.choice = Some(side);
        }
    }

    /// The file with every change taken from its chosen side; `None` while a change has no choice.
    pub fn text(&self) -> Option<String> {
        let mut out = String::new();
        for c in &self.chunks {
            match c {
                Chunk::Same(lines) => lines.iter().for_each(|l| out.push_str(l)),
                Chunk::Change(h) => h.lines(h.choice?).iter().for_each(|l| out.push_str(l)),
            }
        }
        Some(out)
    }
}

#[derive(Clone, Debug)]
pub struct Merge {
    /// Only the files that differ.
    pub files: Vec<FileMerge>,
    /// The folder as it was read when the comparison was made.
    pub theirs: Files,
    /// This tab's version of every file at that time.
    pub mine: Files,
    /// Files that are there, but empty, when nothing of their text is left; any other file without text is gone.
    kept_empty: BTreeSet<String>,
    /// A reason the combined files could not be used (shown above the buttons).
    pub error: Option<String>,
}

fn lines(text: Option<&String>) -> Vec<String> {
    text.map_or_else(Vec::new, |t| t.split_inclusive('\n').map(str::to_string).collect())
}

impl Merge {
    pub fn new(base: &Files, mine: &Files, theirs: &Files) -> Merge {
        let mut paths: Vec<&String> = base.keys().chain(mine.keys()).chain(theirs.keys()).collect();
        paths.sort();
        paths.dedup();
        let mut files = vec![];
        let mut kept_empty = BTreeSet::new();
        for p in paths {
            let kept = match (mine.get(p), theirs.get(p)) {
                (Some(_), Some(_)) => true,
                // one side alone has it, empty: added or emptied there, unless the other side deleted the file as it was
                (Some(only), None) | (None, Some(only)) => only.is_empty() && base.get(p) != Some(only),
                (None, None) => false,
            };
            if kept {
                kept_empty.insert(p.clone());
            }
            let (b, m, t) = (lines(base.get(p)), lines(mine.get(p)), lines(theirs.get(p)));
            let chunks = diff3(&b, &m, &t);
            if chunks.iter().any(|c| matches!(c, Chunk::Change(_))) {
                files.push(FileMerge { path: p.clone(), chunks });
            }
        }
        Merge { files, theirs: theirs.clone(), mine: mine.clone(), kept_empty, error: None }
    }

    /// Changes that still need a choice.
    pub fn unresolved(&self) -> usize {
        self.files.iter().map(FileMerge::unresolved).sum()
    }

    pub fn shown(&self) -> usize {
        self.files.iter().map(FileMerge::shown).sum()
    }

    pub fn set_all(&mut self, side: Side) {
        self.files.iter_mut().for_each(|f| f.set_all(side));
    }

    /// Changes taken from each side: (this tab, the disk).
    pub fn taken(&self) -> (usize, usize) {
        let mut n = (0, 0);
        for h in self.files.iter().flat_map(FileMerge::hunks).filter(|h| h.visible()) {
            match h.choice {
                Some(Side::Mine) => n.0 += 1,
                Some(Side::Theirs) => n.1 += 1,
                None => {}
            }
        }
        n
    }

    /// Every file of the combined folder (a file that one side deleted is gone, an empty one is kept), `None` while a change has no choice.
    pub fn result(&self) -> Option<Files> {
        let mut out = Files::new();
        let mut paths: Vec<&String> = self.mine.keys().chain(self.theirs.keys()).collect();
        paths.sort();
        paths.dedup();
        for p in paths {
            let text = match self.files.iter().find(|f| &f.path == p) {
                Some(f) => f.text()?,
                None => self.mine.get(p).or_else(|| self.theirs.get(p)).cloned().unwrap_or_default(),
            };
            if !text.is_empty() || self.kept_empty.contains(p) {
                out.insert(p.clone(), text);
            }
        }
        Some(out)
    }
}

/// Positions in `a` and `b` of lines that match (a longest common subsequence), ascending.
fn matches(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let mut pre = 0;
    while pre < a.len() && pre < b.len() && a[pre] == b[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < a.len() - pre && suf < b.len() - pre && a[a.len() - 1 - suf] == b[b.len() - 1 - suf] {
        suf += 1;
    }
    let mut out: Vec<(usize, usize)> = (0..pre).map(|i| (i, i)).collect();
    let (ma, mb) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
    let (n, m) = (ma.len(), mb.len());
    if n > 0 && m > 0 && (n + 1) * (m + 1) <= MAX_CELLS {
        // lcs[i][j]: length of the longest common subsequence of ma[i..] and mb[j..]
        let w = m + 1;
        let mut lcs = vec![0u32; (n + 1) * w];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                lcs[i * w + j] = if ma[i] == mb[j] { lcs[(i + 1) * w + j + 1] + 1 } else { lcs[(i + 1) * w + j].max(lcs[i * w + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if ma[i] == mb[j] {
                out.push((pre + i, pre + j));
                i += 1;
                j += 1;
            } else if lcs[(i + 1) * w + j] >= lcs[i * w + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    out.extend((0..suf).map(|k| (a.len() - suf + k, b.len() - suf + k)));
    out
}

/// Split three versions of a file into runs that agree and changes.
fn diff3(base: &[String], mine: &[String], theirs: &[String]) -> Vec<Chunk> {
    let to_mine: std::collections::HashMap<usize, usize> = matches(base, mine).into_iter().collect();
    let to_theirs: std::collections::HashMap<usize, usize> = matches(base, theirs).into_iter().collect();
    // Base lines both sides kept: the places where the three versions line up again.
    let sync: Vec<(usize, usize, usize)> = (0..base.len()).filter_map(|b| Some((b, *to_mine.get(&b)?, *to_theirs.get(&b)?))).collect();
    let mut out: Vec<Chunk> = vec![];
    let mut same: Vec<String> = vec![];
    let (mut b0, mut m0, mut t0) = (0, 0, 0);
    let flush = |b: &[String], m: &[String], t: &[String], at: usize, out: &mut Vec<Chunk>, same: &mut Vec<String>| {
        if b.is_empty() && m.is_empty() && t.is_empty() {
            return;
        }
        if b == m && m == t {
            same.extend(b.iter().cloned());
            return;
        }
        if !same.is_empty() {
            out.push(Chunk::Same(std::mem::take(same)));
        }
        out.push(Chunk::Change(Hunk::new(b, m, t, at + 1)));
    };
    for (b, m, t) in sync {
        flush(&base[b0..b], &mine[m0..m], &theirs[t0..t], m0, &mut out, &mut same);
        same.push(base[b].clone());
        (b0, m0, t0) = (b + 1, m + 1, t + 1);
    }
    flush(&base[b0..], &mine[m0..], &theirs[t0..], m0, &mut out, &mut same);
    if !same.is_empty() {
        out.push(Chunk::Same(same));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, &str)]) -> Files {
        list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn merged(base: &str, mine: &str, theirs: &str) -> Merge {
        Merge::new(&files(&[("f", base)]), &files(&[("f", mine)]), &files(&[("f", theirs)]))
    }

    #[test]
    fn nothing_differs_nothing_to_merge() {
        let m = merged("a\nb\n", "a\nb\n", "a\nb\n");
        assert!(m.files.is_empty() && m.unresolved() == 0);
        assert_eq!(m.result().unwrap(), files(&[("f", "a\nb\n")]));
    }

    #[test]
    fn changes_in_different_places_combine_without_a_question() {
        let m = merged("one\ntwo\nthree\nfour\nfive\n", "ONE\ntwo\nthree\nfour\nfive\n", "one\ntwo\nthree\nfour\nFIVE\n");
        assert_eq!(m.unresolved(), 0);
        let kinds: Vec<Kind> = m.files[0].hunks().map(|h| h.kind).collect();
        assert_eq!(kinds, vec![Kind::OnlyMine, Kind::OnlyTheirs]);
        assert_eq!(m.result().unwrap()["f"], "ONE\ntwo\nthree\nfour\nFIVE\n");
        assert_eq!(m.taken(), (1, 1));
    }

    #[test]
    fn the_same_place_changed_differently_is_a_conflict_until_chosen() {
        let mut m = merged("a\nb\nc\n", "a\nMINE\nc\n", "a\nTHEIRS\nc\n");
        assert_eq!(m.unresolved(), 1);
        assert!(m.result().is_none(), "no result while a conflict has no choice");
        let h = m.files[0].hunks().find(|h| h.kind == Kind::Conflict).unwrap();
        assert_eq!((h.mine.clone(), h.theirs.clone(), h.base.clone(), h.line), (vec!["MINE\n".to_string()], vec!["THEIRS\n".to_string()], vec!["b\n".to_string()], 2));
        m.files[0].hunks_mut().for_each(|h| h.choice = Some(Side::Theirs));
        assert_eq!(m.result().unwrap()["f"], "a\nTHEIRS\nc\n");
        m.set_all(Side::Mine);
        assert_eq!(m.result().unwrap()["f"], "a\nMINE\nc\n");
    }

    #[test]
    fn the_same_edit_on_both_sides_is_not_shown() {
        let m = merged("a\nb\n", "a\nX\n", "a\nX\n");
        assert_eq!((m.unresolved(), m.shown()), (0, 0));
        assert_eq!(m.result().unwrap()["f"], "a\nX\n");
    }

    #[test]
    fn a_line_deleted_on_one_side_and_kept_on_the_other_is_taken_as_deleted() {
        let m = merged("a\nb\nc\n", "a\nc\n", "a\nb\nc\n");
        assert_eq!(m.result().unwrap()["f"], "a\nc\n");
        let m = merged("a\nb\nc\n", "a\nb\nc\n", "a\nc\n");
        assert_eq!(m.result().unwrap()["f"], "a\nc\n");
        // deleted on one side, edited on the other: a question
        let m = merged("a\nb\nc\n", "a\nc\n", "a\nB2\nc\n");
        assert_eq!(m.unresolved(), 1);
    }

    #[test]
    fn a_missing_last_newline_and_blank_lines_survive_the_round_trip() {
        let m = merged("a\n\nb", "a\n\nb\n", "A\n\nb");
        assert_eq!(m.unresolved(), 0);
        assert_eq!(m.result().unwrap()["f"], "A\n\nb\n");
    }

    #[test]
    fn an_empty_file_is_kept_and_a_deleted_one_is_not() {
        let result = |base: &[(&str, &str)], mine: &[(&str, &str)], theirs: &[(&str, &str)]| Merge::new(&files(base), &files(mine), &files(theirs)).result().unwrap();
        let (empty, full, none) = ([("f", "")], [("f", "x\n")], []);
        for (base, mine, theirs) in [(&empty[..], &empty[..], &empty[..]), (&full, &empty, &full), (&full, &full, &empty), (&none, &empty, &none), (&none, &none, &empty), (&full, &empty, &none)] {
            assert_eq!(result(base, mine, theirs), files(&empty), "{base:?} {mine:?} {theirs:?}");
        }
        for (base, mine, theirs) in [(&empty[..], &none[..], &empty[..]), (&empty, &empty, &none), (&full, &full, &none), (&full, &none, &full), (&full, &none, &none)] {
            assert_eq!(result(base, mine, theirs), files(&none), "{base:?} {mine:?} {theirs:?}");
        }
    }

    #[test]
    fn files_that_one_side_added_or_removed() {
        let base = files(&[("keep", "k\n"), ("gone", "g\n")]);
        let mine = files(&[("keep", "k\n"), ("gone", "g\n"), ("mine_new", "m\n")]);
        let theirs = files(&[("keep", "k\n"), ("their_new", "t\n")]);
        let m = Merge::new(&base, &mine, &theirs);
        assert_eq!(m.unresolved(), 0);
        let r = m.result().unwrap();
        assert_eq!(r.keys().cloned().collect::<Vec<_>>(), vec!["keep", "mine_new", "their_new"], "gone was deleted outside, never touched here");
        // the same new file with different text is a conflict
        let m = Merge::new(&files(&[]), &files(&[("n", "mine\n")]), &files(&[("n", "theirs\n")]));
        assert_eq!(m.unresolved(), 1);
    }

    #[test]
    fn a_big_file_with_one_edit_on_each_side_merges_quickly() {
        let base: String = (0..4000).map(|i| format!("line {i}\n")).collect();
        let mine = base.replace("line 100\n", "line 100 mine\n");
        let theirs = base.replace("line 3900\n", "line 3900 theirs\n");
        let m = merged(&base, &mine, &theirs);
        assert_eq!(m.unresolved(), 0);
        let r = &m.result().unwrap()["f"];
        assert!(r.contains("line 100 mine\n") && r.contains("line 3900 theirs\n") && r.lines().count() == 4000);
    }

    #[test]
    fn files_too_big_to_compare_line_by_line_are_still_merged_as_one_change() {
        let a: String = (0..3000).map(|i| format!("a{i}\n")).collect();
        let b: String = (0..3000).map(|i| format!("b{i}\n")).collect();
        // base and theirs agree, mine is completely different: no line matches, over the size cap
        let m = merged(&a, &b, &a);
        assert_eq!(m.unresolved(), 0);
        assert_eq!(m.result().unwrap()["f"], b);
        // both sides rewrote everything differently: one conflict
        let c: String = (0..3000).map(|i| format!("c{i}\n")).collect();
        assert_eq!(merged(&a, &b, &c).unresolved(), 1);
    }
}
