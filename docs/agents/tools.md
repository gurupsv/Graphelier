# Tools, library, sharing and MCP

Read before changing tool templates, the tool library, team sharing or MCP servers. Paths are relative to the repository
root. Start at [AGENTS.md](../../AGENTS.md).

## Tools agents can call

* **No built-in tools**: an agent can enable only the workflow's own tools (`Graph::available_tools`). The former
  `bash` and `codegraph` built-ins were replaced by the `run_shell` and `code_*` templates; a single-file workflow that
  still names them reports an unknown tool (project folders hold their own copy and keep working).
* **Project directory**: `runview::project_dir` (saved `.graphelier.json` folder, else the imported source's folder, else the
  working folder) is put into `GRAPHLR_PROJECT_DIR` by `start_run` when an agent uses any tool whose code mentions it
  (`Graph::project_dir_tools`), unless Environment or the shell already sets it (`App::project_dir_setting`, which the
  State & tools tab uses too). It is a default directory, **not a
  sandbox**; the generated module stays standalone (falls back to the current folder). Keep `stdin=DEVNULL` in tools
  that start processes: the runner's stdin carries human replies. The run log then starts with a "Project directory"
  line naming those tools (also when the Environment table supplies the value) and an "Agent tools" line listing each
  agent's enabled tools: check these first when "the model never called tool X".
* **Presets** (`ToolDef::preset` in `model.rs`): the ready-made `fetch_url` allows `http` and `https` URLs only; any
  other scheme (`file:`, `ftp:`, `data:`, a URL without a scheme) is refused before `urlopen`, so the model cannot read
  local files through it. Link-local addresses (cloud metadata) are refused too, and every redirect is checked the same
  way (`urlopen` alone would follow one to `ftp:`). Loopback is deliberately not blocked (local dev servers); a name
  that resolves differently between the check and the request (DNS rebinding) is not covered. A preset is copied into
  the workflow and never refreshed, so `ToolDef::outdated_warning` flags the earlier bodies (`OLD_FETCH_URL_CODE`, and `OLD_CALCULATOR_CODE` of the removed Calculator preset) in
  the notes card when a project is opened: add the body there when you change the preset for a safety reason.
* **Bounds added by the tool scan**: `grep` matches a pattern with a repeat (`*`, `+`, `{`)
  in a child Python that is killed after `GRAPHLR_GREP_TIMEOUT` (a running match cannot be interrupted from a thread).
  `edit_file` line / insert mode compares every quoted line and refuses an anchor that also stands within 20 lines,
  unless the other anchor tells. A file in a `secrets/`, `.secrets/` or `.env/` folder is a secrets file unless it is
  source code. `run_shell` judges `cp` / `mv` / `install` / `touch` ... in command position only, and redirects by their
  target; it remembers its last six commands, so two that take turns are a loop too. CodeGraph tools sync only when the
  names, sizes or times of the project's files changed since the last sync of the process. MCP calls and MCP tool listing
  time out after 60 seconds by default; `GRAPHLR_MCP_TIMEOUT` overrides this with a positive number of seconds. Remote MCP
  HTTP URLs require HTTPS; plain HTTP is accepted only for localhost or a loopback IP. The generated helper and
  `graphelier_run.py` must stay in step; an already exported module keeps its old helper. On Windows the locks hold within one process only
  and process trees are ended with `taskkill` (not tried on Windows).
* **Project file tools** (`src/tooltpl.rs`, `ToolDef::PROJECT_PRESETS`, the second group of "+ Add tool…"): `list_dir`,
  `read_file`, `grep`, `git_diff`, `edit_file`, `write_file`, distilled from the author's own coding-agent framework's
  repository-sandboxed tool set. Unlike the built-ins they are **ordinary workflow tools** (copied into `Graph.tools`,
  editable, exported with the workflow; `Graph::add_tool_preset` numbers a name that is taken), so each one is a
  standalone function body with no framework imports: everything resolves inside `GRAPHLR_PROJECT_DIR` (else the current
  folder), `.git`, links that lead out, and secrets files (`.env`, `*.pem`, `id_rsa*`, ...; `.env.example` and `*.pub`
  are fine) are refused, output is capped with a hint where to continue, a missing path gets "did you mean" hints, and a
  failure is returned as `error: ...` (an exception would abort the run). `git_diff` includes new files by adding them
  intent-to-add to a **throw-away copy of the index**, leaves secrets out, and neutralises hooks, fsmonitor, external
  diff, textconv and the repository's own clean/smudge filters. An answer over `GRAPHLR_GIT_DIFF_CHARS` (fallback 8 000) ends on a line boundary and names the `start_line` for the next call (`capped` skips that many lines without holding them); the list of changed files comes with the first part only, and a line longer than a whole answer is shown cut and then skipped. Before the diff it runs `--numstat -z --no-renames` and
  leaves out files whose change has more than `GRAPHLR_GIT_DIFF_LINES` (fallback 3 000) added plus deleted lines, naming
  them and telling the model to ask again with `paths=[...]` for one (`stat` and explicit `paths` skip that check). The
  diff itself is read in blocks and only its start is kept, so one huge line cannot fill the memory either. `edit_file` has text, line and insert modes, and (revision 6) `edits`: a list of
  `{old, new, replace_all?, expected_count?}` text replacements, applied in order and written once per file, or not
  at all when one fails; line and insert edits stay one per call, because each shifts the numbers of the next. `new` is
  optional in the schema for that reason, and a single edit without it is refused (never read as a deletion). Line and
  insert modes make the model quote the current text of the line (`first_line` / `after_text`) so a stale number is
  refused; a wrong indentation of `old` is corrected when exactly one place matches; CRLF files and permission bits are
  kept; writes go through a temp file and rename under a lock on the folder (parallel tool calls); a Python / JSON file
  that stops parsing gets a warning; an edit that changes only numbers, on the same lines, is applied
  `GRAPHLR_EDIT_REPEAT` (3, 0 = off) times and then refused until another edit of the file lands (counts in
  `sys.__dict__`, per process: a renumbered debug print before every rerun is a loop the shell guard cannot see,
  revision 4). Revision 7 adds `marker_loop`: one debug marker at the start of a printed text written with yet another
  number is refused across other edits too, since taking the print out reset the first count. `run_shell` revision 14
  adds `stuck_note`: a line naming one failure (file and line, or a test) that shows in `GRAPHLR_SHELL_SAME_FAILURE` (4)
  runs with files changed in between gets a note to stop and trace the value. Revision 16 is about tests that hang:
  `test_run` tells a run of selected tests from a whole suite (`test_commands`, one row per tool), and `GRAPHLR_SHELL_TEST_TIMEOUT` (unset = off)
  caps the first whatever the model asks for, since it asked for 900 s and got them. `stop` ends a command that ran out of time: `family`
  finds descendants in other process groups (`swift test` starts `xctest` in one, which `killpg` misses), and the filters of a pipe end a
  moment later so `| tail` still prints, with the shell held so that the next command does not start. `hang_note` tells the model to look
  for what the test waits on; it also names a run stopped by its own `timeout N`, which behind a pipe looks like success. `edit_file` revision 8 takes `old_text` / `old_string`
  and `new_text` / `new_string` in an `edits` entry (`plain_keys`: models know them from other tools; a key given twice is
  refused). Revision 9 lets an entry name its `path` (or `file_path`; without one it takes the `path` beside `edits`, which is why
  `path` is optional in the schema): `edit_files` groups the entries by resolved file and runs `edit_one` for each, one folder lock at a
  time. All or nothing holds per file, not per call: a failed file is left whole and named first, so the model resends only its
  edits (a call-wide rollback would cost every argument again). With more files each answer shows fewer changed places
  (`writer.py`: lock, atomic write and parse check, shared with `write_file`, which
  creates folders and refuses to replace a file of 30+ lines with under half as many unless `allow_shrink=true`: the
  framework asked for the same call twice, which needs run state, so this is a flag). Left out on purpose: the
  framework's run-wide state (undo history, "stuck on this file" refusals, write guards, repeat detection),
  symbol reads, `restore_file`, the cut-off-content check of `write_file`. These tools are a guard rail,
  **not a sandbox** (a symlink swapped after the check, a hostile repository config beyond the filters named above).
  **`read_file` `ranges`** (revision 7; revision 8 also takes `:start-end` and `:start`): up to `GRAPHLR_READ_FILE_RANGES` (fallback 8) entries (`path`, `path:start`,
  `path:start-end`, or `start-end` of `path`) in one call, so reading several places is not one model call each. They
  share `GRAPHLR_READ_FILE_CHARS`; a bad entry reports its own error and what did not fit is listed to ask again.
  **`run_shell`** (`run_shell.py`, from the framework's `run_shell`): a shell with a policy, run through
  `Popen(shell=True)` in a new session (the whole process group is killed at the end), stdout and stderr merged, output
  cut to its first 16 kB and last 48 kB with progress / passing-test lines dropped once the head is full, ending with
  `[exit code N]` (the run log reads that line). `check_policy` is a port of the framework's: git read-only,
  `deny_bins`, wrappers (`env`, `timeout`, `xargs`...) and `sh -c` / `eval` / `find -exec` payloads checked recursively,
  `rm` / `mv` / `cd` / `find -delete` limited to the project, credential paths (Graphelier's own settings folder included, under the old and the new app name; every file tool refuses its `settings.json`, `prelude.is_settings`; an old copy without the new name gets a run-log line once `~/.graphelier` is in use, `tooltpl::unprotected`)
  and secrets files (`is_secret`) refused; `/proc/.../environ` (and wildcards under `/proc`) and `ps` with a BSD-style
  `e` or an `E` (`ps eww`, `ps auxe`, `ps -E`; `-e` only selects processes; option values are skipped) refused so the
  runner's environment cannot be read; a recursive `grep` / `rg` whose folders hold `.git` or a secrets file that its
  filters do not leave out is refused, and so is a recursive `grep` over another git worktree; a token with a `.git` path component (or a wildcard such as `.g?t/`) refused,
  except where it is a search pattern or an exclusion (its config can hold tokens; read-only `git status` / `diff` / `log` /
  `show` do not name `.git` and still run); `write_reason` refuses commands that change files (heuristic; only a `.log`
  redirect is exempt, narrower than the framework's `.txt` / `.out`). The command gets an allowlisted environment
  (`child_env`), never keys. Git history is not filtered (a committed secret file still shows through `git grep` /
  `git log -p`); documented in `docs/guide/tools.md`, not blocked. Configured by `GRAPHLR_SHELL_TIMEOUT` / `_MAX_TIMEOUT` / `_TEST_TIMEOUT` / `_KEEP_ENV` / `_DENY_EXTRA` /
  `_POLICY`, read from the environment (design rule). Added since: a command with `\"` outside quotes (escaped twice) is
  not run and the answer shows the fix; a pipeline whose output holds `command not found` (or dash's `sh: 1: name: not found`) but exits 0 gets a note; the
  same command with the same output `GRAPHLR_SHELL_REPEAT` (3) times in a row gets a "stop repeating" note (state in
  `sys.__dict__`, per process); in a git repository the same command (and timeout) that already ran `GRAPHLR_SHELL_REPEAT`
  times in a row with no file changed (`workspace()`: HEAD plus size and time of every `git status` entry, ignored files
  left out) is **not run** and the answer repeats the end of the last result (revision 5). Since revision 10 a command
  that differs only in the names of the temporary files it writes (`scratch_names`: `>` and `tee` targets under `/tmp` or
  `$TMPDIR`) is the same command, refused once the result also stayed the same up to numbers; and `GRAPHLR_SHELL_REPEAT`
  differently written commands in a row with a byte-identical, non-empty result and no file changed get a note (never a
  refusal: the result is not known before a command runs); a command that only reads
  (`better_tool`: `git diff`, `git show` without `rev:path`, `cat` / `head` / `tail` / `sed -n` of a file, a shell
  `grep` / `rg`, `ls` / `find`; only the first command of each pipeline counts) still runs and gets a note naming the
  dedicated tool (revision 3), unless a path it names is one that tool refuses (`out_of_reach`: an existing path outside
  the project, and for `read_file` / `grep` also outside the read folders). Revision 15: a line longer than
  `GRAPHLR_SHELL_LINE_CHARS` (1500) keeps its start and its end (`short_line`: a compiler prints its whole command in one
  line), and `cd` with the project's own absolute path is judged like the relative one. **Read folders** (`readroots.py`, in
  `read_file`, `grep` and `run_shell`): `GRAPHLR_READ_ROOTS` (`os.pathsep` separated, absolute or `~`; unset = none) lets
  `read_file` and `grep` read outside the project, under the same secrets and `.git` rules; a link never leads from the
  project into them or out of them, and paths there are reported absolute or `~`. `list_dir` and the writing tools
  ignore it. **Other git worktrees** (`worktree.py`, in `grep`, `list_dir` and `run_shell`): `other_worktree` is true for a
  folder whose `.git` *file* leads to `worktrees/` of the project's own repository (a submodule's leads to `modules/`, so it
  is not one). `grep` does not descend into it unless `path` is inside it, and says so only when nothing else was there
  (naming it on every search would invite the model to look); `list_dir` marks it. Worktrees of a bare repository that is
  the project folder itself are the project and are searched. CodeGraph does not index them. A run once ported its fix from
  such a folder. Left out: the framework's `repeat`, other rerun detection, build-output condensing, pipe
  stripping, the run controller's abort. A guard rail, **not a sandbox**: an interpreter that writes through a path the
  heuristic does not know gets past it. **CodeGraph tools** (`cg.py`, from the framework's `code_graph.py`): thin
  wrappers over `codegraph explore | query | node | callers | callees | impact | implementations | affected` (flags
  checked against codegraph 1.6.7). Without `.codegraph/codegraph.db`, `cli()` first runs
  `codegraph init --local-only -y` under a lock on the project folder (`--local-only` keeps the index out of git;
  `GRAPHLR_CODEGRAPH_SYNC_TIMEOUT`, fallback 600 s). It runs `codegraph sync` and then the query under a lock on `.codegraph/` (two
  syncs at once fail), because an index goes stale after every edit (a new function is "not found" until synced; the
  framework tracked writes with hooks, a template cannot). A missing command, or a failed build
  (codegraph refuses a home folder or filesystem root), is an `error:` text. If the sync fails (for example
  another process holds the lock) the query still runs, with a note that the answer may be out of date. The program gets
  a reduced environment (no API keys) and `DO_NOT_TRACK=1`; file arguments go through `resolve` (secrets, `.git`,
  outside); empty or `not found` answers get the "static index is not proof" note. The framework also appended a long
  `PROMPT_NOTE` to the system prompt of agents with these tools (prefer `code_explore`, then `code_search` / `code_node`
  / `code_calls`, keep grep for exact text): templates cannot do that, so the advice is in the descriptions; paste more
  into the agent's system prompt if models keep grepping. **Models reach for the shell by habit**: an agent that has
  `run_shell` next to `read_file` / `grep` / `git_diff` used it for 72% of its shell calls to read and search (measured
  on a saved run), mostly because its prompt still described a two-tool `bash` + `codegraph` setup ("there is no edit
  tool"). So **how a tool works, and which tool
  replaces which shell command, is written in the tool's description** (`tooltpl::tests` checks those of `list_dir`,
  `read_file`, `grep`, `git_diff` and `run_shell`), which the model gets with every call. A prompt names a tool only for
  a rule about that agent's work ("start with `code_explore`"), so tools can be added or removed without editing it;
  `project::tests::the_dev_pipeline_prompts_leave_tool_usage_to_the_tool_descriptions` fails when a prompt of
  `workflows/dev_pipeline.relay.json` names a tool its agent does not have or spells out a call. `check.py` tests them when the `codegraph` command is
  installed. **Adding a template:** add a label to `tooltpl::LABELS` (or `CODE_LABELS`), a `template` arm and a file;
  keep it standalone (no imports of its own besides the standard library, `os` comes from `nodegen::IMPORTS`) and extend
  `tooltpl/check.py`. In nested helper functions never assign to a tool parameter (`old`, `new`, `path`, ...): that
  makes it a local and breaks the closure.
* **Tool options** (`ToolDef::arg_docs` / `reads_state` / `errors_to_model`; `toolparams::options_ui` on both tool
  editors; files
  and the hash carry them **only when set**, so tools without them, and `tooltpl::SHIPPED`, keep their hashes):
  * `described_params` writes a described parameter as `Annotated[type, "description"]` (`Any` without a type); the
    runtime
    sets the same annotation on the function after `exec`.
  * A tool that reads the state starts with `state = _state()`; agents with such a tool, and a drawn loop's Tool node, run inside
    `with _tools_see(state):` (`nodegen::STATE_HELPER`, same text in `graphelier_run.py`, which wraps every agent call).
    This is a context variable, not LangGraph's `InjectedState`: the agent runs its own graph, whose state is its
    messages. Tool calls in worker threads see it. `toolpkg::from_package` / `graphelier_run.from_package` keep such tools
    inline, because a packaged copy would have its own unset variable.
  * `errors_to_model`: the generated body is wrapped in `try` / `except Exception as e: return f"error: ..."`
    (`TOOL_ERROR_RETURN`); the runtime wraps the function (`functools.wraps`, so the schema stays).
  * `is_async` (file key `async`, 4.3b): `@tool async def ..`, then `name = _sync_also(name)`. The helper is
    `nodegen::SYNC_ALSO_HELPER`, with the same text in `graphelier_run.py`. It sets the tool's `func` to a function that
    runs the coroutine with `asyncio.run`, in a worker thread when a loop is running, because agents invoke tools
    synchronously.
    * The runtime builds `async def`, wraps errors with an async wrapper, then `_sync_also(tool(fn))`.
    * Async tools stay inline in Package mode (`toolpkg::from_package` = `graphelier_run.from_package`).
  * `writes` (comma separated keys): `_write_state(key, value)` collects into the `_tools_see(state, keys)` block, and
    the node returns what was written. `artifact` = `response_format="content_and_artifact"`; `models` = code emitted
    before the tool (the runtime `exec`s it). Such writing tools stay inline in Package mode.
  * Checks have the same texts in `ToolDef::option_problems` and `graphelier_run.tool_option_problems`.
  * Tests: `runner::tests::tools_describe_their_parameters_read_the_state_and_return_errors_to_the_model` (module and
    runtime, scripted model) and `toollib::tests::tool_options_round_trip_and_leave_the_hash_of_other_tools_alone`.
## Modules

### `src/tooltpl.rs`

The ready-made tools of the "+ Add tool…" menu: the project file tools and `run_shell` (`ToolDef::PROJECT_PRESETS`:
`list_dir`, `read_file`, `grep`, `git_diff`, `edit_file`, `write_file`, `run_shell`) and the CodeGraph group
(`CODE_LABELS`, `ToolDef::CODE_PRESETS`: `code_explore`, `code_search`, `code_node`, `code_calls`, `code_tests`).
Python bodies are in `tooltpl/*.py`: `prelude.py`, `finder.py`, `lock.py`, `writer.py` and `cg.py` are shared, each tool
file ends in `def run():`, and `TAIL` calls it and turns every failure into an `error: ...` text. `tooltpl/check.py` is
the end-to-end test. What each tool does: "Tools agents can call" above.

**Templates have versions.** `SHIPPED` lists `(name, revision, hash)` of every version Graphelier shipped (`toollib::hash` of
description, params, returns, body). A tool added from the menu gets `origin { library: "graphelier:<name>", version, hash }`
(`origin_of`); `adopt` links a copy that has no origin and matches a shipped version byte for byte when a workflow is
opened (`project::from_json`, `projectdir::from_files`), so old workflows are recognised. **`tooltpl::refresh`** (called
by `App::refresh_starter_tools` when `open_project` / `open_folder` open a workflow, not by the loaders or the CLI
modes) replaces an untouched copy (hash equals `origin.hash`) whose template has a higher revision, keeps the copy's
name, marks the tab unsaved and puts "name vA → vB" in the toast; edited, detached, library and newer-than-this-Graphelier
copies are never touched. `toollib::source` resolves an origin id: `graphelier:` -> the template (`starter`), anything else
-> the user's library, so the states (up to date / newer / edited / both / not found), Show changes, Update, Revert and
Detach work for both. **Change a template (its description, params, return type, a `.py` file it includes, `prelude.py`,
`cg.py`...) and `tooltpl::tests::the_shipped_table_matches_the_templates` fails until you append the next revision with
the new hash to `SHIPPED`; never edit or delete an old line**

### `src/toollib.rs`

the **tool library** (phase 4): `LibTool { id, revision, updated, requires, def }`, one `<name>.json` per tool (`format:
graphelier-tool`) in `<settings folder>/tools` and the folders in `Config::tool_folders` (an earlier folder wins; saves go to
the first, and `delete` removes only there; no folder = memory only, as in tests), `hash(def)` (FNV-1a of description, params, returns, body, trailing
blanks ignored), `state(copy, lib)` = `UpToDate` / `NewerInLibrary(n)` / `EditedHere` / `BothChanged(n)` / `NotFound`
from three things (the copy now, `ToolDef::origin.hash`, the library now), `diff` (line LCS). A workflow's tool is a
**snapshot** with `origin { library, version, hash }` (saved in the project file, schema updated, ignored by the
runtime), so a project runs without the library

### `src/toolpage.rs`

the library in the app: `Tool library` page of the Settings tab (My tools with Edit / Add to this workflow / Duplicate /
Delete, Starter tools = the presets and built-ins with Duplicate to My tools, Library folders), `row_ui` (the library
row of a tool card in State & tools), `App::tool_act` (`TakeLibrary` = Update / Revert / Use library's, `SaveToLibrary`
= next revision or v1, `Detach`, `ToggleDiff`), `add_library_tool` (declares the variables a tool `requires` in the
workflow's Environment, no value; `infer_requires` reads `os.environ` / `os.getenv` names, not `GRAPHLR_*`)

### `src/toolsync.rs`

(step 3 of the starter-tool plan) saved workflows without a window: `scan(path, lib)` (`Scan { name, items: Vec<Item {
tool, origin, state }> }`), `update(path, lib)` (replaces untouched copies: Graphelier's templates through
`tooltpl::refresh`, library tools whose state is `NewerInLibrary`; edited / detached / not-found copies stay; writes
**only the files that differ** between the regenerated folder before and after, or the single `.graphelier.json`; nothing is
written when nothing changed), `find(path)` (a project folder, a file, or every project folder and `*.graphelier.json` below
a folder, skipping `.git` `node_modules` `target` venvs `.relay`, links not followed).

CLI: `graphlr --check-tools [--library DIR]... PATH...` and `graphlr --update-tools ...` print
`status<TAB>path<TAB>tool<TAB>detail` for every linked tool that is not current and a `summary` line; exit 0 = all
current, 1 = something out of date (after an update: left, such as an edited copy whose source also moved), 2 = a path
could not be read or no usage. `--library` folders come before the settings folder's library.

`Config::mcp_servers` (the MCP library) and `Config::share_file` (Team sharing page, `share.rs`) are saved like
`projects`; `Config::projects` (max 50, most recent first, paths only; `App::remember_project` on open / create / save)
feeds the **Workflows** section of the Tool library page (`toolpage::workflows_card`: per workflow name, linked /
out-of-date chips, the out-of-date tools, Update, Update all, Refresh, + Add folder…, Remove from list; scanned when the
page is shown and again when the library or the list changes; a workflow open in a tab is never written from there) and
the "Saved in N workflows" line of a library tool

### `src/toolpkg.rs`

the library as the Python package `graphelier_tools` (phase 5): `files(tools)` (pyproject.toml, README,
`graphelier_tools/__init__.py` with `__version__` = `0.<sum of revisions>.0` and `VERSIONS`, one module per tool; tools whose
id is not a Python name are left out), `write` (replaces the `graphelier_tools` folder and `relay_tools`, which re-exports it for modules exported under the old name), `run_dir(root, files)` (one folder per
content in `safefs::runtime_dir`, never changed once it is there, as a run may be using it; put in front of `PYTHONPATH` by `runview::run_env`). **Package
mode** = `Settings::package_tools` (saved as `"tool_source": "package"`): `from_package(g, t)` is true for a tool with
an `origin` whose name is still its library id; those are imported (`from graphelier_tools import x` in
`export::langgraph_python`, `package_tool` in `tools/graphelier_run.py`) instead of written / built from the snapshot,
everything else stays inline. **The Rust rule and the Python rule must stay equal.** `requirements(g)` adds
`graphelier-tools>=0.N.0` (N = sum of the revisions the copies were taken at: the package is at least that). A missing
package is a clean `DefinitionError` (exit 2); a package at another revision than the copy runs with a note on stderr.
Imported (patched) graphs are not touched by Package mode. Needs runtime 4 or later.

### `src/toolparams.rs`

the parameter rows of a tool card (State & tools, and the library editor in `toolpage.rs`): `parse` / `join` /
`problems` are pure, `ui` draws one row per parameter (name, type + type menu, default, up / down / remove, + Add
parameter). `ToolDef::params` stays **one Python parameter list**, the only thing exporter, runtime, library and project
files read; the rows are an editing view. The rows are remembered in egui memory (`Memory`, so a row with no name yet
survives) and the text is rewritten **only on an edit**, so showing a list never changes it; a text that differs from
what the rows last wrote (library update, revert) is read again. A list `parse` cannot show (`*args`, `**kwargs`, `/`,
`*`, unbalanced brackets) falls back to the single text field

### `src/share.rs`

**team sharing** (Settings > Team sharing): the share file `graphelier-share.json` (`format: graphelier-share`, `version` 1):
`tools` (a library file's fields plus `id`, no `updated`: files in git must not churn) and `mcp_servers`, sorted by
name.

`export(tools, servers)` -> `Export { text, notes }` (a header with a secret-looking name (`scrub::secret_name`) and a
literal value is written as `Scheme ${HEADER_NAME}` and reported in `notes`: a pasted token never reaches the file),
`parse` / `read` (refuses another format, a newer version, files over `MAX_BYTES`; an entry without id / name goes to
`Bundle::skipped`), `plan(bundle, library, servers)` -> `Item { kind, name, status, about }` with `Status` = `New` /
`Same` (tool: `toollib::hash` and `requires`; server: equal) / `Differs` / `Invalid(reason)` (bad tool name = a file
name, so `../x` is refused, empty code, bad server per `McpServer::problems`, listed twice), `apply(bundle, choices,
library, servers, now)` -> `Summary`: `Choice` = `Skip` / `Take` / `KeepBoth` (`Choice::default_for`: new comes in,
**nothing that exists is touched unless chosen**). A new tool keeps the team's revision (`Library::put`), a replaced one
gets `max(theirs, mine + 1)` so workflows holding the old copy see "newer in library", Keep both uses `Library::free_id`
/ `name_2`. **Export into an existing file** (`export_into(existing, tools, servers, resolutions)`, `conflicts`):
entries already in the file stay; one of mine whose name the file has with other content (tool: hash / `requires`;
server: equal after secret cleaning) needs a `Resolution` (`Replace`, or `Rename(new name)`, checked: valid, not taken
in the file or the export) and without it the export is an `Err`, so nothing is written; the page (`ShareUi::existing`,
`resolutions`) blocks the button until each clash is decided and never overwrites a file that is not a share file.
Importing the same file twice changes nothing (that is the sync). Invalid entries are never written, a bad entry never
stops the others. Never add timestamps or secret values to the file

### `src/sharepage.rs`

the **Team sharing** page (`Page::Share`; `ShareUi` is on `SettingsState::share`): the **MCP library**
(`Config::mcp_servers`, saved in `settings.json`: names of variables only; `save_workflow_servers`,
`add_library_server`, which declares the variables a server reads in the workflow's Environment without a value, as
`add_library_tool` does), the share file path (`Config::share_file`, remembered), Export (tick tools / servers:
`export_share`) and Import (`read_share` -> preview with a choice per entry -> `apply_share`). Logic lives in
`share.rs`; test `settings_tab::tests::a_team_share_file_goes_out_and_comes_in_through_the_settings_page`

### `src/mcp.rs`

MCP servers as a tool source (2.7): `McpServer { name, transport stdio|http, command, args, env (names), url, headers
($VAR), tools (filter) }` in `Graph::mcp_servers` (saved as `mcp_servers` only when there are any, so older files stay
byte-identical), `problems` (same texts as the runtime), `vars` (for `ci::contract`, `Origin::Mcp`), `py` (the dict
`_mcp_tools` gets).

An agent's tool entry `mcp:<name>` enables the server. **A literal secret in a header, the URL, the command or an argument is
refused**: `problems` reports it (`literal_secret` / `clean_url` / `clean_arg`; `_literal_secret` / `_url_secret` /
`_secret_arg` in `graphelier_run.py`, keep the two in step; the test `the_runtime_finds_the_same_secrets_in_arguments` compares them)
and `McpServer::cleaned` removes it from everything written (`to_json`, `py`, share file, settings). Generated code:
`tools=[..] + _mcp_tools("name", {..})` (`nodegen::MCP_HELPER`, same text in `graphelier_run.py`): lists the tools once per
process with `langchain-mcp-adapters` and wraps each async tool in a synchronous `StructuredTool` that runs one session
per call and returns its text. `keep_session` (dict key `session`) holds one session on a loop of its own thread for the
whole process. It is pinged before each use and opened again when the server has gone (a slow ping is not a dead
server; the failed call itself is never repeated, it may have run). `resources` / `prompts` add `<name>_read_resource` / `<name>_get_prompt`. These keys are written only
when set. `mcplist.rs` is the "List tools" button: a short Python process calls `_mcp_tools` with the tab's run
environment; its output is scrubbed. UI: State & tools "MCP servers", the inspector's tool list.

Test: `runner::tests::an_agent_calls_the_tools_of_an_mcp_server` (server `fixtures/mcp/echo_server.py`, kept out of the
`fixtures/*.py` glob: it is not a workflow)
