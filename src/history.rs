//! Run history: every run is recorded as JSON lines in `<project>/.graphelier/runs/<run id>/run.jsonl`
//! (`.relay/runs` in a project that has its history there; a hidden folder with its own `.gitignore`), plus a small `meta.json` once the run has ended.
//!
//! What is stored is what the Run tab was given *after* the scrubber (`scrub.rs`), so a recording never holds a
//! secret. The file is a list of records the Run tab can replay (`RunState::replay`): the runner's events with
//! their time, the lines Graphelier itself added (notes, the intro block), and what the user did (reply, stop).
//!
//! Record kinds (`"k"`): `head` (once, first), `ev` (a runner event), `intro` / `summary` (the "Run started" block),
//! `note` (a line added as it is: program output, "You replied"), and the actions that change the run's state:
//! `reply`, `stop`, `exit`. Replaying runs the same code the live run did.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::json::{self, num, obj, string, Value};

/// How many runs a folder keeps; starting one more removes the oldest.
pub const KEEP_RUNS: usize = 30;
/// Past this size a recording keeps every record but cuts its long texts (model prompts can be large).
const MAX_BYTES: u64 = 64 * 1024 * 1024;
/// What is left of a long text past `MAX_BYTES`.
const CUT_CHARS: usize = 600;
/// A recording never grows past this (`read_run` reads 80 MB).
const HARD_BYTES: u64 = 78 * 1024 * 1024;
const RUN_FILE: &str = "run.jsonl";
const META_FILE: &str = "meta.json";

/// Where runs of a workflow are kept: next to the saved project (or imported source), otherwise in the
/// app's own settings folder. `None` when neither is known.
pub fn runs_dir(project_dir: Option<&Path>, has_location: bool) -> Option<PathBuf> {
    match (project_dir, has_location) {
        (Some(d), true) => Some(crate::brand::hidden_dir(d, "runs").join("runs")),
        // Tests must not write into the developer's own settings folder.
        _ if cfg!(test) => None,
        _ => crate::config::config_dir().map(|d| d.join("runs")),
    }
}

pub struct Recorder {
    pub dir: PathBuf,
    pub id: String,
    pub workflow: String,
    pub mock: bool,
    pub unix: u64,
    file: Option<fs::File>,
    bytes: u64,
    /// The size limit was reached: the rest of the run is not recorded.
    pub truncated: bool,
    /// The profile's name, kept in `meta.json` (set by the app after `start`).
    pub profile: String,
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Recorder {
    /// Open a new recording in `runs` (created if needed). Old runs beyond `KEEP_RUNS` are removed.
    pub fn start(runs: &Path, workflow: &str, mock: bool, input: &str) -> Result<Recorder, String> {
        // The history can hold prompts and model output: owner-only folders and files, and never through a link
        // (a cloned repository could ship it as one).
        if let Some(parent) = runs.parent().filter(|p| crate::brand::is_hidden(p)) {
            crate::safefs::private_dir_no_link(parent).map_err(|e| format!("couldn't create {}: {e}", parent.display()))?;
        }
        crate::safefs::private_dir_no_link(runs).map_err(|e| format!("couldn't create {}: {e}", runs.display()))?;
        // A hidden folder keeps itself out of git.
        if let Some(parent) = runs.parent().filter(|p| crate::brand::is_hidden(p)) {
            let ignore = parent.join(".gitignore");
            if !ignore.exists() {
                let _ = crate::safefs::write_new(&ignore, b"# Graphelier's run history (it can hold prompts and model output)\n*\n", Some(0o600));
            }
        }
        prune(runs, KEEP_RUNS.saturating_sub(1));
        let unix = unix_now();
        let mut id = format!("run-{unix}");
        let mut n = 1;
        while runs.join(&id).exists() {
            n += 1;
            id = format!("run-{unix}-{n}");
        }
        let dir = runs.join(&id);
        crate::safefs::private_dir_no_link(&dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
        let file = crate::safefs::create_private(&dir.join(RUN_FILE)).map_err(|e| format!("couldn't create the run file: {e}"))?;
        let mut r = Recorder { dir, id, workflow: workflow.to_string(), mock, unix, file: Some(file), bytes: 0, truncated: false, profile: String::new() };
        r.write(&obj(vec![("k", string("head")), ("v", num(1)), ("workflow", string(workflow)), ("mock", Value::Bool(mock)), ("unix", num(unix as f64)), ("input", string(input))]));
        Ok(r)
    }

    /// Append one record. Failing to write stops the recording; it never fails the run.
    pub fn write(&mut self, v: &Value) {
        let Some(f) = self.file.as_mut() else { return };
        let mut line = json::to_string(v);
        line.push('\n');
        if self.truncated || self.bytes + line.len() as u64 > MAX_BYTES {
            self.truncated = true;
            line = json::to_string(&cut_texts(v));
            line.push('\n');
            if self.bytes + line.len() as u64 > HARD_BYTES {
                self.file = None;
                return;
            }
        }
        if f.write_all(line.as_bytes()).is_err() {
            self.file = None;
            return;
        }
        self.bytes += line.len() as u64;
    }

    pub fn write_meta(&self, m: &Meta) {
        let _ = crate::safefs::write_atomic(&self.dir.join(META_FILE), json::to_string_pretty(&m.to_value()).as_bytes(), Some(0o600));
    }
}

/// `v` with every text cut to `CUT_CHARS`.
fn cut_texts(v: &Value) -> Value {
    match v {
        Value::Str(s) => match s.char_indices().nth(CUT_CHARS) {
            Some((at, _)) => Value::Str(format!("{}…", &s[..at])),
            None => v.clone(),
        },
        Value::Arr(a) => Value::Arr(a.iter().map(cut_texts).collect()),
        Value::Obj(o) => Value::Obj(o.iter().map(|(k, x)| (k.clone(), cut_texts(x))).collect()),
        _ => v.clone(),
    }
}

/// Keep the newest `keep` runs of a runs folder. Only folders that look like ours (`run-…` with a run file) go.
fn prune(runs: &Path, keep: usize) {
    let mut dirs = run_dirs(runs);
    dirs.sort();
    if dirs.len() > keep {
        for d in &dirs[..dirs.len() - keep] {
            let _ = fs::remove_dir_all(d);
        }
    }
}

fn run_dirs(runs: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(runs) else { return vec![] };
    rd.filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("run-")) && p.join(RUN_FILE).is_file())
        .collect()
}

/// How a recorded run ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Finished,
    Failed,
    /// The user (or auto-stop) ended it.
    Stopped,
    /// No end was recorded: Graphelier was closed during the run.
    Interrupted,
}

impl Outcome {
    pub fn name(self) -> &'static str {
        match self {
            Outcome::Finished => "finished",
            Outcome::Failed => "failed",
            Outcome::Stopped => "stopped",
            Outcome::Interrupted => "interrupted",
        }
    }

    fn from_name(s: &str) -> Outcome {
        match s {
            "finished" => Outcome::Finished,
            "failed" => Outcome::Failed,
            "stopped" => Outcome::Stopped,
            _ => Outcome::Interrupted,
        }
    }
}

/// The summary kept in `meta.json`, enough to list a run without reading it.
#[derive(Clone, Debug, PartialEq)]
pub struct Meta {
    pub id: String,
    pub workflow: String,
    pub mock: bool,
    pub unix: u64,
    pub outcome: Outcome,
    pub seconds: f64,
    pub llm_calls: u32,
    pub tool_calls: u32,
    pub tokens_in: u64,
    pub tokens_out: u64,
    /// The part of `tokens_in` the provider read from its prompt cache (0 for runs saved before it was recorded).
    pub tokens_cached: u64,
    /// The name of the profile the run used (a name only: never a value). Empty for runs saved before profiles.
    pub profile: String,
}

impl Meta {
    fn to_value(&self) -> Value {
        obj(vec![
            ("id", string(&self.id)),
            ("workflow", string(&self.workflow)),
            ("mock", Value::Bool(self.mock)),
            ("unix", num(self.unix as f64)),
            ("outcome", string(self.outcome.name())),
            ("seconds", num(self.seconds)),
            ("llm_calls", num(self.llm_calls)),
            ("tool_calls", num(self.tool_calls)),
            ("tokens_in", num(self.tokens_in as f64)),
            ("tokens_out", num(self.tokens_out as f64)),
            ("tokens_cached", num(self.tokens_cached as f64)),
            ("profile", string(&self.profile)),
        ])
    }

    fn from_value(v: &Value, id: &str) -> Meta {
        Meta {
            id: id.to_string(),
            workflow: v.s("workflow"),
            mock: v.b("mock"),
            unix: v.f("unix", 0.0) as u64,
            outcome: Outcome::from_name(&v.s("outcome")),
            seconds: v.f("seconds", 0.0),
            llm_calls: v.f("llm_calls", 0.0) as u32,
            tool_calls: v.f("tool_calls", 0.0) as u32,
            tokens_in: v.f("tokens_in", 0.0) as u64,
            tokens_out: v.f("tokens_out", 0.0) as u64,
            tokens_cached: v.f("tokens_cached", 0.0) as u64,
            profile: v.s("profile"),
        }
    }
}

/// One run on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Past {
    pub dir: PathBuf,
    pub meta: Meta,
    /// The input the run started with (scrubbed JSON); empty when none was recorded. The app takes it to work out
    /// `asked`.
    pub input: String,
    /// The request in that input, for the History row (only the app knows which key holds it); empty when `list` made
    /// this or there is none to show.
    pub asked: String,
}

/// The runs of a folder, newest first. A run without `meta.json` is listed as interrupted (its head tells
/// when it started).
pub fn list(runs: &Path) -> Vec<Past> {
    let mut out: Vec<Past> = run_dirs(runs)
        .into_iter()
        .map(|dir| {
            let id = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            let meta = crate::safefs::read_text(&dir.join(META_FILE)).ok().and_then(|t| json::parse(&t).ok()).map(|v| Meta::from_value(&v, &id)).unwrap_or_else(|| {
                let head = first_line(&dir.join(RUN_FILE)).and_then(|l| json::parse(&l).ok()).unwrap_or(Value::Null);
                Meta { id: id.clone(), workflow: head.s("workflow"), mock: head.b("mock"), unix: head.f("unix", 0.0) as u64, outcome: Outcome::Interrupted, seconds: 0.0, llm_calls: 0, tool_calls: 0, tokens_in: 0, tokens_out: 0, tokens_cached: 0, profile: String::new() }
            });
            let input = started_with(&dir.join(RUN_FILE));
            Past { dir, meta, input, asked: String::new() }
        })
        .collect();
    out.sort_by(|a, b| b.meta.unix.cmp(&a.meta.unix).then_with(|| b.meta.id.cmp(&a.meta.id)));
    out
}

/// Delete saved runs by id. Only folders `list` would show are touched (`run-…` with a run file), so an id can
/// never reach anything else. Returns how many were removed and the ids that could not be.
pub fn delete(runs: &Path, ids: &[String]) -> (usize, Vec<String>) {
    let known = run_dirs(runs);
    let mut gone = 0;
    let mut failed = Vec::new();
    for id in ids {
        match known.iter().find(|d| d.file_name().and_then(|n| n.to_str()) == Some(id.as_str())) {
            Some(d) if fs::remove_dir_all(d).is_ok() => gone += 1,
            _ => failed.push(id.clone()),
        }
    }
    (gone, failed)
}

/// The input a run file starts with: the one in its head, or, for a run that removes personal data (its head has
/// none), the cleaned one in the runner's `start` event. Only the first records are read.
fn started_with(path: &Path) -> String {
    use std::io::{BufRead, Read};
    if fs::metadata(path).map_or(true, |m| !m.is_file()) {
        return String::new();
    }
    let Ok(file) = fs::File::open(path) else { return String::new() };
    for line in std::io::BufReader::new(file.take(crate::safefs::MAX_TEXT)).lines().take(40) {
        let Some(record) = line.ok().and_then(|l| json::parse(&l).ok()) else { break };
        if record.s("k") == "head" && !record.s("input").is_empty() {
            return record.s("input");
        }
        let event = record.get("e").filter(|e| e.s("event") == "start");
        if let Some(input) = event.and_then(|e| e.get("input")) {
            return json::to_string(input);
        }
    }
    String::new()
}

/// The first line of a run file, without reading the rest.
fn first_line(path: &Path) -> Option<String> {
    use std::io::{BufRead, Read};
    fs::metadata(path).ok().filter(|m| m.is_file())?;
    let mut line = String::new();
    std::io::BufReader::new(fs::File::open(path).ok()?.take(crate::safefs::MAX_TEXT)).read_line(&mut line).ok()?;
    Some(line)
}

pub fn read_run(dir: &Path) -> Result<String, String> {
    // a recorder stops at 64 MB; the margin is for its last records
    crate::safefs::read_text_within(&dir.join(RUN_FILE), 80 << 20).map_err(|e| format!("couldn't read {}: {e}", dir.join(RUN_FILE).display()))
}

// ---- record builders (one place for the format) ---------------------------------------------------

pub fn rec_event(t: f64, e: &Value) -> Value {
    obj(vec![("k", string("ev")), ("t", num(t)), ("e", e.clone())])
}

pub fn rec_intro(title: &str, body: &str) -> Value {
    obj(vec![("k", string("intro")), ("title", string(title)), ("body", string(body))])
}

pub fn rec_summary(text: &str) -> Value {
    obj(vec![("k", string("summary")), ("text", string(text))])
}

pub fn rec_note(t: f64, kind: &str, title: &str, body: &str) -> Value {
    obj(vec![("k", string("note")), ("t", num(t)), ("kind", string(kind)), ("title", string(title)), ("body", string(body))])
}

pub fn rec_reply(t: f64) -> Value {
    obj(vec![("k", string("reply")), ("t", num(t))])
}

pub fn rec_stop(t: f64, why: &str) -> Value {
    obj(vec![("k", string("stop")), ("t", num(t)), ("why", string(why))])
}

pub fn rec_exit(t: f64, code: Option<i32>) -> Value {
    obj(vec![("k", string("exit")), ("t", num(t)), ("code", code.map_or(Value::Null, num))])
}

// ---- dates (UTC: no time-zone data without a dependency) -------------------------------------------

/// `(year, month, day, hour, minute, second)` of a Unix time, in UTC.
pub fn civil(unix: u64) -> (i64, u32, u32, u64, u64, u64) {
    let days = (unix / 86_400) as i64;
    let rem = unix % 86_400;
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, rem / 3600, rem % 3600 / 60, rem % 60)
}

/// `2026-12-19 14:03 UTC`
pub fn utc(unix: u64) -> String {
    let (y, m, d, hh, mm, _) = civil(unix);
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02} UTC")
}

/// `just now`, `5 min ago`, `3 h ago`, `2 d ago`, then the date.
pub fn age(now: u64, then: u64) -> String {
    let s = now.saturating_sub(then);
    match s {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86_399 => format!("{} h ago", s / 3600),
        86_400..=1_209_599 => format!("{} d ago", s / 86_400),
        _ => utc(then).split(' ').next().unwrap_or("").to_string(),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A fresh empty folder under the system temp dir.
    pub fn temp(name: &str) -> PathBuf {
        let d = crate::safefs::test_dir().join(format!("{name}-{}", unix_now() % 100_000));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn dates_read_naturally() {
        assert_eq!(utc(0), "1970-01-01 00:00 UTC");
        assert_eq!(utc(1_766_153_000), "2025-12-19 14:03 UTC");
        assert_eq!(utc(1_709_164_800), "2024-02-29 00:00 UTC", "leap day");
        assert_eq!(age(1000, 990), "just now");
        assert_eq!(age(1000, 700), "5 min ago");
        assert_eq!(age(100_000, 100_000 - 7300), "2 h ago");
        assert_eq!(age(1_766_153_000, 1_766_153_000 - 3 * 86_400), "3 d ago");
        assert_eq!(age(1_766_153_000, 1_709_164_800), "2024-02-29");
    }

    #[test]
    fn a_project_keeps_the_history_folder_it_has() {
        let base = temp("hist-names");
        fs::create_dir_all(base.join(".relay")).unwrap();
        let dir = || runs_dir(Some(&base), true).unwrap();
        assert_eq!(dir(), base.join(".graphelier/runs"), "an old folder without runs is not used");
        fs::create_dir_all(base.join(".relay/runs")).unwrap();
        assert_eq!(dir(), base.join(".relay/runs"));
        // both names keep themselves out of git and are owner-only
        for name in [".relay", ".graphelier"] {
            Recorder::start(&base.join(name).join("runs"), "Demo", true, "{}").unwrap();
            assert!(fs::read_to_string(base.join(name).join(".gitignore")).unwrap().ends_with("*\n"), "{name}");
        }
        assert_eq!(dir(), base.join(".graphelier/runs"), "both have runs: the new one");
        #[cfg(unix)]
        for name in [".relay", ".graphelier"] {
            let base = temp(&format!("hist-link{name}"));
            fs::create_dir_all(base.join("elsewhere/runs")).unwrap();
            std::os::unix::fs::symlink(base.join("elsewhere"), base.join(name)).unwrap();
            let got = Recorder::start(&runs_dir(Some(&base), true).unwrap(), "Demo", true, "{}");
            assert!(got.is_err_and(|e| e.contains("is a link")), "{name}: a link is never followed");
        }
    }

    #[test]
    fn deleting_runs_removes_only_the_named_run_folders() {
        let base = temp("hist-del");
        let runs = base.join(".relay").join("runs");
        let a = Recorder::start(&runs, "Demo", true, "{}").unwrap();
        let b = Recorder::start(&runs, "Demo", true, "{}").unwrap();
        let c = Recorder::start(&runs, "Demo", true, "{}").unwrap();
        fs::write(base.join("keep.txt"), "x").unwrap();
        fs::create_dir_all(runs.join("notes")).unwrap();
        let ids = vec![a.id.clone(), c.id.clone(), "../../keep.txt".to_string(), "notes".to_string(), "run-missing".to_string()];
        let (gone, failed) = delete(&runs, &ids);
        assert_eq!(gone, 2);
        assert_eq!(failed, vec!["../../keep.txt".to_string(), "notes".to_string(), "run-missing".to_string()]);
        let left: Vec<String> = list(&runs).into_iter().map(|p| p.meta.id).collect();
        assert_eq!(left, vec![b.id.clone()]);
        assert!(base.join("keep.txt").is_file() && runs.join("notes").is_dir(), "nothing else is touched");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_recording_past_its_size_keeps_every_record_with_long_texts_cut() {
        let base = temp("hist-big");
        let mut r = Recorder::start(&base.join(".relay").join("runs"), "Big", true, "{}").unwrap();
        let big = "x".repeat(1 << 20);
        for i in 0..70 {
            r.write(&rec_event(i as f64, &json::parse(&format!(r#"{{"event":"tool_end","n":{i},"output":"{big}"}}"#)).unwrap()));
        }
        assert!(r.truncated);
        let text = std::fs::read_to_string(r.dir.join(RUN_FILE)).unwrap();
        assert_eq!(text.lines().count(), 71, "no record is lost");
        assert!(text.len() as u64 <= HARD_BYTES);
        let last = json::parse(text.lines().last().unwrap()).unwrap();
        assert_eq!(last.get("e").map(|e| e.s("output").chars().count()), Some(CUT_CHARS + 1));
        assert!(read_run(&r.dir).is_ok(), "the file can still be read");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_recording_lists_with_its_summary_and_an_unfinished_one_is_interrupted() {
        let base = temp("hist");
        let runs = base.join(".relay").join("runs");
        let mut a = Recorder::start(&runs, "Demo", true, "{}").unwrap();
        a.write(&rec_event(0.5, &json::parse(r#"{"event":"start","graph":"app"}"#).unwrap()));
        a.write_meta(&Meta { id: a.id.clone(), workflow: "Demo".into(), mock: true, unix: 1000, outcome: Outcome::Finished, seconds: 4.5, llm_calls: 2, tool_calls: 1, tokens_in: 900, tokens_out: 100, tokens_cached: 0, profile: "Work".into() });
        let b = Recorder::start(&runs, "Demo", false, "{}").unwrap();
        assert!(base.join(".relay").join(".gitignore").is_file(), "the hidden folder ignores itself");
        assert_ne!(a.id, b.id, "two runs in one second get different folders");
        let l = list(&runs);
        assert_eq!(l.len(), 2);
        let done = l.iter().find(|p| p.meta.id == a.id).unwrap();
        assert_eq!((done.meta.outcome, done.meta.llm_calls, done.meta.tokens_in), (Outcome::Finished, 2, 900));
        assert_eq!(done.meta.profile, "Work", "the profile's name is kept with the run");
        let open = l.iter().find(|p| p.meta.id == b.id).unwrap();
        assert_eq!((open.meta.outcome, open.meta.mock), (Outcome::Interrupted, false));
        let text = read_run(&a.dir).unwrap();
        assert_eq!(text.lines().count(), 2, "head and one event");
        assert!(text.lines().all(|l| json::parse(l).is_ok()));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn only_the_newest_runs_are_kept_and_foreign_folders_are_left_alone() {
        let base = temp("prune");
        let runs = base.join("runs");
        fs::create_dir_all(runs.join("keep-me")).unwrap();
        fs::write(runs.join("keep-me").join("notes.txt"), "mine").unwrap();
        for i in 0..5 {
            let d = runs.join(format!("run-{}", 100 + i));
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join(RUN_FILE), "").unwrap();
        }
        prune(&runs, 2);
        let mut left: Vec<String> = run_dirs(&runs).iter().map(|d| d.file_name().unwrap().to_string_lossy().to_string()).collect();
        left.sort();
        assert_eq!(left, ["run-103", "run-104"]);
        assert!(runs.join("keep-me").join("notes.txt").is_file());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_failed_start_reports_why_instead_of_panicking() {
        let base = temp("nodir");
        let blocker = base.join("file");
        fs::write(&blocker, "x").unwrap();
        assert!(Recorder::start(&blocker.join("runs"), "x", true, "{}").is_err());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_listed_run_tells_what_it_started_with() {
        let base = crate::safefs::test_dir().join("history-input");
        let runs = base.join(".relay").join("runs");
        Recorder::start(&runs, "Demo", true, "{\"request\": \"add a flag\"}").unwrap();
        assert!(list(&runs)[0].input.contains("add a flag"));
        // with personal data to remove, the head has none and the runner's `start` event has the cleaned one
        let cleaned = base.join("cleaned").join(".relay").join("runs");
        let mut r = Recorder::start(&cleaned, "Demo", true, "").unwrap();
        r.write(&rec_intro("Run started", "x"));
        r.write(&rec_event(0.0, &json::parse(r#"{"event":"start","input":{"request":"mail [email]"}}"#).unwrap()));
        assert!(list(&cleaned)[0].input.contains("mail [email]"));
    }
}
