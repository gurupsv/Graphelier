"""Graphelier runner: executes a LangGraph module and reports progress as JSON lines on stdout.

    python graphelier_runner.py MODULE.py --input '{"key": "value"}' [--recursion-limit 25] [--mock]

Events (one JSON object per line):
    {"event": "start", "graph": "app", "controls": true}   `controls`: Pause, Step and Retry work (needs a LangGraph with
                                                           checkpoint streaming; a checkpointer is added when the graph has none)
                                                           `input`: the request with personal data removed, only when
                                                           guardrails name some (the history keeps this copy)
    {"event": "update", "node": "ident", "update": {...}}
    {"event": "interrupt", "value": ...}        waits for ONE line on stdin: the reply (JSON or text); an approval of
                               tool calls also has `calls`: [{"name", "args"}], answered with {"decisions": [..]}
    {"event": "breakpoint", "next": [...]}      waits for a line on stdin, then continues
    {"event": "done", "state": {...}}
    {"event": "error", "message": "...", "trace": "..."}
    {"event": "checkpoint", "id": "...", "next": ["node"], "step": 3}   the state saved before `next` runs (not for the last one)
    {"event": "paused", "next": ["node"], "state": {...}}   the run is held before `next` (see Control commands)
    {"event": "restart", "checkpoint": "...", "state": {...}}   a retry starts from that checkpoint

Detail events (from a LangChain callback handler, only for work done directly inside a graph node):
    {"event": "node_start", "node": "ident"}
    {"event": "node_end", "node": "ident", "ms": 1234}
    {"event": "node_error", "node": "ident", "message": "..."}
    {"event": "step_start" | "step_end" | "step_error", "node": "ident", "name": "child node", "ms": 12,
     "output": "...", "message": "..."}   a node of the subgraph that node `ident` runs
    {"event": "llm_start", "node": "ident", "model": "...", "prompt": "last message",
     "system": "...", "user": "..."}   (`system` / `user`: the system and user messages, on the first model call of a
                                       node execution only: later calls of the same execution resend the same ones)
    {"event": "llm_end", "node": "ident", "model": "...", "ms": 900, "text": "...",
     "input_tokens": 10, "output_tokens": 5, "cached_tokens": 8, "reasoning_tokens": 2,
     "tool_calls": ["name"]}   (tokens/tool_calls when known; `input_tokens` is the whole prompt, of which
                               `cached_tokens` were read from the provider's prompt cache; `output_tokens` is the
                               whole reply, of which `reasoning_tokens` were thinking. Both only when reported;
                               `cleared`: how many old tool results context editing replaced in what was sent)
    {"event": "llm_token", "node": "ident", "text": "..."}   a piece of a reply while it is still arriving, sent in small
                               batches; the whole answer still comes with `llm_end`. GRAPHLR_STREAM_TOKENS=0 turns it off
    {"event": "llm_error" | "tool_error", "node": "ident", "message": "..."}
    {"event": "tool_start", "node": "ident", "tool": "name", "input": "...", "id": "run id"}
    {"event": "tool_end", "node": "ident", "tool": "name", "ms": 12, "output": "...", "id": "run id",
     "chars": 12345, "truncated": true}   (`chars`: size of the whole result the model read; `output` is its start)
    (`id` pairs a tool_end / tool_error with its tool_start when a model calls the same tool several times in
     parallel; the UI falls back to first-in-first-out when it is missing)
    {"event": "custom", "data": ...}   what a node published with `get_stream_writer()(..)`; `node` when known
`node` is the top-level graph node the work happened in (also for agents that run an inner graph). The `llm_*` and
`tool_*` events of a sub-agent (an `ask_*` tool) also carry `agent` (its ident) and `via` (the `id` of the ask call).
Text is clipped to 600 characters (the system / user prompts of `llm_start`: 20 000) unless GRAPHLR_EVENT_CHARS says
otherwise (0 = not clipped; Graphelier sets that for its own runs). The UI treats all of these as optional.

Control commands (stdin). A line starting with the control character U+001E carries one JSON object; every other
line is a reply to `interrupt` / `breakpoint`:
    {"cmd": "pause"}                          hold the run before its next step (at once, even while a node is running)
    {"cmd": "resume", "step": false}          release a held run; with "step": true hold again before the step after
    {"cmd": "retry", "checkpoint": "id", "step": false, "env": {"NAME": "value"}}
                                              only after a run ended (needs --serve): reload the module and run again
                                              from that checkpoint; `env` is added to the environment first
With --step the run is held before its first step. With --serve the process stays alive after `done` / `error`
and waits for `retry` commands (it ends when stdin closes).

Everything the user's code prints goes to stderr, so stdout carries events only.
With --mock (or GRAPHLR_MOCK_LLM=1) `init_chat_model` returns an offline fake model, so a workflow
can be exercised without API keys.
With GRAPHLR_OPENAI_RESPONSES=1 `init_chat_model` adds `use_responses_api=True` for OpenAI and Azure OpenAI models
(unless the code sets it itself), so they use the Responses API instead of Chat Completions. Models the code
builds some other way (for example `ChatOpenAI(...)` directly) are not touched.

Observability: when LANGFUSE_PUBLIC_KEY and LANGFUSE_SECRET_KEY are both set (and `langfuse` is
installed) every run is traced to Langfuse through its LangChain callback handler. LANGFUSE_BASE_URL
(or the older LANGFUSE_HOST) selects a self-hosted instance. Set GRAPHLR_LANGFUSE=0 to switch it off.
A server that accepts no connection within a few seconds is named and the run goes on without tracing.
Traces are flushed before the process exits. Status lines go to stderr, never to stdout.
LangSmith is turned off in these runs (LANGSMITH_TRACING and its older names): LangChain would send
prompts and tool data there without removing secrets.
"""

import argparse
import importlib.util
import json
import os
import signal
import subprocess
import sys
import threading
import time
import traceback

# Keep the real stdout for events; anything the workflow prints goes to stderr. The file descriptor is moved too: a program
# the workflow starts writes to that one, and its output would land in the middle of an event. Half a surrogate pair is
# written as its JSON escape, as UTF-8 has no form for it.
_out = os.fdopen(os.dup(1), "w", buffering=1, encoding="utf-8", errors="backslashreplace")
os.dup2(2, 1)
sys.stdout = sys.stderr

# Everything that is not about the GUI protocol (the tracer that makes the detail events, the offline model, the
# Responses API switch, Langfuse) lives in graphelier_run.py, the same file CI runs; Graphelier writes it next to this script.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import graphelier_run  # noqa: E402
from graphelier_run import (  # noqa: E402,F401
    _plain,
    approval_answer,
    approval_text,
    is_approval,
    flush_langfuse,
    install_mock_llm,
    install_responses_api,
    langfuse_callbacks,
    langfuse_metadata,
    make_tracer,
    responses_wrapper,
    warn_unreachable_models,
)


_emit_lock = threading.Lock()
_scrubber = graphelier_run.Scrubber.from_environment(None)  # secret-looking variables of this process's environment
_T0 = time.monotonic()


def emit(**event):
    # `t`: seconds since this process started, read when the event happens. The app stamps log lines with this,
    # not with the moment it gets round to reading the pipe (a hidden window or a sleeping Mac delays that by
    # hours, which showed finished nodes as taking 0 s).
    event.setdefault("t", round(time.monotonic() - _T0, 3))
    event = _scrubber.obj(event)  # the app scrubs too; this keeps secrets out of anything else that reads the pipe
    line = json.dumps(event, default=_plain, ensure_ascii=False) + "\n"
    with _emit_lock:  # parallel nodes call back from several threads
        _out.write(line)
        _out.flush()


graphelier_run.emit = emit  # the shared tracer reports through this


def load_module(path):
    path = os.path.abspath(path)
    sys.path.insert(0, os.path.dirname(path))
    spec = importlib.util.spec_from_file_location("graphelier_user_workflow", path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def find_graph(mod):
    for name in ("graphelier_app", "relay_app", "app", "graph", "workflow", "agent"):
        obj = getattr(mod, name, None)
        if obj is None:
            continue
        if hasattr(obj, "compile") and not hasattr(obj, "stream"):
            obj = obj.compile()
        if hasattr(obj, "stream"):
            return name, obj
    raise SystemExit("no compiled LangGraph found: define `app = graph.compile()`")


def pending_nodes(app, config):
    try:
        return list(app.get_state(config).next)
    except Exception:  # noqa: BLE001 - no checkpointer
        return []


def end_everything():
    """Ends this process and every program it started. The shell tool starts commands in a session of their own, so ending
    this process alone would leave them at work: a deletion or a deployment would go on after Stop."""
    if os.name != "posix":
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(os.getpid())], capture_output=True)
        os._exit(1)
    for _ in range(5):  # again, as a program may start another while the list is read
        found = started_programs()
        if not found:
            break
        for pid in found:
            try:
                os.kill(pid, signal.SIGKILL)
            except (ProcessLookupError, PermissionError):
                pass
    os._exit(1)


def started_programs():
    """The process ids below this process, and those that share a process group with one of them."""
    try:
        ps = subprocess.Popen(["/bin/ps" if os.path.exists("/bin/ps") else "ps", "-A", "-o", "pid=,ppid=,pgid=,stat="], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        listing = ps.communicate(timeout=5)[0]
    except (OSError, subprocess.SubprocessError):
        return set()
    rows = [line.split() for line in listing.splitlines()]
    # one that has ended (Z) stays in the list until this process asks for its result
    rows = [(int(r[0]), int(r[1]), int(r[2])) for r in rows if len(r) == 4 and not r[3].startswith("Z") and int(r[0]) != ps.pid]
    me, ours = os.getpid(), os.getpgrp()
    found, size = set(), -1
    while len(found) != size:
        size = len(found)
        groups = {group for pid, _, group in rows if pid in found} - {ours}
        found.update(pid for pid, parent, group in rows if pid != me and (parent == me or parent in found or group in groups))
    return found


CTL = "\x1e"  # lines on stdin that start with this carry a JSON control command, all others are replies


class Control:
    """Reads stdin on a thread: `pause` and `stop` take effect at once, everything else is queued for the main thread.
    `serve`: the app holds the other end, so its closing means that the app is gone, and the run ends with it."""

    def __init__(self, step, serve=False):
        import queue

        self.serve = serve

        self.q = queue.Queue()
        self.hold = bool(step)
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        try:
            for line in sys.stdin:
                line = line.rstrip("\n")
                if line.startswith(CTL):
                    try:
                        cmd = json.loads(line[1:])
                    except ValueError:
                        continue
                    if isinstance(cmd, dict) and cmd.get("cmd") == "pause":
                        self.hold = True
                    elif isinstance(cmd, dict) and cmd.get("cmd") == "stop":
                        end_everything()
                    elif isinstance(cmd, dict):
                        self.q.put(("cmd", cmd))
                else:
                    try:
                        self.q.put(("reply", json.loads(line)))
                    except ValueError:
                        self.q.put(("reply", line))
        finally:
            if self.serve:
                end_everything()
            self.q.put(("eof", None))

    def get(self, kinds):
        """The next queued item of one of `kinds` (others are dropped); ("eof", None) when stdin is closed."""
        while True:
            kind, value = self.q.get()
            if kind == "eof":
                self.q.put(("eof", None))
                return kind, value
            if kind in kinds and (kind != "cmd" or value.get("cmd") in kinds[kind]):
                return kind, value


def supports_controls(app):
    """True when checkpoints can be streamed and the graph has (or can be given) a checkpointer."""
    if os.environ.get("GRAPHLR_CHECKPOINTS") == "0":
        return False
    try:
        import typing

        from langgraph.types import StreamMode

        if "checkpoints" not in typing.get_args(StreamMode):
            return False
        if getattr(app, "checkpointer", None) is None:
            from langgraph.checkpoint.memory import InMemorySaver

            app.checkpointer = InMemorySaver()
        return True
    except Exception as e:  # noqa: BLE001
        print(f"Pause and Retry are off: {type(e).__name__}: {e}", file=sys.stderr)
        return False


class RunInfo:
    """What one process knows about the run it drives."""

    def __init__(self, values):
        self.last = values  # the latest full state
        self.seen = None  # the checkpoint that was announced last
        self.configs = {}  # checkpoint id -> its config, for retries
        self.failed = False  # the latest run ended with an error


def run_limit(app, limit):
    """`max_concurrency` for this app. A Functional API workflow gets none: its entrypoint and its tasks wait for each
    other on the limited workers, so a small limit would never end."""
    if not limit:
        return None
    from langgraph.graph.state import CompiledStateGraph

    if not isinstance(app, CompiledStateGraph):
        print("The parallel limit is not used for a Functional API workflow: its tasks wait for each other and would never finish under it.", file=sys.stderr, flush=True)
        return None
    return limit


def run_once(app, cmd, config, ctl, controls, info):
    """Run (or continue) the graph until it ends. Emits `done` or `error`; returns "ended", or "eof" when stdin closed."""
    from langgraph.types import Command

    # `messages` makes models stream, so the tracer can send their replies as they arrive (`llm_token`);
    # GRAPHLR_STREAM_TOKENS=0 turns it off (OpenAI-compatible servers on a custom base URL then report no token usage).
    stream = os.environ.get("GRAPHLR_STREAM_TOKENS", "") != "0"
    modes = ["updates", "values"] + (["checkpoints"] if controls else []) + (["messages"] if stream else []) + ["custom"]
    modes = graphelier_run._stream_modes(config.get("max_concurrency"), modes)
    info.failed = False
    # State lookups ask for the thread's newest checkpoint; `config` may name an older one to fork from.
    latest = {**config, "configurable": {"thread_id": config["configurable"]["thread_id"]}}
    try:
        while True:
            pending, asked = None, []  # "interrupt" | "breakpoint"; the interrupt values
            for mode, chunk in app.stream(cmd, config, stream_mode=modes):
                if mode == "custom":
                    graphelier_run.custom_event(chunk)  # what a node published with get_stream_writer()
                    continue
                if mode == "messages":
                    continue  # the tracer reports streamed text with the node it belongs to
                if mode == "values":
                    info.last = chunk
                    continue
                if mode == "checkpoints":
                    nxt = [n for n in (chunk.get("next") or []) if n != "__start__"]
                    cfg = chunk.get("config") or {}
                    cid = (cfg.get("configurable") or {}).get("checkpoint_id")
                    if not nxt or not cid or cid == info.seen:
                        continue
                    info.seen = cid
                    info.configs[cid] = cfg
                    emit(event="checkpoint", id=cid, next=nxt, step=(chunk.get("metadata") or {}).get("step"))
                    if ctl.hold:
                        emit(event="paused", next=nxt, state=info.last)
                        kind, got = ctl.get({"cmd": ("resume",)})
                        if kind == "eof":
                            emit(event="error", message="the run was stopped while it was paused")
                            return "eof"
                        ctl.hold = bool(got.get("step"))
                    continue
                for node, update in chunk.items():
                    if node == "__interrupt__":
                        asked = [getattr(i, "value", i) for i in update]
                        # an approval of tool calls is shown as one question; the reply is turned into LangChain's decisions
                        # one approval request also lists its calls, so the app can offer Approve / Reject for each
                        calls = {"calls": [{"name": a.get("name"), "args": a.get("args")} for a in asked[0]["action_requests"]]} if len(asked) == 1 and is_approval(asked[0]) else {}
                        emit(event="interrupt", value=[approval_text(v) if is_approval(v) else v for v in asked], next=pending_nodes(app, latest), **calls)
                        pending = "interrupt"
                    else:
                        emit(event="update", node=node, update=update)
            if pending is None:
                try:
                    nxt = list(app.get_state(latest).next)
                except Exception:  # noqa: BLE001
                    nxt = []
                if nxt:
                    emit(event="breakpoint", next=nxt)
                    pending = "breakpoint"
            if pending is None:
                break
            kind, reply = ctl.get({"reply": None})
            if kind == "eof":
                emit(event="error", message="the run was stopped while waiting for input")
                return "eof"
            # The run has moved on since `config`: naming a retried checkpoint again would go back to it and drop the reply.
            config = latest
            if pending == "interrupt":
                cmd = Command(resume=approval_answer(asked[0], reply) if len(asked) == 1 and is_approval(asked[0]) else reply)
            else:
                cmd = None
        emit(event="done", state=info.last)
    except SystemExit as e:
        info.failed = True
        emit(event="error", message=str(e.code) if e.code else "exited")
    except BaseException as e:  # noqa: BLE001 - report everything to the UI
        info.failed = True
        emit(event="error", message=graphelier_run._error_text(e), trace=traceback.format_exc())
    return "ended"


def retry(args, app, config, ctl, info, got):
    """Run again from a checkpoint of this process, with the module read afresh. Returns the app to use next."""
    os.environ.update(graphelier_run.alias_env({str(k): str(v) for k, v in (got.get("env") or {}).items()}))
    cp = info.configs.get(got.get("checkpoint"))
    if cp is None:
        emit(event="error", message="that step is not known to this process any more: run the workflow again")
        return app
    try:
        saver = app.checkpointer
        _, fresh = find_graph(load_module(args.module))  # picks up edits made since the run
        fresh.checkpointer = saver
        state = fresh.get_state(cp).values
    except BaseException as e:  # noqa: BLE001
        emit(event="error", message=f"couldn't load the workflow again: {type(e).__name__}: {e}", trace=traceback.format_exc())
        return app
    cfg = dict(config)
    cfg["configurable"] = dict(cp.get("configurable") or {})
    emit(event="restart", checkpoint=got.get("checkpoint"), state=state)
    ctl.hold = bool(got.get("step"))
    info.last = state if isinstance(state, dict) else {}
    info.seen = None
    run_once(fresh, None, cfg, ctl, True, info)
    return fresh


LANGSMITH_SWITCHES = ("LANGSMITH_TRACING_V2", "LANGCHAIN_TRACING_V2", "LANGSMITH_TRACING", "LANGCHAIN_TRACING")


def turn_off_langsmith():
    """LangChain sends every prompt, tool argument and reply to LangSmith from environment variables alone, without
    removing secret values or personal data. Runs started in Graphelier do not trace there."""
    wanted = any(os.environ.get(name, "").strip().lower() == "true" for name in LANGSMITH_SWITCHES)
    for name in LANGSMITH_SWITCHES:
        os.environ[name] = "false"
    try:
        import langsmith

        langsmith.configure(enabled=False)  # holds also when the workflow's code sets the variables again
    except (ImportError, AttributeError, TypeError):
        pass  # no LangSmith, or a version from before `configure`: the variables above are what it reads
    if wanted:
        print("LangSmith tracing is off in runs started in Graphelier: it would send prompts and tool data without removing secrets. The project's own runner and the exported module still trace.", file=sys.stderr, flush=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("module")
    ap.add_argument("--input", default="{}", help="the input as JSON, or - to read it from the first line of stdin")
    ap.add_argument("--recursion-limit", type=int, default=25)
    ap.add_argument("--max-concurrency", type=int, default=0)  # the workflow's setting; 0 = none
    ap.add_argument("--mock", action="store_true")
    ap.add_argument("--step", action="store_true", help="hold the run before every step")
    ap.add_argument("--serve", action="store_true", help="stay alive after the run and wait for `retry` commands")
    args = ap.parse_args()
    if hasattr(sys.stdin, "reconfigure"):  # the app writes UTF-8 whatever the system's encoding is
        sys.stdin.reconfigure(encoding="utf-8", errors="replace")
    if args.input == "-":  # the first line of stdin: a command line can be read by every user of the computer
        args.input = sys.stdin.readline().strip() or "{}"
    ctl = Control(args.step, args.serve)
    if _scrubber.pii:  # streamed text arrives in pieces, which a redactor cannot check: the answer comes once, cleaned
        os.environ["GRAPHLR_STREAM_TOKENS"] = "0"
    # Checkpoints hold raw state the scrubber has not seen: Graphelier's own runs keep them in memory, never in a store.
    if os.environ.pop("CACHE_URL", "").strip() not in ("", "memory"):
        print("CACHE_URL is not used by runs started in Graphelier (cached results stay in memory); it applies to the project's own runner and the exported module", file=sys.stderr)
    if os.environ.pop("CHECKPOINT_URL", "").strip():
        print("CHECKPOINT_URL is not used by runs started in Graphelier (checkpoints stay in memory); it applies to the project's own runner and the exported module", file=sys.stderr)

    try:
        turn_off_langsmith()
        if args.mock or os.environ.get("GRAPHLR_MOCK_LLM"):
            install_mock_llm()
        elif os.environ.get("GRAPHLR_OPENAI_RESPONSES") == "1":
            install_responses_api()
        graphelier_run.track_publishers()
        mod = load_module(args.module)
        name, app = find_graph(mod)
        controls = supports_controls(app)
        # With personal data to remove, the app keeps no copy of the request as typed: the history gets this one.
        asked = {"input": json.loads(args.input)} if _scrubber.pii else {}
        emit(event="start", graph=name, controls=controls, **asked)
        if not (args.mock or os.environ.get("GRAPHLR_MOCK_LLM")):
            warn_unreachable_models()
        config = {"recursion_limit": args.recursion_limit, "max_concurrency": run_limit(app, args.max_concurrency or graphelier_run._max_concurrency()), "configurable": {"thread_id": "graphelier"}}
        callbacks = langfuse_callbacks(_scrubber)
        try:
            callbacks.append(make_tracer())
        except Exception as e:  # noqa: BLE001 - detail events are optional
            print(f"Run details are off: {type(e).__name__}: {e}", file=sys.stderr)
        if callbacks:
            config["callbacks"] = callbacks
            if any(type(c).__module__.startswith("langfuse") for c in callbacks):
                config["metadata"] = langfuse_metadata()
        cmd = json.loads(args.input)
        info = RunInfo(cmd if isinstance(cmd, dict) else {})
        ended = run_once(app, cmd, config, ctl, controls, info)
        if not (args.serve and controls):
            return 0 if ended == "ended" and not info.failed else 1
        while ended == "ended":
            flush_langfuse()  # this process stays alive: send the traces now
            kind, got = ctl.get({"cmd": ("retry",)})
            if kind == "eof":
                break
            app = retry(args, app, config, ctl, info, got)
        return 0
    except SystemExit as e:
        emit(event="error", message=str(e.code) if e.code else "exited")
        return 1
    except BaseException as e:  # noqa: BLE001 - report everything to the UI
        emit(event="error", message=graphelier_run._error_text(e), trace=traceback.format_exc())
        return 1


if __name__ == "__main__":
    code = main()
    flush_langfuse()
    sys.exit(code)
