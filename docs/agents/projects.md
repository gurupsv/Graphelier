# Projects and files

Read before changing Save, Open, project formats, document tabs or anything that writes files. Paths are relative to the
repository root. Start at [AGENTS.md](../../AGENTS.md).

## Project formats (`project.rs` vs `projectdir.rs`)

| | `project.rs` | `projectdir.rs` |
| --- | --- | --- |
| Format | single `*.graphelier.json` (v1) | folder `graphelier-project` v2: `graphelier.workflow.json`, `graphelier.layout.json`, `prompts/`, `notes/`, `nodes/`, `tools/`, schema |
| Used by | tabs opened from a single file, `--dump` / CLI, fixture tests | New, Open folder, Save, the external-change watcher, merge (`folder.rs`) |
| Imported graphs | still saved as the single file | refused |

**Two sets of names** (`src/brand.rs`, `docs/RENAME_PLAN.md`). A folder uses the old (`relay.workflow.json`) or the new names (`Names`: manifest,
layout, schema, runner, formats). `projectdir::read_dir` finds the set from the manifest (`Opened::names`; both present: the new
one, with a warning), `Folder::names` keeps it, and Save, merge, the runner update, CI files and `toolsync` write that set, so
no file is renamed. `to_files` and new folders use `brand::WRITE` (the new set); `to_files_as` takes a set. A single file, a library tool and a
share file keep the `format` they have (`brand::keep_formats`); new ones get the new format. `runtime` in the
manifest is the set's `Names::runtime`, or at least 55 when a variable is called `GRAPHLR_*` or a
subgraph has the new formats: older runners know neither. The schema file is the embedded one with the names of the set.

**Converting** (`src/convert.rs`; `graphlr --convert-project DIR [--yes]`, Export > "Convert to the new file names…"). `plan`
writes nothing: it refuses links, a taken new name and both definitions at once, and proves that the converted files give the
same Python module. `apply` plans again (changed since: refused), writes the new files with `write_new`, reads them back, and only
then removes the old ones; a failure before that is undone. The JSON files are edited as JSON, not saved again, so unknown settings
survive. `mentions` lists the user's files that name the old ones by line number, never by text (a line may hold a secret).
An open tab notices a conversion in `Folder::follow_names`: the baseline gets the new names (`convert::renamed`), so only real
edits count as edits.

## Document tabs (`src/docs.rs`)

`Doc` holds everything per workflow; `App::docs` / `active` with switch / open / close.

* The **active** document lives in `App`'s own fields (`graph`, `sel`, `pan`, `zoom`, `run`, `project_path`,
  `unsaved`, ...) so every panel works on "the current workflow". Other documents are parked in `App::docs`
  as `Doc`; `switch_to` swaps them (`capture` / `install`). The slot `docs[active]` is a placeholder: never
  read it. When adding a per-workflow field, add it to `Doc`, `Doc::new`, `capture` and `install`; global UI
  state (tool, search, inspector_open, toast, modals) stays on `App`.
* Always open graphs through `App::open_graph(graph, name, reuse_pristine)`, never by assigning
  `self.graph`. `is_pristine()` (the startup sample or an untouched blank) is replaced instead of keeping a
  useless tab. There is always at least one tab (`close_doc` on the last one leaves a blank workflow).
* Undo / redo is per tab (`Doc::history`, captured / installed like the graph). A reload from disk (`folder::adopt`,
  Apply of a merge) is a step too: undo goes back to what was on screen before it.
* Background runs: `RunState::poll` is called for every document each frame (`App::poll_run`), so a run
  continues and finishes while another tab is in front. Closing a tab drops its `Handle`, which kills the
  Python process.
* Layout: the `DOCTABS_H` row at the top of the window, above the row with the Graph / State & tools / Run tabs.

## Modules

### `src/project.rs`

The legacy single-file `*.graphelier.json` reader / writer (format v1). Where each format is used: the table above.

### `src/projectdir.rs`

project folder (`graphelier-project` v2; a `{"file": ..}` reference may only point into `prompts/` `notes/` `nodes/` `tools/`
or `description.md`, nothing hidden, no key files (`check_ref`, same rule in `graphelier_run.py`); `owned_of` = only the
files Graphelier itself would write are ever deleted by a Save, a file a manifest merely refers to under another name is read
but never owned): `to_files` / `from_files` (pure, map of relative path -> text), `read_dir` / `write_dir`, `problems`.
Definition `graphelier.workflow.json` (nodes addressed by ident), `graphelier.layout.json` (positions only), text in `prompts/`
`notes/` `nodes/` `tools/` files, schema `schemas/graphelier.workflow.schema.json` (embedded;
`projectdir::tests::the_schema_knows_every_kind_and_setting` fails when a node kind or `NodeCfg` setting is added
without it). Imported graphs are refused.

CLI: `graphlr --export-project in.graphelier.json out_dir`, `graphlr --validate-project dir`, `graphlr --export dir`. Plan and
decisions: `docs/EXPORT_RUNNER_PLAN.md`

### `src/folder.rs`

project folders in the app (`App::folder`: `Folder { dir, baseline, owned }`, bound with `project_path` = the manifest,
so `runview::project_dir` is the folder): New dialog (`NewDialog`, `create_project`: folder + blank workflow + runner),
`open_folder`, `save_to_folder` / `write_folder`, `export_runner`, `update_runner` (writes `graphelier_run.py`,
`requirements.txt` from `tools/requirements.txt` when missing; an existing file keeps its lines and gains packages that list names which it does not), the Open / Export drop-downs (`Menu`; Open also lists up to `RECENT_OPEN` = 10
workflows of `Config::projects` that still exist, each row drawn with the icon of what it opens (`recent_icon`: a folder for a project folder or a manifest, which the row names after its folder and opens as one, a file for a single file); when none does, `examples.rs` writes the examples embedded from `workflows/` to `<settings folder>/examples`, never over an existing copy, and lists them, at startup and when Open is clicked), and `watch_folder` (once a second, `App::ui`): compares the baseline
(text of every file as last read or written) with the disk; a clean tab reloads (`adopt`), a tab with unsaved changes
sets `App::external` and the modal offers Reload from disk / Keep my changes; **Review changes…** in that modal opens
the comparison (`App::open_merge`, `Folder::merge`, `merge_dialog` / `hunk_ui`): every change between this tab's files
(`to_files`, schema left out) and the disk, side by side, with the side to keep per change (conflicts must be chosen
first); **Apply** (`apply_merge`) re-reads the disk (changed again: the comparison is rebuilt, nothing applied), loads
the combined files with `from_files` (a combination that does not load keeps the dialog open with the reason), makes
them the open workflow with the disk as the new baseline, and leaves it unsaved when it differs from the disk (Save
writes it). A tab bound to a single file is compared the same way (`open_file_merge`, `WorkflowFile::merge`): the text
last seen, the tab and the disk each go through `projectdir::parts` (the folder's files without the schema; nodes sharing
a name are numbered, not refused), and `restore_ids` gives the combined graph its node ids and idents back, since
`from_files` numbers nodes afresh. Imported tabs are not offered it. A file that does not parse is reported once and the open version stays; **Save never writes over an unseen
outside edit**: `write_folder` compares the text of every baseline file with the disk (`Folder::unseen`; line endings and
deleted files do not count) and asks when an edit is left that could not be loaded. Only files in `owned` are ever deleted. Imported (`provenance`) graphs and tabs opened from a single
`.graphelier.json` still save as that file.

A tab bound to such a file has `App::file` (`WorkflowFile`: the path and the text the user has `seen`) instead of `folder`.
`watch_file` is its `watch_folder`, with the same reload / question but no comparison. `may_write_file` guards every
Save: it compares the **text** on disk with `seen` (not size and time), so an edit nobody looked at yet, or one that does
not load, stops the Save; a file that is gone may be written. An imported (`provenance`) tab is never reloaded by the
watcher, as the file holds the graph only and the link to the source would be lost: only Save asks. Whoever sets
`project_path` to a single file sets `file` too

### `src/safefs.rs`

safe writes for everything saved next to files Graphelier does not control: `write_atomic` (random temp name, `create_new`, content on the disk before the rename,
rename; replaces a link instead of writing through it), `write_new`, `private_dir` / `private_dir_no_link` /
`create_private` (0700 / 0600: settings, run history), `runtime_dir` (the one place for temp files Python runs:
`graphelier-<random>` under the temp folder, created 0700 by this process, re-checked at every use, removed on close; **never
use a fixed name under `temp_dir()`**; in tests it lies under `test_dir`, which a waiting `sh` removes when the test
process ends), `read_text` (regular files only, 16 MB: **read every project, library or import
file through it**), `contained` / `create_parents_in` / `remove_in` (a folder link inside a project is used only while
it still leads inside it). `projectdir::write_dir`, `toollib::put`, `toolsync::update`, `config::save_to` /
`write_private`, `history::Recorder`, `folder::write_ci`, `share::write`, single-file Save, code export and trace export
go through it: **never write a project, library or history file with `std::fs::write` directly**

### `src/merge.rs`

three-way merge of a project folder, or of a single file taken apart as one (pure text, no UI): `Merge::new(baseline, mine, theirs)` splits every differing file
into diff3 chunks; a `Hunk` is `OnlyMine` / `OnlyTheirs` (one side kept the baseline, its choice is made), `Same`
(identical edit, hidden) or `Conflict` (no choice until the user makes it). `Merge::result` joins the chosen sides,
`None` while a conflict is open; an empty file is a removed one

### `src/ci.rs`

(phase 3: `contract(g)` lists the variables a workflow needs from production, declared first then implied by its models;
`check(..)` is the Production check against a profile; `env_lines` is the CI `env:` block) the files around a project
folder: `readme`, `env_example`, `gitignore`, `workflow_yaml` (GitHub Actions: a `smoke` job with `--mock` and no
secrets, a manual `run` job whose input goes through the `WORKFLOW_INPUT` environment variable and is never pasted into
a `run:` line, secrets / variables from `needs(g)`; only a Python-name state key reaches the `run:` line, the folder
path is YAML-quoted and refused when it holds `${{` (`safe_rel`), and actions are pinned to a commit SHA: update the SHA
and its version comment together), `workflow_path` (repository root = nearest `.git`, else the folder),
`langgraph_files` (`langgraph.json` with the project folder as its dependency, `runner/graph.py`, which builds the graph
from the definition and drops the in-memory checkpointer, and `.dockerignore`, which keeps `.env` and saved runs out of the image). `Extras { ci, langgraph }`. All of them are written **only when missing**
(`folder::write_missing`), never owned, never deleted

### `src/json.rs`

dependency-free JSON; also parses the runner's event lines `to_string_readable`: lays results out for people (reports as
indented text, not `\n` escapes); `RunState::node_out` / `final_state` and the log's result line use it, `final_json`
(Copy) stays real JSON
