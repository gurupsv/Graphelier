# Install and check Graphelier

Graphelier is built from source for now. There are no downloads yet, so you need Rust to build the app and Python to run
workflows. This page takes about 10 minutes, most of it the first build.

## What you need

| Tool | Version | Why |
| --- | --- | --- |
| [Rust](https://rustup.rs) | 1.96 or newer | To build Graphelier. |
| Python | 3.10 or newer | To run workflows, with LangGraph installed in it. |
| Git | any | Optional: to get the source and to keep your projects under version control. |

Graphelier is tested on macOS. Linux works but is tested less. Windows can be built but has not been tested.

## 1. Get the source

Clone or download the repository, then open a terminal in its folder. Every command below runs from there.

## 2. Build Graphelier

```bash
cargo build --release
```

The first build takes a few minutes. The program is `target/release/grelay`. Start it with:

```bash
target/release/grelay
```

The window opens. To open a LangGraph file or a workflow folder at start-up, give its path after the command, such as
`target/release/grelay path/to/graph.py`. See the [command line](../reference/command-line.md) for the other commands.

To make a packaged app for your own use, see [Building release binaries](../building.md).

## 3. Install the Python packages

Workflows run in your own Python, so install LangGraph into a virtual environment:

```bash
python3 -m venv .venv
. .venv/bin/activate
pip install langgraph langchain langchain-anthropic
```

On Windows, activate the environment with `.venv\Scripts\activate` instead. Replace `langchain-anthropic` with the package of
the provider you use, if it is not Anthropic. Graphelier can also make an environment for you; see
[Python](settings.md#python).

Graphelier installs nothing into your Python. It only reads it.

## 4. Check the install

Run a built-in example offline. The mock model needs no API key and no network.

1. In the window, click **Open**, then **Folder…**, and choose `workflows/WeatherHelper` in the repository.
   Copy the folder first so that your run files stay out of the repository.
2. Leave the switch on **Mock**, and press **Run workflow** (`Ctrl/Cmd+Enter`).
3. The **Run** tab shows the Travel Planner step finishing. Its answer starts with `[mock …]`, the offline model's marker.

You can also check from a terminal, in the copied folder:

```bash
python runner/graphelier_run.py run graphelier.workflow.json --mock
```

The final state prints as JSON, with `"travel_planner_output"` in it. Exit code `0` means the workflow finished.

If something fails, see [Troubleshooting](troubleshooting.md).

## Next steps

- [Your first workflow](first-workflow.md): build a small workflow and run it.
- [Settings, profiles and Python](settings.md): add an API key and use a real model.

## Where Graphelier keeps its files

Settings and the tool library live in `~/.graphelier`. Projects are saved in their own folders, not there. See
[Settings, profiles and Python](settings.md#where-graphelier-keeps-its-files).
