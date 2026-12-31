# Settings, environment and profiles

Read before changing environment variables, settings, profiles or the Python interpreter. Paths are relative to the
repository root. Start at [AGENTS.md](../../AGENTS.md).

## Modules

### `src/env.rs`

environment variables: `EnvVar` (name, value, secret, and the contract fields `description` / `optional`; saved in the
project file, never a secret value), `merge`, `$VAR|fallback` model refs, tracing status, `.env.example`

**Two names** (`src/brand.rs`): `GRAPHLR_X` and `RELAY_X` are one variable. The new name wins within a layer, and a higher layer
wins whichever name it uses (`put_layer`: `merge`, `App::effective_env`). Compare names with `same_var`, read the shell with
`brand::shell`. A started process gets both names (`brand::both`); `graphelier_run.alias_env` does the same on import, for the
definition's defaults and for a retry. Exported modules have no alias: generated code and the tool
templates (`setting` in `prelude.py`) ask for the new name, then the old. Stored names are never rewritten unasked: a row with
an old name offers *Rename* (`brand::renamed`).

### `src/config.rs`

the per-user settings file `settings.json` (0600, atomic, in `config_dir()`, `GRAPHLR_CONFIG_DIR` or `RELAY_CONFIG_DIR` overrides; tests have
none unless they set it, so they never touch the developer's file). `config_dir()` is `~/.graphelier` on every system
(shared with `venv/`), or an older folder (`old_config_dirs`: `~/.relay`, the system's application folder) while only that one
holds data. `migrate_config_dir` moves the first old folder with data, all or nothing, settings first, and repoints paths into
it. `main` calls it just before the window opens, never in a command-line mode. `STAYS` (`venv`, its log and list) is neither
moved nor repointed. Its result goes to `App::tell_about_folder` (toast and Files page): a failed move, or an old folder that
also has data (told once, `old_folder_told`; two sets are never merged):

**version 2** = `Config { defs, profiles, active, interpreters, defaults, loop_stop, from_v1 }`. `defs` (`VarDef`: name,
secret, required, description) is the shared list, kept in the file inside `profiles[0]` (*Default*) next to Default's
own values. Every profile (Default too) gives a definition a `Cell` (`Value` / `SameAsDefault` / `FromShell`) **or none
= *Not set*, which passes nothing and never falls back to Default** (an empty `Value("")` is a real value and is passed,
overriding the shell); a profile may also have `own` variables. A variable added with `add_def` is Not set everywhere;
`share_own`, `fill_from_default` (non-secret only, returns the secrets it skipped), `add_profile(name, Start::Blank |
CopyOf(id))` (a snapshot), `rename_def` / `remove_def`, `gaps(id)` (required variables with no value) and `value_of` /
`profile_vars` (what a profile provides, with the origin: profile, Default, shell) are the operations.

Mock / Live (`mode_of`), the Responses API (`responses_api_of`) and the interpreter (`interpreter_of`) are per profile
and fall back to Default's. `scrub_vars` lists every profile's values for the `Scrubber`. A file without `version` (v1:
`env`, `run_mock`, `responses_api`, `loop_stop`) is read as Default's values and rewritten as v2 on the next save, with
`migrated` kept in the file until the user dismisses the notice on the Profiles page; **keys it does not know are kept,
a file that is not valid JSON or comes from a newer version is never overwritten**. `parse_dotenv` reads `.env` files.
Plan: `docs/SETTINGS_WINDOW_DESIGN.md` (phases 0-2 are done)

### `src/profiles.rs`

profiles in the app (phase 2): `App::profile` (the profile a tab runs with, an id; `Doc::profile`, new tabs start with
the current one, `Config::active` is the one chosen last), `profile_id()` (falls back when the profile was deleted),
`select_profile` (also sets the tab's Mock / Live and Responses API from the profile), the **Profiles page** of the
Settings tab (`profiles_page`: profile chips with "n not set", Runs with, one card per variable with its state chips,
own variables, add, Fill from Default, `.env` import = `import_dotenv`, delete with a second click, the *Effective
environment* card that names the layer of each value and masks secrets, the migration notice and `move_to_workflow` for
`PROJECT_SPECIFIC` variables such as `GRAPHLR_PROJECT_DIR`). A profile chip next to Mock | Live in `chrome::run_controls`,
with a "Runs with" label beside it and a hover tooltip that explains what a profile is and what "n not set" counts.
`Meta.profile` (history) keeps the profile's **name** only; the run log has a "Profile" line and, for a Live run, a "Not
set in this profile" note

### `src/settings_tab.rs`

the **Settings tab** (phase 1 of `docs/SETTINGS_WINDOW_DESIGN.md`): a tab of its own at the right end of the workflow
tab row, **not a `Doc`** (`App::settings_tab: SettingsState { open, active, page, .. }`, `open_settings(page)` /
`close_settings`; `switch_to` clears `active`, the tab stays open). Opened by the Settings button in `doctabs_ui` or `Ctrl/Cmd+,`;
`Ctrl/Cmd+W` closes it first. While `active`: `app_ui` draws `settings_tab_ui` instead of `canvas_ui` (library /
inspector hidden), `tabs_ui` shows only a "Settings" header (no Graph / State / Run tabs, no run controls), `status_ui`
names the settings file, and the canvas shortcuts (Delete, V H C A, Cmd+Enter) are off, so a key never reaches a
workflow you cannot see. Pages: Profiles (`profiles.rs`, above), Tool library (`toolpage.rs`, [tools.md](tools.md)),
Team sharing (`sharepage.rs`, [tools.md](tools.md)), General (app version from `brand::version_line` / `APP_VERSION`, path, Reveal, Export without secrets =
`Config::without_secrets`, two-step Reset), Python (the chosen interpreter = the active profile's `interpreter` or Auto;
list with Verify / Remove; Add by path; Detect), Run (auto-stop, moved from the Run options), New workflows
(`Config::defaults` -> `App::new_graph`, used by New, the + tab, the last-tab-closed blank and New project), Files
(`collect_files`: settings file, run history of every open project, runner scripts, temp project folders;
sizes are counted when the page opens or on Refresh).

Edits are written at once through `config::save`. Verify runs `interp::verify` on a worker thread (result by channel,
polled each frame). The Models and History pages of the design are not built

### `src/update.rs`

The check for a new version (General page, `updates_section`; notice in `status_ui`). `App::poll_update` runs before every frame: it
takes the answer of the one running job, or starts the daily check when `config.update_auto` is on, `GRAPHLR_UPDATE_CHECK` is not
`0` and `update_checked` is a day old. Jobs run on a thread and use the system's `curl` (`-q`, https only) and `shasum`.
* `read_release` accepts an installer only at this repository's release address and with a SHA-256 digest. `accept` removes a
  download whose size or checksum differs. Nothing is downloaded without a click.
* *Update* shows only in a macOS app bundle (`can_install`); elsewhere the button opens the release page. The names in
  `installers` must match what `build_production.sh` writes.
* After the installer is opened, `wait_for` looks once a second (on a thread) whether `/Applications/Graphelier.app` has the new version and a valid
  signature. Then `update_is_installed` restarts, unless `restart_waits_for` names a run or unsaved work: the button *Restart now*
  does it then, through the usual quit question. `on_exit` keeps the open paths (`reopen_list`), and `relaunch`, the last call of
  `main`, starts the new app with `--reopen N PATH...`. `poll_update` runs in `App::logic`, which also runs while the window is hidden.
* A failed daily check is silent; a failed click sets `State::error`. Tests start no job (`cfg!(test)`);
  `cargo test live_release -- --ignored` uses the real release.

### `src/venv.rs`

Graphelier's own environment is always `~/.graphelier/venv` (`venv::dir_in`; an environment left in `~/.relay/venv` is not used; Settings > Python, *Create environment and use it*): `find_base` (versioned
Pythons on `PATH` and Homebrew / MacPorts, as the Dock's `python3` is often too old), `merge_requirements` (the
default list in `tools/requirements.txt`, the project's `runner/requirements.txt`, and what the open workflow needs; never `graphelier-tools`, which local runs get via
`PYTHONPATH`), `start` -> `Job` (thread: a check for Python 3.11, also of an environment that exists; `-m venv` then `pip install -r`, no shell, run in its parent folder, never a project
folder; secret-named variables removed; output in `venv-install.log` there). UI and `poll_venv` / `use_venv` (lists
the interpreter and selects it in the profile) are in `settings_tab.rs`.

This is the only place Graphelier installs packages, and only on a click with the list shown (a requirements file is
untrusted input). `default_dir()` is `None` under `cfg!(test)`

### `src/interp.rs`

which Python a run uses and why: `resolve(tab, profile, project_dir, list)`: the Run option of the tab, else the
selected profile's setting (Settings > Python; `Config::interpreter_of`), each an id of the interpreter list or a path
as typed, else automatic; automatic looks for `.venv` / `venv` in the **project's** folder and up to 4 folders above it
(never the folder Graphelier was launched from: `/` from the Dock), else `python3`. `detect` lists interpreters that exist as
files (project venv, PATH, pyenv, conda, uv) and executes nothing; `verify` (explicit click, worker thread) runs
`<python> -E -c <fixed script>` without a shell, in an empty temp folder, 20 s limit, and reads the version and the
packages (`-E` rather than `-I`: `-I` would hide `pip install --user` packages that a real run finds). `App::run_python`
-> `Choice { path, why }`, shown in Run options and as the run log's "Python" line
