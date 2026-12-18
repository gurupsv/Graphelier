"""Relay runner: executes a LangGraph module and reports progress as JSON lines on stdout.

    python relay_runner.py MODULE.py --input '{"key": "value"}' [--recursion-limit 25] [--mock]

Events (one JSON object per line):
    {"event": "start", "graph": "app"}
    {"event": "update", "node": "ident", "update": {...}}
    {"event": "interrupt", "value": ...}        waits for ONE line on stdin: the reply (JSON or text)
    {"event": "breakpoint", "next": [...]}      waits for a line on stdin, then continues
    {"event": "done", "state": {...}}
    {"event": "error", "message": "...", "trace": "..."}

Everything the user's code prints goes to stderr, so stdout carries events only.
With --mock (or RELAY_MOCK_LLM=1) `init_chat_model` returns an offline fake model, so a workflow
can be exercised without API keys.
"""

import argparse
import importlib.util
import json
import os
import sys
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


def emit(**event):
    _out.write(json.dumps(event, default=_plain, ensure_ascii=False) + "\n")
    _out.flush()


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


def read_reply():
    line = sys.stdin.readline()
    if not line:
        return None
    line = line.rstrip("\n")
    try:
        return json.loads(line)
    except ValueError:
        return line


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("module")
    ap.add_argument("--input", default="{}")
    ap.add_argument("--recursion-limit", type=int, default=25)
    ap.add_argument("--mock", action="store_true")
    args = ap.parse_args()

    try:
        if args.mock or os.environ.get("RELAY_MOCK_LLM"):
            install_mock_llm()
        mod = load_module(args.module)
        name, app = find_graph(mod)
        emit(event="start", graph=name)
        config = {"recursion_limit": args.recursion_limit, "configurable": {"thread_id": "relay"}}
        cmd = json.loads(args.input)
        last_values = cmd if isinstance(cmd, dict) else {}
        from langgraph.types import Command

        while True:
            pending = None  # "interrupt" | "breakpoint"
            for mode, chunk in app.stream(cmd, config, stream_mode=["updates", "values"]):
                if mode == "values":
                    last_values = chunk
                    continue
                for node, update in chunk.items():
                    if node == "__interrupt__":
                        emit(event="interrupt", value=[getattr(i, "value", i) for i in update], next=pending_nodes(app, config))
                        pending = "interrupt"
                    else:
                        emit(event="update", node=node, update=update)
            if pending is None:
                try:
                    nxt = list(app.get_state(config).next)
                except Exception:
                    nxt = []
                if nxt:
                    emit(event="breakpoint", next=nxt)
                    pending = "breakpoint"
            if pending is None:
                break
            reply = read_reply()
            if reply is None:
                emit(event="error", message="the run was stopped while waiting for input")
                return 1
            cmd = Command(resume=reply) if pending == "interrupt" else None
        emit(event="done", state=last_values)
        return 0
    except SystemExit as e:
        emit(event="error", message=str(e.code) if e.code else "exited")
        return 1
    except BaseException as e:  # noqa: BLE001 - report everything to the UI
        emit(event="error", message=f"{type(e).__name__}: {e}", trace=traceback.format_exc())
        return 1


if __name__ == "__main__":
    sys.exit(main())
