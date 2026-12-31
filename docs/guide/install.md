# Install Graphelier

Download Graphelier for a Mac with Apple silicon or for Windows, or build it from source on any system. This page takes
a few minutes, or about 10 if you build it yourself. Then do the [First steps](first-steps.md): you need Python to run
workflows.

## What you need

| Tool | Version | Why |
| --- | --- | --- |
| [Rust](https://rustup.rs) | 1.96 or newer | Only to build Graphelier from source. |
| Python | 3.11 or newer | To run workflows. [First steps](first-steps.md) sets it up. |
| Git | any | Optional: to get the source and to keep your projects under version control. |

Graphelier is tested on macOS. Linux works but is tested less. Windows can be built but has not been tested.

## Get Graphelier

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

Then go on with the [First steps](first-steps.md).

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

## Next steps

1. [First steps](first-steps.md): Python, the virtual environment, API keys and a first run.
2. [Your first workflow](first-workflow.md): build a small workflow and run it.

## Where Graphelier keeps its files

Settings and the tool library live in `~/.graphelier`. Projects are saved in their own folders, not there. See
[Settings, profiles and Python](settings.md#where-graphelier-keeps-its-files).
