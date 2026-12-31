# Tools

How to give agents tools: your own Python functions, Graphelier's ready-made tools, MCP servers, and a library you can share.

- [Your own tools](#your-own-tools)
- [Ready-made project tools](#ready-made-project-tools)
- [Run shell and its policy](#run-shell-and-its-policy)
- [Code graph tools](#code-graph-tools)
- [MCP servers](#mcp-servers)
- [Tool library](#tool-library)
- [Updates to Graphelier's own tools](#updates-to-grapheliers-own-tools)
- [Team sharing](#team-sharing)

## Your own tools

Tools are `@tool` Python functions on **State & tools > Tools**. Each parameter has an editable row: name, type and
default. A parameter without a default is required. Tools fold to one line; *Collapse all* and *Expand all* fold the list.

The Python you edit, in a tool body or a node's Python step, is coloured, and so is the generated Python preview.

A tool card's **Options**:

| Option | What it does |
| --- | --- |
| What the model is told about each parameter | A description per parameter, written as `name: Annotated[type, "description"]`, so the model sees it. |
| Reads the workflow state | The body gets `state`, a copy of the state as it was when the agent was called (`state.get("ticket_id")`). The model never sees it, and changing it changes nothing. |
| Writes state keys | The body calls `_write_state("key", value)`. The value is saved after the agent or Tool node; the last write wins and lists are joined. |
| Return errors to the model | An exception becomes the answer `error: Type: message`, so the model can try again instead of the run failing. |
| Async body | The tool is an `async def` and can `await` an async client such as `httpx.AsyncClient`. |
| Returns `list` | The body may return content blocks, such as `[{"type": "text", "text": "…"}, {"type": "image", "base64": "…", "mime_type": "image/png"}]`, and a model that reads images sees the picture. OpenAI needs its [Responses API](troubleshooting.md#keys-and-models) for this. |
| Returns (content, artifact) | The model reads the first value; the message keeps the second. |
| Classes for the parameters | Pydantic models or enums, with their imports, used as parameter types. |

A tool that reads or writes the state, or has an async body, is always written into the generated code, also in Package
mode.

The **Fetch a URL** preset reads http and https only and refuses link-local (cloud metadata) addresses, redirects
included. A workflow that still has an older copy of it, or of the removed **Calculator** preset, is flagged when opened.

## Ready-made project tools

**+ Add tool…** offers *Project files* tools for coding agents. They are ordinary tools, so you can edit their code.

| Tool | Function | Notes |
| --- | --- | --- |
| List directory | `list_dir` | |
| Read file | `read_file` | Numbered lines in 300-line windows. `ranges` reads several files or ranges in one call. |
| Search files (grep) | `grep` | Regular expressions, with globs and context. |
| Git diff | `git_diff` | Uncommitted changes, including new files. A long answer says which `start_line` to continue from. A file with more changed lines than the limit (see the [environment reference](../reference/environment.md#file-and-search-tools)) is left out and named; ask for it with `paths=[...]`. |
| Edit file | `edit_file` | Replaces text or lines, or inserts lines. `edits` makes several text replacements in one or more files in one call; a file gets all of its edits or none, and a file that fails does not hold back the others. Stale line numbers are refused. Writes are atomic; CRLF and permissions are kept. |
| Write file | `write_file` | Creates or fully replaces a file. Replacing a long file with a fragment is refused unless `allow_shrink` is set. |

**Where they work.** Inside the project directory, which is set for each workflow, or by default the folder of the saved workflow or
imported `.py`. Paths outside it, `.git` and secrets files (`.env`, `*.pem`, …) are refused. Failures come back to the
model as `error: …` text.

**Which agents should have them.** `edit_file` and `write_file` change your files. Give them only to agents that should.

**Other git worktrees.** A worktree made with `git worktree add` inside the project folder holds another branch, often an
older version of the same work. The grep tool leaves it out, List directory marks it, and the code tools do not index it, so
an agent doesn't mix that branch into its work. An agent can still read or search it by giving its path. Submodules are
searched as before, and so is a project that is itself a worktree.

**Reading other folders.** `GRAPHLR_READ_ROOTS` names more folders that `read_file` and `grep` may read, such as dependency
sources (`~/.cargo/registry/src`). Use absolute or `~` paths, separated like `PATH`. Writing tools never use them and
secrets files stay refused.

> [!WARNING]
> What an agent reads is sent to the model provider. Name only source folders in that variable, never your home
> folder.

## Run shell and its policy

**Run shell** (`run_shell`) runs a command in the project directory.

**Time limits.** A command gets 180 seconds, or up to 900 when the agent asks. `GRAPHLR_SHELL_TIMEOUT` and
`GRAPHLR_SHELL_MAX_TIMEOUT` change the two limits, and `GRAPHLR_SHELL_TEST_TIMEOUT` limits a run of selected tests however
long the agent asks (see the
[environment reference](../reference/environment.md#shell-and-edit-tools)).
Such a run normally takes seconds, so one that takes minutes hangs. Leave room for compiling.

> [!WARNING]
> The policy is a guard rail for a model that makes mistakes. It is not a sandbox.

**Refused:**

- changes through git (git is read-only: `git status`, `diff`, `log` and `show` are fine)
- network, GitHub and privileged tools (`curl`, `gh`, `ssh`, `sudo`)
- destructive commands outside the project, and `cd` out of it
- commands that change files (`sed -i`, redirects, `cp`)
- secrets files, `.git` paths and Graphelier's settings folder
- a recursive `grep` / `rg` that would read `.git` or a secrets file; add `--exclude-dir=.git` and `--exclude=...`, or use
  the grep tool
- a recursive `grep` that would read another git worktree of the project; add `--exclude-dir=<its folder>`, or use the grep
  tool
- `ps` environment flags (`ps eww`, `ps auxe`, `ps -E`) and `/proc/*/environ`
- a command with `\"` outside quotes (escaped twice by the model); the answer says to write plain quotes

**Also:**

- API keys and tokens are not in the command's environment.
- A long output keeps its start and end; progress lines are dropped.
- A pipeline that hides an error behind `exit code 0` gets a note.
- A command that keeps giving the same output gets a "stop repeating" note. In a git repository it is then not run again
  until a file or the command changes; a different temporary file name does not count as a change.

**Git history is not filtered.** A committed secret can still be shown by `git grep` or `git log -p`, so keep secrets out
of the repository.

`GRAPHLR_SHELL_DENY_EXTRA` adds patterns to refuse, and `GRAPHLR_SHELL_POLICY=off` turns the policy off: see the
[environment reference](../reference/environment.md#shell-and-edit-tools).

## Code graph tools

**Code explore**, **Code search**, **Code node**, **Code calls** and **Code tests** (`code_explore`, `code_search`,
`code_node`, `code_calls`, `code_tests`) answer questions from the project's CodeGraph index: symbols, source, callers,
impact, and which tests to run.

They need the `codegraph` command from [CodeGraph](https://github.com/colbymchenry/codegraph). Install it with
`npm install -g @colbymchenry/codegraph` (needs Node.js), or follow its README. Graphelier looks for the command on `PATH`,
and in `/opt/homebrew/bin` and `/usr/local/bin`. Without it, these tools answer with an error that tells the agent to use
grep and Read file.

Without an index, the first query builds one (`codegraph init`, kept out of git). An
existing one is updated before each query (`codegraph sync`), so answers include edits made by the file tools.

## MCP servers

MCP (Model Context Protocol) servers are a second source of tools. Add them in **State & tools > MCP servers**:

- a `stdio` server is a command Graphelier starts, with one argument per line;
- an `http` server is a streamable-HTTP URL. Remote servers must use HTTPS; plain HTTP is allowed for `localhost` and
  loopback IP addresses for local development.

A run needs the `langchain-mcp-adapters` package. For Graphelier's environment, enable a server on an agent, then press
**Install packages and use it** on **Settings > Python**. A project's `requirements.txt` lists the package too. In your own
environment, with it active:

```bash
pip install langchain-mcp-adapters
```

An agent enables a server in the inspector and gets all its tools, or only those under *Only these tools*. **List tools**
contacts the server and shows what it offers, with a checkbox for each.

| Option | What it does |
| --- | --- |
| Keep one session for the run | For servers that keep state. Otherwise each call opens its own session. A server that stopped is started again at the next call, without the state it held. |
| Let agents read its resources | Adds the tool `<server>_read_resource`. |
| Use its prompts | Adds the tool `<server>_get_prompt`. |

**Secrets stay out of the project.** A stdio server gets only the variables you name, plus PATH and HOME. An http header
may contain `$VAR` (`Authorization: Bearer $GITHUB_TOKEN`), read when the run starts.

Servers have a 60-second time limit by default. Set `GRAPHLR_MCP_TIMEOUT` to a positive number of seconds to change it
([reference](../reference/environment.md#graphelier-and-its-runner)). OAuth sign-in and sampling are not supported.

## Tool library

**Settings > Tool library** keeps tools on this computer, one file each, with a version that goes up on every save.

- *Add tool…* offers them under "From my library". The workflow gets a **copy**, so it still runs without the library.
- The copy's card says whether it is up to date, edited here, or behind the library, with *Update*, *Save to library*,
  *Revert*, *Show changes* and *Detach*.
- **Workflows**, on the same page, lists saved workflows with outdated tools. *Update* and *Update all* replace the copies
  nobody edited. A workflow open in a tab is updated from its tab.
- A folder added under *Library folders* can live in git. **Delete** never removes a file from such a folder, only from your own.
- The ready-made tools appear as read-only *Starter tools*; duplicate one to make it yours.

**Package mode.** With **Tool source** (State & tools) set to *Package (graphelier_tools)*, exports, CI and runs import library
tools from a Python package instead of embedding their code. *Build tool package…* writes that package (`graphelier-tools`, one
module per tool) for you to publish. Local runs build it themselves.

**From a terminal or CI:**

```bash
graphlr --check-tools PATH...    # print outdated tools; exit 1 when there are any
graphlr --update-tools PATH...   # replace untouched copies
```

`PATH` is a project folder, a `.graphelier.json` file, or a folder to search. `--library DIR` adds a library folder.

## Updates to Graphelier's own tools

Graphelier's starter tools are versioned too.

- **Copies you have not edited** are updated when you open the workflow. A message says which tools changed. The tab is
  marked unsaved and nothing is written until you save.
- **Copies you edited** are never replaced without a click. The card says, for example, "v3 is available", with **Update
  to v3**, **Show changes**, **Revert** and **Save to library**.
- **Library tools** are not refreshed automatically; they show **Update**.
- In workflows saved before this feature, tools that exactly match a shipped version are linked when opened. Others with a
  template's name offer **Link to Graphelier's template**.

## Team sharing

**Settings > Team sharing** moves tools and MCP servers between people through one JSON file, `graphelier-share.json`. Keep it
in a folder or repository your team shares. The page also holds the **MCP servers on this computer**: *Save this
workflow's servers here* and *Add to this workflow* copy servers in and out.

**Export** writes the tools and servers you tick.

- Exporting into an existing share file keeps what is in it. If a name clashes, you choose *Replace the one in the file* or
  *Export mine under another name*.
- A file that is not a share file is never overwritten.
- The output is sorted and has no timestamps, so git shows only real changes.

**Import** shows a preview first: each entry is *new*, *same as yours*, *differs from yours* or *can't import*, with the
reason.

- New entries come in. Existing ones are left alone unless you choose *Replace mine* or *Keep both* (a free name such as
  `lookup_2`).
- Importing the same file again changes nothing, so it doubles as a sync.

**Secrets.** No secret values are written. Tools and servers only name the variables they need. A literal secret in a
header is exported as `Bearer ${AUTHORIZATION}` with a note, and a password or key in a server URL is left out. The same
literal is reported as a problem that stops a run, and Save writes the workflow without it. This also holds for a stdio
server's command and arguments (`--api-key abc`, `TOKEN=abc`, `postgres://user:password@…`): name the variable under
the variables passed on to the server instead.

> [!NOTE]
> Tool code and server arguments are exported as written. Read them before you share the file.
