//! Environment variables for runs.
//!
//! Two levels: **global** variables (stored in a settings file on this computer, applied to every
//! run started from Relay) and **workflow** variables (saved in the project file). A workflow
//! variable overrides a global one of the same name; both override the environment Relay itself was
//! started with. Variables marked *secret* are masked in the UI, never written to a project file
//! and never written into exported Python (the generated code only *reads* `os.environ`).

use std::path::{Path, PathBuf};

use crate::json::{self, obj, string, Value};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct EnvVar {
    pub name: String,
    pub value: String,
    pub secret: bool,
}

impl EnvVar {
    pub fn new(name: &str, value: &str, secret: bool) -> Self {
        Self { name: name.into(), value: value.into(), secret }
    }
}

/// Ready-made groups for "Add variable".
pub const PRESETS: [(&str, &[(&str, bool)]); 7] = [
    ("OpenAI (key + base URL)", &[("OPENAI_API_KEY", true), ("OPENAI_BASE_URL", false)]),
    ("Anthropic (key)", &[("ANTHROPIC_API_KEY", true)]),
    ("Default model (LLM_MODEL)", &[("LLM_MODEL", false)]),
    ("Model timeout and retries", &[("LLM_TIMEOUT", false), ("LLM_MAX_RETRIES", false)]),
    ("Groq (key)", &[("GROQ_API_KEY", true)]),
    ("Google Gemini (key)", &[("GOOGLE_API_KEY", true)]),
    ("Langfuse tracing (keys + host)", &LANGFUSE_VARS),
];

/// What Langfuse needs. The public key is an identifier, not a secret; the host is only for
/// self-hosted instances (the SDK defaults to Langfuse Cloud).
pub const LANGFUSE_VARS: [(&str, bool); 3] = [("LANGFUSE_PUBLIC_KEY", false), ("LANGFUSE_SECRET_KEY", true), ("LANGFUSE_HOST", false)];

/// Whether a run will be traced to Langfuse (decided by `tools/relay_runner.py` from the same variables).
#[derive(Debug, PartialEq, Eq)]
pub enum Tracing {
    /// No Langfuse variable is set.
    Off,
    /// `RELAY_LANGFUSE=0`.
    Disabled,
    /// Only one of the two keys is set; names the missing one.
    Incomplete(&'static str),
    /// Both keys are set; `host` is `None` for Langfuse Cloud.
    On { host: Option<String> },
}

/// Tracing status for the variables `lookup` sees (workflow, global, then the process environment).
pub fn tracing(lookup: &dyn Fn(&str) -> Option<String>) -> Tracing {
    let get = |k: &str| lookup(k).filter(|v| !v.trim().is_empty());
    if get("RELAY_LANGFUSE").is_some_and(|v| v.trim() == "0") {
        return Tracing::Disabled;
    }
    match (get("LANGFUSE_PUBLIC_KEY"), get("LANGFUSE_SECRET_KEY")) {
        (Some(_), Some(_)) => Tracing::On { host: get("LANGFUSE_HOST").or_else(|| get("LANGFUSE_BASE_URL")) },
        (Some(_), None) => Tracing::Incomplete("LANGFUSE_SECRET_KEY"),
        (None, Some(_)) => Tracing::Incomplete("LANGFUSE_PUBLIC_KEY"),
        (None, None) => Tracing::Off,
    }
}

/// `tracing` for what a run started now would get: `global` and `local` over the process environment.
pub fn tracing_for(global: &[EnvVar], local: &[EnvVar]) -> Tracing {
    let merged = merge(global, local);
    tracing(&|k| merged.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).or_else(|| std::env::var(k).ok()))
}

pub fn valid_name(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The variables a run gets: `global`, overridden by `local` (same name). Entries with an empty name
/// or an empty value are skipped (an empty value means "not set here").
pub fn merge(global: &[EnvVar], local: &[EnvVar]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for v in global.iter().chain(local) {
        let name = v.name.trim();
        if name.is_empty() || v.value.is_empty() || !valid_name(name) {
            continue;
        }
        match out.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = v.value.clone(),
            None => out.push((name.to_string(), v.value.clone())),
        }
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
                let value = if v.secret && !keep_secrets { "" } else { v.value.as_str() };
                obj(vec![("name", string(&v.name)), ("value", string(value)), ("secret", Value::Bool(v.secret))])
            })
            .collect(),
    )
}

pub fn from_json(v: Option<&Value>) -> Vec<EnvVar> {
    v.map_or(&[][..], Value::arr)
        .iter()
        .map(|e| EnvVar { name: e.s("name"), value: e.s("value"), secret: e.b("secret") })
        .collect()
}

/// Folder for Relay's per-user settings (`RELAY_CONFIG_DIR` overrides it).
pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("RELAY_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d));
    }
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support/Relay"))
    } else if cfg!(windows) {
        var("APPDATA").map(|h| h.join("Relay"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config"))).map(|h| h.join("relay"))
    }
}

pub fn settings_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("settings.json"))
}

/// Read the global variables from `path`; a missing or unreadable file is "no variables".
pub fn load_from(path: &Path) -> Vec<EnvVar> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| json::parse(&t).ok())
        .map(|v| from_json(v.get("env")))
        .unwrap_or_default()
}

/// Choices the user made that Relay remembers between sessions (in the same private settings file as
/// the global variables). `None`: never chosen, use the default.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Prefs {
    /// Run with the offline mock model.
    pub run_mock: Option<bool>,
    /// Stop a run when a node makes this many similar tool calls among its latest calls; 0 = never.
    pub loop_stop: Option<u32>,
    /// Ask OpenAI models for the Responses API (`use_responses_api=True`) in live runs.
    pub responses_api: Option<bool>,
}

pub fn load_prefs_from(path: &Path) -> Prefs {
    let v = std::fs::read_to_string(path).ok().and_then(|t| json::parse(&t).ok());
    let Some(v) = v else { return Prefs::default() };
    Prefs { run_mock: v.get("run_mock").and_then(Value::bool), loop_stop: v.get("loop_stop").and_then(Value::num).map(|n| n.clamp(0.0, 1000.0) as u32), responses_api: v.get("responses_api").and_then(Value::bool) }
}

/// Write the global variables (including secrets) to `path`, readable by the current user only. The
/// remembered choices in the same file are kept.
pub fn save_to(path: &Path, vars: &[EnvVar]) -> Result<(), String> {
    write_settings(path, vars, load_prefs_from(path))
}

/// Remember the choices, leaving the variables as they are. A settings file that cannot be read as JSON
/// is not overwritten (it may hold keys the user still wants).
pub fn save_prefs_to(path: &Path, prefs: Prefs) -> Result<(), String> {
    if path.exists() {
        let ok = std::fs::read_to_string(path).ok().is_some_and(|t| json::parse(&t).is_ok());
        if !ok {
            return Err(format!("{} is not valid JSON; left unchanged", path.display()));
        }
    }
    write_settings(path, &load_from(path), prefs)
}

fn write_settings(path: &Path, vars: &[EnvVar], prefs: Prefs) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
    }
    let mut items = vec![("env", to_json(vars, true))];
    if let Some(m) = prefs.run_mock {
        items.push(("run_mock", Value::Bool(m)));
    }
    if let Some(n) = prefs.loop_stop {
        items.push(("loop_stop", crate::json::num(n)));
    }
    if let Some(b) = prefs.responses_api {
        items.push(("responses_api", Value::Bool(b)));
    }
    let text = json::to_string_pretty(&obj(items));
    let tmp = path.with_extension("json.tmp");
    write_private(&tmp, &text).map_err(|e| format!("couldn't write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("couldn't write {}: {e}", path.display()))
}

#[cfg(unix)]
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    f.write_all(text.as_bytes())
}

#[cfg(not(unix))]
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)
}

pub fn load_global() -> Vec<EnvVar> {
    settings_path().map(|p| load_from(&p)).unwrap_or_default()
}

/// The remembered choices from the last session.
pub fn load_prefs() -> Prefs {
    settings_path().map(|p| load_prefs_from(&p)).unwrap_or_default()
}

pub fn save_prefs(prefs: Prefs) -> Result<(), String> {
    let p = settings_path().ok_or("no settings folder on this system")?;
    save_prefs_to(&p, prefs)
}

pub fn save_global(vars: &[EnvVar]) -> Result<(), String> {
    let p = settings_path().ok_or("no settings folder on this system")?;
    save_to(&p, vars)
}

/// `.env.example` text: every name, with the value only for non-secret variables.
pub fn example_file(vars: &[EnvVar]) -> String {
    let mut s = String::from("# Environment variables used by this workflow (generated by Relay).\n# Copy to .env and fill in the secret values; never commit real keys.\n");
    for v in vars.iter().filter(|v| valid_name(v.name.trim())) {
        let value = if v.secret { "" } else { v.value.as_str() };
        s.push_str(&format!("{}={}\n", v.name.trim(), value));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn secrets_are_dropped_from_project_json_but_kept_in_the_private_settings_file() {
        let vars = vec![EnvVar::new("OPENAI_API_KEY", "sk-secret", true), EnvVar::new("OPENAI_BASE_URL", "http://x", false)];
        let public = json::to_string(&to_json(&vars, false));
        assert!(!public.contains("sk-secret") && public.contains("http://x"), "{public}");
        let dir = std::env::temp_dir().join(format!("relay-env-test-{}", std::process::id()));
        let path = dir.join("settings.json");
        save_to(&path, &vars).unwrap();
        assert_eq!(load_from(&path), vars);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(load_from(&dir.join("missing.json")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remembered_choices_survive_restarts_and_variable_edits() {
        let dir = std::env::temp_dir().join(format!("relay-prefs-test-{}", std::process::id()));
        let path = dir.join("settings.json");
        assert_eq!(load_prefs_from(&path), Prefs::default(), "never chosen");
        let prefs = Prefs { run_mock: Some(false), loop_stop: Some(5), responses_api: Some(true) };
        save_prefs_to(&path, prefs).unwrap();
        assert_eq!(load_prefs_from(&path), prefs);
        let vars = vec![EnvVar::new("OPENAI_API_KEY", "sk-secret", true)];
        save_to(&path, &vars).unwrap(); // editing the variables keeps the choices
        assert_eq!(load_prefs_from(&path), prefs);
        save_prefs_to(&path, Prefs { run_mock: Some(true), ..prefs }).unwrap(); // and choosing keeps the variables
        assert_eq!(load_from(&path), vars);
        assert_eq!(load_prefs_from(&path), Prefs { run_mock: Some(true), ..prefs });
        std::fs::write(&path, "{ not json").unwrap();
        assert!(save_prefs_to(&path, prefs).is_err(), "a damaged file is left alone");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
        let _ = std::fs::remove_dir_all(&dir);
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
        assert_eq!(tracing(&with(&[("LANGFUSE_PUBLIC_KEY", "pk"), ("LANGFUSE_SECRET_KEY", "sk"), ("RELAY_LANGFUSE", "0")])), Tracing::Disabled);
    }

    #[test]
    fn tracing_for_reads_workflow_over_global_variables() {
        let global = vec![EnvVar::new("LANGFUSE_PUBLIC_KEY", "pk", false), EnvVar::new("LANGFUSE_SECRET_KEY", "sk", true), EnvVar::new("LANGFUSE_HOST", "http://global", false)];
        let local = vec![EnvVar::new("LANGFUSE_HOST", "http://local", false)];
        assert_eq!(tracing_for(&global, &local), Tracing::On { host: Some("http://local".into()) });
    }
}
