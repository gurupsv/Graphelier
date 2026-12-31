# Graphelier

**Design, run and debug LangGraph agent workflows visually, and keep the Python.**

Graphelier is a desktop app for building AI agent workflows on [LangGraph](https://github.com/langchain-ai/langgraph). Draw the
workflow, configure each step, test it offline, then export standard Python or a project that runs without Graphelier.

![Graphelier with the Dev pipeline example open: the block library on the left, the workflow graph in the middle, the inspector on the right](docs/images/graphelier-canvas.png)

> [!NOTE]
> Graphelier is in early development (version 0.1.6) and has no stable release yet. Expect changes, and see
> [Project status](#project-status) for what has and hasn't been tested.

**Contents:** [Why Graphelier](#why-graphelier) · [Features](#features) · [How it compares](#how-it-compares) ·
[Quick start](#quick-start) · [How it works](#how-it-works) · [Project status](#project-status) ·
[Documentation](#documentation) · [Contributing](#contributing) · [License](#license)

## Why Graphelier

Agent workflows are graphs, but they are usually written as code. As they grow, branches, loops and handoffs between agents
become hard to see, review and debug.

Many visual builders solve this by storing the workflow in their own format, which ties you to their platform.

Graphelier gives you the visual view without the lock-in. Your workflow stays in readable files, and the result is ordinary
LangGraph code that runs with or without Graphelier.

**Who it is for:** Python developers who build agents with LangGraph, or want to start, and prefer to see the workflow they
are working on.

## Features

- **Visual editor.** Build with AI agents, tools, conditions, parallel branches, loops, human input and subgraphs. Graphelier
  checks the graph for problems as you draw.
- **Works with existing code.** Open LangGraph Python and see it as a graph. Graphelier never runs your code to read it, and
  exports to a new file instead of changing the original.
- **Offline test runs.** Try a workflow with a mock model: no API key and no cost.
- **Debugging.** Watch each step live, pause, step, retry from a chosen node, and compare saved runs.
- **Any LangChain provider.** Use Anthropic, OpenAI, Gemini, Groq and others, and switch every agent with one variable.
- **Agent tools.** Write your own in Python, connect MCP servers, or use the ready-made file, git, shell and code-search
  tools.
- **Plain files.** A project is JSON, Markdown and Python that you can review in git, with a runner for CI.
- **Careful with secrets.** Keys are never written to project files or exported code, and are masked in run logs.

## How it compares

Graphelier focuses on one job: building LangGraph workflows visually while keeping the code yours. Other tools are a better fit
for other jobs.

| Tool | Best for | How Graphelier differs |
| --- | --- | --- |
| [LangSmith Studio](https://docs.langchain.com/langsmith/studio) | Inspecting, evaluating and deploying agents in the LangSmith ecosystem | You also build and edit the graph itself. Graphelier needs no account or server. |
| [Langflow](https://github.com/langflow-ai/langflow) | Building AI flows from a large set of ready-made components | Exports LangGraph Python. Langflow exports its flows as JSON. |
| [Dify](https://github.com/langgenius/dify) | A complete hosted or self-hosted platform for LLM apps | A desktop app for developers, not a platform to operate. |
| [n8n](https://github.com/n8n-io/n8n) | Automating business processes across hundreds of services | Built for agent logic in Python, not for connecting services. |
| LangGraph extensions for VS Code | Viewing, and sometimes editing, a graph beside its code | Also configures agents, tools and routing, tests with a mock model, and packages the workflow for CI. |

**Choose something else if you need** hosted deployment, real-time collaboration, a large library of integrations, long-term
memory across conversations, or a mature product with a large community. Graphelier does not offer these today.

*Based on public documentation, December 2026.*

## Quick start

**You need** Python 3.11 or newer, to run workflows.

**1. Get Graphelier.** On a Mac with Apple silicon, download `Graphelier-<version>-macos-arm64.pkg` from the
[latest release](https://github.com/gurupsv/Graphelier/releases/latest) and open it. It puts Graphelier into *Applications*.

The installer is not signed by a registered developer yet, so macOS warns you the first time. If you downloaded it from the page
above, close the warning, go to *System Settings > Privacy & Security*, scroll down and click **Open Anyway**.

On another system, or to use the newest code, [build it from source](#build-from-source). There is also a Windows download, which
has not been tested.

**2. Install the Python packages.** In Graphelier, open **Settings > Python** and press **Create environment and use it**. This
includes the Anthropic and OpenAI packages.

To use your own Python instead, see [First steps](docs/guide/first-steps.md#or-use-your-own-environment).

**3. Run an example.** Click **Open** and choose **WeatherHelper**. Leave the switch on **Mock**, then press **Run workflow**
(`Ctrl/Cmd+Enter`). The **Run** tab shows each step as it happens. If WeatherHelper is not listed and you have the
source, use **Folder…** and pick `workflows/WeatherHelper`.

**4. Use a real model.** Open **Settings > Profiles** and add your provider's key, such as `ANTHROPIC_API_KEY`, to the
*Default* profile. Then switch to **Live** and run again.

To open your own LangGraph file instead, click **Open** and choose **File…**, or drop the file on the window.

[First steps](docs/guide/first-steps.md) covers steps 2 to 4 in detail, with Python setup and what to do when something
fails. Next: [build your first workflow](docs/guide/first-workflow.md).

### Build from source

You need [Rust](https://rustup.rs) 1.96 or newer. Clone this repository and run this in its folder. The first build takes a few
minutes.

```bash
cargo run --release
```

Then go on with step 2 above. To open a LangGraph file at start-up, give its path:

```bash
cargo run --release -- path/to/graph.py
```

## How it works

| Step | In Graphelier | What you get |
| --- | --- | --- |
| **1. Design** | Drag blocks onto the canvas, or open existing Python | A graph that is checked as you edit |
| **2. Test** | Run with the mock model, then a real one | A live log, tokens, timings and results |
| **3. Debug** | Pause, step, retry from a node, compare runs | The cause of a problem, without repeating the whole run |
| **4. Ship** | Save as a project, or export a Python module | Plain files for git, CI or your own app |

A saved project includes a small runner, so it works on machines that don't have Graphelier
([how to set up its Python](docs/guide/projects.md#running-without-graphelier)):

```bash
python runner/graphelier_run.py run graphelier.workflow.json --mock
```

Graphelier runs workflows in a separate Python process, using your own Python and LangGraph version. A crash in a workflow does
not take the editor down.

> [!WARNING]
> Workflows contain Python code, and running one executes it. Read projects you did not write before you run them. The
> ready-made shell tool has a safety policy, but it is not a sandbox.

## Project status

| Area | Status |
| --- | --- |
| macOS | Main development platform |
| Linux | Supported by the build script; less tested than macOS |
| Windows | Can be built, but not tested |
| Import and export | Checked against LangGraph 1.x on the sample workflows in this repository |
| Real model providers | A live test, run by hand, passes with Anthropic and OpenAI (one small model each). The automated tests use a mock model |
| Postgres checkpoints | Tested against PostgreSQL 18 |
| LangGraph Server | `langgraph dev` and `langgraph build` tested; a built image needs a LangGraph license to start |

Not available yet: long-term memory, MCP servers that need an OAuth sign-in, and branching off from a saved run. Icons are
temporary.

Graphelier was called Relay before. If you used it under that name, read the [release notes](CHANGELOG.md) before you
update. Open work is listed in [PENDING_WORK.md](PENDING_WORK.md).

## Documentation

| Guide | What it covers |
| --- | --- |
| [First steps](docs/guide/first-steps.md) | After the first start: Python, the virtual environment, API keys, a first run |
| [Install](docs/guide/install.md) | Downloading or building Graphelier |
| [Your first workflow](docs/guide/first-workflow.md) | A 15-minute tutorial: build, run offline, and run the project from a terminal |
| [Building workflows](docs/guide/building-workflows.md) | Canvas, blocks, agents, routing, state, models, shortcuts |
| [Tools](docs/guide/tools.md) | Your own tools, ready-made tools, MCP servers, tool library, team sharing |
| [Running and debugging](docs/guide/running.md) | Mock and live runs, logs, pause and retry, history, tracing |
| [Projects, export and CI](docs/guide/projects.md) | Project files, the runner, GitHub Actions, command line |
| [Safety and privacy](docs/guide/safety.md) | What runs, what is stored, what agents can touch, and what leaves your computer |
| [Troubleshooting and FAQ](docs/guide/troubleshooting.md) | Common messages, failed runs and questions |
| [Upgrading from the earlier name](docs/guide/upgrading.md) | Renamed files and folders, and converting an old project |
| [Importing and exporting Python](docs/guide/import-export.md) | What Graphelier reads, and what it changes on export |
| [Settings, profiles and Python](docs/guide/settings.md) | API keys, profiles, choosing a Python, where files are kept |
| [How the editor and the runner fit together](docs/guide/how-it-works.md) | When to use Graphelier, and when the runner |
| [Block types](docs/reference/block-types.md) | Every block and where it is explained |
| [Keyboard shortcuts](docs/reference/keyboard-shortcuts.md) | Shortcuts for the canvas, tabs and run viewer |
| [Command line](docs/reference/command-line.md) | The `graphlr` commands |
| [Runner](docs/reference/runner.md) | The runner's commands, options and exit codes |
| [Project files](docs/reference/project-files.md) | What each file in a project folder is for |
| [Glossary](docs/reference/glossary.md) | The terms Graphelier uses |
| [Environment variables](docs/reference/environment.md) | Every variable and its default |
| [Release notes](CHANGELOG.md) | What changed, and what to do when you update from Relay |
| [Building release binaries](docs/building.md) | Packages for macOS, Linux and Windows |
| [LangGraph capabilities](docs/LANGGRAPH_CAPABILITIES.md) | Which LangGraph features Graphelier supports |

## Contributing

Contributions are welcome. Start with [AGENTS.md](AGENTS.md): it explains the code structure, the rules and the checks a
change must pass. Before you submit a change, run:

```bash
cargo test
```

```bash
cargo clippy --all-targets
```

## License

Graphelier is open source under the [MIT License](LICENSE). You may use, change and distribute it for any purpose, including
commercial, internal and non-profit use, as long as you keep the copyright and license notice.

The bundled fonts, Inter and IBM Plex Mono, are licensed separately under the
[SIL Open Font License](assets/fonts).
