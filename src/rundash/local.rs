//! The saved runs of the workflow in front (`<project>/.graphelier/runs`, see `history.rs`) as a source. The run that is
//! going on right now is not listed here: the viewer builds its report straight from the tab (`report::from_run`).

use std::path::PathBuf;

use super::report::{self, RunReport, Status};
use super::source::{RunEntry, RunSource};
use crate::history::{self, Outcome};
use crate::runview::RunState;

pub struct LocalSource {
    pub dir: Option<PathBuf>,
    pub workflow: String,
}

fn status_of(o: Outcome) -> Status {
    match o {
        Outcome::Finished => Status::Completed,
        Outcome::Failed | Outcome::Interrupted => Status::Failed,
        Outcome::Stopped => Status::Stopped,
    }
}

impl RunSource for LocalSource {
    fn id(&self) -> &'static str {
        "local"
    }

    fn name(&self) -> String {
        "Saved runs".to_string()
    }

    fn status(&self) -> super::source::SourceStatus {
        match self.dir {
            Some(_) => super::source::SourceStatus::Ready,
            None => super::source::SourceStatus::Needs("Saved runs need a place to live: save the workflow first.".to_string()),
        }
    }

    fn list(&self, _q: &super::source::Query) -> Result<Vec<RunEntry>, String> {
        let Some(dir) = &self.dir else { return Ok(vec![]) };
        Ok(history::list(dir)
            .into_iter()
            .map(|p| {
                let m = p.meta;
                let mut detail = format!("{} · {}", m.outcome.name(), report::dur(m.seconds));
                if m.mock {
                    detail.push_str(" · mock");
                }
                RunEntry { id: m.id.clone(), label: history::utc(m.unix), detail, unix: m.unix, status: status_of(m.outcome) }
            })
            .collect())
    }

    fn load(&self, id: &str) -> Result<RunReport, String> {
        let dir = self.dir.as_ref().ok_or("This workflow has no saved runs yet.")?;
        // The id is a folder name `history::list` showed; never let it point elsewhere.
        if !id.starts_with("run-") || id.contains(['/', '\\']) || id.contains("..") {
            return Err(format!("'{id}' is not a saved run"));
        }
        let run_dir = dir.join(id);
        let meta = history::list(dir).into_iter().find(|p| p.meta.id == id).map(|p| p.meta);
        let unix = meta.as_ref().map(|m| m.unix);
        // Workflow files in one folder share its history: a run goes by the name of the workflow it ran.
        let workflow = meta.map(|m| m.workflow).filter(|w| !w.is_empty()).unwrap_or_else(|| self.workflow.clone());
        let text = history::read_run(&run_dir)?;
        let run = RunState::replay(&text)?;
        Ok(report::from_run(&run, id, "local", &workflow, unix, 0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_runs_are_listed_and_loaded_and_a_bad_id_is_refused() {
        let runs = history::tests::temp("rundash-local");
        let mut rec = history::Recorder::start(&runs, "wf", true, r#"{"task":"Do it"}"#).expect("starts");
        rec.write(&history::rec_event(0.5, &crate::json::parse(r#"{"event":"node_start","node":"a"}"#).expect("json")));
        rec.write(&history::rec_event(1.5, &crate::json::parse(r#"{"event":"node_end","node":"a"}"#).expect("json")));
        rec.write(&history::rec_event(2.0, &crate::json::parse(r#"{"event":"done","state":{}}"#).expect("json")));
        let id = rec.id.clone();
        rec.write_meta(&history::Meta { id: id.clone(), workflow: "wf".into(), mock: true, unix: rec.unix, outcome: Outcome::Finished, seconds: 2.0, llm_calls: 0, tool_calls: 0, tokens_in: 0, tokens_out: 0, tokens_cached: 0, profile: String::new() });

        let src = LocalSource { dir: Some(runs.clone()), workflow: "wf".into() };
        let list = src.list(&Default::default()).expect("lists");
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].id.as_str(), list[0].status), (id.as_str(), Status::Completed));
        let r = src.load(&id).expect("loads");
        assert_eq!((r.title.as_str(), r.status, r.passes.len()), ("Do it", Status::Completed, 1));
        let beside = LocalSource { dir: Some(runs.clone()), workflow: "another file of the folder".into() };
        assert_eq!(beside.load(&id).expect("loads").workflow, "wf", "a run keeps the name of its own workflow");
        assert!(src.load("../etc").is_err());
        assert!(src.load("run-1/../../x").is_err());
        assert!(LocalSource { dir: None, workflow: String::new() }.list(&Default::default()).expect("empty").is_empty());
        let _ = std::fs::remove_dir_all(&runs);
    }
}
