//! The standalone runtime that ships inside every project folder (`runner/graphelier_run.py`, see `tools/graphelier_run.py`)
//! and the files that go with it. The Python file is embedded here and copied as is, so a folder always carries the
//! runtime that matches the Graphelier that wrote it; `RUNTIME_VERSION` inside it must equal `projectdir::RUNTIME`
//! (a test checks that).

use crate::model::{Graph, Kind};
use crate::projectdir::Files;

pub const GRAPHELIER_RUN_PY: &str = include_str!("../tools/graphelier_run.py");
/// The shared package list (`tools/requirements.txt`). The app's virtual environment installs it, and every exported
/// project starts from it. Add a package here to include it in both.
pub const DEFAULT_REQUIREMENTS: &str = include_str!("../tools/requirements.txt");
/// The runner of a new folder (`brand::WRITE`), for the tests.
#[cfg(test)]
pub const RUNNER_FILE: &str = "runner/graphelier_run.py";
pub const REQUIREMENTS_FILE: &str = "runner/requirements.txt";

/// The runtime version a `graphelier_run.py` text declares (`RUNTIME_VERSION = N`).
pub fn version_in(text: &str) -> Option<u32> {
    text.lines().find_map(|l| {
        let rest = l.strip_prefix("RUNTIME_VERSION")?.trim_start().strip_prefix('=')?.trim_start();
        rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
    })
}

/// The runtime version written in the embedded file.
pub fn embedded_version() -> Option<u32> {
    GRAPHELIER_RUN_PY.lines().find_map(|l| l.strip_prefix("RUNTIME_VERSION = ")).and_then(|v| v.split_whitespace().next()).and_then(|v| v.parse().ok())
}

/// The LangChain package for a `provider:model` prefix.
pub fn provider_package(provider: &str) -> Option<&'static str> {
    Some(match provider.trim().to_lowercase().as_str() {
        "anthropic" => "langchain-anthropic",
        "openai" | "azure_openai" => "langchain-openai",
        "groq" => "langchain-groq",
        "google_genai" | "google-genai" => "langchain-google-genai",
        "mistralai" => "langchain-mistralai",
        "cohere" => "langchain-cohere",
        "fireworks" => "langchain-fireworks",
        "together" => "langchain-together",
        "ollama" => "langchain-ollama",
        _ => return None,
    })
}

/// The workflows `g`'s subgraph nodes run, theirs too, each project once (so a cycle ends), and the paths that could
/// not be read.
pub fn subgraphs(g: &Graph) -> (Vec<Graph>, Vec<String>) {
    let mut seen: Vec<std::path::PathBuf> = g.base_dir.iter().filter_map(|b| b.canonicalize().ok()).collect();
    let (mut children, mut unread): (Vec<Graph>, Vec<String>) = (vec![], vec![]);
    let mut next = 0; // index into `children` of the next graph to look into
    loop {
        let from = match next {
            0 => g,
            i => match children.get(i - 1) {
                Some(c) => c,
                None => break,
            },
        };
        let paths: Vec<(String, std::path::PathBuf)> = from
            .nodes
            .iter()
            .filter(|n| n.kind == Kind::Subgraph && !n.cfg.subgraph.trim().is_empty())
            .map(|n| (n.cfg.subgraph.trim().to_string(), crate::model::subgraph_dir(from.base_dir.as_deref(), &n.cfg.subgraph)))
            .collect();
        for (rel, dir) in paths {
            let canon = dir.canonicalize().unwrap_or(dir);
            if seen.contains(&canon) {
                continue;
            }
            match crate::nodegen::read_subgraph(&canon) {
                Ok((child, _)) => children.push(child),
                Err(_) => unread.push(rel),
            }
            seen.push(canon);
        }
        next += 1;
    }
    (children, unread)
}

/// Every model these workflows name: agents, model nodes, LLM routers and agents' fallbacks. An agent without fallbacks
/// of its own takes `shared_fallbacks` (the value of `LLM_FALLBACK_MODELS`, comma separated).
pub fn model_specs(graphs: &[&Graph], shared_fallbacks: &str) -> Vec<String> {
    let mut out = vec![];
    for g in graphs {
        for n in &g.nodes {
            match n.kind {
                Kind::Agent | Kind::Model => out.push(g.model_of(&n.cfg.model).to_string()),
                Kind::Conditional if n.cfg.llm_router => out.push(g.model_of(&n.cfg.router_model).to_string()),
                _ => {}
            }
            if n.kind == Kind::Agent {
                let own: Vec<&str> = n.cfg.fallback_models.iter().map(|m| m.trim()).filter(|m| !m.is_empty()).collect();
                let used = if own.is_empty() { shared_fallbacks.split(',').map(str::trim).filter(|m| !m.is_empty()).collect() } else { own };
                out.extend(used.into_iter().map(str::to_string));
            }
        }
    }
    out
}

/// `runner/requirements.txt`: the default list (`DEFAULT_REQUIREMENTS`), then the provider packages of the models the
/// workflow and its subgraphs name (fallbacks included) that the default list does not already have. A model that comes
/// from a variable without a fallback can't be known here; the file says so.
pub fn requirements(g: &Graph) -> String {
    let mut packages: Vec<&'static str> = vec![];
    let mut unknown: Vec<String> = vec![];
    let (children, unread) = subgraphs(g);
    let graphs: Vec<&Graph> = std::iter::once(g).chain(&children).collect();
    // a run takes the variable from the outer workflow's table, for its subgraphs too
    let shared = g.env.iter().find(|v| v.name.trim() == "LLM_FALLBACK_MODELS" && !v.secret).map_or("", |v| v.value.as_str());
    let specs = model_specs(&graphs, shared);
    if graphs.iter().any(|g| g.nodes.iter().any(|n| n.kind.takes_tools() && n.cfg.tools.iter().any(|t| crate::mcp::server_of(t).is_some()))) {
        packages.push("langchain-mcp-adapters");
    }
    for spec in specs {
        let model = match crate::env::model_var(&spec) {
            Some((_, Some(fallback))) => fallback,
            Some((var, None)) => {
                if !unknown.iter().any(|u| u == var) {
                    unknown.push(var.to_string());
                }
                continue;
            }
            None => spec.trim(),
        };
        if let Some(p) = model.split_once(':').and_then(|(provider, _)| provider_package(provider)) {
            if !packages.contains(&p) && !default_has(p) {
                packages.push(p);
            }
        }
    }
    packages.sort_unstable();
    let mut out = String::new();
    out.push_str(DEFAULT_REQUIREMENTS.trim_end_matches(['\n', '\r']));
    out.push('\n');
    for p in packages {
        out.push_str(p);
        out.push('\n');
    }
    out.push_str("# For a Postgres CHECKPOINT_URL also add: langgraph-checkpoint-postgres and psycopg[binary]\n");
    if g.env.iter().any(|v| v.name.trim() == "LANGFUSE_PUBLIC_KEY") && !default_has("langfuse") {
        out.push_str("langfuse\n");
    }
    // the highest of the lower bounds each workflow asks for (they read "0.<sum of revisions>.0")
    let minor = |v: &String| v.split('.').nth(1).and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
    if let Some(v) = graphs.iter().filter_map(|g| crate::toolpkg::needed_version(g)).max_by_key(minor) {
        if !default_has(crate::toolpkg::DIST) {
            out.push_str(&format!("# Package mode: tools from the tool library come from this package (build it in Graphelier: Settings > Tool library, then publish it).\n{}>={v}\n", crate::toolpkg::DIST));
        }
    }
    for path in unread {
        out.push_str(&format!("# The subgraph project \"{}\" could not be read: add the packages it needs here.\n", path.replace(['\n', '\r'], " ")));
    }
    for var in unknown {
        out.push_str(&format!("# {var} chooses the model at run time: add the langchain-<provider> package for it here.\n"));
    }
    out
}

/// Whether the default list already names `package` (`langchain_openai` and `langchain-openai` are the same).
fn default_has(package: &str) -> bool {
    let want = crate::venv::package_name(package);
    DEFAULT_REQUIREMENTS.lines().any(|l| crate::venv::package_name(l) == want && want.is_some())
}

/// The files that make a project folder runnable on its own: the runtime and its requirements.
pub fn runner_files(g: &Graph, names: &crate::brand::Names) -> Files {
    Files::from([(names.runner.to_string(), GRAPHELIER_RUN_PY.to_string()), (REQUIREMENTS_FILE.to_string(), requirements(g))])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::EnvVar;
    use crate::json::{self, Value};
    use crate::model::{Edge, EdgeKind, NodeCfg};
    use crate::projectdir;
    use crate::project;
    use egui::pos2;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// A `python3` with LangGraph and LangChain, or `None` (the tests that need one are skipped).
    fn python() -> Option<String> {
        Command::new("python3").args(["-c", "import langgraph, langchain"]).output().ok().filter(|o| o.status.success()).map(|_| "python3".into())
    }

    fn scratch(tag: &str) -> PathBuf {
        let p = crate::safefs::test_dir().join(format!("runtime-{tag}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    /// Write `g` as a runnable folder.
    fn folder(g: &Graph, tag: &str) -> PathBuf {
        let dir = scratch(tag);
        let mut files = projectdir::to_files(g, "Test flow", "").unwrap();
        files.extend(runner_files(g, crate::brand::WRITE));
        projectdir::write_dir(&dir, &files, &Default::default()).unwrap();
        dir
    }

    struct Out {
        code: i32,
        stdout: String,
        stderr: String,
    }

    fn run(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Out {
        let mut c = Command::new("python3");
        // the first argument is the command; the workflow file always follows it
        c.arg(dir.join(RUNNER_FILE)).arg(args[0]).arg(dir.join(projectdir::MANIFEST)).args(&args[1..]).current_dir(dir).env_remove("GITHUB_STEP_SUMMARY").env_remove("GITHUB_ACTIONS");
        for (k, v) in env {
            c.env(k, v);
        }
        let o = c.output().unwrap();
        Out { code: o.status.code().unwrap_or(-1), stdout: String::from_utf8_lossy(&o.stdout).into_owned(), stderr: String::from_utf8_lossy(&o.stderr).into_owned() }
    }

    /// Start -> a tool node with `code` -> End.
    fn one_tool(code: &str) -> Graph {
        let mut g = Graph::default();
        let s = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let t = g.add_node(Kind::Tool, pos2(0.0, 100.0));
        let e = g.add_node(Kind::End, pos2(0.0, 200.0));
        g.node_mut(t).unwrap().name = "Boom".into();
        g.node_mut(t).unwrap().ident = "boom".into();
        g.node_mut(t).unwrap().cfg.code = code.into();
        g.state_fields.push(("note".into(), "str".into()));
        for (a, b) in [(s, t), (t, e)] {
            g.edges.push(Edge { from: a, port: 0, to: b, to_port: 0, kind: EdgeKind::Static });
        }
        g
    }

    /// Start -> an agent that has the library tool `shout` -> End, with the tool copied in from a library.
    fn packaged_agent(package_mode: bool) -> (Graph, crate::toollib::Library) {
        let mut lib = crate::toollib::Library::load(vec![]);
        let def = crate::model::ToolDef { name: "shout".into(), description: "Upper-case it".into(), params: "x: str".into(), returns: "str".into(), code: "return x.upper()".into(), origin: None,
        ..Default::default()
    };
        lib.save("shout", &def, &[], 1).unwrap();
        let mut g = Graph::default();
        let s = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let a = g.add_node(Kind::Agent, pos2(0.0, 100.0));
        let e = g.add_node(Kind::End, pos2(0.0, 200.0));
        g.node_mut(a).unwrap().cfg.tools = vec!["shout".into()];
        g.tools.push(lib.get("shout").unwrap().snapshot());
        g.settings.package_tools = package_mode;
        for (x, y) in [(s, a), (a, e)] {
            g.edges.push(Edge { from: x, port: 0, to: y, to_port: 0, kind: EdgeKind::Static });
        }
        (g, lib)
    }

    #[test]
    fn package_mode_imports_library_tools_in_the_runtime_and_the_generated_module() {
        let (mut g, lib) = packaged_agent(true);
        // requirements pin the package; the generated module imports instead of defining
        assert!(requirements(&g).contains("graphelier-tools>=0.1.0"), "{}", requirements(&g));
        let py = crate::export::langgraph_python(&g, "Packaged");
        assert!(py.contains("from graphelier_tools import shout") && !py.contains("def shout(") && py.contains("tools=[shout]") && py.contains("pip install \"graphelier-tools>=0.1.0\""), "{py}");
        g.settings.package_tools = false;
        assert!(!requirements(&g).contains("graphelier-tools"));
        let py = crate::export::langgraph_python(&g, "Embedded");
        assert!(py.contains("def shout(") && !py.contains("graphelier_tools"), "{py}");
        // the runtime follows the same rule
        if python().is_none() {
            return;
        }
        g.settings.package_tools = true;
        let dir = folder(&g, "package");
        assert!(std::fs::read_to_string(dir.join(projectdir::MANIFEST)).unwrap().contains("\"tool_source\": \"package\""));
        let without = run(&dir, &["run", "--mock", "--quiet"], &[("PYTHONPATH", "")]);
        assert_eq!(without.code, 2, "{}\n{}", without.stdout, without.stderr);
        assert!(without.stderr.contains("graphelier_tools") && without.stderr.contains("shout"), "{}", without.stderr);
        let pkg = scratch("pkgdir");
        crate::toolpkg::write(&pkg, &crate::toolpkg::files(&lib.tools)).unwrap();
        let with = run(&dir, &["run", "--mock", "--quiet"], &[("PYTHONPATH", pkg.to_str().unwrap())]);
        assert_eq!(with.code, 0, "{}\n{}", with.stdout, with.stderr);
        // Embed mode needs no package
        g.settings.package_tools = false;
        let dir2 = folder(&g, "embedded");
        let embedded = run(&dir2, &["run", "--mock", "--quiet"], &[("PYTHONPATH", "")]);
        assert_eq!(embedded.code, 0, "{}\n{}", embedded.stdout, embedded.stderr);
        // a package that is another revision than the copy: the run goes on and says so
        let mut newer = crate::toollib::Library::load(vec![]);
        newer.save("shout", &lib.get("shout").unwrap().def, &[], 1).unwrap();
        let def = newer.get("shout").unwrap().def.clone();
        newer.save("shout", &def, &[], 2).unwrap();
        crate::toolpkg::write(&pkg, &crate::toolpkg::files(&newer.tools)).unwrap();
        let drift = run(&dir, &["run", "--mock", "--quiet"], &[("PYTHONPATH", pkg.to_str().unwrap())]);
        assert_eq!(drift.code, 0, "{}", drift.stderr);
        assert!(drift.stderr.contains("revision 2") && drift.stderr.contains("revision 1"), "{}", drift.stderr);
    }

    /// A Python step publishes progress with `get_stream_writer()` (LangGraph's `custom` stream mode): the runtime's
    /// `run` logs it and `--events` keeps the value; the generated module imports the writer and streams the same data.
    #[test]
    fn a_node_can_publish_custom_events_in_the_runtime_and_the_generated_module() {
        if python().is_none() {
            return;
        }
        let mut g = Graph::default();
        let s = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let t = g.add_node(Kind::Tool, pos2(0.0, 100.0));
        let e = g.add_node(Kind::End, pos2(0.0, 200.0));
        if let Some(n) = g.node_mut(t) {
            n.ident = "crawl".into();
            n.name = "Crawl".into();
            n.cfg.code = "write = get_stream_writer()\nwrite({\"page\": 1, \"of\": 2})\nwrite(\"half way\")\nreturn {}".into();
        }
        assert!(g.connect(s, 0, t, 0) && g.connect(t, 0, e, 0));
        let dir = folder(&g, "custom-events");
        let r = run(&dir, &["run", "--mock", "--events", "events.jsonl"], &[]);
        assert_eq!(r.code, 0, "{}", r.stderr);
        assert!(r.stderr.contains("event {\"page\": 1, \"of\": 2}") && r.stderr.contains("event \"half way\""), "{}", r.stderr);
        let events: Vec<Value> = std::fs::read_to_string(dir.join("events.jsonl")).unwrap().lines().map(|l| json::parse(l).unwrap()).collect();
        let custom: Vec<&Value> = events.iter().filter(|v| v.s("event") == "custom").collect();
        assert_eq!(custom.len(), 2, "{events:?}");
        assert_eq!(custom[0].get("data").map(|d| d.f("page", 0.0)), Some(1.0));
        assert_eq!(custom[1].get("data").and_then(Value::str), Some("half way"));
        // the generated module: the writer is imported, and `stream_mode="custom"` carries the same values
        let module = crate::export::langgraph_python(&g, "Crawler");
        assert!(module.contains("from langgraph.config import get_stream_writer"), "{module}");
        let file = dir.join("crawler_mod.py");
        std::fs::write(&file, &module).unwrap();
        let o = Command::new("python3")
            .args(["-c", "import sys, json; sys.path.insert(0, sys.argv[1]); import crawler_mod as m; print(json.dumps([c for c in m.app.stream({}, {'configurable': {'thread_id': 't'}}, stream_mode='custom')]))"])
            .arg(&dir)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "[{\"page\": 1, \"of\": 2}, \"half way\"]");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A tool that knows only one name of a variable sees it whichever name it was set under.
    #[test]
    fn a_variable_works_under_its_old_and_its_new_name() {
        if python().is_none() {
            return;
        }
        let mut g = one_tool("import os\nreturn {\"note\": os.environ.get(\"RELAY_TEST_ALIAS\", \"-\") + \" \" + os.environ.get(\"GRAPHLR_TEST_ALIAS\", \"-\")}");
        let dir = folder(&g, "alias");
        let note = |dir: &Path, env: &[(&str, &str)]| {
            let r = run(dir, &["run", "--mock"], env);
            assert_eq!(r.code, 0, "{}", r.stderr);
            json::parse(&r.stdout).unwrap().s("note")
        };
        assert_eq!(note(&dir, &[]), "- -");
        assert_eq!(note(&dir, &[("RELAY_TEST_ALIAS", "old")]), "old old");
        assert_eq!(note(&dir, &[("GRAPHLR_TEST_ALIAS", "new")]), "new new");
        assert_eq!(note(&dir, &[("RELAY_TEST_ALIAS", "old"), ("GRAPHLR_TEST_ALIAS", "new")]), "new new");
        assert_eq!(note(&dir, &[("RELAY_TEST_ALIAS", "old"), ("GRAPHLR_TEST_ALIAS", "")]), "old old");
        // the definition's value is a default, whichever name the process sets
        g.env.push(EnvVar::new("GRAPHLR_TEST_ALIAS", "table", false));
        let dir2 = folder(&g, "alias-table");
        assert_eq!(note(&dir2, &[]), "table table");
        assert_eq!(note(&dir2, &[("RELAY_TEST_ALIAS", "process")]), "process process");
        let r = run(&dir2, &["run", "--mock"], &[]);
        assert!(r.stderr.contains("1 variable(s) from the definition"), "{}", r.stderr);
        for d in [dir, dir2] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// The runner reads a folder written with the new names, as the workflow and as a subgraph.
    #[test]
    fn a_folder_with_the_new_names_runs_and_works_as_a_subgraph() {
        let names = &crate::brand::GRAPHELIER;
        let root = scratch("new-names");
        let child = one_tool("return {\"note\": \"from the child\"}");
        let mut files = projectdir::to_files_as(&child, "Child", "", names).unwrap();
        files.extend(runner_files(&child, names));
        projectdir::write_dir(&root.join("child"), &files, &Default::default()).unwrap();
        let mut g = Graph::default();
        let s = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let n = g.add_node(Kind::Subgraph, pos2(0.0, 100.0));
        let e = g.add_node(Kind::End, pos2(0.0, 200.0));
        g.node_mut(n).unwrap().cfg.subgraph = "../child".into();
        g.state_fields.push(("note".into(), "str".into()));
        assert!(g.connect(s, 0, n, 0) && g.connect(n, 0, e, 0));
        let mut files = projectdir::to_files(&g, "Parent", "").unwrap();
        files.extend(runner_files(&g, crate::brand::WRITE));
        projectdir::write_dir(&root.join("parent"), &files, &Default::default()).unwrap();
        g.base_dir = Some(root.join("parent"));
        assert_eq!((subgraphs(&g).0.len(), subgraphs(&g).1), (1, vec![]));
        if python().is_some() {
            for (dir, runner) in [("child", names.runner), ("parent", RUNNER_FILE)] {
                let o = Command::new("python3").arg(root.join(dir).join(runner)).arg("run").arg(root.join(dir)).arg("--mock").output().unwrap();
                let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
                assert!(o.status.success() && out.contains("from the child"), "{dir}: {out}\n{err}");
            }
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// Events carry the start of long texts, or all of them with `GRAPHLR_EVENT_CHARS=0` (what Graphelier sets for its runs).
    #[test]
    fn events_are_clipped_unless_the_environment_asks_for_the_whole_text() {
        if python().is_none() {
            return;
        }
        let mut g = Graph::default();
        let s = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let a = g.add_node(Kind::Agent, pos2(0.0, 100.0));
        let e = g.add_node(Kind::End, pos2(0.0, 200.0));
        if let Some(n) = g.node_mut(a) {
            n.cfg.system_prompt = "s".repeat(30_000);
            n.cfg.prompt = "u".repeat(2_000);
        }
        assert!(g.connect(s, 0, a, 0) && g.connect(a, 0, e, 0));
        let dir = folder(&g, "event-chars");
        let lengths = |env: &[(&str, &str)]| {
            let r = run(&dir, &["run", "--mock", "--events", "events.jsonl"], env);
            assert_eq!(r.code, 0, "{}", r.stderr);
            let text = std::fs::read_to_string(dir.join("events.jsonl")).unwrap();
            let start = text.lines().map(|l| json::parse(l).unwrap()).find(|v| v.s("event") == "llm_start").unwrap();
            (start.s("system").chars().count(), start.s("prompt").chars().count())
        };
        assert_eq!(lengths(&[("GRAPHLR_EVENT_CHARS", "")]), (20_001, 601), "cut, with an ellipsis");
        assert_eq!(lengths(&[("GRAPHLR_EVENT_CHARS", "0")]), (30_000, 2_000));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_runtime_reads_report_status_lines_like_generated_code() {
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::STATUS_HELPER), "tools/graphelier_run.py _status drifted from nodegen::STATUS_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::GUARDRAILS_HELPER), "tools/graphelier_run.py _guardrails drifted from nodegen::GUARDRAILS_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::MODEL_STEP_HELPER), "tools/graphelier_run.py _model_step drifted from nodegen::MODEL_STEP_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::LOOP_TOOLS_HELPER), "tools/graphelier_run.py _loop_tools drifted from nodegen::LOOP_TOOLS_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::GUARD_HELPER), "tools/graphelier_run.py _guard drifted from nodegen::GUARD_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::ROUTE_HELPER), "tools/graphelier_run.py _route drifted from nodegen::ROUTE_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::TOOL_SETTINGS_HELPER), "tools/graphelier_run.py tool settings drifted from nodegen::TOOL_SETTINGS_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::ANSWER_FORMAT_HELPER), "tools/graphelier_run.py _answer_format drifted from nodegen::ANSWER_FORMAT_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::SUMMARIZATION_HELPER), "tools/graphelier_run.py _summarization drifted from nodegen::SUMMARIZATION_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::MODEL_FALLBACK_HELPER), "tools/graphelier_run.py _model_fallback drifted from nodegen::MODEL_FALLBACK_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::TOOL_APPROVAL_HELPER), "tools/graphelier_run.py _tool_approval drifted from nodegen::TOOL_APPROVAL_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::STREAM_RETRY_HELPER), "tools/graphelier_run.py _stream_retry drifted from nodegen::STREAM_RETRY_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::CALL_LIMITS_HELPER), "tools/graphelier_run.py _call_limits drifted from nodegen::CALL_LIMITS_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::LLM_OPTIONS_HELPER), "tools/graphelier_run.py _llm_options drifted from nodegen::LLM_OPTIONS_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::STATE_HELPER), "tools/graphelier_run.py _state drifted from nodegen::STATE_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::TOOL_ERROR_RETURN), "tools/graphelier_run.py returns tool errors unlike nodegen::TOOL_ERROR_RETURN");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::ASK_ROUTE_HELPER), "tools/graphelier_run.py _ask_route drifted from nodegen::ASK_ROUTE_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::MCP_HELPER), "tools/graphelier_run.py _mcp_tools drifted from nodegen::MCP_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::RELIABILITY_HELPER), "tools/graphelier_run.py _exceptions / _on_error drifted from nodegen::RELIABILITY_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::BOUNDED_HELPER), "tools/graphelier_run.py _bounded drifted from nodegen::BOUNDED_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::SYNC_ALSO_HELPER), "tools/graphelier_run.py _sync_also drifted from nodegen::SYNC_ALSO_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::SUBGRAPH_HELPER), "tools/graphelier_run.py _subgraph_call drifted from nodegen::SUBGRAPH_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::HANDOFF_HELPER), "tools/graphelier_run.py _handoff drifted from nodegen::HANDOFF_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::SEND_EACH_HELPER), "tools/graphelier_run.py _send_each drifted from nodegen::SEND_EACH_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::CACHE_KEY_HELPER), "tools/graphelier_run.py _cache_key drifted from nodegen::CACHE_KEY_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::CACHE_HELPER), "tools/graphelier_run.py _node_cache drifted from nodegen::CACHE_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::CHECKPOINTER_HELPER), "tools/graphelier_run.py _checkpointer drifted from nodegen::CHECKPOINTER_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(crate::nodegen::ENV_TEMPERATURE_HELPER), "tools/graphelier_run.py _env_temperature drifted from nodegen::ENV_TEMPERATURE_HELPER");
        assert!(GRAPHELIER_RUN_PY.contains(&format!("ROUTER_TEMPERATURE_VAR = \"{}\"", crate::nodegen::ROUTER_TEMPERATURE_VAR)));
    }

    #[test]
    fn an_agent_retries_a_model_call_that_failed_mid_answer() {
        let Some(python) = python() else { return };
        let script = format!(
            r#"import asyncio, os, time
{}
from langchain.agents import create_agent
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage
from langchain_core.tools import tool

waited = []
time.sleep = waited.append
async def no_wait(seconds):
    waited.append(seconds)
asyncio.sleep = no_wait

@tool
def ping() -> str:
    """ping"""
    return "pong"

class APIError(Exception):
    pass
class APIConnectionError(APIError):
    pass
class APITimeoutError(APIConnectionError):
    pass
# as langchain-openai renames them
class OpenAIConnectionError(APIConnectionError):
    pass
class OpenAIStreamServerError(APIError):
    pass
class OpenAITimeoutError(APITimeoutError):
    pass
class OpenAIContextOverflowError(APIError):
    pass

fail, sent = [], []
class Model(GenericFakeChatModel):
    max_retries: int = 2
    def bind_tools(self, tools, **kwargs):
        return self
    def _generate(self, messages, *args, **kwargs):
        sent.append(len(messages))
        if len(sent) in fail:
            raise (ValueError if fail[0] < 0 else APIError)("fetch failed")
        return super()._generate(messages, *args, **kwargs)

request = type("Request", (), {{"model": Model(messages=iter([]))}})()
def tries(error):
    count = []
    def handler(_):
        count.append(1)
        raise error("x")
    try:
        _stream_retry()[0].wrap_model_call(request, handler)
    except Exception:
        return len(count)
print([tries(e) for e in (OpenAIConnectionError, OpenAIStreamServerError, OpenAITimeoutError, OpenAIContextOverflowError)])
waited.clear()

for failing, use_async in (([2, 3], False), ([2, 3], True), ([2, 3, 4], False), ([-1, 1], False)):
    fail[:], sent[:], waited[:] = failing, [], []
    replies = iter([AIMessage("", tool_calls=[{{"name": "ping", "args": {{}}, "id": "c1"}}]), AIMessage("done")])
    agent = create_agent(Model(messages=replies), tools=[ping], middleware=_stream_retry())
    start = {{"messages": [("user", "go")]}}
    try:
        result = asyncio.run(agent.ainvoke(start)) if use_async else agent.invoke(start)
        print(result["messages"][-1].content, sent, waited)
    except Exception as error:
        print(type(error).__name__, sent, waited)
"#,
            crate::nodegen::STREAM_RETRY_HELPER
        );
        let o = Command::new(python).args(["-c", &script]).output().unwrap();
        // the same conversation is sent again (no step is repeated); it gives up after the model's retries; other errors pass
        let want = "[3, 3, 1, 1]\ndone [1, 3, 3, 3] [5, 20]\ndone [1, 3, 3, 3] [5, 20]\nAPIError [1, 3, 3, 3] [5, 20]\nValueError [1] []\n";
        assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{}", String::from_utf8_lossy(&o.stderr));
    }

    #[test]
    fn an_agent_near_its_model_call_limit_is_told_so() {
        let Some(python) = python() else { return };
        let script = format!(
            r#"import asyncio, os
{}
from langchain.agents import create_agent
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage
from langchain_core.tools import tool

@tool
def ping() -> str:
    """ping"""
    return "pong"

seen = []
class Model(GenericFakeChatModel):
    def bind_tools(self, tools, **kwargs):
        return self
    def _generate(self, messages, *args, **kwargs):
        seen.append(str(messages[-1].content))
        return super()._generate(messages, *args, **kwargs)

for limit, use_async in ((6, False), (40, True)):
    seen.clear()
    calls = iter([AIMessage("", tool_calls=[{{"name": "ping", "args": {{}}, "id": f"c{{i}}"}}]) for i in range(limit + 2)])
    agent = create_agent(Model(messages=calls), tools=[ping], middleware=_call_limits(limit, 0))
    start = {{"messages": [("user", "go")]}}
    config = {{"recursion_limit": 500}}
    result = asyncio.run(agent.ainvoke(start, config)) if use_async else agent.invoke(start, config)
    print(limit, [i + 1 for i, c in enumerate(seen) if c.startswith("[Call limit]")], sum("[Call limit]" in str(m.content) for m in result["messages"]))
"#,
            crate::nodegen::CALL_LIMITS_HELPER
        );
        let o = Command::new(python).args(["-c", &script]).output().unwrap();
        // warned on the last calls only (3, or a tenth of the limit), and the warning is never stored
        assert_eq!(String::from_utf8_lossy(&o.stdout), "6 [4, 5, 6] 0\n40 [37, 38, 39, 40] 0\n", "{}", String::from_utf8_lossy(&o.stderr));
    }

    #[test]
    fn an_agent_that_only_looks_things_up_is_told_to_act() {
        let Some(python) = python() else { return };
        let script = format!(
            r#"import asyncio, os
{}
from langchain.agents import create_agent
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage
from langchain_core.tools import tool

@tool
def grep() -> str:
    """search"""
    return "hit"

@tool
def run_shell() -> str:
    """run"""
    return "ok"

seen = []
class Model(GenericFakeChatModel):
    def bind_tools(self, tools, **kwargs):
        return self
    def _generate(self, messages, *args, **kwargs):
        seen.append(str(messages[-1].content))
        return super()._generate(messages, *args, **kwargs)

def go(turns, use_async=False, limit=0):
    seen.clear()
    calls = [AIMessage("", tool_calls=[{{"name": n, "args": {{}}, "id": f"c{{i}}{{j}}"}} for j, n in enumerate(names)]) for i, names in enumerate(turns)]
    agent = create_agent(Model(messages=iter([*calls, AIMessage("done")])), tools=[grep, run_shell], middleware=_call_limits(limit, 0))
    # an earlier round's lookups are not counted: the new message starts afresh
    old = [m for k in range(3) for m in (AIMessage("", tool_calls=[{{"name": "grep", "args": {{}}, "id": f"o{{k}}"}}]), {{"role": "tool", "content": "x", "tool_call_id": f"o{{k}}"}})]
    start = {{"messages": [*old, ("user", "go")]}}
    result = asyncio.run(agent.ainvoke(start)) if use_async else agent.invoke(start)
    print([i + 1 for i, c in enumerate(seen) if c.startswith("[Only looking]")], sum("[Only looking]" in str(m.content) for m in result["messages"]))

look, act = ["grep"], ["grep", "run_shell"]
go([look] * 5)
os.environ["LLM_MAX_LOOKUPS"] = "3"
go([look] * 5)
go([look] * 5, True)
go([look, look, act, look, look, look, look, act])
go([look] * 5, limit=20)
os.environ["LLM_MAX_LOOKUPS"] = "many"
try:
    _call_limits()
except ValueError as error:
    print(error)
"#,
            crate::nodegen::CALL_LIMITS_HELPER
        );
        let o = Command::new(python).args(["-c", &script]).env_remove("LLM_MAX_LOOKUPS").env_remove("LLM_MAX_MODEL_CALLS").output().unwrap();
        // off when unset; told with every call from the limit on until it acts; the note is never stored
        let want = "[] 0\n[4, 5, 6] 0\n[4, 5, 6] 0\n[7, 8] 0\n[4, 5, 6] 0\nLLM_MAX_LOOKUPS must be a whole number, got 'many'\n";
        assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{}", String::from_utf8_lossy(&o.stderr));
    }

    /// The names the streak counts are the templates that only read: a new one must be added, a renamed one changed.
    #[test]
    fn the_lookup_tools_are_the_templates_that_only_read() {
        let line = crate::nodegen::CALL_LIMITS_HELPER.lines().find(|l| l.trim_start().starts_with("looks = {")).unwrap();
        let mut names: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
        let writes = ["edit_file", "write_file", "run_shell"];
        let labels = crate::tooltpl::LABELS.iter().chain(&crate::tooltpl::CODE_LABELS);
        let mut want: Vec<String> = labels.filter_map(|l| crate::tooltpl::template(l)).map(|t| t.name).filter(|n| !writes.contains(&n.as_str())).collect();
        names.sort();
        want.sort();
        assert_eq!(names, want);
    }

    #[test]
    fn the_runtime_clears_tool_results_with_the_same_class_as_generated_code() {
        let indented: String = crate::nodegen::CHUNKED_CLEAR_HELPER
            .lines()
            .map(|l| if l.is_empty() { "\n".to_string() } else { format!("    {l}\n") })
            .collect();
        assert!(GRAPHELIER_RUN_PY.contains(&indented), "tools/graphelier_run.py chunked_clear_edit drifted from nodegen::CHUNKED_CLEAR_HELPER");
    }

    #[test]
    fn the_embedded_runtime_has_the_version_the_definitions_ask_for() {
        assert_eq!(embedded_version(), Some(projectdir::RUNTIME), "bump RUNTIME_VERSION in tools/graphelier_run.py and projectdir::RUNTIME together");
    }

    #[test]
    fn the_runtime_knows_the_same_names() {
        let list = |f: fn(&crate::brand::Names) -> &'static str| crate::brand::ALL.map(|n| format!("\"{}\"", f(n))).join(", ");
        assert!(GRAPHELIER_RUN_PY.contains(&format!("\nFORMATS = ({})\n", list(|n| n.project_format))));
        assert!(GRAPHELIER_RUN_PY.contains(&format!("\nMANIFESTS = ({})\n", list(|n| n.manifest))));
        assert!(crate::brand::ALL.iter().all(|n| n.runtime <= projectdir::RUNTIME));
        assert!(crate::brand::ALL.iter().all(|n| n.runner == format!("runner/{}.py", n.runner_module)));
    }

    #[test]
    fn requirements_follow_the_providers_of_the_models() {
        let mut g = Graph::default();
        let a = g.add_node(Kind::Agent, pos2(0.0, 0.0));
        let r = requirements(&g);
        assert!(r.starts_with(DEFAULT_REQUIREMENTS.trim_end()), "{r}");
        assert!(r.contains("\nlanggraph-checkpoint-sqlite>=3,<4\n"), "{r}"); // CHECKPOINT_URL may name a SQLite file
        assert!(r.contains("langchain-anthropic") && r.contains("langchain-openai"), "{r}"); // the default list, whatever the model
        g.node_mut(a).unwrap().cfg.model = "groq:llama".into();
        g.settings.default_model = "$MODEL_NAME".into();
        g.env.push(EnvVar::new("LANGFUSE_PUBLIC_KEY", "pk", false));
        let r = requirements(&g);
        assert!(r.contains("\nlangchain-groq\n") && r.contains("langfuse"), "{r}");
        g.add_node(Kind::Agent, pos2(0.0, 100.0)); // takes the default model, a variable without a fallback
        assert!(requirements(&g).contains("# MODEL_NAME chooses the model at run time"));
    }

    #[test]
    fn requirements_include_the_providers_of_fallback_models() {
        let mut g = Graph::default();
        let a = g.add_node(Kind::Agent, pos2(0.0, 0.0));
        g.node_mut(a).unwrap().cfg.fallback_models = vec!["openai:gpt-4o".into(), "$BACKUP|groq:llama".into(), "$SPARE".into()];
        g.env.push(EnvVar::new("LLM_FALLBACK_MODELS", "mistralai:large", false));
        let r = requirements(&g);
        assert!(r.contains("\nlangchain-openai\n") && r.contains("\nlangchain-groq\n"), "{r}");
        assert!(r.contains("# SPARE chooses the model at run time") && !r.contains("langchain-mistralai"), "{r}"); // the node's own win
        g.node_mut(a).unwrap().cfg.fallback_models.clear();
        let r = requirements(&g);
        assert!(r.contains("\nlangchain-mistralai\n") && r.contains("langchain-openai"), "{r}"); // openai stays: it is in the default list
    }

    #[test]
    fn requirements_include_what_subgraphs_need() {
        let dir = scratch("sub-reqs");
        let write = |name: &str, g: &Graph| {
            for (path, text) in projectdir::to_files(g, name, "").unwrap() {
                let path = dir.join(name).join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
        };
        let parent_of = |child: &str| {
            let mut g = Graph::default();
            let n = g.add_node(Kind::Subgraph, pos2(0.0, 0.0));
            g.node_mut(n).unwrap().cfg.subgraph = child.into();
            g.base_dir = Some(dir.join("parent"));
            g
        };
        std::fs::create_dir_all(dir.join("parent")).unwrap(); // `..` is resolved on disk
        let mut leaf = Graph::default();
        let a = leaf.add_node(Kind::Agent, pos2(0.0, 0.0));
        leaf.node_mut(a).unwrap().cfg.model = "openai:gpt-4o".into();
        leaf.node_mut(a).unwrap().cfg.tools.push("mcp:files".into());
        write("leaf", &leaf);
        write("middle", &parent_of("../leaf")); // nested: parent -> middle -> leaf
        let r = requirements(&parent_of("../middle"));
        assert!(r.contains("\nlangchain-openai\n") && r.contains("\nlangchain-mcp-adapters\n"), "{r}");
        // a child that cannot be read is said, not dropped; a cycle ends
        let r = requirements(&parent_of("../gone"));
        assert!(r.contains("# The subgraph project \"../gone\" could not be read"), "{r}");
        write("loop", &parent_of("../loop"));
        requirements(&parent_of("../loop"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_runtimes_defaults_are_the_models_defaults() {
        let out = Command::new("python3").arg("-c").arg("pass").output();
        if out.is_err() {
            return;
        }
        let dir = scratch("defaults");
        std::fs::write(dir.join("graphelier_run.py"), GRAPHELIER_RUN_PY).unwrap();
        let o = Command::new("python3").arg(dir.join("graphelier_run.py")).arg("defaults").output().unwrap();
        let py = json::parse(&String::from_utf8_lossy(&o.stdout)).expect("defaults prints JSON");
        let rust = project::cfg_json(&project::cfg_from(&Value::Obj(vec![])));
        let Value::Obj(fields) = rust else { panic!() };
        let cfg = py.get("cfg").unwrap();
        for (k, v) in &fields {
            // `updates` is a list of {key, expr} on the Rust side and of pairs in Python; both are empty by default
            assert_eq!(cfg.get(k), Some(v), "default of {k}");
        }
        assert_eq!(fields.len(), match cfg { Value::Obj(kv) => kv.len(), _ => 0 }, "same set of settings");
        let d = crate::model::Settings::default();
        let s = py.get("settings").unwrap();
        assert_eq!((s.b("checkpointer"), s.f("recursion_limit", 0.0) as u32, s.s("default_model")), (d.checkpointer, d.recursion_limit, d.default_model));
        let _ = NodeCfg::default();
    }

    #[test]
    fn the_authoring_demo_runs_from_its_folder_and_a_human_answer_is_needed() {
        if python().is_none() {
            return;
        }
        let loaded = project::from_json(include_str!("../fixtures/authoring_demo.relay.json")).unwrap();
        let dir = folder(&loaded.graph, "demo");
        assert_eq!(run(&dir, &["validate", "--mock"], &[]).code, 0);
        // without an answer the run stops with exit code 3 and says where
        let waiting = run(&dir, &["run", "--mock"], &[]);
        assert_eq!(waiting.code, 3, "{}", waiting.stderr);
        assert!(waiting.stderr.contains("human input needed at “approve”"), "{}", waiting.stderr);
        // with an answers file it finishes; the result is the final state on stdout, the events go to a file
        std::fs::write(dir.join("answers.json"), "{\"approve\": \"approved\"}").unwrap();
        let ok = run(&dir, &["run", "--mock", "--human", "file:answers.json", "--events", "events.jsonl", "--input", "{\"input\": \"What is LangGraph?\"}"], &[]);
        assert_eq!(ok.code, 0, "{}", ok.stderr);
        let state = json::parse(&ok.stdout).expect("stdout is the final state");
        assert_eq!((state.s("approval"), state.f("counter", -1.0)), ("approved".to_string(), 1.0));
        assert!(state.s("answer").starts_with("[mock"), "{state:?}");
        let events: Vec<Value> = std::fs::read_to_string(dir.join("events.jsonl")).unwrap().lines().map(|l| json::parse(l).unwrap()).collect();
        let order: Vec<String> = events.iter().filter(|e| e.s("event") == "update").map(|e| e.s("node")).collect();
        assert_eq!(order, ["answerer", "approve", "stamp"]);
        assert_eq!(events.last().map(|e| e.s("event")), Some("done".to_string()));
        // an empty answer on request, and the answer goes where --output says
        let dflt = run(&dir, &["run", "--mock", "--human", "default", "--quiet", "--output", "out.json"], &[]);
        assert_eq!((dflt.code, dflt.stdout.as_str()), (0, ""));
        assert_eq!(json::parse(&std::fs::read_to_string(dir.join("out.json")).unwrap()).unwrap().s("approval"), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hand_edited_prompt_file_is_what_the_next_run_uses() {
        if python().is_none() {
            return;
        }
        let mut g = Graph::default();
        let s = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let a = g.add_node(Kind::Agent, pos2(0.0, 100.0));
        let e = g.add_node(Kind::End, pos2(0.0, 200.0));
        {
            let c = &mut g.node_mut(a).unwrap().cfg;
            c.model = "anthropic:claude-sonnet-5-5".into();
            c.output_key = "reply".into();
            c.prompt = "Version one\nof the prompt for {state.input}".into();
        }
        for (x, y) in [(s, a), (a, e)] {
            g.edges.push(Edge { from: x, port: 0, to: y, to_port: 0, kind: EdgeKind::Static });
        }
        let dir = folder(&g, "prompt");
        let file = std::fs::read_dir(dir.join("prompts")).unwrap().next().unwrap().unwrap().path();
        let first = run(&dir, &["run", "--mock", "--quiet", "--set", "input=cats"], &[]);
        assert_eq!(first.code, 0, "{}", first.stderr);
        assert!(json::parse(&first.stdout).unwrap().s("reply").contains("Version one"), "{}", first.stdout);
        std::fs::write(&file, "Version two\r\nfor {state.input}\r\n").unwrap(); // saved by an editor on Windows
        let second = run(&dir, &["run", "--mock", "--quiet", "--set", "input=cats"], &[]);
        let reply = json::parse(&second.stdout).unwrap().s("reply");
        assert!(reply.contains("Version two\nfor cats"), "{reply}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bad answer fields, approval of a tool the agent does not use, a fallback model that is not one: Graphelier and the
    /// runtime's `validate` say the same.
    #[test]
    fn agent_setting_mistakes_read_the_same_in_the_app_and_the_runtime() {
        if python().is_none() {
            return;
        }
        let mut g = Graph::default();
        let s = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let a = g.add_node(Kind::Agent, pos2(0.0, 100.0));
        let e = g.add_node(Kind::End, pos2(0.0, 200.0));
        {
            let n = g.node_mut(a).unwrap();
            n.name = "Judge".into();
            n.ident = "judge".into();
            n.cfg.output_key = "judgement".into();
            n.cfg.model = "openai:gpt-4o-mini".into();
            n.cfg.answer_fields = vec![
                ("score".into(), "int".into(), String::new()),
                ("score".into(), "str".into(), String::new()),
                ("2nd".into(), "str".into(), String::new()),
                ("tags".into(), "dict".into(), String::new()),
            ];
            n.cfg.approve_tools = vec!["run_shell".into()];
            n.cfg.fallback_models = vec!["gpt-4o".into(), "$BACKUP_MODEL".into()];
            n.cfg.top_p = Some(1.5);
        }
        for (x, y) in [(s, a), (a, e)] {
            g.edges.push(Edge { from: x, port: 0, to: y, to_port: 0, kind: EdgeKind::Static });
        }
        let sub = g.add_node(Kind::Subgraph, egui::pos2(300.0, 100.0));
        if let Some(n) = g.node_mut(sub) {
            n.ident = "sub".into();
            n.name = "Sub".into();
            n.cfg.subgraph_inputs = vec![("bad key".into(), "topic".into())];
        }
        let rel = g.add_node(Kind::UpdateState, egui::pos2(300.0, 200.0));
        if let Some(n) = g.node_mut(rel) {
            n.ident = "rel".into();
            n.name = "Rel".into();
            n.cfg.retry_backoff = 0.5;
            n.cfg.retry_on = vec!["9bad".into()];
            n.cfg.cache_ttl = 5;
            n.cfg.on_error = "nowhere".into();
            n.cfg.error_key = "bad key".into();
            n.cfg.code_async = true;
        }
        let ask = g.add_node(Kind::Human, egui::pos2(300.0, 300.0));
        if let Some(n) = g.node_mut(ask) {
            n.ident = "ask".into();
            n.name = "Ask".into();
            n.cfg.timeout = 5.0;
        }
        g.mcp_servers.push(crate::mcp::McpServer { name: "my server".into(), transport: "stdio".into(), env: vec!["1X".into()], ..Default::default() });
        g.mcp_servers.push(crate::mcp::McpServer { name: "web".into(), transport: "http".into(), headers: vec![("Bad:x".into(), "1".into())], ..Default::default() });
        g.mcp_servers.push(crate::mcp::McpServer { name: "web".into(), transport: "carrier pigeon".into(), ..Default::default() });
        if let Some(n) = g.nodes.iter_mut().find(|n| n.kind == Kind::Agent) {
            n.cfg.tools.push("mcp:nowhere".into());
        }
        g.tools.push(crate::model::ToolDef {
            name: "peek".into(),
            description: "Looks".into(),
            params: "state: str".into(),
            returns: "str".into(),
            code: "return state".into(),
            arg_docs: vec![("nope".into(), "not a parameter".into())],
            reads_state: true,
            ..Default::default()
        });
        let issues = g.issues();
        let expected = [
            "Judge: two answer fields are named “score”",
            "Judge: answer field “2nd” is not a valid Python name",
            "Judge: answer field “tags” has the type “dict”; use one of str, int, float, bool, list[str], object, list[object], enum:a|b",
            "Judge: asks for approval of “run_shell”, a tool it does not use",
            "Judge: fallback model “gpt-4o” is not provider:model or $VARIABLE",
            "Judge: top_p must be between 0 and 1",
            "MCP server “my server” is not a valid name (letters, digits and _)",
            "MCP server “my server”: a stdio server needs a command",
            "MCP server “my server”: “1X” is not an environment variable name",
            "MCP server “web”: an http server needs a URL",
            "MCP server “web”: header “Bad:x” is not a header name",
            "Two MCP servers are named “web”",
            "MCP server “web”: transport “carrier pigeon” is not stdio or http",
            "Judge uses the unknown MCP server “nowhere”",
            "Sub has no subgraph project",
            "Sub: subgraph key “bad key” is not a valid Python name",
            "Rel: retry settings are set but retry attempts is 0",
            "Rel: retry backoff must be at least 1",
            "Rel: retry on “9bad” is not an exception name (ValueError, module.ErrorClass)",
            "Rel: a cache lifetime is set but caching is off",
            "Rel: on failure goes on at “nowhere”, which is not a node of this workflow",
            "Rel: error key “bad key” is not a valid Python name",
            "Rel: only a Python step can have async code",
            "Ask: a timeout does not apply to a human input node",
            "Tool “peek”: describes “nope”, which is not one of its parameters",
            "Tool “peek”: reads the workflow state, so a parameter cannot be named “state”",
        ];
        assert!(!issues.iter().any(|i| i.contains("BACKUP_MODEL")), "{issues:?}");
        for text in expected {
            assert!(issues.iter().any(|i| i == text), "{text}: {issues:?}");
        }
        let dir = folder(&g, "answer-fields");
        let v = run(&dir, &["validate", "--mock"], &[]);
        assert_eq!(v.code, 2, "{}", v.stdout);
        for text in expected {
            assert!(v.stdout.contains(text), "{text}: {}", v.stdout);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A branch that leads straight to another router: in LangGraph a router is not a node, so the run would fail (or, after
    /// a node that picks its next node, stop early without an error). With a Merge between them the workflow is fine.
    #[test]
    fn a_branch_straight_to_a_router_is_reported_the_same_in_the_app_and_the_runtime() {
        let mut g = Graph::default();
        let s = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let (first, second) = (g.add_node(Kind::Conditional, pos2(0.0, 100.0)), g.add_node(Kind::Conditional, pos2(0.0, 300.0)));
        let jump = g.add_node(Kind::UpdateState, pos2(300.0, 200.0));
        let e = g.add_node(Kind::End, pos2(0.0, 400.0));
        for (id, name) in [(first, "First"), (second, "Second"), (jump, "Jump")] {
            let n = g.node_mut(id).unwrap();
            (n.name, n.ident) = (name.into(), name.to_lowercase());
        }
        g.state_fields.push(("value".into(), "str".into()));
        g.set_commands(jump, true);
        for (id, a, b) in [(first, "again", "jump"), (second, "yes", "no")] {
            let n = g.node_mut(id).unwrap();
            (n.rules[0].name, n.rules[0].expr, n.rules[1].name) = (a.into(), Some("state.value == \"\"".into()), b.into());
        }
        for (from, port, to) in [(s, 0, first), (first, 0, second), (first, 1, jump), (jump, 0, second), (second, 0, e), (second, 1, e)] {
            assert!(g.connect(from, port, to, 0));
        }
        let expected = [
            "First: branch “again” goes straight to “Second”, which is a Conditional (put a node between them, for example a Merge)",
            "Jump: branch “next” goes straight to “Second”, which is a Conditional (put a node between them, for example a Merge)",
        ];
        assert_eq!(g.issues(), expected);
        let broken = python().map(|_| folder(&g, "router-to-router"));
        let m = g.add_node(Kind::Merge, pos2(0.0, 200.0));
        assert!(g.connect(first, 0, m, 0) && g.connect(m, 0, second, 0));
        // the other branch: `connect` replaces a destination only for a Conditional
        g.edges.retain(|x| x.from != jump);
        assert!(g.connect(jump, 0, m, 0));
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let Some(dir) = broken else { return };
        let v = run(&dir, &["validate", "--mock"], &[]);
        assert_eq!(v.code, 2, "{}", v.stdout);
        for text in expected {
            assert!(v.stdout.contains(text), "{text}: {}", v.stdout);
        }
        let _ = std::fs::remove_dir_all(&dir);
        let dir = folder(&g, "router-merge-router");
        let r = run(&dir, &["run", "--mock"], &[]);
        assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_runtime_refuses_a_literal_secret_written_into_a_definition() {
        if python().is_none() {
            return;
        }
        let mut g = one_tool("return {}");
        let mut srv = crate::mcp::McpServer::new("web");
        srv.transport = "http".into();
        srv.url = "https://example.test/mcp?page=1".into();
        srv.headers = vec![("Authorization".into(), "Bearer $TOKEN_VALUE".into()), ("X-Note".into(), "hello".into())];
        g.mcp_servers.push(srv);
        let dir = folder(&g, "mcp-secret");
        let manifest = dir.join(crate::projectdir::MANIFEST);
        let text = std::fs::read_to_string(&manifest).unwrap();
        // Graphelier never writes such a file: this is one edited by hand
        std::fs::write(&manifest, text.replace("Bearer $TOKEN_VALUE", "Bearer abc$def").replace("example.test/mcp?page=1", "me:pw@example.test/mcp")).unwrap();
        let v = run(&dir, &["validate", "--mock"], &[]);
        assert_eq!(v.code, 2, "{}", v.stdout);
        for text in [
            "MCP server “web”: header “Authorization” holds a literal secret; write it as $VARIABLE (it is saved as ${AUTHORIZATION})",
            "MCP server “web”: the URL holds a secret; pass it in a header as $VARIABLE (it is left out of saved files)",
        ] {
            assert!(v.stdout.contains(text), "{text}: {}", v.stdout);
        }
        assert!(!v.stdout.contains("abc$def") && !v.stdout.contains("X-Note"), "{}", v.stdout);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A message in the state is an object, not text: its secrets went into the events and the result in clear.
    #[test]
    fn secrets_and_personal_data_in_messages_stay_out_of_the_events_and_the_result() {
        if python().is_none() {
            return;
        }
        let mut g = one_tool("from langchain_core.messages import AIMessage\nreturn {\"messages\": [AIMessage(\"mail bob@example.com pw \" + os.environ[\"MY_SECRET\"])]}");
        g.state_fields.push(("messages".into(), crate::model::MESSAGES_TYPE.into()));
        let dir = folder(&g, "message-secret");
        let r = run(&dir, &["run", "--mock", "--events", "events.jsonl", "--output", "final.json"], &[("MY_SECRET", "hunter2-very-secret"), ("LLM_PII_TYPES", "email")]);
        assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
        for file in ["events.jsonl", "final.json"] {
            let at = [dir.join(file), dir.join("runner").join(file)].into_iter().find(|p| p.is_file()).unwrap();
            let text = std::fs::read_to_string(at).unwrap();
            assert!(text.contains("mail ") && !text.contains("hunter2") && !text.contains("bob@example.com"), "{file}: {text}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_app_and_the_runtime_accept_the_same_state_types() {
        let Some(py) = python() else { return };
        let types = ["str", "list[str]", "Optional[int] | None", "Annotated[list, operator.add]", "Annotated[int, 'note']", "Literal['a', -1]", "Callable[[str], None]", "tuple[int, ...]", "open", "list['x()']", "'str'", "int()", "os.system", "operator.__class__", "Annotated['x', add_messages]", "lambda: 1"];
        let script = "import importlib.util, json, sys\ns = importlib.util.spec_from_file_location('r', sys.argv[1]); r = importlib.util.module_from_spec(s); s.loader.exec_module(r)\nprint(''.join('1' if r.type_allowed(t) else '0' for t in json.loads(sys.argv[2])))";
        let json = crate::json::Value::Arr(types.iter().map(|t| crate::json::string(t)).collect());
        let runtime = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/graphelier_run.py");
        let out = std::process::Command::new(py).args(["-B", "-c", script]).arg(runtime).arg(crate::json::to_string_pretty(&json)).output().unwrap();
        let ours: String = types.iter().map(|t| if crate::model::type_allowed(t) { '1' } else { '0' }).collect();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), ours, "{}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn mistakes_in_the_code_point_at_the_file_and_the_line() {
        if python().is_none() {
            return;
        }
        // a syntax error is found without running anything, in the real file at the real line
        let dir = folder(&one_tool("x = 1\nif x ==:\n    pass\nreturn {}"), "syntax");
        let v = run(&dir, &["validate", "--mock"], &[]);
        assert_eq!(v.code, 2);
        assert!(v.stdout.contains("syntax error in nodes/boom.py, line 2"), "{}", v.stdout);
        assert_eq!(run(&dir, &["run", "--mock"], &[]).code, 2);
        // a failure while running shows the user's own file and line in the traceback, and the run exits with 1
        let dir2 = folder(&one_tool("x = 1\nraise ValueError(\"boom\")\nreturn {}"), "boom");
        let r = run(&dir2, &["run", "--mock"], &[]);
        assert_eq!(r.code, 1);
        assert!(r.stderr.contains("nodes/boom.py\", line 2") && r.stderr.contains("ValueError: boom"), "{}", r.stderr);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn a_run_that_takes_too_long_exits_with_4_and_secrets_stay_out_of_every_output() {
        if python().is_none() {
            return;
        }
        let dir = folder(&one_tool("import time\ntime.sleep(30)\nreturn {}"), "slow");
        let t = std::time::Instant::now();
        let r = run(&dir, &["run", "--mock", "--timeout", "1"], &[]);
        assert_eq!(r.code, 4, "{}", r.stderr);
        assert!(t.elapsed().as_secs() < 20 && r.stderr.contains("did not finish within 1"), "{}", r.stderr);
        let dir2 = folder(&one_tool("return {\"note\": os.environ[\"MY_API_KEY\"] + \" and Bearer abcdefghijklmnopqrstuvwxyz0123\"}"), "secret");
        let summary = dir2.join("summary.md");
        let r = run(&dir2, &["run", "--mock", "--events", "e.jsonl"], &[("MY_API_KEY", "sk-test-1234567890abcdefghij"), ("GITHUB_STEP_SUMMARY", summary.to_str().unwrap())]);
        assert_eq!(r.code, 0, "{}", r.stderr);
        let everything = format!("{}{}{}{}", r.stdout, r.stderr, std::fs::read_to_string(dir2.join("e.jsonl")).unwrap(), std::fs::read_to_string(&summary).unwrap_or_default());
        assert!(!everything.contains("sk-test-1234567890") && !everything.contains("abcdefghijklmnopqrstuvwxyz0123"), "{everything}");
        assert!(r.stdout.contains("••••••"), "{}", r.stdout);
        // the job summary is written when the CI asks for it
        assert!(std::fs::read_to_string(&summary).unwrap().contains("## Test flow"), "no summary");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    /// The runtime reads and writes `state.get(..)` in an expression like the generator.
    #[test]
    fn a_get_call_on_the_state_is_the_same_in_both() {
        let cases = ["state.get(\"n\", 0) > 1", "state.get( 'n' ) or state.m", "state.get(key)", "state.get", "status(state.get(\"r\")) == state.get_it", "my.state.get(\"n\")"];
        let mut script = String::from("import json, sys\nsys.path.insert(0, 'tools')\nimport graphelier_run as r\nprint(json.dumps([[r.py_expr(e), r.state_refs(e)] for e in json.loads(sys.argv[1])]))\n");
        script.insert_str(0, "sys = __import__('sys'); sys.dont_write_bytecode = True\n");
        let arg = json::to_string(&json::Value::Arr(cases.iter().map(|s| json::string(s)).collect()));
        let Ok(out) = Command::new("python3").arg("-c").arg(script).arg(arg).current_dir(env!("CARGO_MANIFEST_DIR")).output() else { return };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let theirs = json::parse(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
        for (case, their) in cases.iter().zip(theirs.arr()) {
            let keys = json::Value::Arr(crate::model::state_refs(case).iter().map(|s| json::string(s)).collect());
            assert_eq!(json::to_string(their), json::to_string(&json::Value::Arr(vec![json::string(&crate::nodegen::py_expr(case)), keys])), "{case}");
        }
        assert_eq!(crate::model::state_refs(cases[1]), ["n", "m"]);
    }

    #[test]
    fn graph_and_validate_work_without_langgraph_and_a_newer_definition_is_refused() {
        let g = Graph::sample();
        let dir = folder(&g, "graph");
        let m = Command::new("python3").arg(dir.join(RUNNER_FILE)).arg("graph").arg(dir.join(projectdir::MANIFEST)).args(["--format", "mermaid"]).current_dir(&dir).output().unwrap();
        let text = String::from_utf8_lossy(&m.stdout);
        assert!(text.starts_with("flowchart TD") && text.contains("-->|"), "{text}");
        let j = Command::new("python3").arg(dir.join(RUNNER_FILE)).arg("graph").arg(dir.join(projectdir::MANIFEST)).args(["--format", "json"]).current_dir(&dir).output().unwrap();
        assert_eq!(json::parse(&String::from_utf8_lossy(&j.stdout)).unwrap().get("nodes").map(|n| n.arr().len()), Some(g.nodes.len()));
        // the definition's number is the oldest runner it works with, and the text says so
        let manifest = dir.join(projectdir::MANIFEST);
        let v = Command::new("python3").arg(dir.join(RUNNER_FILE)).arg("validate").arg(&manifest).arg("--mock").current_dir(&dir).output().unwrap();
        let text = String::from_utf8_lossy(&v.stdout);
        assert!(text.contains(&format!("needs runtime {} or newer (this runner: {})", crate::brand::WRITE.runtime, projectdir::RUNTIME)), "{text}");
        // a definition that needs a newer runtime is refused with exit code 2
        let t = std::fs::read_to_string(&manifest).unwrap().replace(&format!("\"runtime\": {}", crate::brand::WRITE.runtime), "\"runtime\": 99");
        std::fs::write(&manifest, t).unwrap();
        let o = Command::new("python3").arg(dir.join(RUNNER_FILE)).arg("validate").arg(&manifest).current_dir(&dir).output().unwrap();
        assert_eq!(o.status.code(), Some(2));
        let error = String::from_utf8_lossy(&o.stderr);
        assert!(error.contains("needs runtime 99") && error.contains(&format!("Export > {})", crate::folder::UPDATE_RUNNER)), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_workflow_file_is_required_and_its_variables_come_from_the_environment() {
        if python().is_none() {
            return;
        }
        let mut g = one_tool("return {\"note\": os.environ.get(\"GREETING\", \"unset\") + \"/\" + os.environ.get(\"REGION\", \"unset\")}");
        g.env = vec![EnvVar::new("GREETING", "", false), EnvVar::new("REGION", "eu-default", false), EnvVar::new("SERVICE_TOKEN", "", true)];
        let dir = folder(&g, "env");
        let script = dir.join(RUNNER_FILE);
        // no workflow file: the runner refuses to start
        for cmd in ["run", "validate", "graph"] {
            let o = Command::new("python3").arg(&script).arg(cmd).current_dir(&dir).output().unwrap();
            assert_eq!(o.status.code(), Some(2), "{cmd}");
            assert!(String::from_utf8_lossy(&o.stderr).contains("WORKFLOW"), "{}", String::from_utf8_lossy(&o.stderr));
        }
        let missing = Command::new("python3").arg(&script).args(["run", "nope.json"]).current_dir(&dir).output().unwrap();
        assert_eq!(missing.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&missing.stderr).contains("nope.json does not exist"));
        // a listed secret that is not set stops the run before it starts; in CI it is a repository secret
        let stopped = run(&dir, &["run"], &[]);
        assert_eq!(stopped.code, 2, "{}", stopped.stderr);
        assert!(stopped.stderr.contains("SERVICE_TOKEN is not set"), "{}", stopped.stderr);
        // a listed variable without a value is only a warning; --mock does not need the secret
        let mocked = run(&dir, &["run", "--mock", "--quiet"], &[]);
        assert_eq!(mocked.code, 0, "{}", mocked.stderr);
        assert_eq!(json::parse(&mocked.stdout).unwrap().s("note"), "unset/eu-default", "the definition's value is the default");
        // the process environment is passed to the workflow and wins over the definition
        let live = run(&dir, &["run", "--mock", "--quiet"], &[("GREETING", "hello"), ("REGION", "us-east"), ("SERVICE_TOKEN", "t0k3n-value")]);
        assert_eq!(live.code, 0, "{}", live.stderr);
        assert_eq!(json::parse(&live.stdout).unwrap().s("note"), "hello/us-east");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
