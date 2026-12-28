# Release notes

## Unreleased (0.1.0)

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
