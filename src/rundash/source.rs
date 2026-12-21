//! Where the Run viewer gets runs from. A source lists runs and turns one of them into a `RunReport`; the viewer
//! knows only this interface, so Langfuse or a custom observability tool is one more implementation, not a change
//! to the screen. Calls may take a while (disk, network), so they run on a worker thread (`Worker`) and the answer
//! comes back over a channel.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use super::report::{RunReport, Status};

/// What the list may be limited by. A source says in `Caps` which of these it honours.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    /// Only runs from this time on (Unix seconds).
    pub from_unix: Option<u64>,
    /// Only runs of this workflow.
    pub workflow: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Caps {
    /// `Query::from_unix` is honoured (the viewer offers a time range).
    pub range: bool,
    /// `Query::workflow` is honoured (the viewer offers "All traces").
    pub workflow_filter: bool,
}

/// One row of the run picker.
#[derive(Clone, Debug, PartialEq)]
pub struct RunEntry {
    pub id: String,
    /// The main text: when it ran.
    pub label: String,
    /// The small text: outcome, time, size.
    pub detail: String,
    pub unix: u64,
    pub status: Status,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SourceStatus {
    Ready,
    /// It cannot be used yet; the text says what is missing.
    Needs(String),
}

pub trait RunSource: Send + Sync {
    /// A stable id, kept in `RunReport::source`.
    fn id(&self) -> &'static str;
    /// The name in the viewer.
    fn name(&self) -> String;
    fn status(&self) -> SourceStatus {
        SourceStatus::Ready
    }
    fn caps(&self) -> Caps {
        Caps::default()
    }
    /// Newest first.
    fn list(&self, q: &Query) -> Result<Vec<RunEntry>, String>;
    fn load(&self, id: &str) -> Result<RunReport, String>;
    /// A web address for the same run in the tool it came from.
    fn link(&self, _id: &str) -> Option<String> {
        None
    }
}

/// An answer from the worker. `seq` says which request it belongs to; the viewer drops answers to older ones.
pub enum Reply {
    List { seq: u64, source: usize, result: Result<Vec<RunEntry>, String> },
    Report { seq: u64, source: usize, id: String, result: Result<Box<RunReport>, String> },
}

pub struct Worker {
    tx: Sender<Reply>,
    pub rx: Receiver<Reply>,
    pub seq: u64,
}

impl Default for Worker {
    fn default() -> Self {
        let (tx, rx) = channel();
        Worker { tx, rx, seq: 0 }
    }
}

impl Worker {
    /// Ask a source for its list. Returns the request number.
    pub fn list(&mut self, source: usize, s: Arc<dyn RunSource>, q: Query) -> u64 {
        self.seq += 1;
        let (seq, tx) = (self.seq, self.tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Reply::List { seq, source, result: s.list(&q) });
        });
        seq
    }

    /// Ask a source for one run.
    pub fn load(&mut self, source: usize, s: Arc<dyn RunSource>, id: String) -> u64 {
        self.seq += 1;
        let (seq, tx) = (self.seq, self.tx.clone());
        std::thread::spawn(move || {
            let result = s.load(&id).map(|mut r| {
                r.link = r.link.take().or_else(|| s.link(&id));
                Box::new(r)
            });
            let _ = tx.send(Reply::Report { seq, source, id, result });
        });
        seq
    }
}
