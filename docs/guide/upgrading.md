# Upgrading from the earlier name

Graphelier was called Relay before. Only the names changed: your workflows, settings, variables and exported files keep
working. If you have never used Relay, skip this page. For the full list of changes, see the [release notes](../../CHANGELOG.md).

## What changed

| | Before | Now |
| --- | --- | --- |
| App | Relay | Graphelier |
| Command | `relay` | `graphlr` |
| Environment variables | `RELAY_*` | `GRAPHLR_*` |
| Settings folder | `~/.relay` | `~/.graphelier` |
| Project files | `relay.workflow.json`, `runner/relay_run.py` | `graphelier.workflow.json`, `runner/graphelier_run.py` |
| Single-file workflow | `*.relay.json` | `*.graphelier.json` |
| Tool package | `relay-tools` | `graphelier-tools` |

Versions 0.1.0 to 0.1.4 used `grelay` and `GRELAY_*` for the command and the variables. Those two names are **not** read any more:
change them to `graphlr` and `GRAPHLR_*` wherever you set them. The [release notes](../../CHANGELOG.md) list the places to look.

## Before you start Graphelier for the first time

1. Quit Relay.
2. Start Graphelier. When its window first opens, your settings folder moves to `~/.graphelier`.
3. Don't start the old version again. It begins with empty settings, because its folder has moved.
4. On macOS, delete `Relay.app` yourself. `Graphelier.app` does not replace it.

Earlier versions kept their settings in `~/.relay`, and before that in `~/Library/Application Support/Relay`,
`%APPDATA%\Relay` or `~/.config/relay`. The move works like this:

- Everything moves, or nothing does. If the move fails, the old folder stays in use and a message says why.
- If both folders have data, `~/.graphelier` is used and the other is left alone. **Settings > Files** names it.
- The Python environment in `~/.relay/venv` is left behind, because it cannot be moved, and is not used. Create a new one in Settings > Python (`~/.graphelier/venv`).

To go back to an earlier version, rename the folder back. Older settings files are rewritten in the current format at
the next save. Keys that this version does not know are kept.

## What to change

- **Scripts** that call `relay` must call `graphlr`.
- **The tool package.** Uninstall `relay-tools` before you install `graphelier-tools`. The new package still provides
  `relay_tools`, so exported modules that import it keep working. An existing `requirements.txt` is not changed.
- **Projects that run outside the app** with an old copy of the shell or file tools don't know that `~/.graphelier` is
  private. Open the project in Graphelier to update its tools, then save it.

## What keeps working

- **Old projects** open and save with their old file names, so their CI commands still work. To give them the new names,
  see [Converting an old project](#converting-an-old-project) below.
- **Old variables** are still read. When both names are set in the same place, `GRAPHLR_*` wins. Python modules exported
  by Relay only know `RELAY_*`: set those variables, or export the workflow again.
- **Run history** from before is still listed. A project that already has runs in an older `.relay` folder keeps using
  that folder.
- **The Python environment** from `~/.relay/venv` is not used. Create a new one under Settings > Python.

## Converting an old project

A project made when Graphelier was called Relay keeps working with its old file names. To give it the new ones, choose
**Export > Convert to the new file names…**, or run:

```bash
graphlr --convert-project DIR
```

The command only shows what would change. Add `--yes` to convert.

- Four files are replaced: the definition, the layout, the schema and the runner, which is updated to the current version.
  Everything else stays as it is, including the run history.
- Files of yours that name the old ones, such as a CI workflow, `runner/graph.py` or the README, are listed with line
  numbers. **Change them yourself**, or the commands in them stop working. The search covers the project folder and, in its
  git repository, the top folder, `.github/workflows` and `.circleci`.
- A project that runs this one as a subgraph needs its own runner updated (**Export > Save and update runner**).
- Nothing is converted while the workflow has unsaved changes, or when a file with a new name is already there.

There is no way back in Graphelier. Commit the folder, or copy it, first.
