//! Turns: the unit the Run log folds an agent's work into.
//!
//! A *turn* is one model call and the tool calls that followed it (an agent that loops 54 times has 54
//! turns). The log shows one line per turn and opens the details on demand; long runs fold their earlier
//! turns into a single summary row. Everything here is pure (no egui) so it can be tested directly.

use crate::json;
use crate::runview::{LineKind, RunLine};

/// A turn is shown as one row. `lines` index into `RunState::lines`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Turn {
    /// 1-based position inside its node execution.
    pub n: usize,
    pub llm: Option<usize>,
    pub tools: Vec<usize>,
    /// Failed model or tool calls of the turn.
    pub errors: Vec<usize>,
    /// A call failed inside a sub-agent that one of the turn's tool calls ran.
    pub inner_failed: bool,
}

impl Turn {
    fn all(&self) -> impl Iterator<Item = usize> + '_ {
        self.llm.into_iter().chain(self.tools.iter().copied()).chain(self.errors.iter().copied())
    }

    pub fn failed(&self) -> bool {
        !self.errors.is_empty() || self.inner_failed
    }

    /// Milliseconds spent in the model and in tools.
    pub fn ms(&self, lines: &[RunLine]) -> u64 {
        self.all().filter_map(|i| lines[i].call.ms).sum()
    }

    pub fn tokens(&self, lines: &[RunLine]) -> (u64, u64) {
        self.all().fold((0, 0), |a, i| (a.0 + lines[i].call.tokens_in, a.1 + lines[i].call.tokens_out))
    }

    /// Seconds since the run started, at the turn's last line.
    pub fn at(&self, lines: &[RunLine]) -> f64 {
        self.all().map(|i| lines[i].at).fold(0.0, f64::max)
    }

    /// Every line of the turn in log order.
    pub fn line_indexes(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.all().collect();
        v.sort_unstable();
        v
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Turn(Turn),
    /// A line that is not part of a turn (result, pause, print, ...).
    Line(usize),
}

/// Sort the visible lines of one node execution into turns and plain lines, keeping their order.
pub fn build(lines: &[RunLine], kids: &[usize]) -> Vec<Item> {
    let mut items = vec![];
    let mut cur: Option<Turn> = None;
    let mut n = 0;
    let start = |n: &mut usize| {
        *n += 1;
        Turn { n: *n, ..Turn::default() }
    };
    for &li in kids {
        match lines[li].kind {
            LineKind::Llm => {
                if let Some(t) = cur.take() {
                    items.push(Item::Turn(t));
                }
                let mut t = start(&mut n);
                t.llm = Some(li);
                cur = Some(t);
            }
            LineKind::Tool => cur.get_or_insert_with(|| start(&mut n)).tools.push(li),
            LineKind::Error => cur.get_or_insert_with(|| start(&mut n)).errors.push(li),
            _ => {
                if let Some(t) = cur.take() {
                    items.push(Item::Turn(t));
                }
                items.push(Item::Line(li));
            }
        }
    }
    if let Some(t) = cur {
        items.push(Item::Turn(t));
    }
    items
}

/// Lines of one node execution split by sub-agent: `top` are the node's own, `under[id]` those of the `ask_*` call
/// with that id. A sub-agent line whose call is not among `kids` (still running, or filtered out) is in `loose`.
#[derive(Debug, Default, PartialEq)]
pub struct Nested {
    pub top: Vec<usize>,
    pub under: std::collections::HashMap<String, Vec<usize>>,
    pub loose: Vec<usize>,
}

pub fn nest(lines: &[RunLine], kids: &[usize]) -> Nested {
    let calls: std::collections::HashSet<&str> = kids.iter().map(|&i| lines[i].call.id.as_str()).filter(|s| !s.is_empty()).collect();
    let mut out = Nested::default();
    for &i in kids {
        let via = lines[i].call.via.as_str();
        if via.is_empty() {
            out.top.push(i);
        } else if calls.contains(via) {
            out.under.entry(via.to_string()).or_default().push(i);
        } else {
            out.loose.push(i);
        }
    }
    out
}

/// Turns whose sub-agents had a failed call count as failed: they open by default and never fold away.
pub fn mark_inner_failures(items: &mut [Item], lines: &[RunLine], nested: &Nested) {
    fn failed(i: usize, lines: &[RunLine], nested: &Nested) -> bool {
        nested.under.get(&lines[i].call.id).into_iter().flatten().any(|&k| lines[k].kind == LineKind::Error || failed(k, lines, nested))
    }
    for item in items {
        if let Item::Turn(t) = item {
            t.inner_failed = t.tools.iter().any(|&i| failed(i, lines, nested));
        }
    }
}

/// Turns that stay visible at the end of a long node execution.
pub const KEEP_TURNS: usize = 6;
/// A node execution with at most this many turns is never folded.
pub const FOLD_ABOVE: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub enum Row<'a> {
    Turn(&'a Turn),
    Line(usize),
    /// The earlier turns, folded (`folded`) or unfolded with a row to fold them again.
    Earlier(Earlier),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Earlier {
    pub folded: bool,
    pub from: usize,
    pub to: usize,
    pub count: usize,
    pub ms: u64,
    pub tokens: u64,
}

/// What to show: when a node ran many turns, all but the last `KEEP_TURNS` fold into one summary row
/// (a turn with a failed call never folds). `unfolded` shows them all, behind a row that folds them again.
pub fn plan<'a>(items: &'a [Item], lines: &[RunLine], unfolded: bool) -> Vec<Row<'a>> {
    let turns = items.iter().filter(|i| matches!(i, Item::Turn(_))).count();
    let fold_to = if turns > FOLD_ABOVE { turns - KEEP_TURNS } else { 0 };
    let mut rows = vec![];
    let (mut seen, mut summary_at): (usize, Option<usize>) = (0, None);
    let mut folded_turns: Vec<&Turn> = vec![];
    for it in items {
        match it {
            Item::Line(li) => rows.push(Row::Line(*li)),
            Item::Turn(t) => {
                seen += 1;
                if seen <= fold_to && !t.failed() {
                    folded_turns.push(t);
                    if summary_at.is_none() {
                        summary_at = Some(rows.len());
                        rows.push(Row::Earlier(Earlier { folded: !unfolded, from: 0, to: 0, count: 0, ms: 0, tokens: 0 }));
                    }
                    if !unfolded {
                        continue;
                    }
                }
                rows.push(Row::Turn(t));
            }
        }
    }
    if let Some(at) = summary_at {
        let (from, to) = (folded_turns.first().map_or(0, |t| t.n), folded_turns.last().map_or(0, |t| t.n));
        let ms = folded_turns.iter().map(|t| t.ms(lines)).sum();
        let tokens = folded_turns.iter().map(|t| t.tokens(lines)).fold(0, |a, (i, o)| a + i + o);
        if let Row::Earlier(e) = &mut rows[at] {
            (e.from, e.to, e.count, e.ms, e.tokens) = (from, to, folded_turns.len(), ms, tokens);
        }
    }
    rows
}

// ---- one-line summaries --------------------------------------------------------------------------

/// A tool's input on one line: `{"command": "ls -la"}` becomes `ls -la`; objects with several fields
/// become `a: 1, b: x`; whitespace runs collapse.
pub fn one_line_input(input: &str) -> String {
    let text = match json::parse(input.trim()) {
        Ok(json::Value::Obj(fields)) if fields.len() == 1 && fields[0].1.str().is_some() => fields[0].1.str().unwrap_or_default().to_string(),
        Ok(json::Value::Obj(fields)) if !fields.is_empty() => fields
            .iter()
            .map(|(k, v)| format!("{k}: {}", v.str().map_or_else(|| json::to_string(v), str::to_string)))
            .collect::<Vec<_>>()
            .join(", "),
        _ => input.to_string(),
    };
    collapse_ws(&text)
}

/// One line of any text: the first non-empty line, whitespace collapsed.
pub fn first_line(text: &str) -> String {
    collapse_ws(text.lines().find(|l| !l.trim().is_empty()).unwrap_or(""))
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The `[exit code N]` a shell tool ends its output with.
pub fn exit_code(output: &str) -> Option<i32> {
    let last = output.lines().rev().find(|l| !l.trim().is_empty())?.trim();
    last.strip_prefix("[exit code ")?.strip_suffix(']')?.trim().parse().ok()
}

/// How a turn ended: its tool calls, as `(ok, text)`.
pub fn outcome(t: &Turn, lines: &[RunLine]) -> Option<(bool, String)> {
    if !t.errors.is_empty() {
        return Some((false, "failed".to_string()));
    }
    let last = *t.tools.last()?;
    let took = t.tools.iter().filter_map(|&i| lines[i].call.ms).sum::<u64>();
    let took = crate::runview::millis(took);
    match exit_code(&lines[last].body) {
        Some(0) => Some((true, format!("exit 0 · {took}"))),
        Some(n) => Some((false, format!("exit {n} · {took}"))),
        None => Some((true, took)),
    }
}

/// A short output (a word or two) is shown inline instead of in a box.
pub fn is_short(text: &str) -> bool {
    let t = text.trim();
    t.lines().count() <= 2 && t.chars().count() <= 100
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(kind: LineKind, ms: Option<u64>, at: f64) -> RunLine {
        let mut l = RunLine::new(kind, "t", "", "", at, "n", Some(1));
        l.call.ms = ms;
        l
    }

    /// llm, tool, tool, llm, error, result, tool (no model before it)
    fn sample() -> Vec<RunLine> {
        vec![
            line(LineKind::Llm, Some(1000), 1.0),
            line(LineKind::Tool, Some(40), 1.1),
            line(LineKind::Tool, Some(60), 1.2),
            line(LineKind::Llm, Some(2000), 3.0),
            line(LineKind::Error, Some(5), 3.1),
            line(LineKind::Update, None, 4.0),
            line(LineKind::Tool, Some(10), 5.0),
        ]
    }

    #[test]
    fn a_sub_agents_lines_go_under_the_call_that_runs_it() {
        let mut lines = sample();
        // 1 is an ask call; 2 and 3 ran inside it, 4 inside a call that has no line yet
        lines[1].call.id = "a".into();
        lines[2].call.via = "a".into();
        lines[3].call.via = "a".into();
        lines[4].call.via = "b".into();
        let n = nest(&lines, &[0, 1, 2, 3, 4]);
        assert_eq!((n.top.clone(), n.under.get("a").cloned(), n.loose.clone()), (vec![0, 1], Some(vec![2, 3]), vec![4]));
        let mut items = build(&lines, &n.top);
        mark_inner_failures(&mut items, &lines, &n);
        assert!(!matches!(&items[0], Item::Turn(t) if t.failed()), "nothing failed under the ask call");
        lines[3].kind = LineKind::Error;
        mark_inner_failures(&mut items, &lines, &n);
        assert!(matches!(&items[0], Item::Turn(t) if t.failed()), "a failure inside the sub-agent shows on the turn");
    }

    #[test]
    fn a_turn_is_a_model_call_with_the_tool_calls_that_follow() {
        let lines = sample();
        let items = build(&lines, &[0, 1, 2, 3, 4, 5, 6]);
        let turns: Vec<&Turn> = items.iter().filter_map(|i| if let Item::Turn(t) = i { Some(t) } else { None }).collect();
        assert_eq!(turns.len(), 3);
        assert_eq!((turns[0].n, turns[0].llm, turns[0].tools.clone()), (1, Some(0), vec![1, 2]));
        assert!(turns[1].failed() && turns[1].llm == Some(3), "an error belongs to the turn that made it");
        assert_eq!((turns[2].llm, turns[2].tools.clone()), (None, vec![6]), "a tool without a model call still gets a row");
        assert!(matches!(items[2], Item::Line(5)), "results stay plain lines, in order");
        assert_eq!(turns[0].ms(&lines), 1100);
        assert_eq!(turns[0].line_indexes(), vec![0, 1, 2]);
        assert_eq!(turns[0].at(&lines), 1.2);
    }

    #[test]
    fn filtering_the_kids_still_makes_sense() {
        let lines = sample();
        let only_tools = build(&lines, &[1, 2, 6]);
        assert_eq!(only_tools.len(), 1, "tool lines with no model call between them are one turn");
        let only_models = build(&lines, &[0, 3]);
        assert_eq!(only_models.len(), 2);
        assert!(build(&lines, &[]).is_empty());
    }

    fn many(n: usize, fail_at: Option<usize>) -> (Vec<RunLine>, Vec<usize>) {
        let mut lines = vec![];
        for i in 0..n {
            lines.push(line(LineKind::Llm, Some(1000), i as f64));
            lines.push(line(if Some(i) == fail_at { LineKind::Error } else { LineKind::Tool }, Some(10), i as f64));
        }
        let kids = (0..lines.len()).collect();
        (lines, kids)
    }

    #[test]
    fn long_runs_fold_their_earlier_turns_but_short_ones_do_not() {
        let (lines, kids) = many(FOLD_ABOVE, None);
        let items = build(&lines, &kids);
        let rows = plan(&items, &lines, false);
        assert_eq!(rows.len(), FOLD_ABOVE, "at the limit nothing folds");
        assert!(rows.iter().all(|r| matches!(r, Row::Turn(_))));

        let (lines, kids) = many(54, None);
        let items = build(&lines, &kids);
        let rows = plan(&items, &lines, false);
        assert_eq!(rows.len(), 1 + KEEP_TURNS);
        let Row::Earlier(e) = &rows[0] else { panic!("{:?}", rows[0]) };
        assert_eq!((e.folded, e.from, e.to, e.count, e.ms), (true, 1, 54 - KEEP_TURNS, 54 - KEEP_TURNS, (54 - KEEP_TURNS) as u64 * 1010));
        assert!(matches!(rows.last(), Some(Row::Turn(t)) if t.n == 54), "the newest turn stays");

        let rows = plan(&items, &lines, true);
        assert_eq!(rows.len(), 54 + 1, "unfolded: every turn plus the row that folds them again");
        assert!(matches!(&rows[0], Row::Earlier(e) if !e.folded));
    }

    #[test]
    fn a_failed_turn_never_folds_away() {
        let (lines, kids) = many(30, Some(3)); // turn 4 failed
        let items = build(&lines, &kids);
        let rows = plan(&items, &lines, false);
        assert!(rows.iter().any(|r| matches!(r, Row::Turn(t) if t.n == 4)), "{rows:?}");
        assert!(matches!(&rows[0], Row::Earlier(e) if e.count == 30 - KEEP_TURNS - 1));
    }

    #[test]
    fn tool_input_becomes_one_readable_line() {
        assert_eq!(one_line_input(r#"{"command": "cd /x &&   python3 - <<'PY'\nnp = 1\nPY"}"#), "cd /x && python3 - <<'PY' np = 1 PY");
        assert_eq!(one_line_input(r#"{"path": "a.txt", "n": 3}"#), "path: a.txt, n: 3");
        assert_eq!(one_line_input("ls   -la\n"), "ls -la");
        assert_eq!(one_line_input(""), "");
        assert_eq!(first_line("\n\n  hello   world \nsecond"), "hello world");
    }

    #[test]
    fn shell_exit_codes_decide_the_outcome() {
        assert_eq!(exit_code("ok\n[exit code 0]"), Some(0));
        assert_eq!(exit_code("boom\n[exit code 2]\n"), Some(2));
        assert_eq!(exit_code("no code here"), None);
        assert_eq!(exit_code(""), None);
        let mut lines = vec![line(LineKind::Llm, Some(1), 0.0), line(LineKind::Tool, Some(41), 0.0)];
        let t = Turn { n: 1, llm: Some(0), tools: vec![1], errors: vec![], inner_failed: false };
        lines[1].body = "ok\n[exit code 0]".into();
        assert_eq!(outcome(&t, &lines), Some((true, "exit 0 · 41ms".to_string())));
        lines[1].body = "bad\n[exit code 1]".into();
        assert_eq!(outcome(&t, &lines), Some((false, "exit 1 · 41ms".to_string())));
        lines[1].body = "plain output".into();
        assert_eq!(outcome(&t, &lines), Some((true, "41ms".to_string())));
        assert_eq!(outcome(&Turn { n: 1, llm: Some(0), tools: vec![], errors: vec![], inner_failed: false }, &lines), None, "no tool: no outcome");
        assert!(is_short("ok\n[exit code 0]") && !is_short(&"x".repeat(101)) && !is_short("a\nb\nc"));
    }
}
