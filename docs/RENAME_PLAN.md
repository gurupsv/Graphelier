# Rename plan: Relay -> Graphelier

Status: **all phases done.** Written 2026-12-23 for another name, reviewed 2026-12-28 against commit
`0561724`.

> **Changed on 30 December 2026:** the command is `graphlr` and the variables are `GRAPHLR_*`. `grelay` and `GRELAY_*`, used by
> versions 0.1.0 to 0.1.4, are not read. `RELAY_*` and Relay's project files still are. The rest of this file is the record of the
> first rename and keeps the names of that time. `graphlr` was free on crates.io, PyPI, npm, Homebrew, Docker Hub, Debian and as a
> GitHub account that day.

## 0. Names and decisions

| Thing | Old | New |
| --- | --- | --- |
| App, window, `.app` | Relay | Graphelier (decided) |
| Command, crate | `relay` | `grelay` (decided) |
| Variables | `RELAY_*` | `GRELAY_*` (decided) |
| Settings folder | `~/.relay` | `~/.graphelier` (decided) |
| Project files | `relay.workflow.json`, `*.relay.json` | `graphelier.workflow.json`, `*.graphelier.json` (decided) |
| Runner, tool package | `relay_run.py`, `relay_tools` | `graphelier_run.py`, `graphelier_tools` (decided) |

Decided 2026-12-28: **full compatibility**. Old projects keep their file names, old variables and exports keep working.

Checked 2026-12-28: `graphelier` and `grelay` are free on PyPI, npm, crates.io and Homebrew; the GitHub account `graphelier`
is free, `grelay` is taken; graphelier .com .dev .app .io .ai have no name servers. No trademark register was searched
that day.

Trademark registers, checked 2026-12-29 (a name search, not legal advice):
* USPTO: no mark "graphelier", live or dead. TMview (EUIPO, WIPO, US, UK, India and other national offices): none that contains
  "graphelier", "grafelier" or "graphatelier". Its Indian data ends on 2026-05-04 and looks incomplete, so the Indian register was also searched by hand on
  2026-12-30 (the user's own search): no "graphelier" mark there either.
* Closest: **Graphélie**, France, no. 5187248, class 42, registered, filed 2025-10-07: logo, graphic and website design, and
  advice about graphics software. No software product. It counts in France only. "Graphélies" (France, 2009) has expired.
* GRAPHEL, US class 9, registered: electrodes and electrical wire. GRAPHELEC SENSE EXCELLENSE, India class 9, registered: goods not
  looked at.
* Also called graphelier: a student project on GitHub from 2019-2020 (`Lercerss/graphelier`). It is not a registered mark.

**`grelay` contains `relay`.** A replacement run twice gives `GGRELAY_`, and a plain search for leftovers finds every new
name. Match whole names. The reverse also holds: `\bRELAY_CONFIG_DIR\b` does not match `GRELAY_CONFIG_DIR`.

## 1. Size of the change

2,070 matching lines in 125 tracked files, plus 14 tracked files with "relay" in their name. They are not one kind of thing, so
**a global search and replace would break saved work**. Four classes:

| Class | Examples | Treatment |
| --- | --- | --- |
| A. Words | window title, hints, toasts, README, comments | replace |
| B. Code names | crate, `RELAY_RUN_PY`, `Icon::RelayMark`, script names | replace |
| C. Names others hold | settings folder, `RELAY_*`, file names, formats, `relay_tools`, trace tags | write new, **read both** |
| D. Records of the past | `SHIPPED` hashes, old fixtures, old markers, `_relay_locks` | **never change** |

It is a good moment: version 0.1.0, no git remote, and few projects on this computer. Each published
copy makes class C more expensive.

## 2. Blast radius

Ordered by the harm done if it is missed.

### 2.1 High

| # | What | Where | What breaks | Handling |
| --- | --- | --- | --- | --- |
| H1 | Settings folder `~/.relay`, or the system folder of earlier builds (settings, secrets, tool library, unsaved runs) | `config::config_dir`, `migrate_config_dir` | App starts blank: profiles, keys and tools seem lost | Move it once at start-up (section 3.2) |
| H2 | The tools block the settings folder **by name** | `cred_paths` in `tooltpl/run_shell.py`, `is_settings` in `tooltpl/prelude.py` | After H1 an old copy of a tool no longer protects the folder holding the API keys. Edited copies are never auto-updated, and CLI modes do not refresh | Block old and new folders and both `*_CONFIG_DIR` names in both files; at run start, warn for a workflow whose tools lack the new name (done; the warning stays silent until `~/.graphelier` is in use) |
| H3 | `RELAY_*` variables, about 40 user-facing | `env.rs`, `model.rs`, `runview.rs`, `tooltpl/*.py`, `relay_run.py`, `relay_runner.py` | Values are **silently** ignored, including safety ones (`RELAY_SHELL_DENY_EXTRA`, `RELAY_READ_ROOTS`, `RELAY_PROJECT_DIR`) | Alias both ways (section 3.3) |
| H4 | Project files `relay.workflow.json`, `relay.layout.json`, schema, `runner/relay_run.py` | `projectdir.rs`, `runtime.rs`, `relay_run.py`, `ci.rs` | Projects do not open. If Save renamed them, the user's CI breaks: its workflow, `runner/graph.py` and README name these files and Relay writes them once only | Existing projects **keep their names**; converting is an explicit command (section 3.4) |
| H5 | `format` values: `relay-project`, `-layout`, `-workflow`, `-tool`, `-share` | `projectdir`, `project`, `toollib`, `share`, `relay_run.py` | "not a Relay project" for every saved file | Accept both, write new for new files |
| H6 | Template hashes | `tooltpl::SHIPPED` (97 rows) | All 12 templates include `prelude.py`, so all change. Without new rows the test fails; if old rows are edited, old copies look hand-edited and stop updating | Append 12 rows, never edit one |

### 2.2 Medium

| # | What | Where | Handling |
| --- | --- | --- | --- |
| M1 | `relay_tools` / `relay-tools` package | `toolpkg.rs`, `relay_run.from_package`, `requirements.txt` | New name `graphelier_tools`. Exported modules import the old one: also build a small `relay_tools` that re-exports. Change the Rust and Python rule together |
| M2 | Tool origin `relay:run_shell` | `tooltpl::SOURCE_PREFIX`, `toollib::source`, `ToolOrigin::is_starter` | One `starter_id()` helper that accepts both prefixes; write the new one |
| M3 | Run history in `<project>/.relay/runs` | `history.rs`, `settings_tab.rs` | Use `.graphelier`; if only `.relay` exists keep using it. Keep `private_dir_no_link` and the `.gitignore` for both |
| M4 | Skip lists containing `.relay` | `prelude.py`, `cg.py`, `toolsync::SKIP` | List **both** (a history folder also has its own `.gitignore`), or agents can read saved prompts and output, and git could pick them up |
| M5 | `~/.relay/venv`, **inside** the settings folder | `venv.rs`, `config::move_config` | A venv cannot be moved safely, so H1 leaves it (and its log and requirements files) behind. Graphelier does not use it; its environment is always `~/.graphelier/venv` |
| M6 | Absolute paths in settings (`interpreters`, `tool_folders`, `share_file`) | `config.rs` | When H1 moves the folder, rewrite only paths inside it, except those into `venv` (`repath` would rewrite them today) |
| M7 | Langfuse tag `relay-workflow:<name>` | `relay_run.langfuse_metadata`, `relay_obs_langfuse.py` | Write the new tag; query each tag separately and merge (done; so it does not matter whether several `tags` mean AND) |
| M8 | Import markers: `— generated by Relay`, `relay_app`, `.relay.py` | `importer.rs`, `export.rs`, `relay_runner.find_graph` | Read both, write new; strip both suffixes so `x.relay.py` does not become `x.relay.graphelier.py` |
| M9 | Runtime version | `RUNTIME_VERSION`, `projectdir::RUNTIME` (both 56) | Done: `needed_runtime` writes 55 only in projects with the new format, a `GRELAY_*` variable or a subgraph with the new format, so old projects still run with their old runner |
| M10 | macOS bundle id `com.relay.workflow-ide` | `build_production.sh` | macOS sees a new app: permissions are asked again and `Relay.app` stays installed. Release note (done: `io.github.gurupsv.graphelier`) |

### 2.3 Low

* `*.relay.json`: new files get `.graphelier.json`; `toolsync::find` accepts both. Open files keep their name.
* CLI name `relay`, archive names, `Relay.app`: rename; mention in the release notes.
* Same text in Rust and Python: messages such as "a type Relay does not accept" are compared by tests. Change both sides
  in one commit.
* Helper names inside generated code (`_RelayStateGraph`, `relay_agent`, `relay_approval`, `relay_state`): regenerated on
  every run. Change `nodegen.rs`, `export.rs` and `relay_run.py` together.
* Process-wide keys `_relay_locks`, `_relay_codegraph_synced`, `_relay_shell_*`: **keep**. On Windows old and new tool copies
  in one process must share the same lock.
* Saved runs and `relay-trace/1`: replay does not depend on the name. Keep reading the old trace format.
* Temporary folders and test prefixes: rename freely.
* Logo: the painted "relay" word and mark (`chrome.rs`, `icons.rs`), the Figma file, and pixel positions next to the word,
  which gets longer.

## 3. Design

### 3.1 One place for names

New `src/brand.rs`: display name, slug, env prefix, file names, formats, and the `LEGACY_*` counterpart of each. Other modules
use it, so old names appear in one Rust file. `relay_run.py` stays standalone and gets its own small table; a `runtime` test
compares the two.

### 3.2 Settings folder

Before the window opens and settings are read, and only when no override is set. Command-line modes move nothing: they find the
old folder through `config_dir`.

1. The new folder has data (`holds_data`): use it. If an old one has data as well, say so once; never merge.
2. Otherwise move the data of `~/.relay`, or else of the older system folder, with `move_config`: every entry is renamed or
   none. Copying would leave a second set of secrets on disk. `venv`, `venv-install.log` and `venv-requirements.txt` stay.
3. The move fails: keep using the old folder and show why. Never start blank.

Then rewrite paths inside the folder (M6). `RELAY_CONFIG_DIR` keeps working. Tests must stay unable to touch the real folder.

### 3.3 Environment variables

* New name wins, then the old name, then nothing. Same rule in Rust and Python.
* `graphelier_run.py` and the runner copy each `RELAY_X` to `GRELAY_X` and back, where one is missing, before any tool
  loads. Old, edited and hand-written tools then keep working without a change to their code.
* Apply it after the environment layers are merged, or an old name in the shell could beat a new name in a profile.
* `project_dir_tools` and `infer_requires` recognise both names; the UI and presets offer the new one only.
* Names already stored in profiles and workflows are not rewritten silently: show "old name, still works" with a Rename button.
* A module exported earlier reads old names only: release note. One exported later, and the tool templates, ask for the new
  name and then the old, so a safety setting under its old name is never ignored.

### 3.4 Project folders

A folder has a naming, `Legacy` or `Current`, found from the manifest present (both present: `Current`, with a warning). It is
kept in `Folder` and used by save, watcher, merge, runner update, CI text, subgraph lookup and `toolsync`.

* Open and Save keep the naming. A `Legacy` folder gets the new runtime under its old file name `runner/relay_run.py`.
* New projects are `Current`.
* **Convert** (Export menu, and `--convert-project DIR`): shows the files first; refuses with unsaved or unseen outside
  changes; writes the new files, checks they load, then removes the old ones; lists every remaining mention in CI,
  `graph.py` and README for the user to change. It does not edit those files.

## 4. Phases

Each phase is its own commit and leaves everything working. Compatibility comes **before** any new name is written.

| Phase | Work | Finished when |
| --- | --- | --- |
| 0. Safety net (done) | Freeze today's formats as fixtures: project folder, single file, tool, share file, v2 settings (fake values), exported module, saved run. Back up the settings folder | Tests load all of them |
| 1. Read both (done) | `brand.rs`; readers accept both names (H3, H5, M2, M4, M8); shell tool protects both folders (H2) | Nothing visible changed; every fixture also loads in its new-name form |
| 2. Write new (done) | New formats, file names, variables, package, tags, generated code (`brand::WRITE`); a further revision of the templates that read `RELAY_*` | A legacy project saves with no file renamed; a new one has no "relay" in it (left: the runner, which reads both, and what the tools protect or share) |
| 3. Move user data (done) | Settings folder, venv rule, history folder (H1, M3, M5, M6) | Tests for each case in 3.2, including a failed rename |
| 4. Visible name (done) | Crate, binary, bundle, title, logo, UI text, `git mv` of `tools/relay_*.py`, schema | Built app checked on screen in light and dark |
| 5. Convert command (done) | Section 3.4 | WeatherHelper converted, validated and run; the user decides on the other saved workflows |
| 6. Documents (done) | README, AGENTS.md, `docs/`, examples, release notes | `doc_check` passes; leftovers test passes |

Phases 1 to 3 go in one release: shipping 3 without 1 exposes H2. Fixtures are added, not renamed (project rule);
`workflows/dev_pipeline.relay.json` also keeps its name, as a real legacy test input.

The release notes are in `CHANGELOG.md`.

## 5. Checks

Every phase: `cargo test`, `cargo clippy --all-targets` with no warnings, `tools/check_langgraph.py`,
`tools/check_authoring.py`; `src/tooltpl/check.py` in phases 1 and 2.

New tests:
* Old and new variable names: each alone, both set, across layers, seen by an old tool copy.
* `run_shell` refuses the settings file under both folder names.
* An untouched template copy from before the rename updates; an edited one does not and is flagged.
* A legacy project: open, save, run, and its existing CI commands still work.
* An untouched imported graph still exports byte-identically.
* **Leftovers:** "relay" may appear only in an explicit allow-list (`doc_check.rs`). This also stops the old name from returning.

By hand: start the new build on a copy of the real settings folder; one Mock and one Live run; Langfuse history from before the
rename; a macOS bundle.

## 6. Going back

* Phases 1 and 2: revert the commit. Files written with new names cannot be opened by the old build.
* Phase 3: rename the folder back; the old build then finds its settings. Rewritten paths (M6) need the backup.
* Convert: the project's own git history; the command warns when the folder is not in git.

## 7. Still to decide

1. The macOS bundle id (M10): decided on 28 December 2026, `io.github.gurupsv.graphelier`.
2. How long old names are read. Recommended: until 1.0, then decide.
