# Safety and privacy

Graphelier helps you keep keys out of files and limit what agents can touch. It is not a sandbox: a workflow runs code
on your computer, and an agent can do what its tools allow. This page lists what Graphelier does, what it does not do,
and what you should check.

## Running code

- **A workflow contains Python, and running it executes that code.** Read a project you did not write before you run it,
  as you would any code you download.
- **Opening a file does not run it.** Graphelier reads LangGraph Python without executing it, and never changes the
  original file.
- **Installing packages runs their code too.** Before Graphelier installs what a workflow needs, it shows you the list.
  Read it first for a project you did not write.
- **Tools run where you run the workflow.** Python steps, the shell tool and MCP servers all act with your user's
  permissions.

## Keys and secrets

- **Keys live in `~/.graphelier/settings.json`, as plain text.** Only your user account can read the file, but anyone
  with access to your account can. Do not print, paste or share it. To see your settings without secret values, run
  `graphlr --show-settings` ([where the command is](../reference/command-line.md#where-the-command-is)), or use **Export
  without secrets** on the settings page.
- **Secret values never go into project files or exported Python.** Mark a variable **secret** in the environment, and
  its value stays out of the workflow, the exported code and the project's `.env.example`, which lists only names.
- **Run logs hide secrets.** Everything a run prints passes a filter first. Values of secret variables, common key
  formats, `password=…` and private keys show as `••••••`.
- **Live text is cleaned too,** but it is not saved in the history. The finished answer is.
- **A Postgres checkpoint address holds a password.** Mark its variable secret.
- **Git keeps history.** A secret committed once stays visible in `git log -p` even after you delete it. Keep keys out of
  the repository from the start.

## What agents can read and change

- **What an agent reads goes to the model provider.** Files that an agent reads are sent to the provider of its model.
  Name only source folders that the file tools may read, never your home folder.
- **Editing tools change your files.** `edit_file` and `write_file` change files in the project. Give them only to agents
  that should have them.
- **The file tools refuse some paths.** They never touch `.git`, secrets files such as `.env` and `*.pem`, or
  Graphelier's own `settings.json`.
- **The shell tool has a policy, not a sandbox.** It refuses commands on a list, and limits how long a command runs.
  A command you allow can still change anything your user account can change.
- **MCP servers run what you configure.** A stdio server gets only the variables you name, plus `PATH` and `HOME`.
  Servers that need an OAuth sign-in are not supported.
- **Ask first.** Tick **ask first** next to a tool, or an MCP server, and every call waits for your approval. See
  [Approving tool calls](building-workflows.md#approving-tool-calls).

## Personal data

Guardrails can keep personal data away from the model: email addresses, card numbers, IP and MAC addresses, and web
addresses. You can redact, mask, hash or refuse them in messages to the model and in its answers. The same kinds are
removed from run logs, saved runs, CI output and Langfuse traces. A saved run keeps your request with them removed, and
leaves out what you replied to a paused run; the Run tab still shows both as you typed them. See
[Guardrails](building-workflows.md#guardrails).

## Update checks

- **Once a day Graphelier asks GitHub for its newest release.** GitHub sees your internet address, as for any visit. Graphelier
  sends no name, settings or workflow. Turn it off under **Settings > General**, or with `GRAPHLR_UPDATE_CHECK=0`.
- **Nothing is downloaded or installed until you click.** The installer comes only from Graphelier's own releases, over an
  encrypted connection, and is removed if its checksum differs from the one in the release.
- **The checksum finds a damaged download, not a false release.** The installer is not signed by a registered developer yet.
  macOS may not warn about it as it does for a file from your browser, so you rely on GitHub and on Graphelier's
  account there.

## Traces

- **Langfuse** receives the prompts, answers and tool calls of each run, when it is set up. Its address decides where they go.
- **LangSmith** is set up by LangChain, not by Graphelier. Graphelier does not remove secrets from LangSmith traces, so
  runs started in Graphelier turn it off. The project's own runner and exported code send to it when you turn it on.
- **Traces leave your computer** when they go to a hosted service. Check the service's data terms before you turn them on.

## Checkpoints

By default, checkpoints of a run stay in memory. Graphelier never writes them to disk, because they hold state that has
not been cleaned. The runner writes checkpoints only when you set a checkpoint address, and then the state of the run
is stored there. See [Checkpoints that survive a restart](projects.md#checkpoints-that-survive-a-restart).

## In continuous integration

- The **smoke** job validates and runs the workflow with the mock model and no secrets. It is safe to run on pull requests.
- The **run** job is started by hand. It receives the repository secrets and variables that the workflow names. Start it
  only for code you trust. See [GitHub Actions](projects.md#github-actions).

## Before you share a project

- Check the folder for `.env` files and for keys typed into prompts, notes and code.
- Check the `runs` folder. It holds the run history, which can contain prompts and answers. Its own `.gitignore` keeps it
  out of git, but a copy you send elsewhere includes it.
