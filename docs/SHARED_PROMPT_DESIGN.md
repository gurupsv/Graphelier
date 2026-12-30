# Shared system prompt: design sketch

Status: built. The user-facing description is in `docs/USER_FEATURES.md`.

## Goal

Give every agent in a workflow the same standing rules, for example the project's `AGENTS.md`, without a loader
node and without repeating `{state.project_rules}` in each system prompt.

Today this takes a Tool node, `GRAPHLR_PROJECT_DIR` set by hand and one edit per agent. A forgotten agent runs
without the rules and nothing says so.

## What the user does

In **State & tools**, a new section **Shared instructions** with two fields, both optional:

| Field | Meaning |
| --- | --- |
| File | A file in the project folder, for example `AGENTS.md` |
| Text | Instructions typed here |

Each AI agent and Model node gets a checkbox **Use shared instructions**, on by default.

## Who receives it

| Node | Receives it |
| --- | --- |
| AI agent, also when asked as a sub-agent | yes, unless switched off |
| Model | yes, unless switched off |
| LLM router | no: it only picks a route, and the text would add cost to every decision |
| Human input, Tool, Update state | no: no system prompt |
| Imported node | no: its code is not Graphelier's to change |
| Nodes inside a subgraph | the child workflow's own setting |

## The text a model gets

One system message: the node's system prompt, then the file, then the typed text, joined by a blank line. Empty
parts are left out, and a node with no system prompt of its own still gets the shared parts.

* The node's own prompt comes first: the agent's role leads, and the shared rules follow it.
* Neither the file nor the typed text has `{state.key}` replaced. A rules file may contain that text as an example.
* It is added when the model is called. It is not written to state, checkpoints or chat history.

## Settings and environment

| Project file | Variable | Default |
| --- | --- | --- |
| `settings.shared_prompt_file` | `LLM_SHARED_PROMPT_FILE` | none |
| `settings.shared_prompt` | none | empty |
| node `shared_prompt: false` | | on |

Precedence for the file: the node's opt-out, then the workflow setting, then the variable, then nothing.
The typed text has no variable: it is content, like a system prompt, not a tunable.

## Reading the file

* Read by the generated code and the runtime, at the first model call of a run, then cached. Never by the
  editor at import. A long-lived deployed module sees a changed file after a restart.
* A relative path starts at `GRAPHLR_PROJECT_DIR`, else the current folder, as for the file tools.
* Graphelier must set `GRAPHLR_PROJECT_DIR` for a run when a file is configured. Today it does so only for workflows
  with project tools (`App::run_env`), and built workflows run from a temporary folder.
* The resolved path (after links) must be inside that folder, and the file must not have a secret-file name
  (the list in `tooltpl/prelude.py`). A workflow from someone else must not be able to send `~/.aws/credentials`
  to a model.
* A configured file that is missing, outside the folder, refused or not UTF-8 stops the run with an error that
  names the file. An empty file adds nothing.
* No size limit. The inspector shows the size, because every model call pays for it.

## What changes

| Area | Change |
| --- | --- |
| `model.rs` | two `Settings` fields, one `NodeCfg` field, a check for an absolute or `..` path |
| `schemas/graphelier.workflow.schema.json`, `project.rs`, `projectdir.rs` | the three keys, written only when set |
| `nodegen.rs`, `export.rs` | a `_with_shared(system)` helper, emitted only when used |
| `tools/graphelier_run.py` | the same helper and checks, same error text; bump `RUNTIME_VERSION` |
| `runview.rs` | set `GRAPHLR_PROJECT_DIR` when a file is configured |
| `env.rs`, `settings_view.rs`, `inspector.rs` | preset, section, checkbox |
| `README.md`, `docs/USER_FEATURES.md`, `docs/agents/model.md` | description |

A project that uses the feature must require the new runtime (`projectdir::RUNTIME`). An older runner ignores
unknown settings, so it would otherwise run without the rules.

Generated agent and Model code always calls the helper (unless the node switches it off), also with nothing set, so
that `LLM_SHARED_PROMPT_FILE` works in exported code as it does in the runtime. An untouched imported graph still
exports byte-identically. Agent nodes added to an imported graph in Graphelier get the shared parts.

## Tests

* Generated module and runtime, mock run: the system message has the three parts in order for an agent, a
  sub-agent and a Model node, and not for a switched-off node or an LLM router.
* Each refused or missing file gives the same error from both.
* A run of a built workflow finds `AGENTS.md` in the project folder.
* The offline model calls `transfer_to_*` tools that a prompt names: check that shared text does not change
  which one it picks.

## Left out

* Picking up `AGENTS.md` automatically. A file in a folder should not change prompts unless someone asked.
* Several files, nested `AGENTS.md` files by folder, and `@include` lines.
* A shared prompt for LLM routers.

## Work steps

1. Model, project format and schema, with round-trip tests.
2. Code generation and runtime, with the run folder fix and tests.
3. UI.
4. Documents.
