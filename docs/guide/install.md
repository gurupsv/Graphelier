# Install and check Graphelier

Download Graphelier for a Mac with Apple silicon or for Windows, or build it from source on any system. You also need Python
to run workflows. This page takes about 10 minutes, most of it the first build if you build it yourself.

## What you need

| Tool | Version | Why |
| --- | --- | --- |
| [Rust](https://rustup.rs) | 1.96 or newer | Only to build Graphelier from source. |
| Python | 3.11 or newer | To run workflows, with LangGraph installed in it. |
| Git | any | Optional: to get the source and to keep your projects under version control. |

Graphelier is tested on macOS. Linux works but is tested less. Windows can be built but has not been tested.

## 1. Get Graphelier

### Download it

The files are on the [releases page](https://github.com/gurupsv/Graphelier/releases):

| System | File | How to install |
| --- | --- | --- |
| Mac with Apple silicon | `Graphelier-<version>-macos-arm64.pkg` (0.1.1 and later) | Open it and follow the steps. It puts Graphelier into *Applications*. |
| Mac with Apple silicon | `Graphelier-<version>-macos-arm64.zip` | Open it in Finder and drag Graphelier into *Applications*. |
| Windows (x64) | `Graphelier-<version>-windows-x64.zip` | Unpack it and start `graphlr.exe`. |

The downloads are not signed by a registered developer yet, so your system warns you the first time. Go on only if the file came
from the page above:

- **macOS:** open the file once and close the warning. Then go to *System Settings > Privacy & Security*, scroll down, and
  click **Open Anyway**.
- **Windows:** click **More info**, then **Run anyway**.

Later versions can be installed from inside Graphelier on a Mac; see [Updates](settings.md#updates).

Then go on with [step 2](#2-install-the-python-packages).

### Or build it from source

Clone or download the repository, then open a terminal in its folder. Every command below runs from there.

```bash
cargo build --release
```

The first build takes a few minutes. The program is `target/release/graphlr`. Start it with:

```bash
target/release/graphlr
```

The window opens. To open a LangGraph file or a workflow folder at start-up, give its path after the command, such as
`target/release/graphlr path/to/graph.py`. See the [command line](../reference/command-line.md) for the other commands.

To make a packaged app for your own use, see [Building release binaries](../building.md).

## 2. Install the Python packages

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

## 3. Check the install

Run a built-in example offline. The mock model needs no API key and no network.

1. In the window, click **Open** and choose **WeatherHelper**. If it is not listed and you have the source, click
   **Folder…** and choose a copy of `workflows/WeatherHelper`, so that your run files stay out of the repository.
2. Leave the switch on **Mock**, and press **Run workflow** (`Ctrl/Cmd+Enter`).
3. The **Run** tab shows the Travel Planner step finishing. Its answer starts with `[mock …]`, the offline model's marker.

You can also check from a terminal, in the folder of that workflow:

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
