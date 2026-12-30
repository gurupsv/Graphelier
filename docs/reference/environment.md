# Environment variables

Every variable Graphelier, its runner and its exported code read. How to set them is described in
[Settings, profiles and Python](../guide/settings.md).

**The rule:** a value set on the node wins, then the variable, then the provider's or LangGraph's own default. A field left at
0 or unticked reads the variable. Where this page gives a default, it is Graphelier's.

`GRELAY_…` variables were called `RELAY_…` before. The old names still work; when both are set in the same place, `GRELAY_…`
wins. Python modules and tools exported before the change only know the old names: set those, or export again.

*Add variable…* in **State & tools > Environment** offers most of these as presets, such as *Fallback models*, *Summarise long
conversations* and *Durable checkpoints*.

## Models and agents

These apply to every agent. LLM routers use the same request options.

| Variable | What it sets |
| --- | --- |
| `LLM_MODEL` | The model of every agent and LLM router that has none of its own (`provider:model`). |
| `LLM_FALLBACK_MODELS` | Models to try when a call fails, comma separated. |
| `LLM_REASONING_EFFORT` | `none`, `minimal`, `low`, `medium`, `high`, `xhigh` or `max`, passed as `reasoning_effort=`. |
| `LLM_MAX_TOKENS` | Longest answer. |
| `LLM_TOP_P`, `LLM_SEED` | Sampling options. Not every provider accepts them. |
| `LLM_TIMEOUT`, `LLM_MAX_RETRIES` | Seconds per request, and retries of a model call. An AI agent, a Model node and an LLM router also retry, this many times, a call that fails after the answer started (waits of 5, 20, then 60 s). A node's *Retry attempts* re-runs the whole node instead. |
| `LLM_TOOL_CHOICE` | `auto`, `required`, `none` or a tool name. |
| `LLM_PARALLEL_TOOL_CALLS` | `1` or `0`. |
| `LLM_MODEL_ARGS` | A JSON object passed to the provider's chat model, such as `{"presence_penalty": 1}`. |
| `LLM_ROUTER_TEMPERATURE` | Temperature of LLM routers. |
| `LLM_SHARED_PROMPT_FILE` | File with [shared instructions](../guide/building-workflows.md#shared-instructions). |

## Limits and long conversations

| Variable | What it sets |
| --- | --- |
| `LLM_MAX_MODEL_CALLS`, `LLM_MAX_TOOL_CALLS` | Model and tool calls per agent run. |
| `LLM_MAX_LOOKUPS` | Model calls in a row that only read or search (Graphelier's file and code graph tools) before the agent is told to test an idea or answer. Unset: off. It never stops the agent. |
| `LLM_HISTORY_MESSAGES` | Most messages kept in `state.messages`. |
| `LLM_SUMMARIZE_AFTER`, `LLM_SUMMARIZE_KEEP` | Summarise past this many tokens, keeping the last messages. |
| `LLM_KEEP_TOOL_RESULTS`, `LLM_CLEAR_AFTER` | Tool results to keep, and the token limit after which older ones are cleared. |
| `LLM_CLEAR_TOOL_INPUTS` | `1` also empties the arguments of cleared calls. |

## Guardrails

| Variable | What it sets |
| --- | --- |
| `LLM_PII_TYPES` | Kinds of personal data, comma separated: `email`, `credit_card`, `ip`, `mac_address`, `url`. |
| `LLM_PII_STRATEGY` | `redact` (when unset), `mask`, `hash` or `block`. |
| `LLM_BLOCK_PATTERN` | A regular expression that stops the run. |

## Storage and tracing

| Variable | What it sets |
| --- | --- |
| `CHECKPOINT_URL` | [Durable checkpoints](../guide/projects.md#checkpoints-that-survive-a-restart). Ignored by runs started in Graphelier. Postgres is untested. |
| `CACHE_URL` | Where cached node results are kept: `sqlite:cache.db` (needs `langgraph-checkpoint-sqlite`) or `redis://…` (needs `redis`). Workflows can share one: each gets only its own results, and starts afresh after any edit. A changed environment variable, or a changed file the workflow reads, does not clear old results. A Redis server that does not answer is ignored, and nothing is cached. Unset: in memory. |
| `LANGFUSE_PUBLIC_KEY`, `LANGFUSE_SECRET_KEY` | Turn on Langfuse tracing. |
| `LANGFUSE_BASE_URL` | The Langfuse address (`LANGFUSE_HOST` is the older name). If nothing answers there when a run starts, that run isn't traced. |
| `LANGFUSE_FLUSH_INTERVAL` | Read by Langfuse itself: `1` uploads faster. |
| `GRELAY_LANGFUSE` | `0` turns Langfuse off. |
| `LANGSMITH_TRACING`, `LANGSMITH_API_KEY` | Read by LangChain itself: turn on LangSmith tracing. |

## Graphelier and its runner

| Variable | What it sets |
| --- | --- |
| `GRELAY_PROJECT_DIR` | The folder the project tools work in. Default: the workflow's folder. |
| `GRELAY_CONFIG_DIR` | Where Graphelier keeps its settings. Default: `~/.graphelier`. |
| `GRELAY_UPDATE_CHECK` | `0` turns the daily check for a new version off. *Check now* in Settings still works. Set it before starting Graphelier. |
| `GRELAY_RUN_MODE` | `codegen` runs the generated module instead of the runner. Set it before starting Graphelier. |
| `GRELAY_MOCK_LLM` | `1` makes every run use the offline mock model, as `--mock` does in the runner. Set it before starting Graphelier. |
| `GRELAY_STREAM_TOKENS` | `0` turns live text off. Set it before starting Graphelier. |
| `GRELAY_CHECKPOINTS` | `0` turns Pause and Retry off. |
| `GRELAY_OPENAI_RESPONSES` | `1` uses OpenAI's Responses API. In Graphelier, use the *Use Responses API* option. |
| `GRELAY_EVENT_CHARS` | Characters of each text logged by the runner. Default 600; 0 = everything. |
| `GRELAY_MCP_TIMEOUT` | Seconds an MCP server may take. |

## File and search tools

Limits of the ready-made tools. They keep one tool call from filling the model's context.

| Variable | Default | What it limits |
| --- | --- | --- |
| `GRELAY_READ_ROOTS` | none | More folders `read_file` and `grep` may read |
| `GRELAY_READ_FILE_LINES` | 300 | Lines per read |
| `GRELAY_READ_FILE_MAX_LINES` | 400 | Most lines an agent can ask for |
| `GRELAY_READ_FILE_CHARS` | 19000 | Characters per read |
| `GRELAY_READ_FILE_LINE_CHARS` | 2000 | Characters per line |
| `GRELAY_READ_FILE_MAX_BYTES` | 20000000 | File size |
| `GRELAY_READ_FILE_RANGES` | 8 | Entries in one `ranges` call |
| `GRELAY_LIST_DIR_ENTRIES` | 300 | Entries listed |
| `GRELAY_LIST_DIR_CHARS` | 8000 | Characters listed |
| `GRELAY_GREP_HITS` | 60 | Matches |
| `GRELAY_GREP_CHARS` | 7700 | Characters of all matches |
| `GRELAY_GREP_LINE_CHARS` | 200 | Characters per match |
| `GRELAY_GREP_TIMEOUT` | 30 | Seconds |
| `GRELAY_GIT_DIFF_CHARS` | 8000 | Characters per answer |
| `GRELAY_GIT_DIFF_LINES` | 3000 | Changed lines in one file before it is left out |
| `GRELAY_GIT_DIFF_SUMMARY_CHARS` | 1500 | Characters of the summary |
| `GRELAY_FETCH_URL_CHARS` | 4000 | Characters fetched |

## Shell and edit tools

| Variable | Default | What it sets |
| --- | --- | --- |
| `GRELAY_SHELL_TIMEOUT` | 180 | Seconds a command may run |
| `GRELAY_SHELL_MAX_TIMEOUT` | 900 | Longest time an agent can ask for |
| `GRELAY_SHELL_TEST_TIMEOUT` | none | Longest time a run of selected tests may take (`swift test --filter …`, `pytest tests/test_a.py`, `cargo test name`), whatever the agent asks for. Whole suites and builds keep the limits above |
| `GRELAY_SHELL_HEAD_BYTES`, `GRELAY_SHELL_TAIL_BYTES` | 16000, 48000 | How much of the start and end of a long output is kept |
| `GRELAY_SHELL_LINE_CHARS` | 1500 | Longest line of command output; a longer one keeps its start and its end |
| `GRELAY_SHELL_KEEP_ENV` | none | Variables the command may see |
| `GRELAY_SHELL_DENY_EXTRA` | none | More regular expressions to refuse, comma separated |
| `GRELAY_SHELL_POLICY` | on | `off` turns the policy off |
| `GRELAY_SHELL_REPEAT` | 3 | Same-output runs before a "stop repeating" note; 0 = off |
| `GRELAY_EDIT_REPEAT` | 3 | Edits in a row that change only the numbers of the same lines before `edit_file` refuses the next. A debug marker (`print("DEBUG14 …")`) written with more than one number beyond this is refused too, even when the print was removed in between; 0 = off |
| `GRELAY_SHELL_SAME_FAILURE` | 4 | Runs, with files changed in between, that show the same failing line before `run_shell` tells the agent to trace it to its cause; 0 = off. Git repositories only |

## Code graph tools

| Variable | Default | What it sets |
| --- | --- | --- |
| `GRELAY_CODEGRAPH_MAX_FILES` | 5 | Files returned by Code explore |
| `GRELAY_CODEGRAPH_CHARS` | per tool | Characters per answer |
| `GRELAY_CODEGRAPH_TIMEOUT` | 60 | Seconds per query |
| `GRELAY_CODEGRAPH_SYNC_TIMEOUT` | 120 (600 for the first index) | Seconds per index update |
