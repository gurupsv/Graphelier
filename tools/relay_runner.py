"""Relay runner: executes a LangGraph module and reports progress as JSON lines on stdout.

    python relay_runner.py MODULE.py --input '{"key": "value"}' [--recursion-limit 25] [--mock]

Events (one JSON object per line):
    {"event": "start", "graph": "app", "controls": true}   `controls`: Pause, Step and Retry work (needs a LangGraph with
                                                           checkpoint streaming; a checkpointer is added when the graph has none)
    {"event": "update", "node": "ident", "update": {...}}
    {"event": "interrupt", "value": ...}        waits for ONE line on stdin: the reply (JSON or text)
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
    {"event": "llm_start", "node": "ident", "model": "...", "prompt": "last message",
     "system": "...", "user": "..."}   (`system` / `user`: the system and user messages, on the first model call of a
                                       node execution only: later calls of the same execution resend the same ones)
    {"event": "llm_end", "node": "ident", "model": "...", "ms": 900, "text": "...",
     "input_tokens": 10, "output_tokens": 5, "cached_tokens": 8, "reasoning_tokens": 2,
     "tool_calls": ["name"]}   (tokens/tool_calls when known; `input_tokens` is the whole prompt, of which
                               `cached_tokens` were read from the provider's prompt cache; `output_tokens` is the
                               whole reply, of which `reasoning_tokens` were thinking. Both only when reported)
    {"event": "llm_error" | "tool_error", "node": "ident", "message": "..."}
    {"event": "tool_start", "node": "ident", "tool": "name", "input": "...", "id": "run id"}
    {"event": "tool_end", "node": "ident", "tool": "name", "ms": 12, "output": "...", "id": "run id"}
    (`id` pairs a tool_end / tool_error with its tool_start when a model calls the same tool several times in
     parallel; the UI falls back to first-in-first-out when it is missing)
`node` is the top-level graph node the work happened in (also for agents that run an inner graph).
Text is clipped to 600 characters (the system / user prompts of `llm_start`: 20 000). The UI treats all of these as optional.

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
With --mock (or RELAY_MOCK_LLM=1) `init_chat_model` returns an offline fake model, so a workflow
can be exercised without API keys.
With RELAY_OPENAI_RESPONSES=1 `init_chat_model` adds `use_responses_api=True` for OpenAI and Azure OpenAI models
(unless the code sets it itself), so they use the Responses API instead of Chat Completions. Models the code
builds some other way (for example `ChatOpenAI(...)` directly) are not touched.

Observability: when LANGFUSE_PUBLIC_KEY and LANGFUSE_SECRET_KEY are both set (and `langfuse` is
installed) every run is traced to Langfuse through its LangChain callback handler. LANGFUSE_HOST
(or LANGFUSE_BASE_URL) selects a self-hosted instance. Set RELAY_LANGFUSE=0 to switch it off.
Traces are flushed before the process exits. Status lines go to stderr, never to stdout.
"""

import argparse
import importlib.util
import json
import os
import sys
import threading
import time
import traceback

# Keep the real stdout for events; anything the workflow prints goes to stderr.
_out = os.fdopen(os.dup(1), "w", buffering=1, encoding="utf-8")
sys.stdout = sys.stderr


def _plain(obj):
    """JSON fallback: chat messages become {"type", "content"}, everything else its repr."""
    if hasattr(obj, "content") and hasattr(obj, "type"):
        return {"type": obj.type, "content": obj.content}
    if hasattr(obj, "model_dump"):
        try:
            return obj.model_dump()
        except Exception:  # noqa: BLE001
            pass
    return repr(obj)


_emit_lock = threading.Lock()


def emit(**event):
    line = json.dumps(event, default=_plain, ensure_ascii=False) + "\n"
    with _emit_lock:  # parallel nodes call back from several threads
        _out.write(line)
        _out.flush()


def _clip(value, limit=600):
    """Text for the log: a string as is, anything else as JSON/repr, shortened."""
    if not isinstance(value, str):
        try:
            value = json.dumps(value, default=_plain, ensure_ascii=False)
        except Exception:  # noqa: BLE001
            value = repr(value)
    value = value.strip()
    return value if len(value) <= limit else value[:limit] + "…"


def _content_text(content):
    if isinstance(content, list):
        return " ".join(b.get("text", "") if isinstance(b, dict) else str(b) for b in content)
    return content if isinstance(content, str) else _clip(content)


def make_tracer():
    """A LangChain callback handler that reports node, model and tool activity as events.

    Work is attributed to the top-level graph node it happened in: a chain whose name equals its
    `langgraph_node` metadata and that has no node ancestor is a node; everything below it (also the
    inner graph of an agent) belongs to that node. Never raises: a bug here must not break a run.
    """
    from langchain_core.callbacks import BaseCallbackHandler

    class Tracer(BaseCallbackHandler):
        def __init__(self):
            self.owner = {}  # run_id -> top-level node it belongs to (None outside any node)
            self.started = {}  # run_id -> time.monotonic()
            self.kind = {}  # run_id -> "node" | "llm" | "tool"
            self.names = {}  # run_id -> model / tool name
            self.prompted = set()  # nodes whose current execution already reported its system / user prompts

        def _begin(self, run_id, parent_run_id, kind, name=""):
            owner = self.owner.get(parent_run_id)
            self.owner[run_id] = owner
            self.started[run_id] = time.monotonic()
            self.kind[run_id] = kind
            self.names[run_id] = name
            return owner

        def _end(self, run_id):
            t0 = self.started.pop(run_id, None)
            owner = self.owner.pop(run_id, None)
            self.kind.pop(run_id, None)
            name = self.names.pop(run_id, "")
            return owner, name, (round((time.monotonic() - t0) * 1000) if t0 is not None else None)

        # ---- nodes -------------------------------------------------------------------------
        def on_chain_start(self, serialized, inputs, *, run_id, parent_run_id=None, metadata=None, **kwargs):
            try:
                name = kwargs.get("name") or (serialized or {}).get("name")
                owner = self.owner.get(parent_run_id)
                is_node = owner is None and name and (metadata or {}).get("langgraph_node") == name
                self._begin(run_id, parent_run_id, "node" if is_node else "chain", name if is_node else "")
                if is_node:
                    self.owner[run_id] = name
                    self.prompted.discard(name)
                    emit(event="node_start", node=name)
            except Exception:  # noqa: BLE001
                pass

        def on_chain_end(self, outputs, *, run_id, **kwargs):
            try:
                was_node = self.kind.get(run_id) == "node"
                owner, name, ms = self._end(run_id)
                if was_node:
                    emit(event="node_end", node=name, ms=ms)
            except Exception:  # noqa: BLE001
                pass

        def on_chain_error(self, error, *, run_id, **kwargs):
            try:
                was_node = self.kind.get(run_id) == "node"
                owner, name, ms = self._end(run_id)
                # A pause (interrupt) is not a failure; the runner reports it on its own.
                if was_node and "Interrupt" not in type(error).__name__:
                    emit(event="node_error", node=name, ms=ms, message=f"{type(error).__name__}: {error}")
            except Exception:  # noqa: BLE001
                pass

        # ---- model calls -------------------------------------------------------------------
        def _llm_start(self, serialized, run_id, parent_run_id, metadata, prompt, kwargs, given=None):
            model = (metadata or {}).get("ls_model_name") or ((serialized or {}).get("kwargs") or {}).get("model") or ((serialized or {}).get("kwargs") or {}).get("model_name") or ""
            owner = self._begin(run_id, parent_run_id, "llm", model)
            extra = {}
            if given and owner is not None and owner not in self.prompted:
                self.prompted.add(owner)
                extra = {k: _clip(v, 20000) for k, v in given.items() if v}
            emit(event="llm_start", node=owner, model=model, prompt=_clip(prompt), **extra)

        def on_chat_model_start(self, serialized, messages, *, run_id, parent_run_id=None, metadata=None, **kwargs):
            try:
                last = messages[0][-1].content if messages and messages[0] else ""
                given = {"system": [], "user": []}
                for m in (messages[0] if messages else []):
                    kind = getattr(m, "type", "")
                    if kind in ("ai", "tool"):
                        break  # what follows is the conversation so far, not the prompts the node was given
                    if kind in ("system", "human"):
                        given["system" if kind == "system" else "user"].append(_content_text(m.content))
                given = {k: "\n\n".join(v) for k, v in given.items()}
                self._llm_start(serialized, run_id, parent_run_id, metadata, _content_text(last), kwargs, given)
            except Exception:  # noqa: BLE001
                pass

        def on_llm_start(self, serialized, prompts, *, run_id, parent_run_id=None, metadata=None, **kwargs):
            try:
                self._llm_start(serialized, run_id, parent_run_id, metadata, prompts[-1] if prompts else "", kwargs)
            except Exception:  # noqa: BLE001
                pass

        def on_llm_end(self, response, *, run_id, **kwargs):
            try:
                owner, model, ms = self._end(run_id)
                info = {}
                gen = response.generations[0][0] if response.generations and response.generations[0] else None
                msg = getattr(gen, "message", None)
                text = _content_text(msg.content) if msg is not None else (getattr(gen, "text", "") or "")
                usage = getattr(msg, "usage_metadata", None) or {}
                if usage.get("input_tokens") is not None:
                    info["input_tokens"] = usage.get("input_tokens")
                if usage.get("output_tokens") is not None:
                    info["output_tokens"] = usage.get("output_tokens")
                # Optional details (LangChain's standard usage metadata); providers report what they have.
                cached = (usage.get("input_token_details") or {}).get("cache_read")
                if isinstance(cached, int) and cached > 0:
                    info["cached_tokens"] = cached
                reasoning = (usage.get("output_token_details") or {}).get("reasoning")
                if isinstance(reasoning, int) and reasoning > 0:
                    info["reasoning_tokens"] = reasoning
                calls = [c.get("name") for c in (getattr(msg, "tool_calls", None) or []) if isinstance(c, dict)]
                if calls:
                    info["tool_calls"] = calls
                emit(event="llm_end", node=owner, model=model, ms=ms, text=_clip(text), **info)
            except Exception:  # noqa: BLE001
                pass

        def on_llm_error(self, error, *, run_id, **kwargs):
            try:
                owner, model, ms = self._end(run_id)
                emit(event="llm_error", node=owner, model=model, ms=ms, message=f"{type(error).__name__}: {error}")
            except Exception:  # noqa: BLE001
                pass

        # ---- tools -------------------------------------------------------------------------
        def on_tool_start(self, serialized, input_str, *, run_id, parent_run_id=None, **kwargs):
            try:
                name = kwargs.get("name") or (serialized or {}).get("name") or "tool"
                owner = self._begin(run_id, parent_run_id, "tool", name)
                emit(event="tool_start", node=owner, tool=name, id=str(run_id), input=_clip(kwargs.get("inputs") or input_str))
            except Exception:  # noqa: BLE001
                pass

        def on_tool_end(self, output, *, run_id, **kwargs):
            try:
                owner, name, ms = self._end(run_id)
                out = getattr(output, "content", output)
                emit(event="tool_end", node=owner, tool=name, id=str(run_id), ms=ms, output=_clip(_content_text(out) if isinstance(out, list) else out))
            except Exception:  # noqa: BLE001
                pass

        def on_tool_error(self, error, *, run_id, **kwargs):
            try:
                owner, name, ms = self._end(run_id)
                emit(event="tool_error", node=owner, tool=name, id=str(run_id), ms=ms, message=f"{type(error).__name__}: {error}")
            except Exception:  # noqa: BLE001
                pass

    return Tracer()


_OPENAI_PROVIDERS = ("openai", "azure_openai")


def responses_wrapper(real):
    """`init_chat_model` that asks OpenAI models for the Responses API; everything else passes through."""

    def is_openai(model, kwargs):
        provider = kwargs.get("model_provider")
        if provider:
            return provider in _OPENAI_PROVIDERS
        name = str(model or "")
        if ":" in name:
            return name.split(":", 1)[0] in _OPENAI_PROVIDERS
        return name.startswith(("gpt-", "chatgpt-", "o1", "o3", "o4"))  # the names init_chat_model infers as OpenAI

    def wrapped(model=None, *args, **kwargs):
        if is_openai(model, kwargs):
            kwargs.setdefault("use_responses_api", True)
        return real(model, *args, **kwargs)

    return wrapped


def install_responses_api():
    import langchain.chat_models as chat_models

    chat_models.init_chat_model = responses_wrapper(chat_models.init_chat_model)


def install_mock_llm():
    from langchain_core.language_models.chat_models import BaseChatModel
    from langchain_core.messages import AIMessage
    from langchain_core.outputs import ChatGeneration, ChatResult
    import langchain.chat_models as chat_models

    class MockChat(BaseChatModel):
        label: str = "mock"

        @property
        def _llm_type(self) -> str:
            return "relay-mock"

        def bind_tools(self, tools, **kwargs):
            return self

        def _generate(self, messages, stop=None, run_manager=None, **kwargs):
            last = messages[-1].content if messages else ""
            if isinstance(last, list):
                last = " ".join(b.get("text", "") if isinstance(b, dict) else str(b) for b in last)
            marker = "Answer with exactly one of:"
            if marker in last:  # an LLM router: pick the first route
                text = last.split(marker, 1)[1].split(",")[0].strip()
            else:
                text = f"[mock {self.label}] {last.strip()[:120]}"
            return ChatResult(generations=[ChatGeneration(message=AIMessage(content=text))])

    chat_models.init_chat_model = lambda model=None, *a, **k: MockChat(label=str(model))


def load_module(path):
    path = os.path.abspath(path)
    sys.path.insert(0, os.path.dirname(path))
    spec = importlib.util.spec_from_file_location("relay_user_workflow", path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def find_graph(mod):
    for name in ("relay_app", "app", "graph", "workflow", "agent"):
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


def langfuse_callbacks():
    """The Langfuse LangChain handler when it is configured, else []. Never raises."""
    if os.environ.get("RELAY_LANGFUSE") == "0":
        return []
    if not (os.environ.get("LANGFUSE_PUBLIC_KEY") and os.environ.get("LANGFUSE_SECRET_KEY")):
        return []
    try:
        from langfuse.langchain import CallbackHandler
    except ImportError:
        print("Langfuse keys are set but the langfuse package is missing: pip install langfuse", file=sys.stderr)
        return []
    try:
        handler = CallbackHandler()
    except Exception as e:  # noqa: BLE001 - tracing must never break a run
        print(f"Langfuse tracing is off: {type(e).__name__}: {e}", file=sys.stderr)
        return []
    print("Langfuse tracing is on", file=sys.stderr)
    return [handler]


def flush_langfuse():
    """Send buffered traces; the process is about to exit."""
    if "langfuse" not in sys.modules:
        return
    try:
        from langfuse import get_client

        get_client().flush()
    except Exception as e:  # noqa: BLE001
        print(f"Langfuse flush failed: {type(e).__name__}: {e}", file=sys.stderr)


CTL = "\x1e"  # lines on stdin that start with this carry a JSON control command, all others are replies


class Control:
    """Reads stdin on a thread: `pause` takes effect at once, everything else is queued for the main thread."""

    def __init__(self, step):
        import queue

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
                    elif isinstance(cmd, dict):
                        self.q.put(("cmd", cmd))
                else:
                    try:
                        self.q.put(("reply", json.loads(line)))
                    except ValueError:
                        self.q.put(("reply", line))
        finally:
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
    if os.environ.get("RELAY_CHECKPOINTS") == "0":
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


def run_once(app, cmd, config, ctl, controls, info):
    """Run (or continue) the graph until it ends. Emits `done` or `error`; returns "ended", or "eof" when stdin closed."""
    from langgraph.types import Command

    modes = ["updates", "values"] + (["checkpoints"] if controls else [])
    info.failed = False
    # State lookups ask for the thread's newest checkpoint; `config` may name an older one to fork from.
    latest = {**config, "configurable": {"thread_id": config["configurable"]["thread_id"]}}
    try:
        while True:
            pending = None  # "interrupt" | "breakpoint"
            for mode, chunk in app.stream(cmd, config, stream_mode=modes):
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
                        emit(event="interrupt", value=[getattr(i, "value", i) for i in update], next=pending_nodes(app, latest))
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
            cmd = Command(resume=reply) if pending == "interrupt" else None
        emit(event="done", state=info.last)
    except SystemExit as e:
        info.failed = True
        emit(event="error", message=str(e.code) if e.code else "exited")
    except BaseException as e:  # noqa: BLE001 - report everything to the UI
        info.failed = True
        emit(event="error", message=f"{type(e).__name__}: {e}", trace=traceback.format_exc())
    return "ended"


def retry(args, app, config, ctl, info, got):
    """Run again from a checkpoint of this process, with the module read afresh. Returns the app to use next."""
    for k, v in (got.get("env") or {}).items():
        os.environ[str(k)] = str(v)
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


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("module")
    ap.add_argument("--input", default="{}")
    ap.add_argument("--recursion-limit", type=int, default=25)
    ap.add_argument("--mock", action="store_true")
    ap.add_argument("--step", action="store_true", help="hold the run before every step")
    ap.add_argument("--serve", action="store_true", help="stay alive after the run and wait for `retry` commands")
    args = ap.parse_args()
    ctl = Control(args.step)

    try:
        if args.mock or os.environ.get("RELAY_MOCK_LLM"):
            install_mock_llm()
        elif os.environ.get("RELAY_OPENAI_RESPONSES") == "1":
            install_responses_api()
        mod = load_module(args.module)
        name, app = find_graph(mod)
        controls = supports_controls(app)
        emit(event="start", graph=name, controls=controls)
        config = {"recursion_limit": args.recursion_limit, "configurable": {"thread_id": "relay"}}
        callbacks = langfuse_callbacks()
        try:
            callbacks.append(make_tracer())
        except Exception as e:  # noqa: BLE001 - detail events are optional
            print(f"Run details are off: {type(e).__name__}: {e}", file=sys.stderr)
        if callbacks:
            config["callbacks"] = callbacks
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
        emit(event="error", message=f"{type(e).__name__}: {e}", trace=traceback.format_exc())
        return 1


if __name__ == "__main__":
    code = main()
    flush_langfuse()
    sys.exit(code)
