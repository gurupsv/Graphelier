//! Environment variables for runs.
//!
//! Two levels: the variables of the selected **profile** (today the Default one; stored in the settings file on
//! this computer, see `config.rs`) and **workflow** variables (saved in the project file). A workflow
//! variable overrides a profile one of the same name; both override the environment Graphelier itself was
//! started with. Variables marked *secret* are masked in the UI, never written to a project file
//! and never written into exported Python (the generated code only *reads* `os.environ`).

use crate::json::{obj, string, Value};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct EnvVar {
    pub name: String,
    pub value: String,
    pub secret: bool,
    /// What the variable is for (part of the workflow's contract with production; never a value).
    pub description: String,
    /// Production may leave it unset. Absent from the file means required, the common case.
    pub optional: bool,
}

impl EnvVar {
    pub fn new(name: &str, value: &str, secret: bool) -> Self {
        Self { name: name.into(), value: value.into(), secret, description: String::new(), optional: false }
    }

    /// Secret by the box or by its name (`OPENAI_API_KEY`, `STRIPE_SECRET`...): a value typed without ticking the box
    /// must still stay out of project files, `.env.example` and CI.
    pub fn is_secret(&self) -> bool {
        self.secret || looks_secret(&self.name)
    }
}

/// Does the name say the value is a secret? Public keys (`LANGFUSE_PUBLIC_KEY`) are identifiers and are not.
pub fn looks_secret(name: &str) -> bool {
    let name = name.trim();
    crate::scrub::secret_name(name) && !name.to_lowercase().contains("public")
}

/// Ready-made groups for "Add variable". Every `GRAPHLR_` variable of `docs/reference/environment.md` is either here or
/// in `NOT_OFFERED`; a test checks that, so a new variable cannot be left out of both by accident.
pub const PRESETS: [(&str, &[(&str, bool)]); 36] = [
    ("OpenAI (key + base URL)", &[("OPENAI_API_KEY", true), ("OPENAI_BASE_URL", false), ("GRAPHLR_OPENAI_RESPONSES", false)]),
    ("Anthropic (key)", &[("ANTHROPIC_API_KEY", true)]),
    ("Default model (LLM_MODEL)", &[("LLM_MODEL", false)]),
    ("Model timeout and retries", &[("LLM_TIMEOUT", false), ("LLM_MAX_RETRIES", false)]),
    ("Reasoning effort", &[("LLM_REASONING_EFFORT", false)]),
    ("LLM router temperature", &[("LLM_ROUTER_TEMPERATURE", false)]),
    // secret: a Postgres URL carries a password
    ("Durable checkpoints (SQLite / Postgres)", &[("CHECKPOINT_URL", true)]),
    ("Pause and Retry (0 = off)", &[("GRAPHLR_CHECKPOINTS", false)]),
    ("Durable node cache (SQLite / Redis)", &[("CACHE_URL", true)]),
    ("Clear old tool results", &[("LLM_KEEP_TOOL_RESULTS", false), ("LLM_CLEAR_AFTER", false), ("LLM_CLEAR_TOOL_INPUTS", false)]),
    ("Summarise long conversations", &[("LLM_SUMMARIZE_AFTER", false), ("LLM_SUMMARIZE_KEEP", false)]),
    ("Trim the shared message history", &[("LLM_HISTORY_MESSAGES", false), ("LLM_HISTORY_TOKENS", false)]),
    ("Guardrails (personal data, blocked text)", &[("LLM_PII_TYPES", false), ("LLM_PII_STRATEGY", false), ("LLM_BLOCK_PATTERN", false)]),
    ("Fallback models", &[("LLM_FALLBACK_MODELS", false)]),
    ("Shared instructions file for agents", &[("LLM_SHARED_PROMPT_FILE", false)]),
    ("Folders grep and read_file may also read (dependency sources)", &[("GRAPHLR_READ_ROOTS", false)]),
    ("Tool choice and parallel tool calls", &[("LLM_TOOL_CHOICE", false), ("LLM_PARALLEL_TOOL_CALLS", false)]),
    ("Provider arguments of the chat model (JSON)", &[("LLM_MODEL_ARGS", false)]),
    ("Output length, top_p and seed", &[("LLM_MAX_TOKENS", false), ("LLM_TOP_P", false), ("LLM_SEED", false)]),
    ("Limit model and tool calls per run, and calls in a row that only look", &[("LLM_MAX_MODEL_CALLS", false), ("LLM_MAX_TOOL_CALLS", false), ("LLM_MAX_LOOKUPS", false)]),
    ("CodeGraph limits (output, timeouts)", &[("GRAPHLR_CODEGRAPH_CHARS", false), ("GRAPHLR_CODEGRAPH_MAX_FILES", false), ("GRAPHLR_CODEGRAPH_TIMEOUT", false), ("GRAPHLR_CODEGRAPH_SYNC_TIMEOUT", false)]),
    ("Time limits of run_shell (seconds; the last one is for runs of selected tests)", &[("GRAPHLR_SHELL_TIMEOUT", false), ("GRAPHLR_SHELL_MAX_TIMEOUT", false), ("GRAPHLR_SHELL_TEST_TIMEOUT", false)]),
    ("Repeat guards of edit_file and run_shell (0 = off)", &[("GRAPHLR_EDIT_REPEAT", false), ("GRAPHLR_SHELL_REPEAT", false), ("GRAPHLR_SHELL_SAME_FAILURE", false)]),
    ("Output kept from run_shell (bytes at the start and at the end)", &[("GRAPHLR_SHELL_HEAD_BYTES", false), ("GRAPHLR_SHELL_TAIL_BYTES", false)]),
    ("Shell commands refused in addition (regular expressions)", &[("GRAPHLR_SHELL_DENY_EXTRA", false)]),
    ("Tool output limits", &[("GRAPHLR_READ_FILE_LINE_CHARS", false), ("GRAPHLR_READ_FILE_MAX_BYTES", false), ("GRAPHLR_READ_FILE_RANGES", false), ("GRAPHLR_READ_FILE_LINES", false), ("GRAPHLR_READ_FILE_MAX_LINES", false), ("GRAPHLR_READ_FILE_CHARS", false), ("GRAPHLR_LIST_DIR_CHARS", false), ("GRAPHLR_LIST_DIR_ENTRIES", false), ("GRAPHLR_GREP_HITS", false), ("GRAPHLR_GREP_CHARS", false), ("GRAPHLR_GREP_LINE_CHARS", false), ("GRAPHLR_GREP_TIMEOUT", false), ("GRAPHLR_GIT_DIFF_SUMMARY_CHARS", false), ("GRAPHLR_GIT_DIFF_CHARS", false), ("GRAPHLR_GIT_DIFF_LINES", false), ("GRAPHLR_FETCH_URL_CHARS", false), ("GRAPHLR_SHELL_LINE_CHARS", false)]),
    ("MCP server timeout (seconds)", &[("GRAPHLR_MCP_TIMEOUT", false)]),
    ("Most tasks of a run at the same time", &[("GRAPHLR_MAX_CONCURRENCY", false)]),
    ("Offline mock model (no calls to a provider)", &[("GRAPHLR_MOCK_LLM", false)]),
    ("Live text while a model answers, and the length of logged text", &[("GRAPHLR_STREAM_TOKENS", false), ("GRAPHLR_EVENT_CHARS", false)]),
    ("Groq (key)", &[("GROQ_API_KEY", true)]),
    ("Google Gemini (key)", &[("GOOGLE_API_KEY", true)]),
    ("Langfuse tracing (keys + URL)", &LANGFUSE_VARS),
    ("Turn Langfuse tracing off", &[("GRAPHLR_LANGFUSE", false)]),
    ("Langfuse upload interval", &[("LANGFUSE_FLUSH_INTERVAL", false)]),
    ("LangSmith tracing (exported code only)", &[("LANGSMITH_TRACING", false), ("LANGSMITH_API_KEY", true)]),
];

/// `GRAPHLR_` variables that the reference documents but "Add variable" does not offer, on purpose. The first four are
/// read when Graphelier starts or set by Graphelier itself, so a run's profile cannot change them. The last two are
/// switches that would turn a shell guard off or let commands see variables: they are typed by hand, never offered
/// with one click. `docs/reference/environment.md` says the same. Only the test reads this list: it keeps the reference
/// and the presets in step, so the list needs no code of its own.
#[cfg(test)]
pub const NOT_OFFERED: [&str; 6] = [
    "GRAPHLR_RUN_MODE",
    "GRAPHLR_UPDATE_CHECK",
    "GRAPHLR_CONFIG_DIR",
    "GRAPHLR_PROJECT_DIR",
    "GRAPHLR_SHELL_POLICY",
    "GRAPHLR_SHELL_KEEP_ENV",
];

/// What Langfuse needs. The public key is an identifier, not a secret; the host is only for
/// self-hosted instances (the SDK defaults to Langfuse Cloud).
pub const LANGFUSE_VARS: [(&str, bool); 3] = [("LANGFUSE_PUBLIC_KEY", false), ("LANGFUSE_SECRET_KEY", true), ("LANGFUSE_BASE_URL", false)];

/// Whether a run will be traced to Langfuse (decided by `tools/graphelier_runner.py` from the same variables).
#[derive(Debug, PartialEq, Eq)]
pub enum Tracing {
    /// No Langfuse variable is set.
    Off,
    /// `GRAPHLR_LANGFUSE=0`.
    Disabled,
    /// Only one of the two keys is set; names the missing one.
    Incomplete(&'static str),
    /// Both keys are set; `host` is `None` for Langfuse Cloud.
    On { host: Option<String> },
}

/// The server a Langfuse variable set names: `LANGFUSE_BASE_URL`, else `LANGFUSE_HOST` (the SDK's order).
pub fn langfuse_host(lookup: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    ["LANGFUSE_BASE_URL", "LANGFUSE_HOST"].into_iter().find_map(|k| lookup(k).filter(|v| !v.trim().is_empty()))
}

/// Tracing status for the variables `lookup` sees (workflow, global, then the process environment).
pub fn tracing(lookup: &dyn Fn(&str) -> Option<String>) -> Tracing {
    let get = |k: &str| crate::brand::lookup(k, lookup).filter(|v| !v.trim().is_empty());
    if get("GRAPHLR_LANGFUSE").is_some_and(|v| v.trim() == "0") {
        return Tracing::Disabled;
    }
    match (get("LANGFUSE_PUBLIC_KEY"), get("LANGFUSE_SECRET_KEY")) {
        (Some(_), Some(_)) => Tracing::On { host: langfuse_host(lookup) },
        (Some(_), None) => Tracing::Incomplete("LANGFUSE_SECRET_KEY"),
        (None, Some(_)) => Tracing::Incomplete("LANGFUSE_PUBLIC_KEY"),
        (None, None) => Tracing::Off,
    }
}

/// `tracing` for what a run started now would get: `global` and `local` over the process environment.
pub fn tracing_for(global: &[EnvVar], local: &[EnvVar]) -> Tracing {
    let merged = merge(global, local);
    // one layer at a time: the shell only counts for a variable that is set under neither name above it
    tracing(&|k| merged.iter().find(|(n, _)| crate::brand::same_var(n, k)).map(|(_, v)| v.clone()).or_else(|| crate::brand::shell(k)))
}

pub fn valid_name(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The variables a run gets: `global`, overridden by `local` (same name). Entries with an empty name
/// or an empty value are skipped (an empty value means "not set here").
pub fn merge(global: &[EnvVar], local: &[EnvVar]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for layer in [global, local] {
        let set = layer.iter().filter(|v| !v.value.is_empty() && valid_name(v.name.trim())).map(|v| (v.name.trim().to_string(), v.value.clone()));
        crate::brand::put_layer(&mut out, set.collect());
    }
    out
}

/// Problems with a list of variables (invalid or duplicate names).
pub fn problems(vars: &[EnvVar], scope: &str) -> Vec<String> {
    let mut out = vec![];
    let mut seen: Vec<&str> = vec![];
    for v in vars {
        let n = v.name.trim();
        if n.is_empty() {
            continue;
        }
        if !valid_name(n) {
            out.push(format!("{scope} variable “{n}” is not a valid name (letters, digits, _)"));
        }
        if seen.contains(&n) {
            out.push(format!("{scope} variable “{n}” is defined twice"));
        }
        seen.push(n);
    }
    out
}

// ---- model references ------------------------------------------------------------------------

/// A model reference may read the model name from an environment variable:
/// `$LLM_MODEL` or `$LLM_MODEL|anthropic:claude-sonnet-5-5` (the part after `|` is the fallback).
/// Returns `(variable, fallback)` for such a reference.
pub fn model_var(spec: &str) -> Option<(&str, Option<&str>)> {
    let rest = spec.trim().strip_prefix('$')?;
    let (var, fallback) = match rest.split_once('|') {
        Some((v, f)) => (v.trim(), Some(f.trim())),
        None => (rest.trim(), None),
    };
    valid_name(var).then_some((var, fallback.filter(|f| !f.is_empty())))
}

/// The model name `spec` stands for, given a way to look variables up.
pub fn resolve_model(spec: &str, lookup: &dyn Fn(&str) -> Option<String>) -> String {
    match model_var(spec) {
        Some((var, fallback)) => lookup(var).filter(|v| !v.is_empty()).or_else(|| fallback.map(str::to_string)).unwrap_or_default(),
        None => spec.trim().to_string(),
    }
}

/// The API-key variable a `provider:model` name needs, for the providers LangChain commonly uses.
pub fn required_key(model: &str) -> Option<&'static str> {
    let provider = model.split_once(':')?.0.trim().to_lowercase();
    Some(match provider.as_str() {
        "anthropic" => "ANTHROPIC_API_KEY",
        "openai" => "OPENAI_API_KEY",
        "groq" => "GROQ_API_KEY",
        "google_genai" | "google-genai" => "GOOGLE_API_KEY",
        "mistralai" => "MISTRAL_API_KEY",
        "cohere" => "COHERE_API_KEY",
        "fireworks" => "FIREWORKS_API_KEY",
        "together" => "TOGETHER_API_KEY",
        _ => return None,
    })
}

// ---- persistence -------------------------------------------------------------------------------

pub fn to_json(vars: &[EnvVar], keep_secrets: bool) -> Value {
    Value::Arr(
        vars.iter()
            .map(|v| {
                let value = if v.is_secret() && !keep_secrets { "" } else { v.value.as_str() };
                let mut e = vec![("name", string(&v.name)), ("value", string(value)), ("secret", Value::Bool(v.is_secret()))];
                if !v.description.trim().is_empty() {
                    e.push(("description", string(v.description.trim())));
                }
                if v.optional {
                    e.push(("optional", Value::Bool(true)));
                }
                obj(e)
            })
            .collect(),
    )
}

pub fn from_json(v: Option<&Value>) -> Vec<EnvVar> {
    v.map_or(&[][..], Value::arr)
        .iter()
        .map(|e| EnvVar { name: e.s("name"), value: e.s("value"), secret: e.b("secret"), description: e.s("description"), optional: e.b("optional") })
        .collect()
}

/// `.env.example` text: every name, with the value only for non-secret variables.
pub fn example_file(vars: &[EnvVar]) -> String {
    let mut s = String::from("# Environment variables used by this workflow (generated by Graphelier).\n# Copy to .env and fill in the secret values; never commit real keys.\n");
    for v in vars.iter().filter(|v| valid_name(v.name.trim())) {
        let value = if v.is_secret() { "" } else { v.value.as_str() };
        for line in v.description.trim().lines() {
            s.push_str(&format!("# {}\n", line.trim()));
        }
        if v.optional {
            s.push_str("# optional\n");
        }
        s.push_str(&format!("{}={}\n", v.name.trim(), value));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    #[test]
    fn a_secret_looking_name_is_kept_out_of_files_even_when_the_box_was_not_ticked() {
        let vars = vec![EnvVar::new("OPENAI_API_KEY", "sk-live-123456", false), EnvVar::new("STRIPE_SECRET", "abcd1234", false), EnvVar::new("LANGFUSE_PUBLIC_KEY", "pk-lf-1", false), EnvVar::new("LLM_MODEL", "x:y", false)];
        let text = json::to_string(&to_json(&vars, false));
        assert!(!text.contains("sk-live-123456") && !text.contains("abcd1234"), "{text}");
        assert!(text.contains("pk-lf-1") && text.contains("x:y"), "public values stay: {text}");
        let back = from_json(Some(&to_json(&vars, false)));
        assert!(back[0].secret && back[1].secret && !back[2].secret && !back[3].secret);
        let ex = example_file(&vars);
        assert!(!ex.contains("sk-live-123456") && ex.contains("OPENAI_API_KEY=\n") && ex.contains("LLM_MODEL=x:y"), "{ex}");
        let mut g = crate::model::Graph::default();
        g.env = vars;
        assert!(crate::ci::needs(&g).secrets.contains(&"STRIPE_SECRET".to_string()));
    }

    #[test]
    fn workflow_variables_override_global_ones_and_empty_values_are_skipped() {
        let global = vec![EnvVar::new("OPENAI_API_KEY", "g-key", true), EnvVar::new("OPENAI_BASE_URL", "http://global", false), EnvVar::new("EMPTY", "", false)];
        let local = vec![EnvVar::new("OPENAI_BASE_URL", "http://local", false), EnvVar::new("OPENAI_API_KEY", "", true), EnvVar::new("bad name", "x", false)];
        let m = merge(&global, &local);
        assert_eq!(m, vec![("OPENAI_API_KEY".to_string(), "g-key".to_string()), ("OPENAI_BASE_URL".to_string(), "http://local".to_string())]);
    }

    #[test]
    fn model_references_read_an_env_var_with_a_fallback() {
        assert_eq!(model_var("$LLM_MODEL"), Some(("LLM_MODEL", None)));
        assert_eq!(model_var("$LLM_MODEL|anthropic:claude-sonnet-5-5"), Some(("LLM_MODEL", Some("anthropic:claude-sonnet-5-5"))));
        assert_eq!(model_var("anthropic:x"), None);
        assert_eq!(model_var("$not valid"), None);
        let set = |k: &str| (k == "LLM_MODEL").then(|| "openai:gpt-4o".to_string());
        let unset = |_: &str| None;
        assert_eq!(resolve_model("$LLM_MODEL|a:b", &set), "openai:gpt-4o");
        assert_eq!(resolve_model("$LLM_MODEL|a:b", &unset), "a:b");
        assert_eq!(resolve_model("$LLM_MODEL", &unset), "");
        assert_eq!(resolve_model(" a:b ", &unset), "a:b");
    }

    #[test]
    fn provider_prefixes_map_to_key_variables() {
        assert_eq!(required_key("anthropic:claude-sonnet-5-5"), Some("ANTHROPIC_API_KEY"));
        assert_eq!(required_key("openai:gpt-4o"), Some("OPENAI_API_KEY"));
        assert_eq!(required_key("ollama:llama3"), None);
        assert_eq!(required_key("no-provider"), None);
    }

    #[test]
    fn secrets_are_dropped_from_project_json() {
        let vars = vec![EnvVar::new("OPENAI_API_KEY", "sk-secret", true), EnvVar::new("OPENAI_BASE_URL", "http://x", false)];
        let public = json::to_string(&to_json(&vars, false));
        assert!(!public.contains("sk-secret") && public.contains("http://x"), "{public}");
        let private = json::to_string(&to_json(&vars, true));
        assert!(private.contains("sk-secret"), "{private}");
    }

    #[test]
    fn example_file_never_contains_secret_values() {
        let s = example_file(&[EnvVar::new("OPENAI_API_KEY", "sk-secret", true), EnvVar::new("LLM_MODEL", "openai:gpt-4o", false)]);
        assert!(!s.contains("sk-secret"));
        assert!(s.contains("OPENAI_API_KEY=\n") && s.contains("LLM_MODEL=openai:gpt-4o\n"), "{s}");
    }

    #[test]
    fn name_problems_are_reported() {
        let p = problems(&[EnvVar::new("A", "", false), EnvVar::new("A", "", false), EnvVar::new("1x", "", false)], "Workflow");
        assert_eq!(p.len(), 2, "{p:?}");
    }

    /// The `GRAPHLR_` names a Markdown file puts between backticks.
    fn graphlr_names_in(markdown: &str) -> Vec<&str> {
        let mut names: Vec<&str> = markdown
            .split('`')
            .enumerate()
            .filter(|(i, _)| i % 2 == 1)
            .map(|(_, s)| s)
            .filter(|s| s.starts_with("GRAPHLR_") && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'))
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    #[test]
    fn every_graphlr_variable_in_the_reference_is_offered_or_listed_as_not_offered() {
        let reference = include_str!("../docs/reference/environment.md");
        let offered: Vec<&str> = PRESETS.iter().flat_map(|(_, names)| names.iter().map(|(name, _)| *name)).collect();
        let documented = graphlr_names_in(reference);
        let missing: Vec<&&str> = documented.iter().filter(|n| !offered.contains(n) && !NOT_OFFERED.contains(n)).collect();
        assert!(missing.is_empty(), "documented but neither offered by Add variable nor listed in NOT_OFFERED: {missing:?}");
        let unknown: Vec<&&str> = offered.iter().filter(|n| n.starts_with("GRAPHLR_") && !documented.contains(n)).collect();
        assert!(unknown.is_empty(), "offered by Add variable but not in docs/reference/environment.md: {unknown:?}");
        let stale: Vec<&&str> = NOT_OFFERED.iter().filter(|n| !documented.contains(n)).collect();
        assert!(stale.is_empty(), "listed in NOT_OFFERED but not documented: {stale:?}");
    }

    #[test]
    fn tracing_status_follows_the_langfuse_variables() {
        let with = |pairs: &'static [(&str, &str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        assert_eq!(tracing(&with(&[])), Tracing::Off);
        assert_eq!(tracing(&with(&[("LANGFUSE_PUBLIC_KEY", "pk")])), Tracing::Incomplete("LANGFUSE_SECRET_KEY"));
        assert_eq!(tracing(&with(&[("LANGFUSE_SECRET_KEY", "sk"), ("LANGFUSE_PUBLIC_KEY", " ")])), Tracing::Incomplete("LANGFUSE_PUBLIC_KEY"));
        assert_eq!(tracing(&with(&[("LANGFUSE_PUBLIC_KEY", "pk"), ("LANGFUSE_SECRET_KEY", "sk")])), Tracing::On { host: None });
        assert_eq!(
            tracing(&with(&[("LANGFUSE_PUBLIC_KEY", "pk"), ("LANGFUSE_SECRET_KEY", "sk"), ("LANGFUSE_HOST", "http://lf:3000")])),
            Tracing::On { host: Some("http://lf:3000".into()) }
        );
        assert_eq!(tracing(&with(&[("LANGFUSE_PUBLIC_KEY", "pk"), ("LANGFUSE_SECRET_KEY", "sk"), ("GRAPHLR_LANGFUSE", "0")])), Tracing::Disabled);
    }

    #[test]
    fn tracing_for_reads_workflow_over_global_variables() {
        let global = vec![EnvVar::new("LANGFUSE_PUBLIC_KEY", "pk", false), EnvVar::new("LANGFUSE_SECRET_KEY", "sk", true), EnvVar::new("LANGFUSE_HOST", "http://global", false)];
        let local = vec![EnvVar::new("LANGFUSE_HOST", "http://local", false)];
        assert_eq!(tracing_for(&global, &local), Tracing::On { host: Some("http://local".into()) });
    }
}
