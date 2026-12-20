# Settings tab: design plan (revision 3)

Status: proposal, nothing implemented. Revision 3. Revision 2 folded in the decisions made after the first draft
(section 1) and changed the model from "shared variables + profiles" to **one Default profile that other profiles inherit
from**. Written against the code as of this working tree (`env.rs`, `settings_view.rs`, `runlog.rs`,
`runview.rs`, `runner.rs`, `project.rs`, `docs.rs`, `chrome.rs`). Revision 3: **a workflow's own value of a
variable always wins over any profile** (the order Relay has today), so refinement D of revision 2 is dropped, and
`RELAY_PROJECT_DIR` is defined per workflow, not in a profile.

---------------------------------------------------------------------------------------------------------

## 1. Decisions

| # | Topic | Decision | Review |
| --- | --- | --- | --- |
| 1 | Where settings live | An **in-app tab**, like a workflow tab (singleton, closable, `Cmd/Ctrl+,`) | accepted; details in 4.1 |
| 2 | Variables | Everything is a **profile**. The *Default* profile defines every variable and its default value; other profiles inherit it and change values only. Global variables are for Relay's local runner; production supplies its own values. **A workflow's own value overrides every profile, for every variable** | accepted with **three refinements** (3.1, 3.4); precedence as the user stated |
| 3 | Tool library | Tools carry a **version**; a copy in a workflow knows where it came from and can be updated. Also offer the library as a **Python package** that exported workflows import | **confirmed**: both delivery modes, project keeps a snapshot (3.5) |
| 4 | Profile in the workflow | Not stored. Values are supplied at run time (Relay locally, the CI system in production) | accepted; this also removes the planned `.relay/local.json` |
| 5 | Secrets | `settings.json` with mode 0600 now; OS keychain evaluated later | accepted; evaluation is a separate item (phase 6) |
| 6 | Mock / Live | A profile can set it | accepted; interplay with the header switch in 3.2 |

Refinements for #2 (section 12):

* **A. Four cell states, not two.** A profile cell is *inherit*, *value*, *from shell* or *unset*. Without *unset*
  an inheriting "Offline" profile cannot switch Langfuse or an API key **off**, so offline runs would still
  trace and call out.
* **B. A profile may add a variable.** The variable is created in Default (empty there), so "Default defines every
  variable" still holds, and nobody has to leave the profile they are editing.
* **C. The workflow declares what it needs.** Today's workflow *Environment* table becomes "Variables this
  workflow uses" (name, secret?, description, required?, optional non-secret value). It stays the **highest layer**
  for local runs and is the **contract with production** (3.4).
* **D. (dropped)** Revision 2 proposed putting profiles above workflow values. The decision is the opposite: the
  workflow value wins, for every variable. Nothing changes from today's behaviour, so there is no migration
  impact from precedence.

---------------------------------------------------------------------------------------------------------

## 2. What exists today (unchanged survey)

| Thing | Scope | Stored in | Edited in |
| --- | --- | --- | --- |
| Global variables (`App::global_env`) | this computer | `settings.json` (0600) `env` | State & tools -> Environment -> *Global* |
| Workflow variables (`Graph::env`) | workflow | `*.relay.json` `env` (secret values dropped) | State & tools -> Environment -> *This workflow* |
| Mock / Live, auto-stop, Responses API | this computer | `settings.json` flat keys (`env::Prefs`) | Run tab header switch and Options |
| Pause after each step | session | `RunState::step_mode` | Run tab Options |
| Python interpreter | tab, session | `RunState::python`, default `runner::default_python(cwd)` | Run tab Options (bottom) |
| Tools | workflow | `*.relay.json` `tools` (each workflow holds copies; `dev_pipeline` has 13) | State & tools -> Tools |
| Default model, recursion limit, checkpointer | workflow | `*.relay.json` `settings` | State & tools -> Workflow |
| Run history retention | this computer | constant `history::KEEP_RUNS = 30` | nowhere |

Problems: global configuration is edited in several places; there is no way to switch credential sets; the Python
choice is per tab, lost on restart, and `.venv` is looked up in the *launch* directory (which is `/` when the app
is started from the Dock); tools are copied into each workflow; `env::write_settings` rebuilds the file from the
keys it knows, so any other key is dropped on the next save.

One concrete example from this machine's settings file: it holds `OPENAI_API_KEY`, `OPENAI_BASE_URL`,
`LLM_MODEL`, `LANGFUSE_*`, `LLM_TIMEOUT` ... and also `RELAY_PROJECT_DIR`, which is really a *per-project* value.
In a profile it would apply to every workflow. It is a *per-workflow* value: define it in the workflow's variables,
where it wins over everything else (when a workflow does not set it, Relay derives it from the project folder, as
today). The migration (6.1) points this out instead of silently carrying it.

---------------------------------------------------------------------------------------------------------

## 3. Concepts

### 3.1 Profiles with inheritance

```
Default profile                         the schema: every variable, its secret flag, description and default value
  ├─ Anthropic (work)                   changes values only (plus 3.1-B additions)
  ├─ OpenAI (personal)
  └─ Local Ollama                       may switch things off with "unset"
```

**Variable definition** (lives in Default only): `{ name, secret, description, value }`. The secret flag belongs to the
definition, not to a cell, so a profile can never turn a secret into a visible value.

**Cell of a non-default profile**, per variable:

| State | Meaning | Shown as |
| --- | --- | --- |
| inherit (no entry) | use Default's value | grey text, "from Default" |
| value | this profile's own value | normal / masked |
| from shell | read the variable from the environment Relay was started from | "from shell" tag |
| unset | the variable is **not** passed to the run, even though Default has a value | struck-through "unset" |

Adding a variable from a non-default profile (B) creates the definition in Default with an empty value and a value in
the profile. Renaming or deleting a variable acts on every profile (with a confirmation that lists them).
Default cannot be deleted or renamed. Profiles do not inherit from each other: one level keeps the matrix
readable and the "where does this value come from" answer a single hop.

**Per-profile run settings** (each *inherit* by default, Default holds the real value):

| Setting | Values | Notes |
| --- | --- | --- |
| Mode | Mock / Live | decision 6 |
| Python interpreter | Auto / one of the interpreter list | Auto = `.venv` / `venv` next to the saved project, else `python3` |
| Use Responses API | on / off | belongs with the OpenAI profile; today a global Run option |

The auto-stop-on-repeats setting stays global (it is about Relay's loop detector, not about a provider).

**Effective environment of a local run** (lowest to highest):

```
  1. the shell Relay was started from
  2. Default profile
  3. the selected profile   after applying its four cell states
  4. the workflow's own values   (State & tools -> variables this workflow uses; empty = "not set here")
```

The same rule for every variable, with no exceptions: **whatever a workflow defines wins**, so `RELAY_PROJECT_DIR`,
a pinned base URL or a workflow-specific `LLM_MODEL` stay with the workflow whichever profile is selected. This is
today's order, so nothing changes for existing workflows.

Consequences worth knowing:

* A workflow value cannot be *unset* by a profile (it is above it). To make a workflow follow the profile, leave its
  value empty or remove the row; the Effective-environment view names the layer of each value, so a pinned value that
  hides a profile's one is visible.
* Workflow values apply to **Relay's local runs**. The exported module only reads `os.environ`, so in production the
  workflow's non-secret values serve as documented defaults (`.env.example`), not as applied values.

**Which profile is selected**: UI state, not saved with the workflow (decision 4). A global *active profile* is
remembered between sessions; each open workflow tab starts with it and may be switched independently during the
session (so one tab can run Local while another runs Work). The chip in the run controls shows it; the history entry
records its *name*.

### 3.2 Mock / Live and the header switch

The header **Mock | Live** switch stays as a quick override. Selecting a profile sets the switch to the profile's
mode (shown as "Live (from Work)"). The user may flip the switch for that tab; it is not written back to the profile
unless they use *Save as profile default* in the switch's menu. This replaces the global `run_mock` memory: on
restart the active profile decides. Safe default: Default profile mode is **Mock**.

### 3.3 Python interpreters

* **Entry**: `{ id, label, path }` plus a non-persistent check result (version, `langgraph`, `langchain`, `langfuse`,
  provider packages).
* **Resolution**: the selected profile's interpreter, else Default's; **Auto** means `.venv` / `venv` next to the
  saved project file (not the launch directory), else `python3`. The UI always shows the winner and the reason.
* **Detect** only lists paths (project folder, `PATH`, `~/.pyenv/versions/*`, conda / mamba envs, uv pythons) and
  executes nothing. **Verify** (explicit click) runs `<python> -I -c <fixed script>` on a worker thread.
* Relay never installs packages; a failed check shows the `pip install ...` line to copy.

### 3.4 Production: what Relay gives, what it does not

Relay's profiles are for **local runs only**. Production, CI or a server supplies its own environment. To make that
hand-over reliable, the workflow carries a **contract**, and Relay can export it:

| Piece | Where | Content |
| --- | --- | --- |
| Declared variables (C) | project file, `env` | name, secret?, description, optional non-secret value (also the local override), *required?*; **never a secret value** |
| `.env.example` | exported (already exists) | names, and non-secret defaults |
| `requirements.txt` | exported (new) | `langgraph`, `langchain`, the provider packages the workflow's models need, `langfuse` when tracing is declared, and the tool package pin when 3.5 package mode is on |
| CI snippet | exported (new, optional) | a GitHub Actions job whose `env:` block maps each declared secret to `${{ secrets.NAME }}` and each non-secret to `${{ vars.NAME }}` |

In Relay, a **"Production check"** view lists each declared variable against a chosen profile ("provided / missing /
only has a default") so the user sees what production will have to set before shipping. A profile can be flagged
**reference only** (it documents production's non-secret values, cannot be selected for a run) if you want that; it is
off by default.

Alternatives I considered and rejected: (1) storing a production profile in the workflow file (risks secrets in git and
contradicts decision 4); (2) a second "runtime" settings object separate from profiles (two concepts for one idea).

### 3.5 Tool library: versions, copies, and an importable package

**Library tool**: a `ToolDef` plus `{ id, version (integer, bumped on each Save), updated, requires: [ENV_NAME] }`, one
file per tool in `<config>/tools/` (a folder can live in git; more folders can be added). *Starter tools* (today's
`tooltpl` presets and the built-ins) appear read-only with *Duplicate to My tools*.

**In a workflow, a tool is a snapshot with an origin**: adding it copies the code into the project file and records
`origin { library, version, hash }`. The snapshot keeps a project openable and runnable on a machine without the
library. The card shows a state:

| State | Meaning | Actions |
| --- | --- | --- |
| up to date | hash equals the library's | detach |
| newer in library | library moved on, the copy did not | **Update to vN** (diff first), detach |
| edited here | the copy differs from its origin | **Save to library** (-> vN+1), revert, detach |
| both changed | | diff, then choose |
| not found | library entry missing on this machine | behaves as a normal tool |

**Two export modes per workflow** (default **Embed**), chosen in State & tools -> Tools -> *Tool source*:

| | Embed (today) | Package |
| --- | --- | --- |
| Generated module | the tool's code is inlined | `from relay_tools import read_file` |
| Standalone? | yes | needs the package installed |
| Fixes propagate | by Update in each workflow | by upgrading the package |
| Reproducible | by the file alone | by the pin in `requirements.txt` (`relay-tools==N`) |
| Relay's own runs | as today | the library folder is put on `PYTHONPATH` so no install is needed locally |

*How the package is made*: **Build tool package...** writes a Python package folder from the library (one module per
tool, an `__init__` that exposes each as a LangChain `@tool`, a `pyproject.toml`, a version = library revision). The
user publishes it however they like (git tag, internal index); Relay does not publish anything. Because the project
snapshot is always kept, switching between Embed and Package never loses code.

I read "imported by the main runner and shared with the workflow during execution" as **the exported module imports
the package**. I rejected the other reading, `relay_runner.py` injecting tools into a module that does not mention
them: the same file would behave differently under Relay and under CI, which breaks the "what you export is what runs"
property. Tell me if you meant the injection.

---------------------------------------------------------------------------------------------------------

## 4. The Settings tab

### 4.1 Mechanics

* A **special tab** at the right end of the workflow tab row (gear icon, "Settings"), singleton, closable, opened by a
  gear button in the top bar and `Cmd/Ctrl+,`. It is **not** a `Doc`: `App` gets `settings_open` and
  `settings_active`; `docs.rs` capture / install stay as they are, and choosing a workflow tab clears
  `settings_active`. Runs in workflow tabs continue while Settings is shown.
* While Settings is active the second row (Graph / State & tools / Run) is replaced by the page navigation, and the run
  controls (status pill, Mock | Live, Run / Stop) are hidden, because Settings is not a workflow.
* Edits apply at once and are written with the existing atomic 0600 writer (debounced). No Apply / Cancel; deleting
  a profile, a variable or a library tool asks once.
* Everything renders through the normal frame, so the existing headless render helpers test it with no special
  path (the native-window fallback from revision 1 is gone).

### 4.2 Wireframes

```
 [ Support triage ×] [ Dev pipeline ×] [ ⚙ Settings × ]                                       Relay
 ┌───────────────┬────────────────────────────────────────────────────────────────────────────────┐
 │ General       │ PROFILES            [+ New profile] [Duplicate] [Import .env…]                  │
 │ Profiles   ◀  │                                                                                │
 │ Python        │               Default      Anthropic (work)   OpenAI (personal)   Local Ollama │
 │ Tool library  │ Mode          Mock         Live               Live                Live         │
 │ Run           │ Interpreter   Auto         conda-lg           (Default)           (Default)    │
 │ New workflows │ Responses API off          (Default)          on                  (Default)    │
 │ Models        │ ───────────────────────────────────────────────────────────────────────────── │
 │ History       │ OPENAI_API_KEY 🔒 ••••         (Default)      ••••••              unset        │
 │ Files         │ OPENAI_BASE_URL  https://…     (Default)      (Default)           http://local │
 │               │ ANTHROPIC_API_KEY 🔒 –         ••••••         –                   unset        │
 │               │ LLM_MODEL        openai:gpt-.. anthropic:..   (Default)           ollama:llama │
 │               │ LANGFUSE_PUBLIC_KEY 🔒 ••••    (Default)      (Default)           unset        │
 │               │ [+ Add variable ▾]   Cell menu: Inherit · Value… · From shell · Unset          │
 │               │ Active profile for new tabs: ( Anthropic (work) ▾ )                            │
 └───────────────┴────────────────────────────────────────────────────────────────────────────────┘
```

The **matrix** (rows = variables, columns = profiles) is the main editor: one glance shows what differs between
environments, which is the point of profiles. A narrow window falls back to a profile selector with one list.

```
Python page   Using for runs of "Anthropic (work)": ~/anaconda3/envs/lg/bin/python  (why: profile setting)
              [Detect…] [+ Add path…]
              conda-lg   ~/anaconda3/envs/lg/bin/python   3.12.4  langgraph 1.2 ✓  langchain ✓  langfuse –   [Verify] [x]
              Missing package?  pip install langgraph langchain langchain-anthropic                          [Copy]

Tool library  My tools   read_file v3  (used in: dev_pipeline, support_triage)  [Edit] [Duplicate] [x]
              Starter    list_dir · read_file · grep · git_diff · … (read-only)  [Duplicate to My tools]
              [Build tool package…]   Library folders: ~/…/Relay/tools  [+ Add folder…]

Workflow tab, State & tools:
  Variables this workflow uses   OPENAI_API_KEY 🔒 required · LLM_MODEL (default openai:gpt-5) · RELAY_PROJECT_DIR
                                 Production check: [profile ▾]  provided 5 · missing 0 · default only 1     [Export for CI…]
  Tools   Tool source ( Embed | Package )   read_file  from library v3 · ● v4 available  [Update…] [Detach]

Run controls (right end of the tab row)   Profile: Anthropic (work) ▾   [Mock | Live]   [Run]
```

### 4.3 Pages

| Page | Content |
| --- | --- |
| General | where settings live, *Reveal*, export settings without secrets, import, reset |
| Profiles | the matrix, profile list actions, per-profile mode / interpreter / Responses API, `.env` import, *Effective environment* inspector (value masked, layer named) |
| Python | interpreter list, detect, verify, why |
| Tool library | library tools, folders, starter tools, usage, *Build tool package* |
| Run | auto-stop on repeats, pause-after-step default, wrap / follow defaults |
| New workflows | default model, recursion limit, checkpointer, workspace name |
| Models | provider -> key variable map (`env::required_key`), friendly editors for `LLM_MODEL`, `LLM_TIMEOUT`, `LLM_MAX_RETRIES`, Langfuse that **write variables** into the selected profile (config stays in the environment) |
| History | keep last N runs (replaces `KEEP_RUNS`), size cap, delete history |
| Files | list of every file Relay keeps for the user |

---------------------------------------------------------------------------------------------------------

## 5. Data and files

### 5.1 `settings.json` (0600) version 2

```json
{
  "version": 2,
  "profiles": [
    { "id": "default", "name": "Default", "mode": "mock", "interpreter": "auto", "responses_api": false,
      "variables": [
        {"name": "OPENAI_API_KEY", "secret": true,  "description": "", "value": "…"},
        {"name": "LLM_MODEL",      "secret": false, "description": "", "value": "openai:gpt-5"} ] },
    { "id": "work", "name": "Anthropic (work)", "mode": "live", "interpreter": "conda-lg",
      "cells": { "ANTHROPIC_API_KEY": {"value": "…"}, "LLM_MODEL": {"value": "anthropic:claude-sonnet-5-5"},
                 "OPENAI_API_KEY": {"unset": true}, "OPENAI_BASE_URL": {"from_shell": true} } }
  ],
  "active_profile": "work",
  "interpreters": [ {"id": "conda-lg", "label": "conda langgraph", "path": "/…/bin/python"} ],
  "tool_dirs": [],
  "defaults": { "default_model": "$LLM_MODEL|anthropic:claude-sonnet-5-5", "recursion_limit": 25, "checkpointer": false },
  "history": { "keep": 30 },
  "loop_stop": 8
}
```

Absent `mode` / `interpreter` / `responses_api` in a non-default profile means *inherit*. Absent cell means *inherit*.
**Unknown keys are preserved on every save** (read the object, replace the known keys, write it back). A file that is
not valid JSON is never overwritten (as `save_prefs_to` does today).

### 5.2 Project file (`*.relay.json`), additive

* `env` entries gain `description`, `required` (secret values still never written).
* `tools[].origin = { library, version, hash }` and a workflow-level `tool_source: "embed" | "package"`.
* `VERSION` + 1; older files load unchanged. **No profile name, interpreter path or variable value is added.**

### 5.3 Run history

`meta.json` gains `profile` (name only), shown in the History list.

---------------------------------------------------------------------------------------------------------

## 6. Migration and code plan

### 6.1 Migration of an existing `settings.json` (no `version`)

* `env` -> variables of the **Default** profile (secret flag and values kept); `run_mock` -> Default mode;
  `responses_api` -> Default; `loop_stop` stays global.
* One notice (not a blocking dialog) lists variables that look **project-specific** (`RELAY_PROJECT_DIR`): they are
  carried into Default as they were, and the notice offers *Move to the workflow...* (opens the workflow's variables with
  the value prefilled) and *Remove from Default*. No precedence notice is needed: the order does not change.
* Nothing is rewritten until the user changes something; the old file keeps loading.

### 6.2 Modules

| Module | Change |
| --- | --- |
| `config.rs` (new) | `Config { profiles, active_profile, interpreters, tool_dirs, defaults, history, loop_stop }`, `Profile`, `Cell`, `resolve(profile) -> Vec<(name, value, layer)>`, load / save (unknown keys kept), v1 migration. Takes over the persistence half of `env.rs`; `env.rs` keeps `EnvVar`, name checks, tracing, model helpers |
| `interp.rs` (new) | detect, resolve with reason, verify on a worker thread |
| `toollib.rs` (new) | library files, versions, hashes, origin state, diff, package builder |
| `settings_tab.rs` (new) | the page navigation and pages, including the profile matrix |
| `app.rs` | `global_env` -> `config`; `App::effective_env(tab)` is the **only** place that layers 1-4; `settings_open`, `settings_active`; shortcut; `profile` per tab |
| `docs.rs` / `chrome.rs` | per-tab profile (session only); extra tab entry at the end of the tab row; profile chip in `run_controls`; hide run controls on Settings |
| `runview.rs` | `run_env` uses `effective_env`; Scrubber built from the secret values of **every** profile (cheap; switching profiles can never expose a value); intro lines name the profile (names only); mode / interpreter / Responses API come from the profile |
| `model.rs` | `Graph::missing_env` over the effective list; `Graph.env` gains `description`, `required`; `ToolDef` gains `origin`, `requires` |
| `project.rs` | read / write the additive fields; `VERSION` + 1 |
| `export.rs` / `nodegen.rs` | Package mode emits `from relay_tools import ...`; `requirements.txt` and CI snippet exporters |
| `settings_view.rs` | Environment section becomes "Variables this workflow uses" + Production check; Tools section gets library actions and *Tool source* |
| `runlog.rs` (Run Options) | Python field and global counts become the compact summary (profile, interpreter and why, missing variables) |
| `history.rs` | `Meta.profile`; retention as a parameter |
| `runner.rs` | error text points to Settings -> Python |
| `AGENTS.md`, `README.md` | new section, layout table, test count |

---------------------------------------------------------------------------------------------------------

## 7. Phases

| Phase | Scope | Notes |
| --- | --- | --- |
| **0. Groundwork** | `config.rs` (v2 file, unknown-key preservation, migration), `App::effective_env`, `interp::resolve` with the project-folder fix; the existing Global table keeps working on top of Default | no visible change except the Python fix |
| **1. Settings tab + Python** | special tab, navigation, General, Python, Files; Run / New workflows pages move there | first visible slice |
| **2. Profiles** | matrix, four cell states, additions from any profile, per-profile mode / interpreter / Responses API, active profile + chip, Effective environment (with the layer of each value), `.env` import, `Meta.profile`, migration notice | the core of the request |
| **3. Workflow contract and production** | "Variables this workflow uses", Production check, `.env.example` / `requirements.txt` / CI snippet export | needs 2 |
| **4. Tool library** | versions, origin states, Update / Save to library / Detach / diff, starter group, Embed mode | independent of 3 |
| **5. Tool package** | `relay_tools` builder, Package export mode, `PYTHONPATH` for local runs | needs 4 |
| **6. Defaults, models, history pages; keychain evaluation** | friendly editors that write variables; configurable retention; a written evaluation of macOS Keychain, Windows Credential Manager and Linux Secret Service (CLI vs crate, headless Linux, CI), then a decision | the evaluation is a document, not code |

Each phase ships on its own with `cargo test` and `cargo clippy --all-targets` clean. Rough size: 0 small, 1 medium,
2 medium-large, 3 medium, 4 medium, 5 medium, 6 small-medium.

---------------------------------------------------------------------------------------------------------

## 8. Tests to add

* `config`: v1 -> v2 migration keeps every variable and flag; unknown keys survive a save; a corrupt file is not
  overwritten; 0600 stays.
* **Resolution matrix** (table driven): shell < Default < selected profile < workflow, for each cell state (inherit /
  value / from shell / unset); a workflow value beats a profile value, a profile *unset* hides Default's value but not a
  workflow's; an empty workflow value falls through; the secret flag stays with the definition.
* A variable added from a non-default profile appears in Default, empty; rename / delete reach every profile.
* **Secret hygiene**: no profile value appears in `project::to_json`, exported Python, `.env.example`, the CI snippet,
  `requirements.txt`, the run history, `trace_json`, `log_text` or toasts; the Scrubber masks values of **inactive**
  profiles.
* `interp::resolve` for each rule, including a `.venv` next to a project while the working directory is `/`;
  `detect` executes nothing; `verify` against a real `python3` (skipped without it).
* Mode: selecting a profile sets the switch; flipping it does not change the profile; *Save as profile default* does.
* `toollib`: save / load; version bump; origin state machine (five states); name collisions; a project that references a
  missing library tool still loads and runs; **Package mode**: the built package imports under real Python and a
  generated module using it runs with the mock model.
* Production check: provided / missing / default-only counts against a profile; the exported snippet maps every declared
  secret and no value.
* Headless render of the Settings tab pages, the matrix text, the profile chip and its tooltip.
* End to end (real Python): two profiles with different `LLM_MODEL` give two runs with different environment lines and
  history entries naming different profiles.

---------------------------------------------------------------------------------------------------------

## 9. Security notes

* Same model as today: `settings.json` 0600, atomic writes, secrets masked, never in project files, exports, logs,
  traces or toasts. Profiles add no new storage place.
* The tool package and every export contain **no** variable values.
* `.env` import reads only a file the user picks and masks values whose name matches `scrub::secret_name`.
* Interpreter detection lists paths only; execution happens on **Verify** or a run, with a fixed argument list, no shell.
* A shared library folder is code that will run inside agents. The first use of a tool from a non-default folder shows
  its source; the `origin` hash turns a later change into "newer in library" instead of a silent update.
* Keychain migration (phase 6) must keep the 0600 file as the fallback on systems without a usable keychain, so that a
  headless Linux box still works.

## 10. Risks

| Risk | Mitigation |
| --- | --- |
| Inheritance surprises: Default changes silently affect other profiles | every inherited cell is labelled "(Default)"; editing a Default value shows how many profiles inherit it |
| An offline profile still traces or calls out | the *unset* cell state; the Effective-environment view shows what a run will really get |
| A workflow value hides the selected profile's value without the user noticing | Effective-environment view and the Production check name the layer of every value and flag "pinned by workflow" |
| Settings tab confuses the "active document" logic | it is not a `Doc`; only `settings_active` is added, covered by render tests |
| Package mode drift between Relay and CI | version pin in `requirements.txt`; the snapshot in the project; "newer in library" state |
| Scope growth | phases 5 and 6 are separable; phases 0-2 already deliver the four original asks |

## 11. Not in scope

Cloud sync, provider "test my key" calls, installing Python packages, publishing the tool package, a visual theme
editor.

## 12. Please confirm

| Id | Question | My recommendation |
| --- | --- | --- |
| A | Four cell states (inherit / value / from shell / unset) | yes |
| B | A non-default profile may add a variable (created empty in Default) | yes |
| C | Workflow env table becomes the declared contract (names, description, required, non-secret default) | yes |
| D | (settled) workflow value > selected profile > Default > shell, for every variable | settled by your answer |
| E | Package reading of #3 ("exported module imports `relay_tools`"), not runner injection | settled: "looks good for now" |
| F | Profile chip lives in the run controls; selection is per tab, session only, last one remembered globally | yes |
| G | A profile may be marked reference-only for documenting production values | optional, off by default; skip unless wanted |
