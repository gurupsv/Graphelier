# How Graphelier and the runner fit together

Graphelier has two parts that run the same workflow in different ways. Knowing which one does what tells you where to look
when something goes wrong.

- **Graphelier** is the editor and debugger. You build a workflow, run it, pause it, step through it and retry a node.
- **The runner** (`runner/graphelier_run.py`) is a single file in every project folder. It runs the workflow unattended,
  the same way every time, in CI, in a script or on a server.

A run in Graphelier happens in a separate Python process, using your own Python and LangGraph version. A crash in a
workflow does not take the editor down.

| | Graphelier (the app) | The runner (CI, scripts, servers) |
| --- | --- | --- |
| Purpose | Build and debug | Run unattended, the same way every time |
| Pause, step, breakpoints | Yes | No: ignored, with a note on stderr |
| Retry a node | Yes, while the run's process is alive | No: run again, or continue a durable thread (see [Checkpoints](projects.md#checkpoints-that-survive-a-restart)) |
| Human input | Reply box | `--human`, else exit code 3 |
| What you look at | Live log, timeline, history, compare | Log on stderr, `--events`, `--output`, `$GITHUB_STEP_SUMMARY`, Langfuse |
| Checkpoints on disk | Never (they hold unscrubbed state) | Only when a checkpoint address is set |

This split is deliberate: the debugging tools belong to the app only. The runner's commands and options are listed in
[Runner: commands and options](../reference/runner.md).
