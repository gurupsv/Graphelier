# Command line

The `graphlr` command opens Graphelier, and runs the import, export and check tools without the window.

| Command | What it does |
| --- | --- |
| `graphlr` | Opens Graphelier. |
| `graphlr --version` | Prints the version of Graphelier (`-V` works too). A workflow's own version is a different thing: see [Name and version](../guide/building-workflows.md#name-and-version). |
| `graphlr FILE` | Opens a `.py` or `.graphelier.json` file. |
| `graphlr --dump file.py` | Prints what the importer understood. |
| `graphlr --export FILE` | Prints the Python that Export would write, for a `.py`, a `.graphelier.json` or a project folder. |
| `graphlr --export-project file.graphelier.json DIR` | Turns a single-file workflow into a project folder. |
| `graphlr --validate-project DIR` | Checks a project folder. |
| `graphlr --convert-project DIR` | Shows what [converting an old project](../guide/projects.md#converting-an-old-project) would change. `--yes` converts it. |
| `graphlr --check-tools`, `graphlr --update-tools` | Finds or updates outdated tools: see [Tool library](../guide/tools.md#tool-library). |
| `graphlr --show-settings` | Prints the settings without secret values. |

The runner in a project folder has its own commands: see [Runner: commands and options](runner.md).

## Where the command is

The downloads do not add `graphlr` to your `PATH`. Where these pages say `graphlr`, use:

| You got Graphelier from | Command |
| --- | --- |
| The macOS download | `/Applications/Graphelier.app/Contents/MacOS/graphlr` |
| The Windows download (not tested) | `graphlr.exe` in the unpacked folder |
| The source, after `cargo build --release` | `target/release/graphlr` in the source folder |
