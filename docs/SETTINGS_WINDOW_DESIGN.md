# Settings tab: design plan (revision 4)

Status: phases 0 to 5 are built, with the differences noted in section 7. Phase 6 is not finished: history retention is
still fixed, and there is no keychain evaluation. The text below is the plan as written. Revision 4. Revision 2 folded in the decisions made after the first draft
(section 1) and introduced a Default profile. Revision 3: **a workflow's own value of a variable always wins over
any profile**, and `GRAPHLR_PROJECT_DIR` is defined per workflow. Revision 4: **profiles no longer inherit values from
Default.** Default holds the shared list of variables; a variable that is new in Default is *Not set* in every other
profile until someone gives it a value there, and a profile may have variables of its own (3.1). Written against the
code as of this working tree (`env.rs`, `settings_view.rs`, `runlog.rs`, `runview.rs`, `runner.rs`, `project.rs`,
`docs.rs`, `chrome.rs`).

---------------------------------------------------------------------------------------------------------

## 1. Decisions

| # | Topic | Decision | Review |
| --- | --- | --- | --- |
| 1 | Where settings live | An **in-app tab**, like a workflow tab (singleton, closable, `Cmd/Ctrl+,`) | accepted; details in 4.1 |
| 2 | Variables | Everything is a **profile**. *Default* holds the shared list of variables (name, secret flag, description, required) and its own values; **every other profile gives its own value to each**, and a variable that is new starts as *Not set* there, so nothing is inherited by accident. A profile may also have variables of its own. Global variables are for Graphelier's local runner; production supplies its own values. **A workflow's own value overrides every profile, for every variable** | accepted; revision 4 replaces "inherit" by explicit values (3.1); precedence as the user stated |
| 3 | Tool library | Tools carry a **version**; a copy in a workflow knows where it came from and can be updated. Also offer the library as a **Python package** that exported workflows import | **confirmed**: both delivery modes, project keeps a snapshot (3.5) |
| 4 | Profile in the workflow | Not stored. Values are supplied at run time (Graphelier locally, the CI system in production) | accepted; this also removes the planned `.graphelier/local.json` |
| 5 | Secrets | `settings.json` with mode 0600 now; OS keychain evaluated later | accepted; evaluation is a separate item (phase 6) |
| 6 | Mock / Live | A profile can set it | accepted; interplay with the header switch in 3.2 |

Refinements for #2 (section 12):

* **A. Cell states.** A profile cell is *Not set*, *Value*, *Same as Default* or *From shell*, and **Not set is where
  every new variable starts**: nothing is inherited unless somebody links it. An empty Value is different from Not set.
  (Revision 3 had *inherit* as the start and a separate *unset*; both are folded into this.)
* **B. A profile may have variables of its own.** They are local to that profile; *Share with all profiles* promotes one
  into Default, where the other profiles get a Not set cell.
* **C. The workflow declares what it needs.** Today's workflow *Environment* table becomes "Variables this
  workflow uses" (name, secret?, description, required?, optional non-secret value). It stays the **highest layer**
  for local runs and is the **contract with production** (3.4).
* **D. (dropped)** Revision 2 proposed putting profiles above workflow values. The decision is the opposite: the
  workflow value wins, for every variable. Nothing changes from today's behaviour, so there is no migration
  impact from precedence.
* **H. Gaps are warnings.** A Not set cell counts only for a *required* variable that the open workflow uses, and only
  for Live runs; Mock runs are never blocked.

---------------------------------------------------------------------------------------------------------

## 2. What exists today (unchanged survey)

| Thing | Scope | Stored in | Edited in |
| --- | --- | --- | --- |
| Global variables (`App::global_env`) | this computer | `settings.json` (0600) `env` | State & tools -> Environment -> *Global* |
| Workflow variables (`Graph::env`) | workflow | `*.graphelier.json` `env` (secret values dropped) | State & tools -> Environment -> *This workflow* |
| Mock / Live, auto-stop, Responses API | this computer | `settings.json` flat keys (`env::Prefs`) | Run tab header switch and Options |
| Pause after each step | session | `RunState::step_mode` | Run tab Options |
| Python interpreter | tab, session | `RunState::python`, default `runner::default_python(cwd)` | Run tab Options (bottom) |
| Tools | workflow | `*.graphelier.json` `tools` (each workflow holds copies; `dev_pipeline` has 13) | State & tools -> Tools |
| Default model, recursion limit, checkpointer | workflow | `*.graphelier.json` `settings` | State & tools -> Workflow |
| Run history retention | this computer | constant `history::KEEP_RUNS = 30` | nowhere |

Problems: global configuration is edited in several places; there is no way to switch credential sets; the Python
choice is per tab, lost on restart, and `.venv` is looked up in the *launch* directory (which is `/` when the app
is started from the Dock); tools are copied into each workflow; `env::write_settings` rebuilds the file from the
keys it knows, so any other key is dropped on the next save.

One concrete example from this machine's settings file: it holds `OPENAI_API_KEY`, `OPENAI_BASE_URL`,
`LLM_MODEL`, `LANGFUSE_*`, `LLM_TIMEOUT` ... and also `GRAPHLR_PROJECT_DIR`, which is really a *per-project* value.
In a profile it would apply to every workflow. It is a *per-workflow* value: define it in the workflow's variables,
where it wins over everything else (when a workflow does not set it, Graphelier derives it from the project folder, as
today). The migration (6.1) points this out instead of silently carrying it.

---------------------------------------------------------------------------------------------------------

## 3. Concepts

### 3.1 Profiles: one shared list of variables, explicit values per profile

```
Default profile                         the catalogue: every shared variable (name, secret flag, description,
  │                                     required?) and the values Default itself runs with
  ├─ Anthropic (work)                   gives its own value to each shared variable; nothing is inherited by accident
  ├─ OpenAI (personal)                  may also have variables of its own (local to it)
  └─ Local Ollama
```

**Variable definition** (the catalogue lives in Default): `{ name, secret, required, description }`. The secret flag
belongs to the definition, not to a cell, so a profile can never turn a secret into a visible value. *Required*
defaults to on; an "optional" box per variable turns it off.

**The rule: nothing flows between profiles by accident.** When a variable is added in Default, it shows up as a row in
every other profile, and in each of them its cell starts as **Not set**: amber, not passed to the run, and there is
**no fallback to Default's value**. Somebody has to open that profile and give the cell a state. Revision 3 let a new
variable be inherited; revision 4 reverses that, for two reasons: a development key or base URL can no longer be used
by a staging or customer profile unnoticed, and the Not set cells of a production-like profile are exactly the list of
what production still needs (3.4).

**Cell of a profile**, per variable (Default has the same cells, minus *Same as Default*):

| State | Meaning | Shown as |
| --- | --- | --- |
| Not set | the profile gives the variable no value; **it is not passed to the run**. Where every new variable starts | amber `not set` (grey if optional) |
| Value | this profile's own value; an **empty** value is allowed and is passed as an empty string | normal / masked |
| Same as Default | a live link to Default's cell: later changes of Default's value follow. Always an explicit choice | `= Default` |
| From shell | read the variable from the environment Graphelier was started from | "from shell" tag |

* **Empty is not Not set.** A Value of `""` is passed as an empty string, which some libraries treat differently from an
  absent variable and which overrides a variable the shell already has. Not set passes nothing, but it does **not**
  remove a variable that the shell already provides (Graphelier started from the Dock has almost none): to override one, give
  the profile a Value, empty if needed. In the workflow's own table an empty value still means "not set here" (it falls
  through), as today.
* **Secrets are linked one at a time.** *Same as Default* on a secret is a deliberate click with a lock marker, so a
  work key is not shared with another profile by a bulk action.

**Less typing, no silent sharing**

* *New profile* offers **Blank** (every cell Not set) or **Copy of...** (values are copied as a snapshot, later changes
  of the source do not follow).
* **Fill from Default** (per profile) sets every Not set cell of a *non-secret* variable to *Same as Default* and lists
  the secrets it skipped.

**Variables of a profile's own.** Any profile may add a variable that exists only there (for example a test key used
by one provider). It is **local**: it is not listed in Default or in other profiles, so the other columns show `·`
and no "not set" noise. *Share with all profiles* moves the definition into Default, keeps this profile's value, and
gives the other profiles a Not set cell. If a name that a profile already owns is later added in Default, the two
merge and the profile keeps its value. Variable names are checked the same way as today (`env.rs`).

**Rename and delete.** Both act on the definition in Default and therefore on every profile; the confirmation lists the
profiles that hold a value. Deleting a profile's own variable affects only that profile. Default cannot be deleted or
renamed. Profiles never reference each other: *Same as Default* is the only link, so "where does this value come from" is
always one hop.

**Gaps are warnings, not errors.** A profile column shows "n not set", counting Not set cells of **required**
variables. A Live run warns (the run-controls chip turns amber) only for required variables that the **open
workflow** uses and the effective environment lacks (`Graph::missing_env` over the effective list). A Mock run is
never blocked: it already fills placeholders for model variables.

**Per-profile run settings.** These keep the earlier behaviour: each is *same as Default* unless the profile sets it
(a wrong mode or interpreter is visible and harmless, unlike a credential that is silently shared). Default holds the
real value.

| Setting | Values | Notes |
| --- | --- | --- |
| Mode | Mock / Live | decision 6 |
| Python interpreter | Auto / one of the interpreter list | Auto = `.venv` / `venv` next to the saved project, else `python3` |
| Use Responses API | on / off | belongs with the OpenAI profile; today a global Run option |

The auto-stop-on-repeats setting stays global (it is about Graphelier's loop detector, not about a provider).

**Effective environment of a local run** (lowest to highest):

```
  1. the shell Graphelier was started from
  2. the selected profile   (Default is simply one of the profiles; it is not a layer under the others.
                             "Same as Default" reads Default's cell; Not set adds nothing)
  3. the workflow's own values   (State & tools -> variables this workflow uses; empty = "not set here")
```

The same rule for every variable, with no exceptions: **whatever a workflow defines wins**, so `GRAPHLR_PROJECT_DIR`,
a pinned base URL or a workflow-specific `LLM_MODEL` stay with the workflow whichever profile is selected. Revision 3
had Default as a separate layer under the selected profile; with explicit values that layer would leak Default's
values into every profile, so it is gone.

Consequences worth knowing:

* A workflow value cannot be *unset* by a profile (it is above it). To make a workflow follow the profile, leave its
  value empty or remove the row; the Effective-environment view names the layer of each value, so a pinned value that
  hides a profile's one is visible.
* Workflow values apply to **Graphelier's local runs**. The exported module only reads `os.environ`, so in production the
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
* Graphelier never installs packages; a failed check shows the `pip install ...` line to copy.

### 3.4 Production: what Graphelier gives, what it does not

Graphelier's profiles are for **local runs only**. Production, CI or a server supplies its own environment. To make that
hand-over reliable, the workflow carries a **contract**, and Graphelier can export it:

| Piece | Where | Content |
| --- | --- | --- |
| Declared variables (C) | project file, `env` | name, secret?, description, optional non-secret value (also the local override), *required?*; **never a secret value** |
| `.env.example` | exported (already exists) | names, and non-secret defaults |
| `requirements.txt` | exported (new) | `langgraph`, `langchain`, the provider packages the workflow's models need, `langfuse` when tracing is declared, and the tool package pin when 3.5 package mode is on |
| CI snippet | exported (new, optional) | a GitHub Actions job whose `env:` block maps each declared secret to `${{ secrets.NAME }}` and each non-secret to `${{ vars.NAME }}` |

In Graphelier, a **"Production check"** view lists each declared variable against a chosen profile ("provided / missing /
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
| Generated module | the tool's code is inlined | `from graphelier_tools import read_file` |
| Standalone? | yes | needs the package installed |
| Fixes propagate | by Update in each workflow | by upgrading the package |
| Reproducible | by the file alone | by the pin in `requirements.txt` (`graphelier-tools==N`) |
| Graphelier's own runs | as today | the library folder is put on `PYTHONPATH` so no install is needed locally |

*How the package is made*: **Build tool package...** writes a Python package folder from the library (one module per
tool, an `__init__` that exposes each as a LangChain `@tool`, a `pyproject.toml`, a version = library revision). The
user publishes it however they like (git tag, internal index); Graphelier does not publish anything. Because the project
snapshot is always kept, switching between Embed and Package never loses code.

I read "imported by the main runner and shared with the workflow during execution" as **the exported module imports
the package**. I rejected the other reading, `graphelier_runner.py` injecting tools into a module that does not mention
them: the same file would behave differently under Graphelier and under CI, which breaks the "what you export is what runs"
property. Tell me if you meant the injection.

### 3.6 Graphelier's starter tools are a source of their own

A copy of a starter tool (the project file tools, `run_shell`, the code graph tools of *Add tool…*) carries `origin { library: "graphelier:<name>", version, hash }`:
Graphelier's own templates act as a read-only library whose revision is the number of lines in `tooltpl::SHIPPED` for that name. The states, *Show changes*, *Update*,
*Revert*, *Save to library* (which makes a library tool of the same name) and *Detach* are the ones of section 3.5; Package mode leaves starter copies inline (the
copy's name is not its library id). A workflow saved before origins existed is linked on open when a tool is exactly a shipped version (an edited one is left alone and gets
*Link to Graphelier's template*). **Opening a workflow refreshes untouched copies** (`tooltpl::refresh`, called by `App::refresh_starter_tools` from `open_project` and
`open_folder`): a copy whose hash still equals its origin's and whose template has a higher revision is replaced by that revision (the workflow's name for it is kept), the tab
is marked unsaved and a sticky toast says what moved ("Updated code_calls v1 → v2 … (unsaved)", clamped to the canvas and wrapped, since a list of tools can be long), staying until the user closes it because a fleeting one is too easy to miss); nothing is written until Save, so `git diff` shows the change and closing without saving
undoes it. Never refreshed: an edited copy (it keeps its *Update* / *Show changes* buttons), a detached one, a library tool (manual *Update* only), and a copy taken at a
higher revision than this Graphelier has. The loaders (`from_json`, `from_files`) and the command-line modes do not refresh, they only read. `toolsync.rs` does the same for saved workflows
without a window: `graphlr --check-tools PATH...` (exit 1 when a linked tool is out of date: a CI gate) and `graphlr --update-tools PATH...` (untouched copies of Graphelier's templates, and of library
tools when their source is found; only the files that change are written), and `Config::projects` (workflows opened or saved here) feeds the *Workflows* section of the Tool library page with
*Update* and *Update all*. Library tools are updated only by these explicit actions, never when a workflow opens. All four steps of this plan are built.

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
 [ Support triage ×] [ Dev pipeline ×] [ ⚙ Settings × ]                                       Graphelier
 ┌───────────────┬────────────────────────────────────────────────────────────────────────────────┐
 │ General       │ PROFILES   [+ New profile ▾ Blank | Copy of…] [Fill from Default] [Import .env…] │
 │ Profiles   ◀  │                                                                                │
 │ Python        │               Default      Anthropic (work)   OpenAI (personal)   Local Ollama │
 │ Tool library  │ Mode          Mock         Live               Live                Live         │
 │ Run           │ Interpreter   Auto         conda-lg           = Default           = Default    │
 │ New workflows │ Responses API off          = Default          on                  = Default    │
 │ Models        │ not set       –            2                  1                   3            │
 │ History       │ ───────────────────────────────────────────────────────────────────────────── │
 │ Files         │ OPENAI_API_KEY 🔒 ••••         not set        ••••••              not set      │
 │               │ OPENAI_BASE_URL  https://…     = Default      = Default           http://local │
 │               │ ANTHROPIC_API_KEY 🔒 not set   ••••••         not set             not set      │
 │               │ LLM_MODEL        openai:gpt-.. anthropic:..   = Default           ollama:llama │
 │               │ LANGFUSE_PUBLIC_KEY 🔒 ••••    = Default      = Default           not set      │
 │               │ STRIPE_TEST_KEY 🔒 (own)       ·              ·                   ••••••       │
 │               │ [+ Add variable ▾]   Cell menu: Not set · Value… · = Default · From shell      │
 │               │ Active profile for new tabs: ( Anthropic (work) ▾ )                            │
 └───────────────┴────────────────────────────────────────────────────────────────────────────────┘
```

The **matrix** (rows = variables, columns = profiles) is the main editor: one glance shows what differs between
environments, which is the point of profiles. `not set` is amber for a required variable and grey for an optional one;
`= Default` is a link to Default's cell; `·` means the variable does not exist in that profile (a variable of
another profile's own). The "not set" row counts the gaps per profile. A narrow window falls back to a profile selector
with one list.

```
Python page   Using for runs of "Anthropic (work)": ~/anaconda3/envs/lg/bin/python  (why: profile setting)
              [Detect…] [+ Add path…]
              conda-lg   ~/anaconda3/envs/lg/bin/python   3.12.4  langgraph 1.2 ✓  langchain ✓  langfuse –   [Verify] [x]
              Missing package?  pip install langgraph langchain langchain-anthropic                          [Copy]

Tool library  My tools   read_file v3  (used in: dev_pipeline, support_triage)  [Edit] [Duplicate] [x]
              Starter    list_dir · read_file · grep · git_diff · … (read-only)  [Duplicate to My tools]
              [Build tool package…]   Library folders: ~/…/Graphelier/tools  [+ Add folder…]

Workflow tab, State & tools:
  Variables this workflow uses   OPENAI_API_KEY 🔒 required · LLM_MODEL (default openai:gpt-5) · GRAPHLR_PROJECT_DIR
                                 Production check: [profile ▾]  provided 5 · missing 0 · default only 1     [Export for CI…]
  Tools   Tool source ( Embed | Package )   read_file  from library v3 · ● v4 available  [Update…] [Detach]

Run controls (right end of the tab row)   Profile: Anthropic (work) ▾   [Mock | Live]   [Run]
```

### 4.3 Pages

| Page | Content |
| --- | --- |
| General | where settings live, *Reveal*, export settings without secrets, import, reset |
| Profiles | the matrix, profile list actions (*New profile* Blank / Copy of..., *Fill from Default*, `.env` import), the "n not set" counts, per-profile mode / interpreter / Responses API, *Effective environment* inspector (value masked, layer named) |
| Python | interpreter list, detect, verify, why |
| Tool library | library tools, folders, starter tools, usage, *Build tool package* |
| Run | auto-stop on repeats, pause-after-step default, wrap / follow defaults |
| New workflows | default model, recursion limit, checkpointer, workspace name |
| Models | provider -> key variable map (`env::required_key`), friendly editors for `LLM_MODEL`, `LLM_TIMEOUT`, `LLM_MAX_RETRIES`, Langfuse that **write variables** into the selected profile (config stays in the environment) |
| History | keep last N runs (replaces `KEEP_RUNS`), size cap, delete history |
| Files | list of every file Graphelier keeps for the user |

---------------------------------------------------------------------------------------------------------

## 5. Data and files

### 5.1 `settings.json` (0600) version 2

```json
{
  "version": 2,
  "profiles": [
    { "id": "default", "name": "Default", "mode": "mock", "interpreter": "auto", "responses_api": false,
      "variables": [
        {"name": "OPENAI_API_KEY",      "secret": true,  "required": true,  "description": "", "value": "…"},
        {"name": "ANTHROPIC_API_KEY",   "secret": true,  "required": true,  "description": ""},
        {"name": "LANGFUSE_PUBLIC_KEY", "secret": true,  "required": false, "description": "", "value": "…"},
        {"name": "LLM_MODEL",           "secret": false, "required": true,  "description": "", "value": "openai:gpt-5"},
        {"name": "LLM_TIMEOUT",         "secret": false, "required": false, "description": "", "value": "120"} ] },
    { "id": "work", "name": "Anthropic (work)", "mode": "live", "interpreter": "conda-lg",
      "cells": { "ANTHROPIC_API_KEY":   {"value": "…"},
                 "LLM_MODEL":           {"value": "anthropic:claude-sonnet-5-5"},
                 "LLM_TIMEOUT":         {"same_as_default": true},
                 "OPENAI_API_KEY":      {"from_shell": true},
                 "LANGFUSE_PUBLIC_KEY": {"value": ""} },
      "own": [ {"name": "STRIPE_TEST_KEY", "secret": true, "description": "", "value": "…"} ] }
  ],
  "active_profile": "work",
  "interpreters": [ {"id": "conda-lg", "label": "conda langgraph", "path": "/…/bin/python"} ],
  "tool_dirs": [],
  "defaults": { "default_model": "$LLM_MODEL|anthropic:claude-sonnet-5-5", "recursion_limit": 25, "checkpointer": false },
  "history": { "keep": 30 },
  "loop_stop": 8
}
```

In Default, a variable entry without `value` is **Not set**. In another profile a name in `cells` has one of the three
other states (`value`, `same_as_default`, `from_shell`); **a name that is absent is Not set**, which is also what a variable
that is new in Default looks like there. `"value": ""` is a real empty value, different from Not set. `own` holds the
variables that exist only in that profile. Absent `mode` / `interpreter` / `responses_api` in a non-default profile
means *same as Default* (run settings still follow Default, see 3.1). **Unknown keys are preserved on every save**
(read the object, replace the known keys, write it back). A file that is not valid JSON is never overwritten (as
`save_prefs_to` does today).

### 5.2 Project file (`*.graphelier.json`), additive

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
* One notice (not a blocking dialog) lists variables that look **project-specific** (`GRAPHLR_PROJECT_DIR`): they are
  carried into Default as they were, and the notice offers *Move to the workflow...* (opens the workflow's variables with
  the value prefilled) and *Remove from Default*. No precedence notice is needed: the order does not change.
* After migration only Default exists, so there are no Not set cells to fix. The first extra profile is created Blank
  (every cell Not set) or *Copy of...* an existing one.
* Nothing is rewritten until the user changes something; the old file keeps loading.

### 6.2 Modules

| Module | Change |
| --- | --- |
| `config.rs` (new) | `Config { profiles, active_profile, interpreters, tool_dirs, defaults, history, loop_stop }`, `Profile`, `Cell` (four states), `OwnVar`, `resolve(profile) -> Vec<(name, value, layer)>`, load / save (unknown keys kept), v1 migration. Takes over the persistence half of `env.rs`; `env.rs` keeps `EnvVar`, name checks, tracing, model helpers |
| `interp.rs` (new) | detect, resolve with reason, verify on a worker thread |
| `toollib.rs` (new) | library files, versions, hashes, origin state, diff, package builder |
| `settings_tab.rs` (new) | the page navigation and pages, including the profile matrix |
| `app.rs` | `global_env` -> `config`; `App::effective_env(tab)` is the **only** place that layers 1-3; `settings_open`, `settings_active`; shortcut; `profile` per tab |
| `docs.rs` / `chrome.rs` | per-tab profile (session only); extra tab entry at the end of the tab row; profile chip in `run_controls`; hide run controls on Settings |
| `runview.rs` | `run_env` uses `effective_env`; Scrubber built from the secret values of **every** profile (cheap; switching profiles can never expose a value); intro lines name the profile (names only); mode / interpreter / Responses API come from the profile |
| `model.rs` | `Graph::missing_env` over the effective list; `Graph.env` gains `description`, `required`; `ToolDef` gains `origin`, `requires` |
| `project.rs` | read / write the additive fields; `VERSION` + 1 |
| `export.rs` / `nodegen.rs` | Package mode emits `from graphelier_tools import ...`; `requirements.txt` and CI snippet exporters |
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
| **1. Settings tab + Python** | special tab, navigation, General, Python, Files; Run / New workflows pages move there | first visible slice. **Done**, with these differences from the plan: the list of pages is a column on the left of the page (as in the wireframe) and the second tab row only says "Settings"; the gear sits at the right end of the document tab row instead of the top bar; *Verify* runs `python -E -c <fixed script>` in an empty folder instead of `-I` (which would hide `pip install --user` packages that a real run sees); General has Reveal, Export without secrets and Reset, but **Import is left for the profiles phase** (it belongs with `.env` import); the Run page holds the auto-stop limit only (pause-after-step and wrap / follow defaults were not built: they would be new features), and the Run options now show it as one line with a button to the page; New workflows has the model, recursion limit and checkpointer (no workspace name: it is a property of a saved project) |
| **2. Profiles** | matrix, four cell states (Not set start), profile-local variables and *Share*, Fill from Default / Copy of, "n not set" counts and the required flag, per-profile mode / interpreter / Responses API, active profile + chip, Effective environment (with the layer of each value), `.env` import, `Meta.profile`, migration notice | the core of the request. **Done**, with these differences from the plan: the page shows one profile at a time (profile chips on top, its variables as cards with a row of state chips) instead of a table with a column per profile; the "Global" table of the State & tools tab is gone (a summary line and *Edit profiles…* take its place); the Mock | Live switch saves into the profile the tab runs with (it is not a separate per-tab override with *Save as profile default*); the migration notice is kept in the file (`migrated`) until *Got it*, so a save for another reason does not hide it |
| **3. Workflow contract and production** | "Variables this workflow uses", Production check, `.env.example` / `requirements.txt` / CI snippet export | needs 2. **Done**, with these differences from the plan: `requirements.txt`, `.env.example` and the CI workflow already existed (`runtime.rs`, `ci.rs`), so the new parts are the contract itself (`description` and `optional` on a declared variable, saved in the project file; absent means required), the **Variables this workflow uses** section of State & tools (declared variables plus the keys and model names the agents imply, with a *Declare* button for the implied ones), the **Production check** (a chosen profile against each variable: provided / only has a default in the workflow / optional, not set / missing, and one line naming what production has to set), `.env.example` with descriptions and `# optional`, and copy buttons for `.env.example`, `requirements.txt` and the CI `env:` block (`ci::env_lines`, shared with the workflow). The *reference only* profile flag stays off the list: it was optional in the plan and nothing needs it yet |
| **4. Tool library** | versions, origin states, Update / Save to library / Detach / diff, starter group, Embed mode | independent of 3. **Done**, with these differences from the plan: *Embed* is simply how it always worked (the copy is inlined), so there is no mode switch yet: it arrives with Package in phase 5; the page lists *My tools*, *Starter tools* and *Library folders* (no "used in" for workflows that are not open); a tool's `requires` is read from `os.environ` / `os.getenv` in its code when it is first saved and can be edited on the page; adding a tool to a workflow declares those variables in Environment without a value; *Show changes* compares the library's current version with the copy as a line diff (there is no three-way merge for *both changed*: you choose a side) |
| **5. Tool package** | `graphelier_tools` builder, Package export mode, `PYTHONPATH` for local runs | needs 4. **Done**, with these differences from the plan: the switch is *Tool source: Embed code | Package (graphelier_tools)* in State & tools (per workflow, `"tool_source": "package"` in the project file; runtime 4); in Package mode only copies that came from the library and kept their name are imported, everything else stays inline; the package holds the whole library (`0.<sum of revisions>.0`), and a workflow's requirements ask for `graphelier-tools>=0.N.0` with N = the revisions its copies were taken at (a pin to an exact version is not possible before the package is published); *Build tool package…* writes `graphelier-tools/` into a folder you pick, local runs build their own into a temp folder and put it on `PYTHONPATH` (the run log has a "Tool package" line); the runtime stops with exit 2 and the fix when the package is missing, and goes on with a stderr note when the package's revision is not the copy's; a copy that was edited here is **not** what runs in Package mode (the card says so); imported (patched) graphs ignore the mode |
| **6. Defaults, models, history pages; keychain evaluation** | friendly editors that write variables; configurable retention; a written evaluation of macOS Keychain, Windows Credential Manager and Linux Secret Service (CLI vs crate, headless Linux, CI), then a decision | the evaluation is a document, not code |

Each phase ships on its own with `cargo test` and `cargo clippy --all-targets` clean. Rough size: 0 small, 1 medium,
2 medium-large, 3 medium, 4 medium, 5 medium, 6 small-medium.

---------------------------------------------------------------------------------------------------------

## 8. Tests to add

* `config`: v1 -> v2 migration keeps every variable and flag; unknown keys survive a save; a corrupt file is not
  overwritten; 0600 stays.
* **Resolution matrix** (table driven): shell < selected profile < workflow, for each cell state (Not set / Value /
  Same as Default / From shell). Not set contributes nothing and **never falls back to Default**, a shell variable still
  passes; a Value of `""` overrides the shell; Same as Default follows later changes of Default (including Default's
  own From shell and Not set); a workflow value beats a profile value; an empty workflow value falls through; the
  secret flag stays with the definition.
* A variable added in Default is Not set in every other profile (and counted there when required). A variable added in
  a profile is local to it; *Share with all profiles* adds it to Default and as Not set elsewhere and keeps this
  profile's value; a name that later appears in Default merges with the profile's own one. Rename / delete reach every
  profile, and the confirmation lists the profiles that hold a value.
* *Fill from Default* links only non-secret Not set cells and reports the secrets it skipped; *Copy of...* copies
  values as a snapshot (later changes of the source do not follow).
* A Live run warns about required variables the workflow uses that are Not set; a Mock run is never blocked.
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
| Gaps: a new variable leaves every other profile with Not set cells | amber cells, a "n not set" count per profile, *Fill from Default*, *Copy of...*; a warning only where it matters (required, used by the workflow, Live run) |
| Typing the same non-secret value into many profiles | *Same as Default* link; *Fill from Default* |
| An offline profile still traces or calls out | Not set cells are not passed, and Default's value no longer leaks in; a variable the shell already has still passes, so override it with an (empty) value; the Effective-environment view shows what a run will really get |
| A workflow value hides the selected profile's value without the user noticing | Effective-environment view and the Production check name the layer of every value and flag "pinned by workflow" |
| Settings tab confuses the "active document" logic | it is not a `Doc`; only `settings_active` is added, covered by render tests |
| Package mode drift between Graphelier and CI | version pin in `requirements.txt`; the snapshot in the project; "newer in library" state |
| Scope growth | phases 5 and 6 are separable; phases 0-2 already deliver the four original asks |

## 11. Not in scope

Cloud sync, provider "test my key" calls, installing Python packages, publishing the tool package, a visual theme
editor.

## 12. Please confirm

| Id | Question | My recommendation |
| --- | --- | --- |
| A | Cell states: **Not set** (where a new variable starts) / Value / Same as Default / From shell; an empty value is not the same as Not set | yes (replaces "inherit / value / from shell / unset") |
| B | A profile may have variables of its own, local to it, with *Share with all profiles* | yes (replaces "created empty in Default") |
| C | Workflow env table becomes the declared contract (names, description, required, non-secret default) | yes |
| D | (settled) workflow value > selected profile > shell, for every variable | settled by your answer |
| E | Package reading of #3 ("exported module imports `graphelier_tools`"), not runner injection | settled: "looks good for now" |
| F | Profile chip lives in the run controls; selection is per tab, session only, last one remembered globally | yes |
| G | A profile may be marked reference-only for documenting production values | optional, off by default; skip unless wanted |
| H | Not set is a warning, not an error: it counts as a gap only for a **required** variable the workflow uses, and only for Live runs; new variables are required by default, with an "optional" box per variable | yes |

## Addendum: Team sharing page

Settings > Team sharing (`share.rs`, `sharepage.rs`) exports and imports library tools and MCP servers as one `graphelier-share.json` so a team can share and sync a setup (keep the file in a shared folder or git). MCP servers had no home outside a workflow, so settings gained an **MCP library** (`Config::mcp_servers`) next to the tool library; a workflow's servers are copied in with *Save this workflow's servers here* and out with *Add to this workflow*. Import previews every entry (new / same / differs / invalid) and changes nothing the user did not choose; the file carries no secret values (see AGENTS.md, `share.rs`).
