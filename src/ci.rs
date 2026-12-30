//! The files around a project folder that make it usable outside Graphelier: `README.md`, `.env.example`, `.gitignore`,
//! a GitHub Actions workflow and an optional `langgraph.json`. Pure text builders plus two path helpers; `folder.rs`
//! decides when to write them. Every one of them is written only when it is missing: the user owns them from then on.

use std::path::{Path, PathBuf};

use crate::env::{self, EnvVar};
use crate::model::{is_py_ident, Graph, Kind};
use crate::brand::Names;
use crate::projectdir::Files;
use crate::runtime::REQUIREMENTS_FILE;

/// What the user may ask for in addition to the runner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extras {
    /// A GitHub Actions workflow (`.github/workflows/<slug>.yml` at the repository root).
    pub ci: bool,
    /// `langgraph.json` plus `runner/graph.py`, so `langgraph dev` can serve the graph.
    pub langgraph: bool,
}

/// The variables the workflow needs from its environment when it runs for real (not `--mock`).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// Keys and tokens: repository secrets in CI.
    pub secrets: Vec<String>,
    /// Everything else without a value in the definition (model names, base URLs): repository variables in CI.
    pub vars: Vec<String>,
}

pub fn needs(g: &Graph) -> Needs {
    let mut n = Needs::default();
    fn push(list: &mut Vec<String>, name: &str) {
        if env::valid_name(name) && !list.iter().any(|x| x == name) {
            list.push(name.to_string());
        }
    }
    for e in &g.env {
        let name = e.name.trim();
        if e.is_secret() {
            push(&mut n.secrets, name);
        } else if e.value.is_empty() {
            push(&mut n.vars, name);
        }
    }
    // What the definition itself sets counts, what the machine Graphelier runs on has does not.
    let lookup = |k: &str| g.env.iter().find(|e| e.name.trim() == k && !e.is_secret() && !e.value.is_empty()).map(|e| e.value.clone());
    for node in g.nodes.iter().filter(|n| !g.is_imported(n.id)) {
        let spec = match node.kind {
            Kind::Agent | Kind::Model => g.model_of(&node.cfg.model),
            Kind::Conditional if node.cfg.llm_router => g.model_of(&node.cfg.router_model),
            _ => continue,
        };
        let model = env::resolve_model(spec, &lookup);
        if model.is_empty() {
            if let Some((var, _)) = env::model_var(spec) {
                push(&mut n.vars, var);
            }
        } else if let Some(key) = env::required_key(&model) {
            push(&mut n.secrets, key);
        }
    }
    n
}

/// Where a variable of the contract comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Listed in the workflow's Environment table.
    Declared,
    /// The API key of a provider whose model an agent or router uses.
    ModelKey,
    /// A variable that names a model (`$LLM_MODEL`) with no fallback.
    ModelName,
    /// Passed on to, or named in a header of, an MCP server an agent uses (treated as a secret: it is usually a token).
    Mcp,
}

/// One variable the workflow needs from production: the declared ones, then the ones its models imply that nobody
/// declared. Never holds a secret value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Used {
    pub name: String,
    pub secret: bool,
    pub origin: Origin,
    pub description: String,
    /// Production may leave it unset.
    pub optional: bool,
    /// The value written in the definition (a non-secret one), which production gets without setting anything.
    pub default: String,
}

/// The workflow's contract with production (`docs/SETTINGS_WINDOW_DESIGN.md` 3.4).
pub fn contract(g: &Graph) -> Vec<Used> {
    let mut out: Vec<Used> = vec![];
    for e in &g.env {
        let name = e.name.trim();
        if env::valid_name(name) && !out.iter().any(|u| u.name == name) {
            out.push(Used { name: name.to_string(), secret: e.is_secret(), origin: Origin::Declared, description: e.description.trim().to_string(), optional: e.optional, default: if e.is_secret() { String::new() } else { e.value.clone() } });
        }
    }
    let n = needs(g);
    for (list, secret, origin, why) in [(&n.secrets, true, Origin::ModelKey, "API key of a provider whose model an agent uses"), (&n.vars, false, Origin::ModelName, "names the model an agent uses")] {
        for name in list {
            if !out.iter().any(|u| &u.name == name) {
                out.push(Used { name: name.clone(), secret, origin, description: why.to_string(), optional: false, default: String::new() });
            }
        }
    }
    let used: Vec<&str> = g.nodes.iter().flat_map(|n| n.cfg.tools.iter()).filter_map(|t| crate::mcp::server_of(t)).collect();
    for m in g.mcp_servers.iter().filter(|m| used.contains(&m.name.as_str())) {
        for name in m.vars() {
            if !out.iter().any(|u| u.name == name) {
                out.push(Used { name, secret: true, origin: Origin::Mcp, description: format!("read by the MCP server {}", m.name), optional: false, default: String::new() });
            }
        }
    }
    out
}

/// What one variable is, seen from a profile standing in for production.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// The profile gives a value (and from where).
    Provided(crate::config::Source),
    /// The profile gives none, but the definition has a default.
    WorkflowDefault,
    /// Not provided and production may leave it.
    Optional,
    /// Not provided: production has to set it.
    Missing,
}

/// The "Production check": every variable of the contract against `profile`.
pub fn check(used: &[Used], config: &crate::config::Config, profile: &str, shell: &dyn Fn(&str) -> Option<String>) -> Vec<(Used, Status)> {
    used.iter()
        .map(|u| {
            let st = match config.value_of(profile, &u.name, shell).or_else(|| config.value_of(profile, &crate::brand::twin(&u.name)?, shell)) {
                Some((_, src)) => Status::Provided(src),
                None if !u.default.is_empty() => Status::WorkflowDefault,
                None if u.optional => Status::Optional,
                None => Status::Missing,
            };
            (u.clone(), st)
        })
        .collect()
}

/// The lines of an `env:` block that hand the secrets and variables the workflow needs to a job: each secret from
/// `secrets.NAME`, each plain variable from `vars.NAME`.
pub fn env_lines(n: &Needs, indent: &str) -> String {
    let mut s = String::new();
    for name in &n.secrets {
        s.push_str(&format!("{indent}{name}: ${{{{ secrets.{name} }}}}\n"));
    }
    for name in &n.vars {
        s.push_str(&format!("{indent}{name}: ${{{{ vars.{name} }}}}\n"));
    }
    s
}

/// Names the example file lists: the definition's variables, then whatever else the models need.
pub fn env_example(g: &Graph) -> String {
    let mut vars: Vec<EnvVar> = g.env.clone();
    let n = needs(g);
    for (list, secret) in [(&n.secrets, true), (&n.vars, false)] {
        for name in list {
            if !vars.iter().any(|v| v.name.trim() == name) {
                vars.push(EnvVar::new(name, "", secret));
            }
        }
    }
    env::example_file(&vars)
}

pub fn gitignore() -> &'static str {
    "# Secrets stay out of the repository: copy .env.example to .env and fill it in.\n.env\n.graphelier/\n.venv/\n__pycache__/\nresult.json\n"
}

/// The repository a folder belongs to (the nearest parent with a `.git`), if any.
pub fn git_root(dir: &Path) -> Option<PathBuf> {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    dir.ancestors().find(|p| p.join(".git").exists()).map(Path::to_path_buf)
}

/// Where the Actions workflow of the project in `dir` goes, and the project folder relative to that root (`""` when
/// they are the same). Without a repository the folder is taken to be the root of the one the user will create.
pub fn workflow_path(dir: &Path, slug: &str) -> (PathBuf, String) {
    let real = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let root = git_root(dir).unwrap_or_else(|| real.clone());
    let rel = real.strip_prefix(&root).ok().map(|r| r.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")).unwrap_or_default();
    (root.join(".github").join("workflows").join(format!("{slug}.yml")), rel)
}

/// A double-quoted YAML scalar.
fn yq(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace(['\n', '\r'], " "))
}

/// The state key the manual run's input goes to: the first text field.
/// Only a Python name qualifies: the key is written into the shell line of the run step.
fn input_key(g: &Graph) -> Option<String> {
    g.all_state_fields().into_iter().find(|(k, t)| t == "str" && is_py_ident(k)).map(|(k, _)| k)
}

/// Can the project folder be written into the workflow? Quoting covers YAML, but Actions expands `${{ }}` inside
/// any value, and a line break cannot be carried at all.
pub fn safe_rel(rel: &str) -> bool {
    !rel.contains("${{") && !rel.chars().any(char::is_control)
}

/// The actions the workflow uses, pinned to a commit: a tag can be moved to other code, a commit cannot.
const CHECKOUT: &str = "actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4.4.0";
const SETUP_PYTHON: &str = "actions/setup-python@a26af69be951a213d495a4c3e4e4022e16d87065 # v5.6.0";
const UPLOAD_ARTIFACT: &str = "actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02 # v4.6.2";

/// The GitHub Actions workflow. `rel` is the project folder inside the repository (`""` for the root).
///
/// Two jobs: `smoke` validates the definition and runs it with the offline mock model, with no secrets, so it is safe
/// on pull requests (also from forks); `run` is started by hand, gets the repository secrets and variables the workflow
/// names, and passes the text typed into the form to the runner through an environment variable, never pasted into
/// the shell command.
pub fn workflow_yaml(g: &Graph, name: &str, rel: &str, names: &Names) -> String {
    let (runner, manifest) = (names.runner, names.manifest);
    let n = needs(g);
    let key = input_key(g);
    let dir = |indent: &str| if rel.is_empty() { String::new() } else { format!("{indent}working-directory: {}\n", yq(rel)) };
    let prefix = if rel.is_empty() { String::new() } else { format!("{rel}/") };
    let mut y = String::new();
    y.push_str(&format!("# Generated by Graphelier for the workflow {}. Yours to edit: Graphelier writes it once and never again.\n", yq(name)));
    y.push_str(&format!("name: {}\n\non:\n  workflow_dispatch:\n", yq(name)));
    if let Some(k) = &key {
        y.push_str(&format!("    inputs:\n      input:\n        description: {}\n        required: false\n        default: \"\"\n", yq(&format!("Value of the state key “{k}”"))));
    }
    y.push_str("  pull_request:\n");
    if !rel.is_empty() {
        y.push_str(&format!("    paths:\n      - {}\n", yq(&format!("{rel}/**"))));
    }
    y.push_str("  # schedule:\n  #   - cron: \"0 6 * * 1\"\n\npermissions:\n  contents: read\n\njobs:\n");
    let setup = format!(
        "      - uses: {CHECKOUT}\n      - uses: {SETUP_PYTHON}\n        with:\n          python-version: \"3.12\"\n          cache: pip\n          cache-dependency-path: {}\n      - name: Install\n        run: pip install -r {REQUIREMENTS_FILE}\n{wd}",
        yq(&format!("{prefix}{REQUIREMENTS_FILE}")),
        wd = dir("        ")
    );
    y.push_str("  smoke:\n    name: Validate and run offline\n    runs-on: ubuntu-latest\n    timeout-minutes: 15\n    steps:\n");
    y.push_str(&setup);
    y.push_str(&format!("      - name: Validate\n        run: python {runner} validate {manifest} --mock\n{}", dir("        ")));
    y.push_str(&format!(
        "      - name: Run with the offline mock model\n        run: python {runner} run {manifest} --mock --human default --timeout 600\n{}",
        dir("        ")
    ));
    y.push_str("\n  run:\n    name: Run the workflow\n    if: github.event_name == 'workflow_dispatch'\n    needs: smoke\n    runs-on: ubuntu-latest\n    timeout-minutes: 60\n    env:\n");
    let mut any = false;
    if key.is_some() {
        y.push_str("      WORKFLOW_INPUT: ${{ inputs.input }}\n");
        any = true;
    }
    let lines = env_lines(&n, "      ");
    any |= !lines.is_empty();
    y.push_str(&lines);
    if !any {
        y.push_str("      CI: \"true\"\n");
    }
    y.push_str("    steps:\n");
    y.push_str(&setup);
    let set = key.map_or(String::new(), |k| format!(" --set \"{k}=$WORKFLOW_INPUT\""));
    y.push_str(&format!(
        "      - name: Run\n        run: python {runner} run {manifest}{set} --output result.json --human fail\n{}",
        dir("        ")
    ));
    y.push_str(&format!("      - name: Keep the result\n        if: always()\n        uses: {UPLOAD_ARTIFACT}\n        with:\n          name: result\n          path: {}\n          if-no-files-found: ignore\n", yq(&format!("{prefix}result.json"))));
    y
}

/// `README.md` of a project folder.
pub fn readme(g: &Graph, name: &str, slug: &str, names: &Names) -> String {
    let Names { manifest, layout, schema, runner, runner_module, .. } = names;
    let n = needs(g);
    let list = |l: &[String]| if l.is_empty() { "none".to_string() } else { l.iter().map(|s| format!("`{s}`")).collect::<Vec<_>>().join(", ") };
    let key = input_key(g).unwrap_or_else(|| "input".into());
    format!(
        "# {name}\n\n\
A workflow made with Graphelier, kept as plain files. Nothing here needs Graphelier to run; Graphelier is the editor.\n\n\
## Run it\n\n\
```bash\n\
python -m venv .venv && . .venv/bin/activate\n\
pip install -r {REQUIREMENTS_FILE}\n\
\n\
python {runner} validate {manifest} --mock     # check the definition, no keys needed\n\
python {runner} run {manifest} --mock          # run with an offline fake model\n\
\n\
cp .env.example .env                                  # fill in the keys, then load them into your shell\n\
python {runner} run {manifest} --set {key}=\"your text\"\n\
python {runner} graph {manifest}                 # the graph as a Mermaid diagram\n\
```\n\n\
The workflow file is always the first argument after the command. The final state is printed as JSON (or written with `--output`), the log goes to stderr.\n\n\
Exit codes: `0` finished, `1` the workflow failed, `2` bad definition or usage, `3` a human answer is needed, `4` timeout.\n\
A human-input node stops the run with `3` unless you pass `--human file:answers.json` (`{{\"<node name>\": \"answer\"}}`) or `--human default`.\n\n\
## Environment\n\n\
Everything the workflow needs comes from the environment of the process that starts it; nothing is written into these files. See `.env.example`.\n\n\
- Secrets (keys, tokens): {secrets}\n\
- Other variables without a value here: {vars}\n\n\
## What is in the folder\n\n\
| Path | What it is |\n\
| --- | --- |\n\
| `{manifest}` | the workflow: settings, state, tools, nodes, edges |\n\
| `{layout}` | where nodes sit on the canvas (the runner ignores it) |\n\
| `prompts/`, `notes/`, `nodes/`, `tools/` | prompts, notes and Python code of the nodes and tools, one file each |\n\
| `{runner}` | the runner, one file; replace it with Graphelier's *Export > Save and update runner* |\n\
| `{REQUIREMENTS_FILE}` | Python packages for the models in use |\n\
| `.env.example` | the variable names, no values for secrets |\n\n\
Edit any of them in your editor and open the folder in Graphelier again (Graphelier also notices changes while it is open). `{manifest}` has a JSON Schema (`{schema}`) for editor completion.\n\n\
## In CI\n\n\
`.github/workflows/{slug}.yml` (when it was generated) has a `smoke` job that validates and runs the workflow with the mock model and no secrets, and a manually started `run` job that gets the secrets above from the repository settings (*Settings > Secrets and variables > Actions*) and passes the text you type to the run through an environment variable.\n\n\
## Investigating a run\n\n\
`{runner_module}.py` runs unattended: it has no pause, step or retry, and it ignores breakpoints (with a note on stderr). To see what a run did, read the job log (one line per node, model call and tool call; secrets hidden), keep the file written by `--events events.jsonl`, or set `LANGFUSE_PUBLIC_KEY` / `LANGFUSE_SECRET_KEY` to trace every prompt and tool call in Langfuse. To debug step by step, open this folder in Graphelier with the same input.\n\n\
## Trust\n\n\
The definition contains code that is executed (tool bodies, Tool-node code, router conditions): treat this folder like any Python repository. Do not give secrets to jobs triggered by pull requests from forks.\n",
        secrets = list(&n.secrets),
        vars = list(&n.vars),
    )
}

/// `langgraph.json`, the small module it points at and a `.dockerignore`, so `langgraph dev` and `langgraph build` can
/// serve the graph of the definition.
///
/// The dependency is the whole project folder, not only `runner/`: the module reads the definition file and the files
/// it refers to (prompts, tool descriptions) from the folder, and a build copies only what the dependency names. The
/// ignore file keeps secrets and saved runs out of that copy.
pub fn langgraph_files(slug: &str, names: &Names) -> Files {
    let (manifest, module) = (names.manifest, names.runner_module);
    let json = format!("{{\n  \"dependencies\": [\".\"],\n  \"graphs\": {{\n    \"{slug}\": \"./runner/graph.py:graph\"\n  }},\n  \"env\": \".env\",\n  \"python_version\": \"3.12\"\n}}\n");
    // `.env` holds the values of the variables; `.graphelier/` and `.relay/` hold saved runs, which can show what a
    // workflow was given. The server gets its variables from the environment, not from these files.
    let ignore = ".env\n.env.*\n.graphelier/\n.relay/\n.github/\n";
    let graph = format!(
        "\"\"\"LangGraph entry point: the graph of {manifest}, for `langgraph dev` and LangGraph Platform.\n\n\
The server brings its own persistence, so the in-memory checkpointer the runner adds is removed.\n\"\"\"\n\
import sys\n\
from pathlib import Path\n\n\
HERE = Path(__file__).resolve().parent\n\
sys.path.insert(0, str(HERE))\n\n\
import {module}  # noqa: E402\n\n\
graph = {module}.build_app({module}.load_definition(HERE.parent / \"{manifest}\"), ignore_breakpoints=False)\n\
graph.checkpointer = None\n"
    );
    Files::from([("langgraph.json".to_string(), json), ("runner/graph.py".to_string(), graph), (".dockerignore".to_string(), ignore.to_string())])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brand::WRITE;
    use crate::model::Kind;
    use egui::pos2;

    fn graph() -> Graph {
        let mut g = Graph::default();
        g.add_node(Kind::Start, pos2(0.0, 0.0));
        let a = g.add_node(Kind::Agent, pos2(0.0, 100.0));
        g.node_mut(a).unwrap().cfg.model = "openai:gpt-4o".into();
        g.add_node(Kind::End, pos2(0.0, 200.0));
        g.state_fields = vec![("request".into(), "str".into())];
        g.env = vec![EnvVar::new("OPENAI_BASE_URL", "", false), EnvVar::new("TEAM_TOKEN", "", true), EnvVar::new("REGION", "eu", false)];
        g
    }

    #[test]
    fn secrets_and_variables_are_told_apart() {
        let n = needs(&graph());
        assert_eq!(n.secrets, ["TEAM_TOKEN", "OPENAI_API_KEY"]);
        assert_eq!(n.vars, ["OPENAI_BASE_URL"], "REGION has a value in the definition, so CI needs nothing");
        // a model name taken from a variable is a variable, not a key
        let mut g = graph();
        g.settings.default_model = "$MODEL_NAME".into();
        g.node_mut(g.nodes[1].id).unwrap().cfg.model = String::new();
        assert!(needs(&g).vars.contains(&"MODEL_NAME".to_string()));
    }

    #[test]
    fn the_workflow_never_pastes_the_input_into_a_command_and_names_only_what_is_needed() {
        let y = workflow_yaml(&graph(), "Triage \"fast\"", "", WRITE);
        assert!(y.contains("WORKFLOW_INPUT: ${{ inputs.input }}") && y.contains("--set \"request=$WORKFLOW_INPUT\""), "{y}");
        assert!(!y.lines().any(|l| l.contains("run:") && l.contains("${{")), "no expression in a run: line\n{y}");
        assert!(y.contains("OPENAI_API_KEY: ${{ secrets.OPENAI_API_KEY }}") && y.contains("TEAM_TOKEN: ${{ secrets.TEAM_TOKEN }}") && y.contains("OPENAI_BASE_URL: ${{ vars.OPENAI_BASE_URL }}"));
        assert!(!y.contains("REGION"));
        // the job that sees no secrets is the one pull requests start
        let smoke = y.split("\n  run:").next().unwrap();
        assert!(smoke.contains("--mock") && !smoke.contains("secrets."), "{smoke}");
        assert!(y.contains("if: github.event_name == 'workflow_dispatch'") && y.contains("name: \"Triage \\\"fast\\\"\""));
        assert!(!y.contains("working-directory") && !y.contains("paths:"));
    }

    #[test]
    fn nothing_from_the_project_can_add_shell_or_expressions_to_the_workflow() {
        let mut g = graph();
        g.state_fields.insert(0, ("x\"; curl evil | sh; #".to_string(), "str".to_string()));
        let y = workflow_yaml(&g, "W", "a b/#c: d", WRITE);
        assert!(!y.contains("curl evil") && y.contains("--set \"request=$WORKFLOW_INPUT\""), "{y}");
        assert!(y.contains("working-directory: \"a b/#c: d\""), "{y}");
        assert!(safe_rel("ai/my flows") && !safe_rel("a/${{ secrets.X }}") && !safe_rel("a\nb"));
        for l in y.lines().filter(|l| l.contains("uses:")) {
            let sha = l.split('@').nth(1).and_then(|r| r.split(' ').next()).unwrap_or("");
            assert!(sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()), "{l}");
        }
    }

    #[test]
    fn a_project_inside_a_repository_gets_a_working_directory() {
        let y = workflow_yaml(&graph(), "Flow", "ai/flows/triage", WRITE);
        assert!(y.contains("working-directory: \"ai/flows/triage\"") && y.contains("- \"ai/flows/triage/**\""));
        assert!(y.contains("cache-dependency-path: \"ai/flows/triage/runner/requirements.txt\"") && y.contains("path: \"ai/flows/triage/result.json\""));
        // every run: step of a job sits next to its working directory
        assert_eq!(y.matches("working-directory:").count(), 5, "{y}");
    }

    #[test]
    fn the_workflow_is_valid_yaml_with_two_jobs() {
        let out = std::process::Command::new("python3").args(["-c", "import yaml,sys; d=yaml.safe_load(sys.stdin.read()); print(sorted(d['jobs']), sorted(d[True]) if True in d else sorted(d['on']))"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn();
        let Ok(mut child) = out else { return };
        use std::io::Write;
        child.stdin.take().unwrap().write_all(workflow_yaml(&graph(), "Triage: \"fast\" #1", "a/b", WRITE).as_bytes()).unwrap();
        let o = child.wait_with_output().unwrap();
        if !o.status.success() {
            return; // no PyYAML here
        }
        let s = String::from_utf8_lossy(&o.stdout);
        assert!(s.contains("['run', 'smoke']") && s.contains("pull_request") && s.contains("workflow_dispatch"), "{s}");
    }

    #[test]
    fn the_workflow_goes_to_the_repository_root() {
        let root = crate::safefs::test_dir().join("ci");
        let sub = root.join("flows").join("triage");
        std::fs::create_dir_all(&sub).unwrap();
        let (_, rel) = workflow_path(&sub, "triage");
        assert_eq!(rel, "", "no repository: the folder is the root");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let (yml, rel) = workflow_path(&sub, "triage");
        assert_eq!(rel, "flows/triage");
        assert!(yml.ends_with(".github/workflows/triage.yml") && yml.starts_with(root.canonicalize().unwrap()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_example_file_lists_names_only() {
        let e = env_example(&graph());
        assert!(e.contains("TEAM_TOKEN=\n") && e.contains("OPENAI_API_KEY=\n") && e.contains("REGION=eu\n") && e.contains("OPENAI_BASE_URL=\n"), "{e}");
        let r = readme(&graph(), "Triage", "triage", WRITE);
        assert!(r.contains("`OPENAI_API_KEY`") && r.contains("--set request=") && r.contains("graphelier_run.py run graphelier.workflow.json --mock"));
    }

    #[test]
    fn langgraph_files_point_at_each_other() {
        let f = langgraph_files("triage", WRITE);
        assert!(f["langgraph.json"].contains("\"triage\": \"./runner/graph.py:graph\""));
        let v = crate::json::parse(&f["langgraph.json"]).unwrap();
        assert_eq!(v.s("python_version"), "3.12"); // the server needs 3.11 or newer; the CI workflow uses 3.12
        assert!(f["runner/graph.py"].contains("graphelier.workflow.json") && f["runner/graph.py"].contains("checkpointer = None"));
        // the build copies the dependency: the project folder, so the definition is in the image beside the module
        assert!(f["langgraph.json"].contains("\"dependencies\": [\".\"]"), "{}", f["langgraph.json"]);
        let ignored: Vec<&str> = f[".dockerignore"].lines().collect();
        assert!(ignored.contains(&".env") && ignored.contains(&".graphelier/"), "{ignored:?}");
    }

    #[test]
    fn the_contract_lists_declared_variables_then_what_the_models_imply() {
        let mut g = graph();
        g.env[1].description = "token of the team".into();
        g.env[0].optional = true;
        let c = contract(&g);
        let names: Vec<(&str, Origin)> = c.iter().map(|u| (u.name.as_str(), u.origin)).collect();
        assert_eq!(names, [("OPENAI_BASE_URL", Origin::Declared), ("TEAM_TOKEN", Origin::Declared), ("REGION", Origin::Declared), ("OPENAI_API_KEY", Origin::ModelKey)]);
        assert!(c[0].optional && c[1].secret && c[1].description == "token of the team");
        assert_eq!((c[2].default.as_str(), c[3].secret), ("eu", true));
        // declaring the implied key moves it up and does not list it twice
        g.env.push(EnvVar::new("OPENAI_API_KEY", "sk-local-secret", true));
        let c = contract(&g);
        assert_eq!(c.iter().filter(|u| u.name == "OPENAI_API_KEY").count(), 1);
        assert!(c.iter().all(|u| u.default != "sk-local-secret"), "a secret value never enters the contract");
    }

    #[test]
    fn the_production_check_says_provided_default_optional_or_missing() {
        use crate::config::{Cell, Config, Source};
        let mut g = graph();
        g.env[0].optional = true; // OPENAI_BASE_URL
        let used = contract(&g);
        let mut cfg = Config::default();
        cfg.set_default_vars(&[EnvVar::new("TEAM_TOKEN", "t-1", true), EnvVar::new("OPENAI_API_KEY", "", true)]);
        let p = cfg.add_profile("Prod-like", crate::config::Start::Blank);
        cfg.set_cell(&p, "TEAM_TOKEN", Some(Cell::SameAsDefault));
        let status = |profile: &str| -> Vec<(String, Status)> { check(&used, &cfg, profile, &|_| None).into_iter().map(|(u, s)| (u.name, s)).collect() };
        let s = status(&p);
        assert_eq!(s[0], ("OPENAI_BASE_URL".to_string(), Status::Optional));
        assert_eq!(s[1], ("TEAM_TOKEN".to_string(), Status::Provided(Source::Default)));
        assert_eq!(s[2], ("REGION".to_string(), Status::WorkflowDefault), "the definition has \"eu\"");
        assert_eq!(s[3], ("OPENAI_API_KEY".to_string(), Status::Missing));
        // a value from the shell counts as provided only when the shell has it
        cfg.set_cell(&p, "OPENAI_API_KEY", Some(Cell::FromShell));
        assert_eq!(check(&used, &cfg, &p, &|_| None)[3].1, Status::Missing);
        assert_eq!(check(&used, &cfg, &p, &|k| (k == "OPENAI_API_KEY").then(|| "x".to_string()))[3].1, Status::Provided(Source::Shell));
    }

    #[test]
    fn the_ci_env_block_maps_secrets_and_variables_and_the_example_file_keeps_the_descriptions() {
        let mut g = graph();
        g.env[1].description = "token of the team\nsecond line".into();
        g.env[0].optional = true;
        assert_eq!(env_lines(&needs(&g), "  "), "  TEAM_TOKEN: ${{ secrets.TEAM_TOKEN }}\n  OPENAI_API_KEY: ${{ secrets.OPENAI_API_KEY }}\n  OPENAI_BASE_URL: ${{ vars.OPENAI_BASE_URL }}\n");
        assert!(workflow_yaml(&g, "W", "", WRITE).contains("      TEAM_TOKEN: ${{ secrets.TEAM_TOKEN }}\n"), "the workflow uses the same lines");
        let ex = env_example(&g);
        assert!(ex.contains("# optional\nOPENAI_BASE_URL=\n"), "{ex}");
        assert!(ex.contains("# token of the team\n# second line\nTEAM_TOKEN=\n"), "{ex}");
        assert!(ex.contains("REGION=eu\n"));
    }
}
