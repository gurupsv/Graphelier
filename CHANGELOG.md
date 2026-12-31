# Release notes

## Unreleased

### Changes

- **Python is coloured:** in a node's Python step and its *Expand* window, tool bodies (in a workflow and in the tool
  library), the classes for parameters, the *Generated Python* preview and the `python` code blocks of an answer in the
  chat.

### Fixes

- **Names that differ only in upper and lower case** (`Plan` and `plan`) no longer lose a prompt or a tool: on macOS and
  Windows they are one file. Saving a project folder, saving to the tool library and importing a share file now refuse
  the second name and say which one to change.
- **Secrets and personal data inside chat messages** are removed from the events, the result and the run log, as they
  already were from plain text. Update the runner of existing projects (*Export > Save and update runner*).
- **A key written into the command or the arguments of an MCP server** (`--api-key abc`) is reported, stops a run and is
  left out of saved files, share files and exported Python, like one in a header. Pass it on as a variable.
- **Changing one condition of an imported router no longer changes the others.** `state.get("key")` stays as it is; it
  became `state["key"]`, which fails while the key is not set. A router over a Pydantic or dataclass state keeps
  `state.key`. Conditions, updates and worker inputs may use `state.get("key", default)`.
- **Exported Python stays valid** when a workflow's description holds a backslash, or a tool's description or a router's name
  ends with a quote.
- Opening a Python file with a chain of thousands of calls no longer crashes the app, and names written with an escape such
  as `\u00e9` are read as Python reads them.
- **Deleting a library tool only deletes your own copy.** It also deleted the file from every added library folder,
  including one a team shares.
- The input of a run is no longer on the command line of its Python process, where other users of the computer could read it,
  and a very long one (a long conversation) no longer keeps a run from starting.
- Starting a run in *Package* mode no longer replaces the tool package under a run that is still using it.
- A failed save into a new folder no longer changes where the workflow's subgraphs are looked for, combining outside edits
  keeps empty files, and a power cut during a save no longer leaves an empty file in place of the old one.
- **Stop ends the programs a run started too**, such as a command of the shell tool, which used to go on. So do closing the
  tab and quitting the app.
- **Runs no longer stay on *Running*, freeze the window or lose steps** because of what a step prints or returns: blank
  lines, output of a program it starts, text that is not UTF-8, `NaN` or `Infinity` (shown as text, also in `--events` and
  `--output`), or a very deeply nested value.

## 0.1.6 (31 December 2026)

### Before you upgrade

- **Remote MCP servers need `https://`**, and MCP calls stop after 60 seconds unless `GRAPHLR_MCP_TIMEOUT` says otherwise.
- **LangSmith tracing is off** for runs started in Graphelier.
- ***Large* is now the standard text size.** *Medium* is in Settings > Appearance.
- **A project that sets a parallel limit needs this version's runner.**
- **Python files exported earlier** keep the old MCP behaviour until you export them again.

### Changes

- **App icon:** the one at the top left is larger, and pointing at it shows the name and version.
- **New *First steps* guide:** Python, the virtual environment, API keys and a first run, in one place
  ([docs/guide/first-steps.md](docs/guide/first-steps.md)). The other guides point to it.
- **Chat: your messages on the right:** what you send sits against the right edge, with **Edit request** under it.
  Answers are plain text across the width, with **Copy** and the other buttons underneath, and the line between runs is
  gone. The scroll bar no longer covers the right edge of the chat side.
- **Chat: undo Clear:** **Undo clear** brings the transcript and what it remembered back, until the next run.
- **Chat: larger text:** requests, answers and the box you type in are 13 pt, with the details around them a step up too.
- **Chat: clearer Send:** the button waits for text, says whether real models or the mock are called, the box mentions
  Shift+Enter, and pressing Enter during a run explains why nothing was sent.
- **Chat: continue a saved conversation:** open a run from History and press **Continue** to carry it on.
- **Chat: history says what was asked:** each saved run shows the first line of its request.
- **Chat: reuse a request:** **Edit request** under a message, **Send again** under the last answer, the Up arrow in the empty box, and the whole
  error of a failed run behind **Show details** with **Copy error**.
- **Chat: one settings menu:** *Sends as*, *Memory* and *Shows* are now **Chat settings**, worded in plain language, and
  the result is titled **Answer** instead of the state key.
- **Chat: more room:** the chat column is wider and grows with the window, the divider has a grip you can see, *History*
  and *Run options* share one row, and **Focus chat** gives the chat the whole Run tab.
- **Chat: long answers can be read whole:** an answer over 6,000 characters now ends at a whole line with **Show all**,
  and *Copy* sits under the answer.
- **Chat: read an answer from the top:** when a run finishes, or you open a saved one, the chat shows the start of the
  answer instead of its last lines, with your message above it when that is short. While the answer is being written it still follows the newest text.
- **Review changes for single files:** when a `.graphelier.json` file changes outside Graphelier while you have unsaved
  changes, **Review changes…** now combines both sides, as it does for a project folder.
- **History token limit:** *History token limit* on an agent or Model node (or `LLM_HISTORY_TOKENS`) trims
  `state.messages` by size, next to the message limit.
- **Trimming works beside parallel agents:** agents and Model nodes that write the history side by side now trim it too.
  Exported code for such workflows has its own `messages` reducer in `State`, and a limit set on such a node is no longer
  reported as a problem.
- **Parallel limit:** the Workflow page (or `GRAPHLR_MAX_CONCURRENCY`) caps how many branches and fan-out copies work at
  the same time. A limit of 1 turns off live text in runs, and Functional API workflows run without the limit. A project
  that sets a limit needs this version's runner.
- **Export of an unedited import is a copy of your file**, byte for byte, also for Functional API files and builders that
  cannot be edited in place. Before, wiring lines could be rewritten, or the code appended or written anew. Export also
  no longer offers to write a Functional API import over its own file.
- **Guardrails also cover the saved request:** in a workflow that removes personal data, the run history keeps the
  request with that data removed, and leaves out replies you typed to a paused run. The run itself is unchanged.
- **LangSmith is off in Graphelier's runs:** `LANGSMITH_TRACING` no longer sends a run started in the app to LangSmith,
  because prompts and tool data would arrive without secrets removed. The project's own runner and exported code are
  unchanged.
- **MCP sessions come back:** with *Keep one session for the run*, a server that stopped is started again at the next
  call (the state it held is gone). A Python file exported earlier keeps the old behaviour until you export it again.
- **Functional API picture:** tasks called inside `match` blocks or through plain helper functions now have their edges,
  instead of being reported as never called.
- **Bigger text:** *Large* is now the standard text size. Choose *Medium* in Settings > Appearance for the size
  Graphelier had before; a *Medium* chosen earlier was not saved as such, so choose it again.
- **Fields are easier to see:** text fields, drop-downs and check boxes have a darker outline in every tint.
- **Run tab in a narrow window:** the log's buttons move to a row of their own instead of covering the tabs.
- **Failures say so:** a failed tool step in the Run viewer reads *failed*, and a failed pass in its flow graph carries
  a mark, not only the colour red. The hovered red button of the dark theme is easier to read.
- **Wide fonts fit:** with Verdana or Georgia, the narrowest inspector no longer cuts off the agent's settings.
- **MCP servers:** a remote server now needs `https://`; plain `http://` is for `localhost` and loopback addresses only.
  Calls and *List tools* stop after 60 seconds unless `GRAPHLR_MCP_TIMEOUT` sets another limit. A Python file exported
  earlier keeps the old behaviour until you export it again.
- **The Dev pipeline example runs as shipped:** it now comes with the `AGENTS.md` it names. A copy written by an earlier
  version does not get the file: add one beside it.
- **Less room for the bars.** The top of the window is two rows instead of three: workflow tabs with New, Open, Save,
  Export and Settings; then the views and the run controls.
- **Problems lead you to them.** Click the count in the status bar for the list, and a problem to go to its block or
  setting. Blocks with a problem carry a warning triangle. A missing shared instructions file is counted too.
- **State & tools** has a list of pages at the left and opens on the state schema. Variables are on the *Variables* page.
- **Keyboard:** a ring shows which control has the focus, and `Tab` goes from the top of the window down. `Delete` and the
  tool keys also work while a button has the focus, and not behind a dialog or menu.
- **Screen readers:** buttons and fields have names.
- **Easier to read:** faint text is darker, and a block's run status differs by shape as well as colour.
- **Notices** appear at the top right of the canvas. The minimap shows only while part of the graph is out of sight.
- **A first step on the first screen.** A new, untouched workflow offers an example, a `.py` file to open, or an agent to
  drag in. It reports its problems from the first edit on.
- **Inspector:** a number you have not set reads *Default* (or *Off*, *No limit*, *No expiry*) instead of 0, with the
  variable it then comes from. *Expand* opens a prompt or code field in a large window. A long line name is shortened;
  point at it to read it.
- **Run tab:** the counters appear once there is a run, and *Run workflow* is outlined there, as *Send* is the main button.
- **Controls** are a little taller and show when they are pressed. In *New workflow*, *Create project folder* looks like
  the default it is, and *Without a folder* is now *Choose a folder later*.
- **Arrowheads** on the canvas show which way each line goes.
- **Long names** on a card end in an ellipsis instead of being cut mid-letter; point at the block to read them. Zoomed
  out, a name that does not fit takes the icon's room.
- **Retry from here** in a workflow that asks a person: the reply was lost. The run went back to the retried block and asked the same
  question again. It now goes on from the reply, also after a breakpoint.

## 0.1.5 (30 December 2026)

### The command is now `graphlr`, the variables `GRAPHLR_*`

They were `grelay` and `GRELAY_*`. **The `grelay` names are no longer read, and nothing warns about them.** Change them yourself:

- **Variables** in your shell, CI, `.env` files, profiles, and *State & tools > Environment*: write `GRAPHLR_X` for `GRELAY_X`. Check
  the ones that restrict a tool first, such as `GRELAY_SHELL_DENY_EXTRA`, and `GRELAY_CONFIG_DIR`, which names your settings folder.
- **Scripts and shortcuts** that start `grelay` or `grelay.exe` must start `graphlr`. On macOS, `Graphelier.app` keeps its name.
- **Python files exported by 0.1.x** only know the old variables: export them again. In project folders, choose *Export > Save and
  update runner*.
- **Tools you wrote or edited** that read a `GRELAY_*` variable need the new name. Untouched copies of Graphelier's tools are updated
  when you open the workflow; save it to keep that.

`RELAY_*` variables and project files from before the app was called Graphelier still work.

### Choose a tint

*Settings > Appearance > Tint* colours the interface: *Violet* (as before), *Cream*, *Apricot*, *Ocean*, *Rose* or *Graphite*, each for
light and dark. The Run viewer follows.

### Choose fonts and how text is drawn

*Settings > Appearance* now has the interface font (Inter, the system font or any installed one), the code font, the text weight
(*Lighter*, *Standard*, *Stronger*) and the letter spacing (*Even*, *Crisp*).

### Fixes and improvements

- **Tool choice `none` with Claude models:** the request asked Claude to call a tool named "none" instead of forbidding tool calls. It
  now forbids them. For project folders choose *Export > Save and update runner*; export Python files again.
- **Cached results with `CACHE_URL` (SQLite or Redis):** a workflow could get the results of another one, or its own from before an
  edit, and could then skip nodes added since. Results now belong to one version of one workflow. Export Python files again, and
  choose *Export > Save and update runner* for project folders. Earlier cached results are not used any more; those without an
  expiry stay in the store until you clear it. Runs inside Graphelier were not affected.
- **Cached nodes inside a subgraph:** an exported Python file ran them every time. It now caches them, as the runner does.
- **Refused model calls say why:** with some OpenAI-compatible servers the run log showed only "Error code: 400". It now adds the
  server's own explanation.
- **Cut-off settings in the inspector:** a long hint could push fields, hints and buttons past the edge of the panel. *Remove* for
  fallback models and the type menu of answer fields could not be reached at the usual width. Everything now fits, also in the
  narrowest panel.
- **List tools of an MCP server** failed with "couldn't start `python`" until a workflow had been run once. It now works at once.
- **Run tab:** *Send*, *Approve* and *Reject* are no longer cut off at the bottom. Progress published with `get_stream_writer()`
  shows its data in the line's title, not only `{`.
- **Run viewer:** a saved run keeps the name of the workflow it ran, also when several workflow files share a folder.
  The same goes for a Langfuse trace of another workflow (*All traces*). A trace of a retried run, or one with a long input, is titled
  after its request, not "LangGraph".
- **Canvas:** a dashed line (*goto*, *hand off*) that shares its port with a solid one is drawn beside it instead of under it. *Fit to
  view* keeps the lines in sight too, not only the blocks.
- **Run timeline:** the time a node waited for a person has its own colour, also after the reply. It used to look like working time.
- **Forms:** menus, radio buttons and number boxes have the same text size as the fields around them.

## 0.1.3 (29 December 2026)

- **Updates restart Graphelier:** when the installer is done, Graphelier starts the new version and opens the same workflows again. With
  unsaved changes or a run in progress it waits until you press *Restart now*. This works for updates made *from* this version.

## 0.1.2 (29 December 2026)

### Before you update

- **Runs now need Python 3.11 or newer.** The default packages no longer install on 3.10. If Graphelier's own environment was made
  with 3.10, you are told the next time you install packages into it: delete `~/.graphelier/venv` and create it again.
- **The Python environment of Relay is no longer used.** If your runs still use `~/.relay/venv`, create a new one with *Settings >
  Python > Create environment and use it*.
- Building from source needs Rust 1.96, as before. An older Rust now stops at once and says so.

### Python packages

New projects and Graphelier's own environment start from one default list: LangGraph 1.2, LangChain 1.5, the SQLite checkpointer,
and the Anthropic and OpenAI packages. An existing `runner/requirements.txt` keeps your lines and gets only the packages it does not
name.

### Fixes

- **`git_diff` tool:** with the git that Apple ships, an agent that asked for a new file by its path was told "(no changes)". It
  now sees the file.
- **`run_shell` tool:** on Debian and Ubuntu, an error hidden by a pipeline (`a | b`) is now pointed out to the agent, as on
  other systems.
- **MCP servers:** a server that is too slow is always reported as "did not answer within N seconds". Sometimes an unrelated
  error was shown instead.
- Messages about an old runner name the real menu entry, *Export > Save and update runner*.
- The runner's `validate` command says "needs runtime 55 or newer (this runner: 58)". The old wording looked like a mismatch.
- The *Open* menu shows a file icon for single-file workflows and a folder icon for project folders.

### Getting the fixes into your workflows

- **Tools:** copies of `git_diff` and `run_shell` that you have not edited are updated when you open the workflow. Save it to keep
  them. In your tool library, press *Update*.
- **Project folders:** choose *Export > Save and update runner* for the MCP fix and the new `validate` text.
- **Exported Python files:** export them again.

## 0.1.1 (28 December 2026)

### Updates

Graphelier looks for a new version once a day and tells you in the status bar. *Settings > General > Updates* checks at once, and on
macOS downloads the installer and opens it. The daily check asks GitHub and sends nothing about you; you can turn it off there or
with `GRELAY_UPDATE_CHECK=0`.

### Installing on macOS

- There is now an installer, `Graphelier-<version>-macos-arm64.pkg`, next to the zip file.
- The app has its final id, `io.github.gurupsv.graphelier`. macOS treats it as a new app, so permissions you gave 0.1.0 are asked
  for again. Your settings and workflows stay.
- The zip file opens with a valid signature in every unpacking tool.

### Names of the downloads

The files are called `Graphelier-<version>-…` instead of `grelay-<version>-…`, also for Windows. The files of 0.1.0 were renamed
to match, so old direct links to them no longer work. The command is still `grelay`.

## 0.1.0 (28 December 2026)

### Version

Graphelier shows its own version in *Settings > General*, and `grelay --version` prints it. It comes from the version in `Cargo.toml`.

### Relay is now Graphelier

The app was called Relay before. Only the names changed: your workflows, settings, variables and exported files keep working.

| | Before | Now |
| --- | --- | --- |
| App | Relay | Graphelier |
| Command | `relay` | `grelay` |
| Environment variables | `RELAY_*` | `GRELAY_*` |
| Settings folder | `~/.relay` | `~/.graphelier` |
| Project folder | `relay.workflow.json`, `runner/relay_run.py` | `graphelier.workflow.json`, `runner/graphelier_run.py` |
| Single-file workflow | `*.relay.json` | `*.graphelier.json` |
| Tool package | `relay-tools` | `graphelier-tools` |

**Before the first start**

1. Quit Relay. Your settings folder moves to the new name when the Graphelier window first opens.
2. After that, don't start the old version again: it begins with empty settings.
3. On macOS, delete `Relay.app` yourself. `Graphelier.app` does not replace it.

**What you need to change**

- **Scripts** that call `relay` must call `grelay`.
- **The tool package:** uninstall `relay-tools` before you install `graphelier-tools`. The new package still provides
  `relay_tools`, so exported modules that import it keep working. An existing `requirements.txt` is not changed.
- **Projects that run outside the app** with an old copy of the shell or file tools don't know that `~/.graphelier` is
  private. Open the project in Graphelier to update its tools, then save it.

**What keeps working**

- **Old projects** open and save with their old file names, so their CI commands still work. To switch a project to the new
  names, use *Export > Convert to the new file names…* or `grelay --convert-project DIR`. See
  [Converting an old project](docs/guide/projects.md#converting-an-old-project).
- **Old variables** are still read. When both names are set in the same place, `GRELAY_*` wins. Python modules exported by
  Relay only know `RELAY_*`: set those, or export again.
- **Run history** and Langfuse traces from before are still listed.

**Going back:** Relay can't open projects or workflow files that have the new names.
