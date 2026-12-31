//! The example workflows built into the binary. When the recent list has nothing to offer (a first start, or every
//! entry forgotten or gone), they are written beside the settings and listed there, so there is something to open.

use std::path::{Path, PathBuf};

use crate::app::App;
use crate::safefs;

/// One example: what the recent list names, and its files. The last file is the one that says the example is there,
/// so a write that stopped half way is done again.
struct Example {
    open: &'static str,
    files: &'static [(&'static str, &'static str)],
}

macro_rules! file {
    ($path:literal) => {
        ($path, include_str!(concat!("../workflows/", $path)))
    };
}

/// In the order the recent list shows them.
const EXAMPLES: [Example; 2] = [
    Example { open: "dev_pipeline.relay.json", files: &[file!("AGENTS.md"), file!("dev_pipeline.relay.json")] },
    Example {
        open: "WeatherHelper",
        files: &[
            file!("WeatherHelper/prompts/travel_planner.system.md"),
            file!("WeatherHelper/tools/get_weather.py"),
            file!("WeatherHelper/tools/get_weather.description.md"),
            file!("WeatherHelper/graphelier.layout.json"),
            file!("WeatherHelper/graphelier.workflow.schema.json"),
            file!("WeatherHelper/graphelier.workflow.json"),
        ],
    },
];

/// Write one example under `dir` unless it is already there: a copy the user has changed is never written over.
fn install(dir: &Path, example: &Example) -> std::io::Result<PathBuf> {
    let there = example.files.last().is_some_and(|(name, _)| dir.join(name).exists());
    if !there {
        for (name, text) in example.files {
            let path = dir.join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            safefs::write_atomic(&path, text.as_bytes(), None)?;
        }
    }
    Ok(dir.join(example.open))
}

/// The one the first screen offers: a single agent with a tool.
const FIRST: usize = 1;

impl App {
    /// Writes the example the first screen offers, unless it is there already, and opens it.
    pub fn open_example(&mut self, now: f64) {
        match crate::config::config_dir() {
            Some(dir) => self.open_example_in(&dir.join("examples"), now),
            None => self.show_toast("There is no settings folder to keep the example in", now),
        }
    }

    fn open_example_in(&mut self, dir: &Path, now: f64) {
        match install(dir, &EXAMPLES[FIRST]) {
            Ok(path) => self.request_import(std::fs::canonicalize(&path).unwrap_or(path), now),
            Err(e) => self.show_toast(format!("Couldn't write the example workflow: {e}"), now),
        }
    }

    /// Puts the examples in the recent list when it has nothing that can be opened. Without a settings folder there
    /// is nowhere to keep them.
    pub fn offer_examples(&mut self, now: f64) {
        if let Some(dir) = crate::config::config_dir() {
            self.offer_examples_in(&dir.join("examples"), now);
        }
    }

    fn offer_examples_in(&mut self, dir: &Path, now: f64) {
        if self.config.projects.iter().any(|p| Path::new(p).exists()) {
            return;
        }
        let mut added = false;
        // Backwards, because each one goes to the front of the list.
        for example in EXAMPLES.iter().rev() {
            match install(dir, example) {
                Ok(path) => {
                    let path = std::fs::canonicalize(&path).unwrap_or(path);
                    added |= self.config.remember_project(&path.display().to_string());
                }
                Err(e) => self.show_toast(format!("Couldn't write the example workflows: {e}"), now),
            }
        }
        if added {
            self.save_config(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(what: &str) -> PathBuf {
        let dir = crate::safefs::test_dir().join(format!("examples-{what}"));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn an_empty_recent_list_gets_the_examples_and_they_open() {
        let dir = scratch("empty");
        let mut app = App::new();
        app.config.projects = vec![dir.join("gone").display().to_string()];
        app.offer_examples_in(&dir, 1.0);
        let names: Vec<&str> = app.config.projects.iter().filter_map(|p| Path::new(p).file_name()?.to_str()).collect();
        assert_eq!(names, ["dev_pipeline.relay.json", "WeatherHelper", "gone"]);
        for path in app.config.projects.clone().iter().take(2) {
            app.open_error = None;
            app.import_file(Path::new(path), 2.0);
            assert!(app.open_error.is_none(), "{path}: {:?}", app.open_error);
            // a run stops without the shared instructions file a workflow names
            let shared = app.graph.settings.shared_prompt_file.clone();
            let folder = if Path::new(path).is_dir() { Path::new(path) } else { Path::new(path).parent().unwrap() };
            assert!(shared.is_empty() || folder.join(&shared).is_file(), "{path}: {shared} did not come with the example");
        }
        assert_eq!(app.workflow_name, "Weather based Travel Planner");
        // the agent can call the tool; its code is the body of the function and its description comes from its own file
        let tool = app.graph.tools.iter().find(|t| t.name == "get_weather").expect("the weather tool");
        assert!(tool.code.starts_with("import json") && tool.description.starts_with("Daily weather"), "{}: {}", tool.description, tool.code);
        let module = crate::export::langgraph_python(&app.graph, &app.workflow_name);
        assert!(module.contains("def get_weather(place: str, start_date: str, end_date: str) -> str:"), "{module}");
        assert!(app.graph.nodes.iter().any(|n| n.cfg.tools == ["get_weather"]), "attached to the agent");
        assert!(app.doc_count() >= 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_first_screen_opens_an_example_in_place_of_the_untouched_workflow() {
        let dir = scratch("first");
        let mut app = App::new();
        assert!(app.untouched());
        app.open_example_in(&dir, 1.0);
        assert!(app.open_error.is_none(), "{:?}", app.open_error);
        assert_eq!((app.doc_count(), app.workflow_name.as_str()), (1, "Weather based Travel Planner"));
        assert!(!app.untouched());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_list_with_something_in_it_is_left_alone() {
        let dir = scratch("kept");
        let mine = scratch("mine");
        std::fs::create_dir_all(&mine).unwrap();
        let mut app = App::new();
        app.config.projects = vec![mine.display().to_string()];
        app.offer_examples_in(&dir, 1.0);
        assert_eq!(app.config.projects, [mine.display().to_string()]);
        assert!(!dir.exists(), "nothing is written");
        let _ = std::fs::remove_dir_all(&mine);
    }

    #[test]
    fn an_edited_example_is_not_written_over() {
        let dir = scratch("edited");
        let mut app = App::new();
        app.offer_examples_in(&dir, 1.0);
        let prompt = dir.join("WeatherHelper/prompts/travel_planner.system.md");
        std::fs::write(&prompt, "mine").unwrap();
        app.config.projects.clear();
        app.offer_examples_in(&dir, 2.0);
        assert_eq!(app.config.projects.len(), 2);
        assert_eq!(std::fs::read_to_string(&prompt).unwrap(), "mine");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
