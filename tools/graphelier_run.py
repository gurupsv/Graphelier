#!/usr/bin/env python3
"""Graphelier runtime: runs a workflow folder (graphelier.workflow.json + the files it refers to) with LangGraph.

    python runner/graphelier_run.py run      WORKFLOW [--input JSON | --input-file F] [--set key=value ...]
                                        [--mock] [--recursion-limit N] [--human fail|default|file:answers.json]
                                        [--output result.json] [--events events.jsonl] [--timeout SECONDS] [--quiet]
    python runner/graphelier_run.py validate WORKFLOW [--mock]
    python runner/graphelier_run.py graph    WORKFLOW [--format mermaid|json]

WORKFLOW is the definition file (graphelier.workflow.json); it is required. The runner parses it, builds the graph and runs it.

This file is copied into every exported project (runner/graphelier_run.py; runner/relay_run.py in a project made when Graphelier was called Relay) and needs only the standard library plus
`langgraph` / `langchain` (and the provider package of the models in use) to run. `validate` and `graph` need
nothing but Python. Graphelier itself is not needed.

The definition is data; the graph is built from it when the process starts, so editing a prompt or a tool file
takes effect on the next run. Nodes behave exactly like the Python Graphelier generates (src/nodegen.rs, src/export.rs):
tests/check_authoring.py runs both and compares them.

Environment (no value is hard coded here): every variable the workflow needs comes from the environment of the
process that starts this runner (in CI: `env:` / secrets of the job) and is handed to the workflow (its tools and
nodes read os.environ). That covers the variables listed in the definition's `env` table, the ones that name a
model ($LLM_MODEL ...), the API key of each provider in use, LLM_TIMEOUT / LLM_MAX_RETRIES / LLM_REASONING_EFFORT, LANGFUSE_*,
GRAPHLR_PROJECT_DIR (the folder the file tools work in; the current folder when unset), GRAPHLR_MOCK_LLM=1,
GRAPHLR_OPENAI_RESPONSES=1, GRAPHLR_LANGFUSE=0. The process environment wins; a non-secret value written in the
definition's `env` table is only a default for a variable that is not set. A listed secret that is not set, or a
model or key that is missing, stops `run` and `validate` before anything starts (except with --mock).

Exit codes: 0 done, 1 the workflow failed, 2 bad definition or usage, 3 a human answer is needed, 4 timed out.
Output: the final state as JSON on stdout (or --output), a log on stderr, a summary in $GITHUB_STEP_SUMMARY when set.
Everything the workflow's own code prints goes to stderr.
"""

import argparse
import ast
import builtins
import contextlib
import collections
import contextvars
import fnmatch
import json
import keyword
import os
import re
import sys
import threading
import time
import traceback
import uuid
from functools import lru_cache
from pathlib import Path

RUNTIME_VERSION = 66  # bump with every change of this file (and projectdir::RUNTIME in Graphelier when a definition needs it)
# The names of the files and formats, the ones that win first: Graphelier was called Relay, both are read (src/brand.rs).
FORMATS = ("graphelier-project", "relay-project")
SINGLE_FORMATS = ("graphelier-workflow", "relay-workflow")  # a workflow saved as one file (project.rs), e.g. a subgraph's child
MANIFESTS = ("graphelier.workflow.json", "relay.workflow.json")
DEFAULT_MODEL = "$LLM_MODEL|anthropic:claude-sonnet-5-5"
ROUTER_TEMPERATURE_VAR = "LLM_ROUTER_TEMPERATURE"  # nodegen::ROUTER_TEMPERATURE_VAR
MESSAGES_TYPE = "Annotated[list[AnyMessage], add_messages]"
CLEARED_PLACEHOLDER = "[earlier tool output cleared to save context; run the command again if you need it]"

EXIT_FAILED, EXIT_BAD, EXIT_HUMAN, EXIT_TIMEOUT = 1, 2, 3, 4


def alias_env(env):
    """Give each `RELAY_X` / `GRAPHLR_X` variable of `env` its other name too, so that code which knows only one of them works.
    The new name (GRAPHLR_) wins, unless it is empty and the old one is not (brand::lookup). Returns `env`."""
    for name in [k for k in env if k.startswith(("RELAY_", "GRAPHLR_"))]:
        rest = name.split("_", 1)[1]
        value = env.get("GRAPHLR_" + rest) or env.get("RELAY_" + rest) or ""
        env["GRAPHLR_" + rest] = env["RELAY_" + rest] = value
    return env


alias_env(os.environ)  # on import: graphelier_runner.py and runner/graph.py never reach main()

# Keep the real stdout for the result; anything the workflow prints goes to stderr.
_out = sys.stdout
if __name__ == "__main__":
    _out = os.fdopen(os.dup(1), "w", buffering=1, encoding="utf-8")
    sys.stdout = sys.stderr


class DefinitionError(Exception):
    """The definition (or a file it refers to) can't be used."""


# ================================================================================================
# The definition
# ================================================================================================

# What a node setting is when the definition leaves it out (src/model.rs NodeCfg::default + project.rs cfg_from;
# `graphelier_run.py defaults` prints this and a Rust test compares it).
CFG_DEFAULTS = {
    "model": "",
    "system_prompt": "",
    "shared_prompt": True,
    "prompt": "{state.input}",
    "temperature": None,
    "reasoning": "",
    "tools": [],
    "output_key": "",
    "use_history": False,
    "resume": False,
    "context_keys": [],
    "keep_tool_results": 0,
    "clear_after": 0,
    "answer_fields": [],
    "summarize_after": 0,
    "summarize_keep": 0,
    "keep_history": 0,
    "keep_history_tokens": 0,
    "code": "",
    "updates": [],
    "llm_router": False,
    "router_model": "",
    "router_prompt": "Pick the best route for this input:\n{state.input}",
    "router_instruction": "",
    "router_structured": False,
    "router_multi": False,
    "router_send": "",
    "map_payload": "",
    "goto_code": False,
    "map_over": "",
    "map_as": "item",
    "handoffs": [],
    "subagents": [],
    "ask_description": "",
    "fallback_models": [],
    "pii_types": [],
    "pii_strategy": "",
    "block_pattern": "",
    "approve_tools": [],
    "max_model_calls": 0,
    "max_tool_calls": 0,
    "llm_timeout": 0,
    "llm_max_retries": None,
    "max_tokens": 0,
    "top_p": None,
    "tool_choice": "",
    "parallel_tool_calls": None,
    "model_args": "",
    "seed": None,
    "question": "Please review and reply.",
    "answer_key": "",
    "subgraph": "",  # a project folder, relative to this one (model::NodeCfg::subgraph)
    "subgraph_inputs": [],  # [(its key, this workflow's key)]
    "subgraph_outputs": [],  # [(this workflow's key, its key)]
    "retry": 0,
    "retry_initial": 0.0,
    "retry_backoff": 0.0,
    "retry_max_interval": 0.0,
    "retry_no_jitter": False,
    "retry_on": [],
    "cache": False,
    "cache_ttl": 0,
    "defer": False,
    "code_async": False,
    "timeout": 0.0,
    "on_error": "",
    "error_key": "",
    "pause_before": False,
    "pause_after": False,
    "notes": "",
}
SETTINGS_DEFAULTS = {"checkpointer": False, "recursion_limit": 25, "max_concurrency": 0, "description": "", "default_model": DEFAULT_MODEL, "tool_source": "embed", "shared_prompt_file": "", "shared_prompt": ""}
REASONING_LEVELS = ("none", "minimal", "low", "medium", "high", "xhigh", "max")  # model.rs REASONING_LEVELS
TEXT_FIELDS = ("system_prompt", "prompt", "router_prompt", "question", "notes", "code")
KINDS = ("start", "conditional", "merge", "end", "agent", "tool", "update_state", "human", "subgraph", "model", "tool_node")
KIND_LABELS = {"start": "Start", "conditional": "Conditional", "merge": "Merge", "end": "End", "agent": "AI agent", "tool": "Tool", "update_state": "Update state", "human": "Human input", "subgraph": "Subgraph", "model": "Model", "tool_node": "Tool node"}
PY_RESERVED = {"state", "print", "tool", "app", "graph"}
SECRET_ENV_WORDS = ("password", "passwd", "secret", "token", "apikey", "privatekey", "credential", "authorization", "accesskey", "cookie")


class Node:
    def __init__(self, ident, kind, name, rules, cfg, origins):
        self.ident, self.kind, self.name, self.rules, self.cfg, self.origins = ident, kind, name, rules, cfg, origins

    def inputs(self):
        return 0 if self.kind == "start" else 2 if self.kind == "merge" else 1

    def outputs(self):
        if self.kind == "end":
            return 0
        return len(self.rules) if self.kind == "conditional" or commands(self) else 1


class Edge:
    def __init__(self, src, port, dst, to_port, kind):
        self.src, self.port, self.dst, self.to_port, self.kind = src, port, dst, to_port, kind


class Tool:
    def __init__(self, name, description, params, returns, code, origin, library=None, arg_docs=(), reads_state=False, errors_to_model=False, is_async=False, writes="", artifact=False, models=""):
        self.name, self.description, self.params, self.returns, self.code, self.origin = name, description, params, returns, code, origin
        self.library = library  # {"library": id, "version": n, "hash": ..} when the tool came from a Graphelier tool library
        self.arg_docs = [(n, doc) for n, doc in arg_docs if n.strip() and doc.strip()]  # what the model is told per parameter
        self.reads_state = reads_state  # the body gets `state`, a copy of the workflow state (model::ToolDef)
        self.errors_to_model = errors_to_model  # an exception is returned to the model as text
        self.is_async = is_async  # the body is a coroutine (async def); _sync_also gives it a synchronous entry
        self.writes = list(dict.fromkeys(k.strip() for k in writes.split(",") if k.strip()))  # state keys _write_state may set
        self.artifact = artifact  # the body returns (content, artifact)
        self.models = models  # classes its parameters are typed with, defined before the function


class Defn:
    def __init__(self):
        self.name = "Untitled workflow"
        self.base = Path(".")
        self.runtime = 1
        self.settings = dict(SETTINGS_DEFAULTS)
        self.env = []  # [{"name", "value", "secret"}]
        self.mcp_servers = []  # mcp.rs: [{"name", "transport", "command", "args", "env", "url", "headers": {..}, "tools"}]
        self.state = []  # [(name, type)]
        self.tools = []
        self.nodes = []
        self.edges = []
        self.warnings = []

    def node(self, ident):
        return next((n for n in self.nodes if n.ident == ident), None)

    def model_of(self, own):
        return (self.settings["default_model"] if not own.strip() else own).strip()


class Text(str):
    """A text field; `origin` is the file it came from (None when it was written in the definition)."""

    origin = None


def normalise(text):
    t = text.replace("\r\n", "\n")
    return t[:-1] if t.endswith("\n") else t


def check_path(p):
    bad = (not p) or p.startswith("/") or "\\" in p or ":" in p or any(s in ("", ".", "..") for s in p.split("/"))
    if bad:
        raise DefinitionError(f"“{p}” is not a path inside the project folder")


REF_DIRS = ("prompts", "notes", "nodes", "tools")


def check_ref(p):
    """A file a text field may refer to: Graphelier's own text folders only, nothing hidden, no key files."""
    check_path(p)
    parts = p.split("/")
    base = parts[-1].lower()
    secret = base.startswith(("id_rsa", "id_ed25519")) or base.endswith((".pem", ".key"))
    place = p == "description.md" or (len(parts) >= 2 and parts[0] in REF_DIRS)
    if not place or any(s.startswith(".") for s in parts) or secret:
        raise DefinitionError(f"“{p}” can't be used as a text file: only files under prompts/, notes/, nodes/ and tools/ (and description.md) can")


def own_meta(meta, key):
    """What generated code notes for the run log; modules exported under the old name use the old key."""
    return (meta or {}).get("graphelier_" + key) or (meta or {}).get("relay_" + key)


def manifest_in(folder):
    """The definition file of a project folder; the name of a missing one is the new one."""
    return next((folder / m for m in MANIFESTS if (folder / m).is_file()), folder / MANIFESTS[0])


def load_definition(arg):
    """Parse the definition file `arg` (its project folder is accepted too) and the files it refers to."""
    manifest = Path(arg)
    if manifest.is_dir():
        manifest = manifest_in(manifest)
    if not manifest.is_file():
        raise DefinitionError(f"the workflow file {manifest} does not exist")
    base = manifest.parent.resolve()
    d = Defn()
    d.base = base
    d.file = manifest.resolve()

    def read(rel, what):
        try:
            check_ref(rel)
        except DefinitionError as e:
            raise DefinitionError(f"{what}: {e}") from None
        p = base / rel
        if not p.exists():
            raise DefinitionError(f"{what}: the file {rel} does not exist")
        real = p.resolve()
        if base not in real.parents:
            raise DefinitionError(f"{what}: {rel} leads outside the project folder")
        t = Text(normalise(real.read_text(encoding="utf-8")))
        t.origin = rel
        return t

    def text(v, what, default=""):
        if v is None:
            return Text(default)
        if isinstance(v, str):
            return Text(v)
        if isinstance(v, dict) and isinstance(v.get("file"), str):
            return read(v["file"], what)
        raise DefinitionError(f"{what} must be text or {{\"file\": \"…\"}}")

    try:
        v = json.loads(manifest.read_text(encoding="utf-8"))
    except (OSError, ValueError) as e:
        raise DefinitionError(f"{manifest.name} is not valid JSON ({e})") from None
    if not isinstance(v, dict) or v.get("format") not in FORMATS + SINGLE_FORMATS:
        raise DefinitionError(f"{manifest.name} is not a Graphelier project (expected \"format\": \"{FORMATS[0]}\")")
    ids = {}  # a single-file workflow's edges name nodes by id
    if v.get("format") in SINGLE_FORMATS:
        ids = {n.get("id"): str(n.get("ident", "")) for n in v.get("nodes") or [] if isinstance(n, dict)}
    version = v.get("version", 0)
    if not isinstance(version, int) or version < 1 or version > 2:
        raise DefinitionError(f"unsupported project version {version}")
    d.runtime = v.get("runtime", 1)
    if not isinstance(d.runtime, int) or d.runtime > RUNTIME_VERSION:
        raise DefinitionError(f"this project needs runtime {d.runtime}, this runner is runtime {RUNTIME_VERSION}: update the runner (Graphelier: Export > Save and update runner)")
    d.name = v.get("name") or d.name

    s = v.get("settings") or {}
    d.settings["checkpointer"] = s.get("checkpointer") is True
    d.settings["recursion_limit"] = max(1, min(10000, int(s.get("recursion_limit", SETTINGS_DEFAULTS["recursion_limit"]) or 1)))
    d.settings["max_concurrency"] = max(0, min(10000, int(s.get("max_concurrency") or 0)))
    d.settings["description"] = text(s.get("description"), "settings.description")
    if isinstance(s.get("shared_prompt_file"), str):
        d.settings["shared_prompt_file"] = s["shared_prompt_file"]
    d.settings["shared_prompt"] = str(text(s.get("shared_prompt"), "settings.shared_prompt"))
    if isinstance(s.get("default_model"), str):
        d.settings["default_model"] = s["default_model"]
    if s.get("tool_source") in ("embed", "package"):
        d.settings["tool_source"] = s["tool_source"]
    d.env = [{"name": str(e.get("name", "")), "value": str(e.get("value", "")), "secret": e.get("secret") is True} for e in v.get("env") or [] if isinstance(e, dict)]
    strs = lambda x: [str(s) for s in x or [] if isinstance(s, str)]  # noqa: E731
    d.mcp_servers = [
        {
            "name": str(m.get("name", "")),
            "transport": str(m.get("transport") or "stdio"),
            "command": str(m.get("command", "")),
            "args": strs(m.get("args")),
            "env": strs(m.get("env")),
            "url": str(m.get("url", "")),
            "headers": {str(h.get("name", "")): str(h.get("value", "")) for h in m.get("headers") or [] if isinstance(h, dict)},
            "tools": strs(m.get("tools")),
            **{k: m.get(k) is True for k in ("keep_session", "resources", "prompts")},
        }
        for m in v.get("mcp_servers") or []
        if isinstance(m, dict)
    ]
    st = v.get("state")
    if isinstance(st, dict):
        d.state = [(k, t if isinstance(t, str) else "") for k, t in st.items() if k]
    elif isinstance(st, list):
        d.state = [(f.get("name", ""), f.get("type", "")) for f in st if isinstance(f, dict) and f.get("name")]

    for i, t in enumerate(v.get("tools") or []):
        name = str(t.get("name", "")).strip()
        if not name:
            raise DefinitionError(f"tool #{i + 1} has no \"name\"")
        code = text(t.get("code"), f"tool “{name}” code")
        lib = t.get("origin")
        lib = lib if isinstance(lib, dict) and isinstance(lib.get("library"), str) else None
        docs = [(str(a.get("name", "")), str(a.get("description", ""))) for a in (t.get("arg_docs") or []) if isinstance(a, dict)]
        d.tools.append(
            Tool(
                name, text(t.get("description"), f"tool “{name}” description"), str(t.get("params", "")), str(t.get("returns", "")), code, code.origin, lib,
                docs, t.get("reads_state") is True, t.get("errors_to_model") is True, t.get("async") is True,
                str(t.get("writes") or ""), t.get("artifact") is True, str(t.get("models") or ""),
            )
        )

    for i, n in enumerate(v.get("nodes") or []):
        ident = str(n.get("ident", ""))
        if not ident.strip():
            raise DefinitionError(f"node #{i + 1} has no \"ident\"")
        if d.node(ident):
            raise DefinitionError(f"two nodes are named “{ident}”")
        kind = n.get("kind")
        if kind not in KINDS:
            raise DefinitionError(f"node “{ident}”: unknown kind “{kind}”")
        rules = [(str(r.get("name", "")), r.get("expr") if isinstance(r.get("expr"), str) else None) for r in n.get("rules") or []]
        cfg, origins = dict(CFG_DEFAULTS), {}
        for k, x in (n.get("cfg") or {}).items():
            if k not in CFG_DEFAULTS:
                d.warnings.append(f"node “{ident}”: unknown setting “{k}” ignored")
            elif k in TEXT_FIELDS:
                t = text(x, f"node “{ident}” {k}")
                cfg[k], origins[k] = str(t), t.origin
            elif k == "shared_prompt":
                cfg[k] = x is not False
            elif k in ("temperature", "top_p"):
                cfg[k] = float(x) if isinstance(x, (int, float)) and not isinstance(x, bool) else None
            elif k == "parallel_tool_calls":
                cfg[k] = x if isinstance(x, bool) else None
            elif k in ("llm_max_retries", "seed"):
                cfg[k] = max(0, int(x)) if isinstance(x, (int, float)) and not isinstance(x, bool) else None
            elif k == "llm_timeout":
                cfg[k] = max(0.0, min(86400.0, float(x))) if isinstance(x, (int, float)) and not isinstance(x, bool) else 0
            elif k == "reasoning":
                if x in REASONING_LEVELS or x == "":
                    cfg[k] = x
                else:
                    d.warnings.append(f"node “{ident}”: reasoning effort “{x}” is not one of {', '.join(REASONING_LEVELS)}; the environment's is used")
            elif k in ("keep_tool_results", "clear_after", "retry", "summarize_after", "summarize_keep", "keep_history", "keep_history_tokens", "max_model_calls", "max_tool_calls", "max_tokens"):
                lo, hi = {
                    "keep_tool_results": (0, 200),
                    "clear_after": (0, 1000000),
                    "retry": (0, 50),
                    "summarize_after": (0, 10000000),
                    "summarize_keep": (0, 10000),
                    "keep_history": (0, 10000),
                    "keep_history_tokens": (0, 10000000),
                    "max_model_calls": (0, 100000),
                    "max_tool_calls": (0, 100000),
                    "max_tokens": (0, 10000000),
                }[k]
                cfg[k] = max(lo, min(hi, int(x))) if isinstance(x, (int, float)) and not isinstance(x, bool) else CFG_DEFAULTS[k]
            elif k in ("retry_initial", "retry_backoff", "retry_max_interval", "timeout"):
                hi = {"retry_initial": 3600.0, "retry_backoff": 100.0, "retry_max_interval": 86400.0, "timeout": 86400.0}[k]
                cfg[k] = max(0.0, min(hi, float(x))) if isinstance(x, (int, float)) and not isinstance(x, bool) else 0.0
            elif k == "cache_ttl":
                cfg[k] = max(0, min(31536000, int(x))) if isinstance(x, (int, float)) and not isinstance(x, bool) else 0
            elif k in ("use_history", "resume", "llm_router", "pause_before", "pause_after", "router_structured", "router_multi", "goto_code", "retry_no_jitter", "cache", "defer", "code_async"):
                cfg[k] = x is True
            elif k in ("tools", "context_keys", "handoffs", "subagents", "fallback_models", "approve_tools", "retry_on", "pii_types"):
                cfg[k] = [str(y) for y in x] if isinstance(x, list) else []
            elif k == "answer_fields":
                cfg[k] = [(str(f.get("name", "")), str(f.get("type", "")), str(f.get("description", ""))) for f in x if isinstance(f, dict)] if isinstance(x, list) else []
            elif k == "updates":
                cfg[k] = [(str(u.get("key", "")), str(u.get("expr", ""))) for u in x if isinstance(u, dict)] if isinstance(x, list) else []
            elif k in ("subgraph_inputs", "subgraph_outputs"):  # project.rs pairs: {"subgraph", "from"} / {"into", "subgraph"}
                a, b = ("subgraph", "from") if k == "subgraph_inputs" else ("into", "subgraph")
                cfg[k] = [(str(u.get(a, "")), str(u.get(b, ""))) for u in x if isinstance(u, dict)] if isinstance(x, list) else []
            else:
                cfg[k] = x if isinstance(x, str) else CFG_DEFAULTS[k]
        d.nodes.append(Node(ident, kind, n.get("name") or ident, rules, cfg, origins))

    for i, e in enumerate(v.get("edges") or []):
        a, b = str(ids.get(e.get("from"), e.get("from", ""))), str(ids.get(e.get("to"), e.get("to", "")))
        src, dst = d.node(a), d.node(b)
        if src is None or dst is None:
            raise DefinitionError(f"edge #{i + 1} ({a} -> {b}): there is no node named “{a if src is None else b}”")
        kind = e.get("kind", "static")
        if kind not in ("static", "join", "dynamic"):
            raise DefinitionError(f"edge #{i + 1} ({a} -> {b}): unknown kind “{kind}”")
        port, to_port = max(0, int(e.get("port", 0) or 0)), max(0, int(e.get("to_port", 0) or 0))
        if port >= src.outputs() or to_port >= dst.inputs():
            d.warnings.append(f"edge #{i + 1} ({a} -> {b}) uses a port the node does not have and was skipped")
            continue
        d.edges.append(Edge(src, port, dst, to_port, kind))
    return d


# ---- state schema (src/model.rs: state_refs, all_state_fields, infer_type, default_input_json) ----

_STATE_REF = re.compile(r"(?<![\w.])state\.(?!get\()(\w+)")
# the same with the key of `state.get("key")`
_STATE_KEY = re.compile(r"(?<![\w.])state\.(?:get\(\s*([\"'])([A-Za-z_][A-Za-z0-9_]*)\1|(?!get\()(\w+))")


def state_refs(text):
    keys = []
    for _, got, k in _STATE_KEY.findall(text or ""):
        k = got or k
        if k not in keys:
            keys.append(k)
    return keys


def is_arithmetic(expr):
    e = expr.strip()
    return not e.startswith(('"', "'")) and any(c.isdigit() for c in e) and any(c in e for c in "+-*/%")


def infer_type(expr):
    e = expr.strip()
    if e.startswith(('"', "'")):
        return "str"
    if e.startswith("["):
        return "list"
    if e.startswith("{"):
        return "dict"
    if e in ("True", "False"):
        return "bool"
    try:
        int(e)
        return "int"
    except ValueError:
        pass
    try:
        float(e)
        return "float"
    except ValueError:
        pass
    return "int" if is_arithmetic(e) else "str"


def all_state_fields(d):
    """Every state key with its type: the declared schema, then keys that nodes read or write."""
    fields = list(d.state)

    def add(k, t):
        k = k.strip()
        if k and not any(f == k for f, _ in fields):
            fields.append((k, "RemainingSteps" if k == "remaining_steps" else t))

    for n in d.nodes:  # a map router's list and item first (model::Graph::all_state_fields)
        if maps(n):
            add(n.cfg["map_over"], "list")
            add(n.cfg["map_as"], "str")
    for n in d.nodes:
        if sends_tasks(n):
            add(n.cfg["router_send"], "str")
    for n in d.nodes:
        if n.kind in ("agent", "tool_node"):
            for k in tool_write_keys(d, n):
                add(k, "str")
    for n in d.nodes:
        if not n.cfg["llm_router"]:
            for _, expr in n.rules:
                for k in state_refs(expr or ""):
                    add(k, "str")
        c = n.cfg
        if n.kind == "agent" and is_helper(d, n):  # writes nothing; what its prompts read is still state
            for text in (c["prompt"], c["system_prompt"]):
                for k in state_refs(text):
                    add(k, "str")
            for k in c["context_keys"]:
                add(k, "str")
        elif n.kind == "agent":
            add(c["output_key"], "dict" if c["answer_fields"] else "str")  # model::Graph::all_state_fields
            for text in (c["prompt"], c["system_prompt"]):
                for k in state_refs(text):
                    add(k, "str")
            for k in c["context_keys"]:
                add(k, "str")
            if c["use_history"]:
                add("messages", MESSAGES_TYPE)
            if c["resume"]:
                add(conversation_key(n.ident), "list")
        elif n.kind == "model":
            add(c["output_key"], "str")
            for text in (c["prompt"], c["system_prompt"]):
                for k in state_refs(text):
                    add(k, "str")
            add("messages", MESSAGES_TYPE)
        elif n.kind == "tool_node":
            add("messages", MESSAGES_TYPE)
        elif n.kind == "human":
            add(c["answer_key"], "str")
            for k in state_refs(c["question"]):
                add(k, "str")
        elif n.kind == "update_state":
            for k, e in c["updates"]:
                numeric = "int" if is_arithmetic(e) else "str"
                for r in state_refs(e):
                    add(r, numeric)
                add(k, infer_type(e))
        elif n.kind == "conditional" and c["llm_router"]:
            for k in state_refs(c["router_prompt"]):
                add(k, "str")
        elif n.kind == "subgraph":
            for _, k in c["subgraph_inputs"]:
                add(k, "str")
            for k, _ in c["subgraph_outputs"]:
                add(k, "str")
        if c["on_error"].strip() and n.kind not in ("start", "end", "conditional"):
            add(error_key_of(c), "str")
    return fields


def base_type(t):
    """model::base_type: `Annotated[int, operator.add]` -> `int`, anything else as is."""
    t = t.strip()
    if not (t.startswith("Annotated[") and t.endswith("]")):
        return t
    inner, depth = t[len("Annotated["):-1], 0
    for i, c in enumerate(inner):
        if c in "[(":
            depth += 1
        elif c in "])":
            depth -= 1
        elif c == "," and depth == 0:
            return inner[:i].strip()
    return inner.strip()


def has_reducer(t):
    """model::has_reducer: the type is `Annotated[type, reducer]`."""
    t = t.strip()
    return t.startswith("Annotated[") and base_type(t) != t[len("Annotated["):].rstrip("]").strip()


def default_input(d):
    out = {}
    for k, t in all_state_fields(d):
        if t == "RemainingSteps":  # LangGraph fills it in
            continue
        t = base_type(t)  # `Annotated[int, operator.add]` starts at 0 like `int`
        if "list" in t or "List" in t or "Sequence" in t:
            out[k] = []
        elif "dict" in t or "Dict" in t:
            out[k] = {}
        elif t.startswith(("int", "float")):
            out[k] = 0
        elif t.startswith("bool"):
            out[k] = False
        else:
            out[k] = ""
    return out


# ================================================================================================
# Text of generated code (src/nodegen.rs, src/export.rs) – the user's own code is compiled from its files
# ================================================================================================


def conversation_key(ident):
    """State key that holds an agent's own conversation when `resume` is on (model::conversation_key)."""
    return f"{ident}_conversation"


def py_expr(expr):
    """`state.priority == "high"` -> `state["priority"] == "high"`; `status(..)` -> `_status(..)`"""
    return _STATUS_CALL.sub("_status(", _STATE_REF.sub(lambda m: f'state["{m.group(1)}"]', expr))


_STATUS_CALL = re.compile(r"(?<![\w.])status\(")


def _route(reply, routes, router="") -> str:
    """The route an LLM router's reply names; the last route, with a note on stderr, when it names none or several."""
    text = str(reply or "").strip()
    names = [str(name) for name, _ in routes]
    lower = [name.lower() for name in names]

    def bare(s):
        return s.strip().strip("*`'\".:;!,()[]#> ").strip().lower()

    for candidate in (bare(text), bare(text.splitlines()[0]) if text else ""):
        if candidate in lower:
            return names[lower.index(candidate)]
    found = [names[i] for i, name in enumerate(lower) if re.search(r"(?<![\w-])" + re.escape(name) + r"(?![\w-])", text.lower())]
    if len(found) == 1:
        return found[0]
    import sys

    why = "names several routes (" + ", ".join(found) + ")" if found else "names no route"
    print(f"{router or 'router'}: the model's reply {text[:200]!r} {why}; taking the last route {names[-1]!r}", file=sys.stderr)
    return names[-1]


def _env_temperature(name: str) -> dict:
    """`temperature=` from the environment variable `name`; nothing when it is unset (the provider's default)."""
    value = os.environ.get(name, "").strip()
    if not value:
        return {}
    try:
        return {"temperature": float(value)}
    except ValueError:
        raise ValueError(f"{name} must be a number, got {value!r}") from None


def _cache_key(workflow: bytes = b""):
    """The key of a cached node: its input and the `workflow` (this file, when not given). LangGraph's own key has only names
    and the input, and a cached result includes where the run goes next: with a CACHE_URL that outlives the process, a
    workflow that was edited, or another one, would get results that are not its own."""
    import hashlib

    from langgraph.types import CachePolicy

    if not workflow:
        try:
            with open(__file__, "rb") as f:
                workflow = f.read()
        except (NameError, OSError):  # not run from a file
            workflow = __name__.encode()
    version, of_input = hashlib.sha256(workflow).digest(), CachePolicy().key_func

    def key(*args, **kwargs):
        made = of_input(*args, **kwargs)
        return version + (made.encode() if isinstance(made, str) else made)

    return key


def _node_cache():
    """Where cached node results are kept, from CACHE_URL: in memory (unset or "memory"), sqlite:PATH (or a path ending
    in .db) or redis://.... A durable one also serves later runs of the same workflow (`_cache_key`)."""
    url = os.environ.get("CACHE_URL", "").strip()
    if url in ("", "memory"):
        from langgraph.cache.memory import InMemoryCache

        return InMemoryCache()
    if url.startswith("sqlite:") or url.endswith((".db", ".sqlite", ".sqlite3")):
        try:
            from langgraph.cache.sqlite import SqliteCache
        except ImportError:
            raise ImportError("CACHE_URL names a SQLite file: pip install langgraph-checkpoint-sqlite") from None
        path = url[len("sqlite:"):] if url.startswith("sqlite:") else url
        return SqliteCache(path=path[2:] if path.startswith("//") else path)
    if url.startswith(("redis://", "rediss://")):
        try:
            from langgraph.cache.redis import RedisCache
            from redis import Redis
        except ImportError:
            raise ImportError("CACHE_URL names a Redis server: pip install redis") from None
        return RedisCache(Redis.from_url(url))
    scheme = url.split("://")[0] + "://..." if "://" in url else "a value"
    raise ValueError(f"CACHE_URL must be memory, sqlite:PATH (or a path ending in .db) or redis://..., got {scheme}")


def _checkpointer(needed: bool):
    """The graph's checkpointer, from CHECKPOINT_URL: memory, sqlite:PATH (or a path ending in .db) or postgresql://...
    Unset: an in-memory one when the graph needs it (human input, breakpoints, or asked for), else none."""
    url = os.environ.get("CHECKPOINT_URL", "").strip()
    if url == "memory" or (not url and needed):
        from langgraph.checkpoint.memory import InMemorySaver

        return InMemorySaver()
    if not url:
        return None
    if url.startswith("sqlite:") or url.endswith((".db", ".sqlite", ".sqlite3")):
        try:
            import sqlite3

            from langgraph.checkpoint.sqlite import SqliteSaver
        except ImportError:
            raise ImportError("CHECKPOINT_URL names a SQLite file: pip install langgraph-checkpoint-sqlite") from None
        path = url[len("sqlite:"):] if url.startswith("sqlite:") else url
        path = path[2:] if path.startswith("//") else path
        return SqliteSaver(sqlite3.connect(path, check_same_thread=False))
    if url.startswith(("postgres://", "postgresql://")):
        try:
            from langgraph.checkpoint.postgres import PostgresSaver
            from psycopg import Connection
            from psycopg.rows import dict_row
        except ImportError:
            raise ImportError("CHECKPOINT_URL names a Postgres database: pip install langgraph-checkpoint-postgres psycopg[binary]") from None
        saver = PostgresSaver(Connection.connect(url, autocommit=True, prepare_threshold=0, row_factory=dict_row))
        saver.setup()
        return saver
    scheme = url.split("://")[0] + "://..." if "://" in url else "a value"
    raise ValueError(f"CHECKPOINT_URL must be memory, sqlite:PATH (or a path ending in .db) or postgresql://..., got {scheme}")


def durable_checkpoints():
    """Whether CHECKPOINT_URL names a store that outlives this process (a stopped run can be resumed later)."""
    return os.environ.get("CHECKPOINT_URL", "").strip() not in ("", "memory")


def _status(text) -> str:
    """The value of the first `STATUS: x` or `VERDICT: x` line of a report, in lower case ("" when there is none).

    Lets a router rule compare exactly (`status(state.test_report) == "pass"` never matches `pass_needs_seam`)
    instead of asking a model. Markdown around the label (`**STATUS:** pass`, `# Verdict: approve`) is ignored.
    """
    for line in str(text or "").splitlines():
        m = re.match(r"[\s#>*`]*(?:status|verdict)[\s*`]*:[\s*`]*([\w-]+)", line, re.I)
        if m:
            return m.group(1).lower()
    return ""



def model_var(spec):
    """`$VAR` / `$VAR|fallback` -> (var, fallback or None); None for a literal model name."""
    s = spec.strip()
    if not s.startswith("$"):
        return None
    var, _, fb = s[1:].partition("|")
    var, fb = var.strip(), fb.strip()
    return (var, fb or None) if re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", var) else None


def resolve_model(spec):
    mv = model_var(spec)
    if mv is None:
        return spec.strip()
    var, fb = mv
    if fb is None:
        if var not in os.environ:
            raise RuntimeError(f"environment variable {var} is not set: it names the model (set it, or write the model as ${var}|provider:model to have a fallback)")
        return os.environ[var]
    return os.environ.get(var, fb)


def body_text(code, fallback):
    code = code.rstrip()
    if not code.strip():
        code = fallback
    return "\n".join(("    " + ln) if ln.strip() else "" for ln in code.split("\n"))


class Unit:
    """Python source built from the definition, with where its user-written lines really are."""

    def __init__(self, src, label, origin=None, body_line=None, base=None):
        self.src, self.label, self.origin, self.body_line, self.base = src, label, origin, body_line, base  # body_line: 1-based line of the first body line

    def compile(self):
        filename = str(self.base / self.origin) if self.origin and self.base else self.origin or f"<{self.label}>"
        try:
            tree = ast.parse(self.src, filename)
        except SyntaxError as e:
            line = (e.lineno or 1) - (self.body_line - 1 if self.body_line else 0)
            where = f"{self.origin}, line {line}" if self.origin and self.body_line and line >= 1 else self.label
            raise DefinitionError(f"{where}: {e.msg}") from None
        if self.body_line and self.origin:
            shift = self.body_line - 1
            for fn in tree.body:
                if isinstance(fn, (ast.FunctionDef, ast.AsyncFunctionDef)):
                    for st in fn.body[1:]:
                        ast.increment_lineno(st, -shift)
        return compile(tree, filename, "exec")


def tool_unit(t, base=None):
    # the docstring is replaced by the real description after exec (no quoting problems); a tool that reads the state
    # starts with `state = _state()` (nodegen::tool_def), one line more before the user's first line
    head = f"{'async ' if t.is_async else ''}def {t.name}({t.params.strip()}) -> {t.returns.strip() or 'str'}:\n    \"\"\".\"\"\"\n"
    if t.reads_state:
        head += "    state = _state()  # a copy of the workflow state\n"
    first = 4 if t.reads_state else 3
    return Unit(head + body_text(t.code, 'return ""'), f"tool {t.name}", t.origin, first if t.origin else None, base)


def param_names(params):
    """The names of a plain parameter list (toolparams::parse in Graphelier), or None for *args, **kwargs, / or *."""
    try:
        a = ast.parse(f"def f({params}): pass").body[0].args
    except SyntaxError:
        return None
    if a.vararg or a.kwarg or a.posonlyargs or a.kwonlyargs:
        return None
    return [x.arg for x in a.args]


def tool_option_problems(t):
    """model::ToolDef::option_problems, same texts."""
    out = []
    names = param_names(t.params)
    for n, _ in t.arg_docs:
        n = n.strip()
        if names is None:
            msg = f"Tool “{t.name}”: parameter descriptions need a plain parameter list (no *args, **kwargs, / or *)"
        elif n not in names:
            msg = f"Tool “{t.name}”: describes “{n}”, which is not one of its parameters"
        else:
            continue
        if not out or out[-1] != msg:
            out.append(msg)
    if t.reads_state and names is not None and "state" in names:
        out.append(f"Tool “{t.name}”: reads the workflow state, so a parameter cannot be named “state”")
    for k in t.writes:
        if not is_py_ident(k):
            out.append(f"Tool “{t.name}”: writes “{k}”, which is not a valid Python name")
        elif k == "messages":
            out.append(f"Tool “{t.name}”: cannot write “messages”, the node that runs it does")
    return out


def tool_node_unit(n, base=None):
    head = f"{'async ' if n.cfg['code_async'] else ''}def {n.ident}(state) -> dict:\n    \"\"\".\"\"\"\n"
    return Unit(head + body_text(n.cfg["code"], "return {}"), f"node {n.ident}", n.origins.get("code"), 3 if n.origins.get("code") else None, base)


def router_unit(n):
    s = f"def {n.ident}(state) -> str:\n    \"\"\".\"\"\"\n"
    last = len(n.rules) - 1
    for i, (name, expr) in enumerate(n.rules):
        if expr is not None and i != last:
            s += f"    if {py_expr(expr)}:\n        return {json.dumps(name)}\n"
        else:
            s += f"    return {json.dumps(name)}\n"
    if not n.rules:
        s += '    return ""\n'
    return Unit(s, f"router {n.ident}")


def update_unit(n, gotos=None):
    """An Update-state node; with `gotos` (one list of destinations per branch: nodegen::node_def_in) it picks its next
    node by its branch rules and returns Command(update=.., goto=..)."""
    items = [f"{json.dumps(k.strip())}: {py_expr(e) if e.strip() else 'None'}" for k, e in n.cfg["updates"] if k.strip()]
    if not commands(n):
        return Unit(f"def {n.ident}(state) -> dict:\n    \"\"\".\"\"\"\n    return {{{', '.join(items)}}}\n", f"node {n.ident}")
    gotos = gotos or [[] for _ in n.rules]
    s = f"def {n.ident}(state):\n    \"\"\".\"\"\"\n    from langgraph.types import Command\n\n    update = {{{', '.join(items)}}}\n"
    last = len(n.rules) - 1
    for i, (_, expr) in enumerate(n.rules):
        goto = json.dumps(gotos[i][0] if len(gotos[i]) == 1 else gotos[i])
        if expr is not None and i != last:
            s += f"    if {py_expr(expr)}:\n        return Command(update=update, goto={goto})\n"
        else:
            s += f"    return Command(update=update, goto={goto})\n"
    return Unit(s, f"node {n.ident}")


def units(d):
    """Every piece of user code of the definition, for validation (and the nodes that run use the same ones)."""
    out = [tool_unit(t, d.base) for t in d.tools]
    for n in d.nodes:
        if n.kind == "tool":
            out.append(tool_node_unit(n, d.base))
        elif n.kind == "update_state":
            out.append(update_unit(n))
        elif n.kind == "conditional" and not (n.cfg["llm_router"] and n.rules) and not maps(n):
            out.append(router_unit(n))
    return out


# ---- the generated helpers ----

def _fmt(template, state):
    """Fill {state.key} placeholders from the graph state."""
    return re.sub(r"\{state\.(\w+)\}", lambda m: str(state.get(m.group(1), "")), template)


def _sections(state, items):
    """Labelled blocks for the outputs of earlier steps; empty values are left out."""
    out = ""
    for label, key in items:
        value = state.get(key)
        if value not in (None, "", [], {}):
            out += f"\n\n## {label}\n{value}"
    return out



@lru_cache(maxsize=None)
def _shared_file(name: str) -> str:
    """The text of the shared instructions file, which must be inside GRAPHLR_PROJECT_DIR (else the current folder)."""
    root = os.path.realpath(os.environ.get("GRAPHLR_PROJECT_DIR") or os.environ.get("RELAY_PROJECT_DIR") or os.getcwd())
    path = os.path.realpath(os.path.join(root, name))
    up = os.path.relpath(path, root)
    if up == ".." or up.startswith(".." + os.sep):
        raise ValueError(f"shared instructions: {name} is outside the project folder {root}")
    secret = (".env", ".env.*", "*.env", "*.pem", "*.key", "*.p12", "*.pfx", "*.jks", "*.keystore", "*.p8", "id_rsa*", "id_dsa*", "id_ecdsa*", "id_ed25519*", ".netrc", ".npmrc", ".pypirc", ".git-credentials", "credentials.json", "secrets.json", "secrets.yml", "secrets.yaml", "service-account*.json")
    parts = up.lower().split(os.sep)
    if any(fnmatch.fnmatchcase(parts[-1], g) for g in secret) or {"secrets", ".secrets", ".env"} & set(parts[:-1]):
        raise ValueError(f"shared instructions: {name} looks like a file with secrets, so it is not read")
    try:
        with open(path, encoding="utf-8-sig") as f:
            return f.read().strip()
    except FileNotFoundError:
        raise ValueError(f"shared instructions: {name} does not exist in {root}") from None
    except (OSError, UnicodeDecodeError) as e:
        raise ValueError(f"shared instructions: could not read {name}: {e}") from None


def _with_shared(own: str, file: str = "", text: str = "") -> str:
    """The system prompt: the node's own, then the shared file (`file`, else LLM_SHARED_PROMPT_FILE), then `text`."""
    name = file or os.environ.get("LLM_SHARED_PROMPT_FILE", "").strip()
    parts = [own, _shared_file(name) if name else "", text.strip()]
    return "\n\n".join(p for p in parts if p.strip())


def _system_messages(own: str, file: str = "", text: str = "") -> list:
    from langchain_core.messages import SystemMessage

    system = _with_shared(own, file, text)
    return [SystemMessage(system)] if system else []


def _shared_args(d):
    file, typed = d.settings["shared_prompt_file"].strip(), d.settings["shared_prompt"]
    return file, typed if typed.strip() else ""


def _agent_system(d, c, state):
    """The system message of an agent's call, as a list (nodegen::system_message)."""
    from langchain_core.messages import SystemMessage

    own = _fmt(c["system_prompt"], state) if c["system_prompt"].strip() else ""
    if c["shared_prompt"]:
        return _system_messages(own, *_shared_args(d))
    return [SystemMessage(own)] if c["system_prompt"].strip() else []


@lru_cache(maxsize=None)
def chunked_clear_edit():
    """The tool-result clearing edit of agents (same text as nodegen::CHUNKED_CLEAR_HELPER in Graphelier)."""
    from langchain.agents.middleware import ClearToolUsesEdit

    class _ChunkedClearToolUses(ClearToolUsesEdit):
        """ClearToolUsesEdit that clears older tool results in chunks of `keep`, not one per call.

        The plain edit clears everything but the latest `keep` results on every call once past
        `trigger`, so each new result changes the conversation in the middle and the provider's
        prompt cache stops matching (every call re-reads the whole history). Here the number of
        cleared results only moves in steps of `keep`: the text sent stays the same for `keep`
        tool results in a row, and between `keep` and 2 * `keep` recent results stay readable.
        """

        def apply(self, messages, *, count_tokens):
            from dataclasses import replace

            from langchain_core.messages import ToolMessage

            total = sum(isinstance(m, ToolMessage) for m in messages)
            step = max(self.keep, 1)
            cleared = max(0, (total - self.keep) // step * step)
            ClearToolUsesEdit.apply(replace(self, keep=total - cleared), messages, count_tokens=count_tokens)
            if not self.clear_tool_inputs:
                return
            # the Responses API repeats a call's arguments in the message content: empty those of cleared calls too
            for i, m in enumerate(messages):
                ids = (getattr(m, "response_metadata", None) or {}).get("context_editing", {}).get("cleared_tool_inputs")
                if ids and isinstance(m.content, list):
                    blocks = [
                        dict(b, arguments="{}") if isinstance(b, dict) and b.get("type") == "function_call" and b.get("call_id") in ids else b
                        for b in m.content
                    ]
                    messages[i] = m.model_copy(update={"content": blocks})

    return _ChunkedClearToolUses


def _env_count(name, own):
    """A whole number setting: the node's own value when set (non-zero), else the environment variable, else 0."""
    if own:
        return own
    value = os.environ.get(name, "").strip()
    if not value:
        return 0
    try:
        number = int(value)
    except ValueError:
        raise ValueError(f"{name} must be a whole number, got {value!r}") from None
    if number < 0:
        raise ValueError(f"{name} must not be negative, got {value!r}")
    return number


def _context_edits(keep=0, trigger=0):
    """Clearing of old tool results: keep the latest `keep` once the conversation passes `trigger` tokens. Each number
    comes from the node, else LLM_KEEP_TOOL_RESULTS / LLM_CLEAR_AFTER; no `keep` = off, no `trigger` = LangChain's
    default. LLM_CLEAR_TOOL_INPUTS=1 also empties the arguments of the cleared calls. Same rules as the generated
    `_context_edits`."""
    keep = _env_count("LLM_KEEP_TOOL_RESULTS", keep)
    if not keep:
        return []
    from langchain.agents.middleware import ContextEditingMiddleware

    trigger = _env_count("LLM_CLEAR_AFTER", trigger)
    inputs = os.environ.get("LLM_CLEAR_TOOL_INPUTS", "").strip()
    if inputs.lower() not in ("", "0", "false", "no", "1", "true", "yes"):
        raise ValueError(f"LLM_CLEAR_TOOL_INPUTS must be 1 or 0, got {inputs!r}")
    edit = chunked_clear_edit()(keep=keep, clear_tool_inputs=inputs.lower() in ("1", "true", "yes"), placeholder=CLEARED_PLACEHOLDER, **({"trigger": trigger} if trigger else {}))
    return [ContextEditingMiddleware(edits=[edit])]


def _retry_wait(model, error, tried):
    """Seconds before a model call that failed after the answer had started (an error sent in the stream, a dropped
    connection) is sent again, or None when the error is not one to retry or no retry is left. The provider's client
    library only retries before that. As many retries as the model has (the node's, else LLM_MAX_RETRIES, else the
    provider's own), waiting 5, 20, then 60 seconds."""
    name = type(error).__name__
    kinds = {base.__name__ for base in type(error).__mro__}  # langchain's own classes subclass the library's
    dropped = "APIConnectionError" in kinds and "APITimeoutError" not in kinds
    named = ("APIError", "OpenAIStreamServerError", "OpenAIResponsesServerError", "RemoteProtocolError", "ReadError")
    if not (dropped or name in named or getattr(error, "status_code", None) == 200):
        return None
    retries = getattr(model, "max_retries", None)
    if retries is None:
        retries = getattr(getattr(model, "root_client", None), "max_retries", 0)
    return min(5 * 4**tried, 60) if tried < retries else None


def _retried(model, call):
    """`call()`, a call of `model` made outside an agent, sent again as `_retry_wait` says. A `model` that wraps others and
    has no retries of its own (fallbacks, a changing tool choice) is not retried here: each of its models is."""
    import time

    tried = 0
    while True:
        try:
            return call()
        except Exception as error:
            seconds = _retry_wait(model, error, tried)
            if seconds is None:
                raise
        time.sleep(seconds)
        tried += 1


def _stream_retry() -> list:
    """The retry of `_retry_wait` for an agent's model calls: only the call is sent again and the conversation is kept,
    where one such error would end the run."""
    import asyncio

    from langchain.agents.middleware import AgentMiddleware

    class _StreamRetry(AgentMiddleware):
        def wrap_model_call(self, request, handler):
            return _retried(request.model, lambda: handler(request))

        async def awrap_model_call(self, request, handler):
            tried = 0
            while True:
                try:
                    return await handler(request)
                except Exception as error:
                    seconds = _retry_wait(request.model, error, tried)
                    if seconds is None:
                        raise
                await asyncio.sleep(seconds)
                tried += 1

    return [_StreamRetry()]


def _call_limits(model: int = 0, tools: int = 0) -> list:
    """Limits on the model and tool calls of one agent run: each the node's own number, else LLM_MAX_MODEL_CALLS /
    LLM_MAX_TOOL_CALLS (whole numbers), else no limit. The model limit ends the agent, the tool limit refuses further calls.
    Before the model limit is reached the agent is told how many calls are left, so it can still give its answer.
    LLM_MAX_LOOKUPS (unset = off): after this many model calls in a row that only read or searched, the agent is told
    to test an idea or answer, with every call until it does."""
    from langchain.agents.middleware import AgentMiddleware, ModelCallLimitMiddleware, ToolCallLimitMiddleware
    from langchain_core.messages import HumanMessage

    # Graphelier's tools that only look; any other tool may change or run something, so it ends a streak
    looks = {"list_dir", "read_file", "grep", "git_diff", "code_explore", "code_search", "code_node", "code_calls", "code_tests"}

    class _Warning(AgentMiddleware):
        def __init__(self, limit):
            super().__init__()
            self.limit = limit

        def _warned(self, request):
            note = self._note(request)
            # sent with this call only, after everything else: the history and the prompt cache stay as they are
            return request.override(messages=[*request.messages, HumanMessage(note)]) if note else request

        def wrap_model_call(self, request, handler):
            return handler(self._warned(request))

        async def awrap_model_call(self, request, handler):
            return await handler(self._warned(request))

    class _LookupWarning(_Warning):
        def _note(self, request):
            streak = 0
            for message in reversed(request.messages):
                if message.type == "tool":
                    continue
                calls = getattr(message, "tool_calls", None)
                if not calls or any(call["name"] not in looks for call in calls):
                    break
                streak += 1
            if streak < self.limit:
                return ""
            return (f"[Only looking] Your last {streak} model calls only read or searched: nothing was changed or run. Stop "
                    "collecting. If you have an idea of the cause, test it now with one edit or one command. If you cannot "
                    "test it, or already have what you need, give your final answer now in the required format, saying what "
                    "is still unproven.")

    class _CallLimitWarning(_Warning):
        def _note(self, request):
            used = request.state.get("run_model_call_count", 0)
            left = self.limit - used
            if not used or left > max(3, self.limit // 10):
                return ""
            return (f"[Call limit] {left} model call(s) left in this run, this one included. Stop exploring: finish only what "
                    "is essential and give your final answer now in the required format, saying what you did not do. "
                    "If the limit is reached first, your work is not reported.")

    def count(name, own):
        if own:
            return own
        value = os.environ.get(name, "").strip()
        if not value:
            return 0
        try:
            number = int(value)
        except ValueError:
            raise ValueError(f"{name} must be a whole number, got {value!r}") from None
        if number < 0:
            raise ValueError(f"{name} must not be negative, got {value!r}")
        return number

    limits = []
    tools = count("LLM_MAX_TOOL_CALLS", tools)
    if tools:
        limits.append(ToolCallLimitMiddleware(run_limit=tools))
    lookups = count("LLM_MAX_LOOKUPS", 0)
    if lookups:
        limits.append(_LookupWarning(lookups))
    model = count("LLM_MAX_MODEL_CALLS", model)
    if model:
        limits.append(ModelCallLimitMiddleware(run_limit=model, exit_behavior="end"))
        limits.append(_CallLimitWarning(model))
    return limits


def _tool_settings(choice: str = "", parallel=None) -> tuple:
    """How a model uses its tools. `choice`: auto, required, none or a tool name (else LLM_TOOL_CHOICE); `parallel`:
    may one reply call several tools (else LLM_PARALLEL_TOOL_CALLS, 1 or 0). Empty / None = the provider's default."""
    choice = choice or os.environ.get("LLM_TOOL_CHOICE", "").strip()
    if parallel is None:
        value = os.environ.get("LLM_PARALLEL_TOOL_CALLS", "").strip().lower()
        if value not in ("", "0", "false", "no", "1", "true", "yes"):
            raise ValueError(f"LLM_PARALLEL_TOOL_CALLS must be 1 or 0, got {value!r}")
        parallel = value in ("1", "true", "yes") if value else None
    return choice, parallel


def _forces_a_call(choice: str) -> bool:
    return choice not in ("", "auto", "none")


def _tool_binding(model, choice: str, parallel) -> dict:
    """The settings as `bind_tools` arguments. Claude's `none` is spelled out: LangChain takes the word for the name of a
    tool, and the API refuses the parallel setting beside it."""
    if choice == "none" and "anthropic" in str(getattr(model, "_llm_type", "")):
        return {"tool_choice": {"type": "none"}}
    settings = {} if parallel is None else {"parallel_tool_calls": parallel}
    if choice:
        settings["tool_choice"] = "any" if choice == "required" else choice
    return settings


def _tool_options(choice: str = "", parallel=None) -> list:
    """The tool settings (`_tool_settings`) as agent middleware. A choice that forces a call holds only until the first
    tool result, or the agent could never answer."""
    choice, parallel = _tool_settings(choice, parallel)
    if not choice and parallel is None:
        return []
    from langchain.agents.middleware import wrap_model_call

    @wrap_model_call
    def tool_options(request, handler):
        answered = bool(request.messages) and request.messages[-1].type == "tool"
        applies = request.response_format is None and not (answered and _forces_a_call(choice))
        settings = _tool_binding(request.model, choice if applies else "", parallel)
        changes = {"tool_choice": settings.pop("tool_choice")} if "tool_choice" in settings else {}
        if settings:
            changes["model_settings"] = {**request.model_settings, **settings}
        return handler(request.override(**changes))

    return [tool_options]


def _bind_tools(model, tools, choice: str = "", parallel=None):
    """`model.bind_tools(tools)` with the tool settings (`_tool_settings`), for the Model node of a drawn loop."""
    choice, parallel = _tool_settings(choice, parallel)
    chosen = model.bind_tools(tools, **_tool_binding(model, choice, parallel))
    if not _forces_a_call(choice):
        return chosen
    from langchain_core.runnables import RunnableLambda

    free = model.bind_tools(tools, **_tool_binding(model, "", parallel))
    return RunnableLambda(lambda messages: _retried(model, lambda: (free if messages and messages[-1].type == "tool" else chosen).invoke(messages)))


def _llm_options(reasoning: str = "", **own) -> dict:
    """Request options of a model call. Each is the node's own value (`own`: timeout, max_retries, max_tokens, top_p, seed;
    `extra` and `reasoning`), else its environment variable, else unset (the provider's default): LLM_TIMEOUT (seconds),
    LLM_MAX_RETRIES, LLM_MAX_TOKENS (output length), LLM_TOP_P (0 to 1), LLM_SEED, LLM_REASONING_EFFORT."""
    options = {}
    for name, key, cast in (
        ("LLM_TIMEOUT", "timeout", float),
        ("LLM_MAX_RETRIES", "max_retries", int),
        ("LLM_MAX_TOKENS", "max_tokens", int),
        ("LLM_TOP_P", "top_p", float),
        ("LLM_SEED", "seed", int),
    ):
        if own.get(key) is not None:
            options[key] = own[key]
            continue
        value = os.environ.get(name, "").strip()
        if not value:
            continue
        try:
            options[key] = cast(value)
        except ValueError:
            raise ValueError(f"{name} must be a number, got {value!r}") from None
        if key == "max_tokens" and options[key] < 1:
            raise ValueError(f"LLM_MAX_TOKENS must be at least 1, got {value!r}")
        if key == "top_p" and not 0 <= options[key] <= 1:
            raise ValueError(f"LLM_TOP_P must be between 0 and 1, got {value!r}")
    effort = reasoning or os.environ.get("LLM_REASONING_EFFORT", "").strip().lower()
    if effort:
        if effort not in ("none", "minimal", "low", "medium", "high", "xhigh", "max"):
            raise ValueError(f"LLM_REASONING_EFFORT must be one of none, minimal, low, medium, high, xhigh, max, got {effort!r}")
        options["reasoning_effort"] = effort
    # further arguments of the provider's chat model, a JSON object; the node's replaces the variable's
    name, text = ("The node's provider arguments", own["extra"]) if own.get("extra") else ("LLM_MODEL_ARGS", os.environ.get("LLM_MODEL_ARGS", "").strip())
    if text:
        import json

        try:
            extra = json.loads(text)
        except ValueError:
            extra = None
        if not isinstance(extra, dict):
            raise ValueError(f"{name} must be a JSON object, got {text!r}")
        options.update(extra)
    return options


def _text(content):
    """Chat models may return a string or a list of content blocks."""
    if isinstance(content, list):
        return "".join(b.get("text", "") if isinstance(b, dict) else str(b) for b in content)
    return str(content)


def context_label(key, own):
    words = key.replace("_", " ")
    return f"Your previous {words.lower()}" if own else (words[:1].upper() + words[1:])


def own_options(c):
    """The node's own request options for `_llm_options` (nodegen::own_options): only the ones it sets."""
    own = {"timeout": c["llm_timeout"] or None, "max_retries": c["llm_max_retries"], "max_tokens": c["max_tokens"] or None, "top_p": c["top_p"], "seed": c["seed"], "extra": c["model_args"].strip() or None}
    return {k: v for k, v in own.items() if v is not None}


def new_chat_model(spec, temperature=None, reasoning="", own=None):
    import langchain.chat_models as chat_models  # looked up at call time so the offline mock can replace it

    kwargs = {} if temperature is None else {"temperature": temperature}
    return chat_models.init_chat_model(resolve_model(spec), **kwargs, **_llm_options(reasoning, **(own or {})))


# ================================================================================================
# Building the graph
# ================================================================================================


def needs_checkpointer(d):
    """export::needs_checkpointer: a Human node, a pause, or an agent whose tool calls wait for approval."""
    return d.settings["checkpointer"] or any(
        n.kind == "human" or n.cfg["pause_before"] or n.cfg["pause_after"] or (n.kind in ("agent", "tool_node") and any(t.strip() for t in n.cfg["approve_tools"])) for n in d.nodes
    )


def _type_namespace():
    import operator
    import typing

    from langchain_core.messages import AnyMessage
    from langgraph.graph.message import add_messages

    ns = {k: getattr(typing, k) for k in ("Annotated", "Any", "Optional", "Union", "List", "Dict", "Sequence", "Literal", "Tuple", "Set", "Callable")}
    from langgraph.managed import RemainingSteps

    ns.update(AnyMessage=AnyMessage, add_messages=add_messages, operator=operator, RemainingSteps=RemainingSteps)
    return ns


TYPE_NAMES = ("str", "int", "float", "bool", "bytes", "list", "dict", "set", "tuple", "frozenset", "object", "None", "Any", "Optional", "Union", "List", "Dict", "Sequence", "Literal", "Tuple", "Set", "Callable", "AnyMessage", "RemainingSteps")


def type_allowed(t):
    """Is `t` plainly a type: names, [..], | and constants, never a call? Strings only where typing does not evaluate
    them (in Literal[..] and as the extra text of Annotated). The same rule as model.rs `type_allowed`."""
    t = t.strip()
    if not t:
        return True
    try:
        tree = ast.parse(t, mode="eval").body
    except (SyntaxError, ValueError, RecursionError, MemoryError):
        return False

    def ok(n, text_ok, depth):
        if depth > 32:
            return False
        if isinstance(n, ast.Name):
            return n.id in TYPE_NAMES or n.id in ("Annotated", "add_messages")
        if isinstance(n, ast.Constant):
            return text_ok if isinstance(n.value, str) else not isinstance(n.value, bytes)
        if isinstance(n, ast.Attribute):
            return isinstance(n.value, ast.Name) and n.value.id == "operator" and not n.attr.startswith("_")
        if isinstance(n, ast.List):
            return all(ok(e, text_ok, depth + 1) for e in n.elts)
        if isinstance(n, ast.BinOp):
            return isinstance(n.op, ast.BitOr) and ok(n.left, text_ok, depth + 1) and ok(n.right, text_ok, depth + 1)
        if isinstance(n, ast.UnaryOp):
            return isinstance(n.op, ast.USub) and isinstance(n.operand, ast.Constant) and isinstance(n.operand.value, (int, float))
        if isinstance(n, ast.Subscript):
            base = n.value.id if isinstance(n.value, ast.Name) else None
            items = n.slice.elts if isinstance(n.slice, ast.Tuple) else [n.slice]
            return ok(n.value, False, depth + 1) and all(ok(e, base == "Literal" or (base == "Annotated" and i > 0), depth + 1) for i, e in enumerate(items))
        return False

    return ok(tree, False, 0)


def state_class(d):
    from typing import TypedDict

    ns = _type_namespace()
    ann = {}
    for k, t in all_state_fields(d):
        if not type_allowed(t):
            raise DefinitionError(f"state field “{k}”: the type “{t}” is not one Graphelier accepts")
        try:
            ann[k] = eval(t.strip() or "str", {"__builtins__": {n: getattr(builtins, n) for n in ("str", "int", "float", "bool", "bytes", "list", "dict", "set", "tuple", "frozenset", "object")}}, ns)
        except Exception as e:  # noqa: BLE001
            raise DefinitionError(f"state field “{k}”: the type “{t}” can't be evaluated ({type(e).__name__}: {e})") from None
    if _needs_tolerant_history(d):
        ann["messages"] = ns["Annotated"][list[ns["AnyMessage"]], _add_messages]
    return TypedDict("State", ann, total=False)


def exec_namespace():
    import operator

    from langchain_core.messages import AIMessage, AnyMessage, HumanMessage, SystemMessage
    from langchain_core.tools import tool
    from langgraph.graph.message import add_messages
    from langgraph.config import get_stream_writer
    from langgraph.types import Command, Send, interrupt

    return {"os": os, "re": re, "operator": operator, "lru_cache": lru_cache, "AIMessage": AIMessage, "AnyMessage": AnyMessage, "HumanMessage": HumanMessage,
            "SystemMessage": SystemMessage, "tool": tool, "add_messages": add_messages, "interrupt": interrupt, "get_stream_writer": get_stream_writer, "_status": _status, "_state": _state, "_write_state": _write_state, "Command": Command, "Send": Send}


PACKAGE_MODULE = "graphelier_tools"
OLD_PACKAGE_MODULE = "relay_tools"  # used when only a package built under the old name is installed


def from_package(d, t):
    """Package mode: a tool that came from the library and still has its library name is imported from `graphelier_tools`
    (the rule of toolpkg::from_package in Graphelier)."""
    # a tool that reads the workflow state stays inline: a packaged copy would have its own, never-set state variable
    return d.settings.get("tool_source") == "package" and t.library is not None and t.library["library"] == t.name and not t.reads_state and not t.is_async and not t.writes


def package_tool(t):
    import importlib

    try:
        try:
            pkg = importlib.import_module(PACKAGE_MODULE)
        except ModuleNotFoundError as e:
            if e.name != PACKAGE_MODULE:
                raise
            pkg = importlib.import_module(OLD_PACKAGE_MODULE)
    except ImportError:
        raise DefinitionError(
            f"tool “{t.name}” comes from the {PACKAGE_MODULE} package (this workflow's Tool source is Package) and it is not installed: pip install graphelier-tools, or build it in Graphelier (Settings > Tool library > Build tool package) and put its folder on PYTHONPATH"
        ) from None
    obj = getattr(pkg, t.name, None)
    if obj is None:
        raise DefinitionError(f"tool “{t.name}”: the installed {PACKAGE_MODULE} (version {getattr(pkg, '__version__', '?')}) has no tool of that name: build or install a newer package")
    have = getattr(pkg, "VERSIONS", {}).get(t.name)
    want = t.library.get("version")
    if isinstance(have, int) and isinstance(want, int) and have != want:
        print(f"note: tool {t.name} is revision {have} in the installed {PACKAGE_MODULE} but this workflow's copy was taken at revision {want}; the package's is used", file=sys.stderr)
    return obj


def build_tool(t, ns, base=None, d=None):
    from langchain_core.tools import tool

    if d is not None and from_package(d, t):
        return package_tool(t)
    local = dict(ns)
    try:
        if t.models.strip():
            exec(compile(t.models, f"<tool {t.name} classes>", "exec", dont_inherit=True), local)
        exec(tool_unit(t, base).compile(), local)
    except DefinitionError:
        raise
    except Exception as e:  # noqa: BLE001
        raise DefinitionError(f"tool “{t.name}”: {type(e).__name__}: {e}") from None
    fn = local[t.name]
    fn.__doc__ = re.sub(r"\s*\n\s*", " ", t.description.strip()) if t.description.strip() else None
    if t.arg_docs:  # `name: Annotated[type, "description"]`, as nodegen::tool_def writes it
        from typing import Annotated, Any

        for n, doc in t.arg_docs:
            fn.__annotations__[n.strip()] = Annotated[fn.__annotations__.get(n.strip(), Any), doc.strip()]
    if t.errors_to_model:
        import functools

        inner = fn

        if t.is_async:

            @functools.wraps(inner)
            async def fn(*args, **kwargs):
                try:
                    return await inner(*args, **kwargs)
                except Exception as e:  # errors go back to the model
                    if t.artifact:
                        return f"error: {type(e).__name__}: {e}", None
                    return f"error: {type(e).__name__}: {e}"

        else:

            @functools.wraps(inner)
            def fn(*args, **kwargs):
                try:
                    return inner(*args, **kwargs)
                except Exception as e:  # errors go back to the model
                    if t.artifact:
                        return f"error: {type(e).__name__}: {e}", None
                    return f"error: {type(e).__name__}: {e}"

    made = tool(response_format="content_and_artifact")(fn) if t.artifact else tool(fn)
    return _sync_also(made) if t.is_async else made


def build_app(d, ignore_breakpoints=False, nested=()):
    """The compiled LangGraph of a definition (the same graph Graphelier's generated module builds). `nested`: the project
    folders of the workflows this one runs inside, outermost first; a subgraph is compiled without a checkpointer or
    breakpoints of its own (it uses the run's, as the generated module's `graph.compile()` does)."""
    global Send  # the module-level _send_each (nodegen::SEND_EACH_HELPER) uses it, as the generated module does
    from langgraph.checkpoint.memory import InMemorySaver
    from langgraph.graph import END, START, StateGraph
    from langgraph.types import CachePolicy, RetryPolicy, Send, interrupt
    from langchain_core.messages import AIMessage, HumanMessage, SystemMessage

    ns = exec_namespace()
    State = state_class(d)
    ns["State"] = State
    tools = {}

    def tools_of(names, who):
        out = []
        for name in names:
            if name.startswith("mcp:"):  # every tool of an MCP server (mcp.rs, nodegen: `_mcp_tools("name", {..})`)
                m = next((x for x in d.mcp_servers if x["name"] == name[4:].strip()), None)
                if m is None:
                    raise DefinitionError(f"{who} uses the unknown MCP server “{name[4:].strip()}”")
                server = {"transport": "http", "url": m["url"].strip(), "headers": {k.strip(): v for k, v in m["headers"].items()}} if m["transport"] == "http" else {
                    "transport": "stdio", "command": m["command"].strip(), "args": [a for a in m["args"] if a.strip()], "env": [e.strip() for e in m["env"] if e.strip()]}
                extra = {key: True for key, set_ in (("session", m["keep_session"]), ("resources", m["resources"]), ("prompts", m["prompts"])) if set_}
                out += _mcp_tools(m["name"], {**server, **extra, "tools": [t.strip() for t in m["tools"] if t.strip()]})
                continue
            t = next((x for x in d.tools if x.name == name), None)
            if t is None:
                raise DefinitionError(f"{who} uses the unknown tool “{name}” (a built-in tool must be present in the definition's tools: open and save the project in Graphelier)")
            if name not in tools:
                tools[name] = build_tool(t, ns, d.base, d)
            out.append(tools[name])
        return out

    def user_function(unit, ident):
        local = dict(ns)
        try:
            exec(unit.compile(), local)
        except DefinitionError:
            raise
        except Exception as e:  # noqa: BLE001
            raise DefinitionError(f"{ident}: {type(e).__name__}: {e}") from None
        fn = local[ident]
        fn.__doc__ = f"{next((n.name for n in d.nodes if n.ident == ident), ident)} ({KIND_LABELS.get(next((n.kind for n in d.nodes if n.ident == ident), ''), '')})"
        return fn

    def approved_names(n):
        """The tools of agent `n` that ask first; "mcp:server" stands for every tool of that server (nodegen: the same)."""
        names = []
        for t in (t.strip() for t in n.cfg["approve_tools"]):
            if t.startswith("mcp:"):
                names += [x.name for x in tools_of([t], f"node “{n.name}”")]
            elif t:
                names.append(t)
        return names

    def agent_parts(n):
        """The agent of node `n`: its cached runner and the function that builds its user prompt from the state."""
        c = n.cfg
        spec = d.model_of(c["model"])
        agent_tools = tools_of(c["tools"], f"agent “{n.name}”")
        agent_tools += [_handoff(h.strip(), c["output_key"].strip()) for h in c["handoffs"] if h.strip()]
        agent_tools += [ask_tool(s.strip(), (n.ident,)) for s in c["subagents"] if s.strip()]
        approve = approved_names(n)
        # tools that wait for approval are marked (on a copy) so the offline mock model calls one, to show the approval step
        agent_tools = [t.model_copy(update={"metadata": {**(t.metadata or {}), "graphelier_approval": True}}) if t.name in approve else t for t in agent_tools]

        @lru_cache(maxsize=None)
        def runner():
            from langchain.agents import create_agent

            kwargs = {}
            if agent_tools:
                kwargs["tools"] = agent_tools
            # in order: summarising (rewrites the conversation), then clearing of old tool results, call limits (nodegen: same order)
            make = lambda: new_chat_model(spec, c["temperature"], c["reasoning"], own_options(c))  # noqa: E731
            middleware = (
                _guardrails([t.strip() for t in c["pii_types"]], c["pii_strategy"].strip(), c["block_pattern"])
                + _summarization(make, c["summarize_after"], c["summarize_keep"])
                + _model_fallback(lambda name: new_chat_model(name, c["temperature"], c["reasoning"], own_options(c)), [m.strip() for m in c["fallback_models"] if m.strip()])
                + _stream_retry()
                + _context_edits(c["keep_tool_results"], c["clear_after"])
                + _call_limits(c["max_model_calls"], c["max_tool_calls"])
                + (_tool_options(c["tool_choice"].strip(), c["parallel_tool_calls"]) if agent_tools else [])
                + _tool_approval(approved_names(n))
            )
            if middleware:
                kwargs["middleware"] = middleware
            if c["answer_fields"]:
                kwargs["response_format"] = _answer_format(f"{n.ident}_answer", [(f.strip(), t.strip(), d.strip()) for f, t, d in c["answer_fields"]])
            return create_agent(make(), **kwargs)

        mentioned = state_refs(c["prompt"]) + state_refs(c["system_prompt"])
        sections = [(context_label(k.strip(), k.strip() == c["output_key"].strip()), k.strip()) for k in c["context_keys"] if k.strip() and k.strip() not in mentioned]

        def user_prompt(state):
            prompt = _fmt(c["prompt"], state)
            if sections:
                prompt += _sections(state, sections)
            return prompt

        return runner, user_prompt

    asked = {}

    def ask_tool(ident, callers):
        """The tool `ask_<ident>(task)` (nodegen: the same function): that agent with an empty conversation; its answer."""
        from langchain_core.tools import tool

        if ident not in asked:
            n = next((x for x in d.nodes if x.kind == "agent" and x.ident == ident), None)
            if n is None or ident in callers or any(_asks(d, ident, a, set()) for a in callers):
                raise DefinitionError(f"“{callers[-1]}” cannot ask “{ident}”: it must be another AI agent, without a cycle")
            c = n.cfg
            runner, user_prompt = agent_parts(n)

            def ask(task: str) -> str:
                state = _state()
                prompt = user_prompt(state) + "\n\n## Task\n" + task
                msgs = _agent_system(d, c, state)
                result = runner().invoke({"messages": msgs + [HumanMessage(prompt)]})
                if c["answer_fields"]:
                    return json.dumps(result["structured_response"], ensure_ascii=False)
                return _text(result["messages"][-1].content)

            asked[ident] = tool(f"ask_{ident}", description=c["ask_description"].strip())(ask)
            asked[ident].metadata = {"graphelier_agent": ident}  # the run log nests what it does under the call
        return asked[ident]

    def agent_node(n):
        c = n.cfg
        runner, user_prompt = agent_parts(n)
        beside = _history_beside(d, n)
        by_id = _trims_by_id(d)

        def node(state):
            prompt = user_prompt(state)
            msgs = _agent_system(d, c, state)
            if c["use_history"]:
                msgs.extend(state.get("messages", []))
            if c["resume"]:
                msgs.extend(state.get(conversation_key(n.ident)) or [])
            msgs.append(HumanMessage(prompt))
            with _tools_see(state, tool_write_keys(d, n)) as written:  # tools that read or write the state (nodegen: only when one does)
                result = runner().invoke({"messages": msgs})
            # what goes into the state passes the guardrails too; the model's messages already have
            guards = _guardrails([t.strip() for t in c["pii_types"]], c["pii_strategy"].strip(), c["block_pattern"])
            reply = _guard_value(result["structured_response"], guards) if c["answer_fields"] else _text(result["messages"][-1].content)
            out = {c["output_key"]: reply}
            if c["use_history"]:
                said = json.dumps(reply, ensure_ascii=False) if c["answer_fields"] else reply
                new = [*_guard([HumanMessage(prompt)], guards), AIMessage(said)]
                # trimming replaces the whole list, which would lose what a node running beside this one adds
                out["messages"] = new if beside and not by_id else _trim_history(state, new, c["keep_history"], c["keep_history_tokens"], beside)
            if c["resume"]:
                out[conversation_key(n.ident)] = [m for m in result["messages"] if m.type != "system"]
            return {**out, **written}

        node.__name__ = n.ident
        node.__doc__ = f"{n.name} ({KIND_LABELS['agent']})"
        return node

    def model_node(n):
        c = n.cfg
        spec = d.model_of(c["model"])
        bound = tools_of(c["tools"], f"model “{n.name}”")
        beside = _history_beside(d, n)
        keep = -1 if beside and not _trims_by_id(d) else c["keep_history"]  # nodegen: the same

        def make(name):
            model = new_chat_model(name, c["temperature"], c["reasoning"], own_options(c))
            if not bound:
                return model
            # marked (on copies) so the offline mock model calls one, to try the loop without a provider
            marked = [t.model_copy(update={"metadata": {**(t.metadata or {}), "graphelier_approval": True}}) for t in bound]
            return _bind_tools(model, marked, c["tool_choice"].strip(), c["parallel_tool_calls"])

        @lru_cache(maxsize=None)
        def llm():
            return _with_model_fallbacks(make(spec), make, [m.strip() for m in c["fallback_models"] if m.strip()])

        @lru_cache(maxsize=None)
        def summary():
            if _history_beside(d, n):
                return []
            return _summarization(lambda: new_chat_model(spec, c["temperature"], c["reasoning"], own_options(c)), c["summarize_after"], c["summarize_keep"])

        def node(state):
            system = _fmt(c["system_prompt"], state) if c["system_prompt"].strip() else ""
            if c["shared_prompt"]:
                system = _with_shared(system, *_shared_args(d))
            prompt = _fmt(c["prompt"], state) if c["prompt"].strip() else ""
            guards = _guardrails([t.strip() for t in c["pii_types"]], c["pii_strategy"].strip(), c["block_pattern"])
            return _model_step(state, llm(), system, prompt, c["output_key"].strip(), guards, keep, c["max_model_calls"], summary(), c["keep_history_tokens"], beside and keep >= 0)

        node.__name__ = n.ident
        return node

    def llm_router(n):
        c = n.cfg
        spec = d.model_of(c["router_model"])
        routes = [(name, expr if expr is not None else "anything else") for name, expr in n.rules]

        @lru_cache(maxsize=None)
        def llm():
            # the node's temperature, else LLM_ROUTER_TEMPERATURE, else the provider's default (nodegen::router_model_call)
            temperature = c["temperature"] if c["temperature"] is not None else _env_temperature(ROUTER_TEMPERATURE_VAR).get("temperature")
            return new_chat_model(spec, temperature, c["reasoning"], own_options(c))

        def route(state):
            send = None
            if c["router_send"].strip():
                nodes = {name: [t.ident for t in targets(d, n, i) if t.kind != "end"] for i, (name, _) in enumerate(n.rules)}
                send = (state, c["router_send"].strip(), nodes)
            return _ask_route(llm(), _fmt(c["router_prompt"], state), routes, n.ident, c["router_instruction"].strip(), c["router_structured"], c["router_multi"], send)

        route.__name__ = n.ident
        return route

    def map_router(n):
        # nodegen::map_router_def: one Send per item and node of the first branch, else the default branch
        nodes = [t.ident for t in targets(d, n, 0)]
        lst, item, default = n.cfg["map_over"].strip(), n.cfg["map_as"].strip(), n.rules[-1][0]

        expr = n.cfg["map_payload"].strip()
        payload = eval("lambda state, item: " + py_expr(expr), dict(ns)) if expr else None  # noqa: S307 - the user's own expression

        def route(state):
            return _send_each(state, lst, item, nodes, payload) or default

        route.__name__ = n.ident
        return route

    def human_node(n):
        c = n.cfg

        def node(state):
            answer = interrupt(_fmt(c["question"], state))
            return {c["answer_key"]: answer}

        node.__name__ = n.ident
        return node

    def subgraph_node(n):
        # nodegen::subgraph_def: the child definition, built now (a missing folder or a cycle is a DefinitionError)
        c = n.cfg
        rel = c["subgraph"].strip()
        path = Path(rel) if Path(rel).is_absolute() else d.base / rel
        target = path if path.is_file() and path.suffix == ".json" else manifest_in(path)
        if not rel or not target.is_file():
            raise DefinitionError(f"{n.name}: the subgraph project “{rel}” does not exist")
        target = target.resolve()
        if target == d.file or target in nested:
            raise DefinitionError(f"{n.name}: the subgraph project “{rel}” runs this workflow again (a cycle)")
        try:
            child = load_definition(target)
        except DefinitionError as e:
            raise DefinitionError(f"{n.name}: the subgraph project “{rel}” does not load: {e}") from None
        app = build_app(child, True, nested + (d.file,))
        children.append(child.workflow)
        ins, outs = subgraph_keys(n, all_state_fields(d), all_state_fields(child))
        start = default_input(child)

        def node(state):
            return _subgraph_call(app, state, ins, outs, start)

        node.__name__ = n.ident
        return node

    def pass_through(state):
        return {}

    graph = StateGraph(State)
    funcs, children = {}, []
    for n in d.nodes:
        if n.kind in ("start", "end") or is_helper(d, n):
            continue
        if n.kind == "agent":
            funcs[n.ident] = agent_node(n)
        elif n.kind == "model":
            funcs[n.ident] = model_node(n)
        elif n.kind == "tool_node":
            from langgraph.prebuilt import ToolNode

            funcs[n.ident] = _loop_tools(ToolNode(tools_of(n.cfg["tools"], f"tool node “{n.name}”")), approved_names(n), n.cfg["max_tool_calls"], tool_write_keys(d, n))
        elif n.kind == "tool":
            funcs[n.ident] = user_function(tool_node_unit(n, d.base), n.ident)
        elif n.kind == "update_state":
            gotos = [[("__end__" if t.kind == "end" else t.ident) for t in targets(d, n, i)] for i in range(len(n.rules))]
            funcs[n.ident] = user_function(update_unit(n, gotos), n.ident)
        elif n.kind == "human":
            funcs[n.ident] = human_node(n)
        elif n.kind == "subgraph":
            funcs[n.ident] = subgraph_node(n)
        elif n.kind == "conditional":
            if maps(n):
                funcs[n.ident] = map_router(n)
            else:
                funcs[n.ident] = llm_router(n) if n.cfg["llm_router"] and n.rules else user_function(router_unit(n), n.ident)
        else:
            fn = lambda state: {}  # noqa: E731 - a merge node only passes through
            fn.__name__ = n.ident
            funcs[n.ident] = fn
    d.workflow = _workflow_bytes(d, children)
    for n in d.nodes:
        if n.kind not in ("start", "end", "conditional") and not is_helper(d, n):
            kw = reliability_options(d, n, CachePolicy, RetryPolicy, d.workflow)
            # where the node may send the run besides its edges: Command routing, agent handoffs (export::add_node_args)
            dests = []
            if commands(n):
                for i in range(len(n.rules)):
                    dests += [END if t.kind == "end" else t.ident for t in targets(d, n, i) if (END if t.kind == "end" else t.ident) not in dests]
            elif code_routes(n):
                dests = list(dict.fromkeys(END if t.kind == "end" else t.ident for t in targets(d, n, 0)))
            elif n.kind == "agent":
                dests = [h.strip() for h in n.cfg["handoffs"] if h.strip()]
            if dests:
                kw["destinations"] = tuple(dests)
            fn = funcs[n.ident]
            timed = n.cfg["timeout"] if n.kind != "human" else 0
            if timed > 0 or (n.kind == "tool" and n.cfg["code_async"]):
                fn = _bounded(fn, timed)  # export::add_node_args: the same wrapper
            graph.add_node(n.ident, fn, **kw)

    def ref(n):
        return START if n.kind == "start" else END if n.kind == "end" else n.ident

    joined = set()
    for e in d.edges:
        if e.kind == "dynamic" or e.src.kind == "conditional" or commands(e.src) or code_routes(e.src):
            continue  # a routing Update-state node's Command(goto=..) routes it
        if e.dst.kind == "conditional":
            keys = branch_keys(d, e.dst)
            mapping = {key: ref(t) for _, ks in keys for key, t in ks}
            path = funcs[e.dst.ident]
            if not maps(e.dst) and not sends_tasks(e.dst) and any(len(ks) > 1 for _, ks in keys):  # a branch with several destinations runs them in parallel
                lists = {branch: [key for key, _ in ks] for branch, ks in keys}
                if picks_many(e.dst):
                    path = (lambda route, lists: lambda state: sum(map(lists.get, route(state)), []))(path, lists)
                else:
                    path = (lambda route, lists: lambda state: lists[route(state)])(path, lists)
            graph.add_conditional_edges(ref(e.src), path, mapping)
        elif e.kind == "join":
            if e.dst.ident in joined:
                continue
            joined.add(e.dst.ident)
            graph.add_edge([ref(x.src) for x in d.edges if x.dst is e.dst and x.kind == "join"], ref(e.dst))
        else:
            graph.add_edge(ref(e.src), ref(e.dst))

    cache = {}
    if any(n.cfg["cache"] and n.kind not in ("start", "end", "conditional") for n in d.nodes):
        cache["cache"] = _node_cache()
    if nested:
        return graph.compile(**cache)
    opts = dict(cache)
    saver = _checkpointer(needs_checkpointer(d))  # CHECKPOINT_URL, else in memory when needed (nodegen::CHECKPOINTER_HELPER)
    if saver is not None:
        opts["checkpointer"] = saver
    if not ignore_breakpoints:
        before = [n.ident for n in d.nodes if n.cfg["pause_before"] and n.kind not in ("start", "end", "conditional")]
        after = [n.ident for n in d.nodes if n.cfg["pause_after"] and n.kind not in ("start", "end", "conditional")]
        if before:
            opts["interrupt_before"] = before
        if after:
            opts["interrupt_after"] = after
    return graph.compile(**opts)


# ================================================================================================
# Validation
# ================================================================================================

PROVIDER_KEYS = {"anthropic": "ANTHROPIC_API_KEY", "openai": "OPENAI_API_KEY", "groq": "GROQ_API_KEY", "google_genai": "GOOGLE_API_KEY", "google-genai": "GOOGLE_API_KEY",
                 "mistralai": "MISTRAL_API_KEY", "cohere": "COHERE_API_KEY", "fireworks": "FIREWORKS_API_KEY", "together": "TOGETHER_API_KEY"}


def is_py_ident(s):
    return s.isidentifier() and not keyword.iskeyword(s) and s not in PY_RESERVED


def environment(d):
    """The process environment, with the definition's non-secret values filling in what is not set."""
    env = dict(os.environ)
    for v in d.env:
        if v["name"].strip() and v["value"] and not v["secret"] and v["name"].strip() not in env:
            env[v["name"].strip()] = v["value"]
    return alias_env(env)


def declared_env(d, env):
    """The variables the definition lists: (name, secret, where its value comes from: "environment", "definition" or None)."""
    out = []
    for v in d.env:
        name = v["name"].strip()
        if not name:
            continue
        where = "environment" if os.environ.get(name) else "definition" if env.get(name) else None
        out.append((name, v["secret"], where))
    return out


def missing_env(d, env):
    out = []

    def need(spec):
        mv = model_var(spec)
        if mv is not None:
            var, fb = mv
            model = env.get(var) or fb or ""
            if not model:
                out.append(f"{var} (the model name; no fallback is set)")
                return
        else:
            model = spec.strip()
        key = PROVIDER_KEYS.get(model.split(":", 1)[0].strip().lower()) if ":" in model else None
        if key and not env.get(key) and key not in out:
            out.append(key)

    for n in d.nodes:
        if n.kind in ("agent", "model"):
            need(d.model_of(n.cfg["model"]))
        elif n.kind == "conditional" and n.cfg["llm_router"]:
            need(d.model_of(n.cfg["router_model"]))
    return out


def targets(d, src, port):
    """model::Graph::targets: destinations of one output port, in edge order."""
    out = []
    for e in d.edges:
        if e.src is src and e.port == port and e.kind != "dynamic" and e.dst not in out:
            out.append(e.dst)
    return out


def branch_keys(d, router):
    """export::branch_keys: [(branch, [(path_map key, destination)])]; a branch with several destinations gets
    `branch:destination` keys (a key names one node), one with a single destination keeps its name."""
    out = []
    for i, (name, _) in enumerate(router.rules):
        ts = targets(d, router, i)
        if len(ts) == 1:
            out.append((name, [(name, ts[0])]))
        else:
            out.append((name, [(f"{name}:{'__end__' if t.kind == 'end' else t.ident}", t) for t in ts]))
    return out


def _send_each(state, key, item_key, nodes, payload=None):
    """One Send per item of state[key] and node (a "for each item" router). The node receives payload(state, item),
    else the state with the item under item_key."""
    items = state.get(key)
    if items is None:
        return []
    if isinstance(items, (str, bytes, dict)) or not hasattr(items, "__iter__"):
        raise TypeError(f"{key} must be a list to run a node once per item, got {type(items).__name__}")
    return [Send(node, payload(state, item) if payload else {**state, item_key: item}) for item in items for node in nodes]


def _handoff(node, key):
    """The tool `transfer_to_<node>`: ends this agent and continues the run at `node`, the task in state key `key`."""
    from langchain_core.tools import tool
    from langgraph.types import Command

    @tool(f"transfer_to_{node}", description=f"Hand the work over to {node}: say in `task` what it should do. You stop here; {node} continues.")
    def transfer(task: str):
        return Command(goto=node, graph=Command.PARENT, update={key: task} if key else {})

    return transfer


def _answer_format(name: str, fields: list):
    """A structured answer: `fields` is [(name, type, description)]. The name `a.b` is field b of the object (or of each
    object of the list) `a`, listed before it. Types: str, int, float, bool, list[str], object, list[object] and
    enum:one|two; a trailing ? makes a field optional."""
    from langchain.agents.structured_output import ToolStrategy

    kinds = {"str": {"type": "string"}, "int": {"type": "integer"}, "float": {"type": "number"}, "bool": {"type": "boolean"}, "list[str]": {"type": "array", "items": {"type": "string"}}}
    schema = {"title": name, "description": "Give your answer with these fields.", "type": "object", "properties": {}, "required": []}
    objects = {"": schema}
    for path, kind, description in fields:
        parent, _, leaf = path.rpartition(".")
        optional = kind.endswith("?")
        kind = kind.rstrip("?")
        if kind in ("object", "list[object]"):
            objects[path] = {"type": "object", "properties": {}, "required": []}
            field = objects[path] if kind == "object" else {"type": "array", "items": objects[path]}
        elif kind.startswith("enum:"):
            field = {"type": "string", "enum": [choice.strip() for choice in kind[5:].split("|")]}
        else:
            field = dict(kinds[kind])
        if description:
            field["description"] = description
        objects[parent]["properties"][leaf] = field
        if not optional:
            objects[parent]["required"].append(leaf)
    return ToolStrategy(schema)


ANSWER_TYPES = ("str", "int", "float", "bool", "list[str]", "object", "list[object]")  # model::ANSWER_TYPES


def option_problems(c) -> list:
    """What is wrong with a node's tool choice and provider arguments (model.rs `option_problems`: same texts)."""
    out = []
    choice = c["tool_choice"].strip()
    if choice not in ("", "auto", "required", "none") and choice not in c["tools"]:
        out.append(f"tool choice “{choice}” is not auto, required, none or a tool it uses")
    args = c["model_args"].strip()
    if args:
        try:
            parsed = json.loads(args)
        except ValueError:
            parsed = None
        if not isinstance(parsed, dict):
            out.append("provider arguments are not a JSON object")
        else:
            key = _secret_key(parsed)
            if key:
                out.append(f"provider arguments cannot hold “{key}”: secrets come from the environment")
    return out


def _secret_key(value):
    if isinstance(value, dict):
        for k, v in value.items():
            low = k.lower()
            if any(w in low for w in ("api_key", "apikey", "secret", "password", "authorization", "header", "credential")) or low == "token" or low.endswith("_token"):
                return k
            found = _secret_key(v)
            if found:
                return found
    elif isinstance(value, list):
        return next(filter(None, map(_secret_key, value)), None)
    return None


def answer_problems(fields) -> list:
    """What is wrong with a node's answer fields (model.rs `answer_field_problems`: same texts)."""
    out = []
    names = [f.strip() for f, _, _ in fields]
    types = [t.strip() for _, t, _ in fields]

    def is_object(t):
        return t.rstrip("?") in ("object", "list[object]")

    for i, (f, t) in enumerate(zip(names, types)):
        if not all(is_py_ident(part) for part in f.split(".")):
            out.append(f"answer field “{f}” is not a valid Python name")
        elif f in names[:i]:
            out.append(f"two answer fields are named “{f}”")
        elif "." in f:
            parent = f.rsplit(".", 1)[0]
            if not any(g == parent and is_object(u) for g, u in zip(names[:i], types[:i])):
                out.append(f"answer field “{f}” needs an object or list[object] field “{parent}” listed before it")
        kind = t.rstrip("?")
        if kind.startswith("enum:"):
            choices = [c.strip() for c in kind[5:].split("|")]
            if "" in choices or len(set(choices)) != len(choices):
                out.append(f"answer field “{f}” needs different, non-empty choices separated by |")
        elif kind not in ANSWER_TYPES or t.endswith("??"):
            out.append(f"answer field “{f}” has the type “{t}”; use one of {', '.join(ANSWER_TYPES)}, enum:a|b")
        if is_object(t) and not any(g.startswith(f + ".") for g in names):
            out.append(f"answer field “{f}” is an object with no fields: add one named “{f}.name”")
    return out


def _turn_start(messages: list) -> int:
    """Where the current turn of a drawn loop begins: after the latest user message."""
    return next((i + 1 for i in range(len(messages) - 1, -1, -1) if getattr(messages[i], "type", "") == "human"), 0)


def _limit(name: str, own: int = 0) -> int:
    """A call limit: the node's own number, else the variable `name`, else 0 (no limit)."""
    if own:
        return own
    value = os.environ.get(name, "").strip()
    if not value:
        return 0
    try:
        number = int(value)
    except ValueError:
        raise ValueError(f"{name} must be a whole number, got {value!r}") from None
    if number < 0:
        raise ValueError(f"{name} must not be negative, got {value!r}")
    return number


def _with_model_fallbacks(llm, make, models=()):
    """`llm`, and when a call to it fails the same call goes to each of these models in turn: the node's own, else
    LLM_FALLBACK_MODELS (comma separated). `make(name)` builds one like `llm`."""
    names = [m for m in models if m] or [m.strip() for m in os.environ.get("LLM_FALLBACK_MODELS", "").split(",") if m.strip()]
    if not names:
        return llm
    from langchain_core.runnables import RunnableLambda

    def again(model):  # the same model is tried again before the next one takes over
        return RunnableLambda(lambda messages: _retried(model, lambda: model.invoke(messages)))

    return again(llm).with_fallbacks([again(make(name)) for name in names])


def _model_step(state, llm, system: str, prompt: str, key: str, guards: list, keep: int = 0, max_calls: int = 0, summarize=(), keep_tokens: int = 0, beside: bool = False) -> dict:
    """One model call of a drawn agent loop over state.messages. `prompt` opens a turn; coming back from the tools adds
    nothing. The reply goes into `messages` (with its tool calls) and, once it asks for no tool, into `key`.
    `max_calls` (else LLM_MAX_MODEL_CALLS) limits the calls of one turn; `summarize` (see `_summarization`) replaces
    older messages with a summary first."""
    from langchain_core.messages import AIMessage, HumanMessage, SystemMessage

    messages = list(state.get("messages", []))
    new = []
    if prompt and not (messages and getattr(messages[-1], "type", "") == "tool"):
        new.append(_guard([HumanMessage(prompt)], guards)[0])
    history, cleared = [*messages, *new], []
    update = summarize[0].before_model({"messages": _guard(history, guards)}, None) if summarize else None
    if update:
        cleared, history = update["messages"][:1], update["messages"][1:]
    limit = _limit("LLM_MAX_MODEL_CALLS", max_calls)
    used = sum(1 for m in history[_turn_start(history):] if getattr(m, "tool_calls", None)) if limit else 0
    if limit and used >= limit:
        reply = AIMessage(f"Model call limit reached: {used} of {limit} calls in this turn.")
    else:
        asked = [*([SystemMessage(system)] if system else []), *history]
        sent = _guard(asked, guards)
        reply = _guard([_retried(llm, lambda: llm.invoke(sent))], guards)[0]
    added = [*cleared, *history, reply] if cleared else [*new, reply]
    if getattr(reply, "tool_calls", None):
        return {"messages": added}
    if keep >= 0:
        if cleared:
            trimmed = _trim_history({}, [*history, reply], keep, keep_tokens)
            added = trimmed if trimmed[0].__class__.__name__ == "RemoveMessage" else added
        else:
            added = _trim_history(state, added, keep, keep_tokens, beside)
    out = {"messages": added}
    if key:
        out[key] = _text(reply.content)
    return out


def _loop_tools(tools, ask=(), max_calls=0, writes=()):
    """The Tool node of a drawn agent loop: `tools` (a ToolNode) runs the calls of the latest reply, and its tools see
    the workflow state. A call to a tool named in `ask` waits for a person first (the same interrupt as an agent's
    "ask first": approve, edit or reject). `max_calls` (else LLM_MAX_TOOL_CALLS) limits the calls of one turn."""

    def run(state, config):
        messages = list(state.get("messages", []))
        last = messages[-1] if messages else None
        calls = list(getattr(last, "tool_calls", None) or [])
        refused, edited = {}, {}
        limit = _limit("LLM_MAX_TOOL_CALLS", max_calls)
        if limit:
            done = sum(1 for m in messages[_turn_start(messages):] if getattr(m, "type", "") == "tool")
            for c in calls[max(0, limit - done):]:
                refused[c["id"]] = "Tool call limit exceeded. Do not make additional tool calls."
        gated = [c for c in calls if c["name"] in ask and c["id"] not in refused]
        if gated:
            from langgraph.types import interrupt

            answer = interrupt({
                "action_requests": [{"name": c["name"], "args": c["args"], "description": f"Approve this tool call: {c['name']}"} for c in gated],
                "review_configs": [{"action_name": c["name"], "allowed_decisions": ["approve", "edit", "reject"]} for c in gated],
            })
            decisions = answer["decisions"]
            if len(decisions) != len(gated):
                raise ValueError(f"{len(gated)} tool call(s) wait for approval, but {len(decisions)} decision(s) came back")
            for c, decision in zip(gated, decisions):
                if decision["type"] == "edit":
                    edited[c["id"]] = {**c, "args": decision["edited_action"]["args"], "name": decision["edited_action"]["name"]}
                elif decision["type"] == "reject":
                    refused[c["id"]] = decision.get("message") or "not approved"
                elif decision["type"] != "approve":
                    raise ValueError(f"unknown decision {decision['type']!r}: approve, edit or reject")
        changed = [edited.get(c["id"], c) for c in calls]
        allowed = [c for c in changed if c["id"] not in refused]
        results, written = [], {}
        if allowed or not calls:
            asked = [*messages[:-1], last.model_copy(update={"tool_calls": allowed})] if calls else messages
            with _tools_see(state, writes) as written:
                out = tools.invoke({**state, "messages": asked}, config)
            if not isinstance(out, dict):
                return out
            results = list(out["messages"])
        if refused:
            from langchain_core.messages import ToolMessage

            results += [ToolMessage(content=refused[c["id"]], tool_call_id=c["id"], name=c["name"], status="error") for c in calls if c["id"] in refused]
            order = [c["id"] for c in calls]
            results.sort(key=lambda m: order.index(m.tool_call_id))
        if edited:  # the history shows what really ran (same message id: replaced in place)
            results = [last.model_copy(update={"tool_calls": changed}), *results]
        return {"messages": results, **written}

    return run


def _add_messages(left, right):
    """`add_messages` that lets a message be removed twice: agents side by side each trim the history they were given,
    so both may drop the same old message."""
    from langchain_core.messages import RemoveMessage
    from langgraph.graph.message import REMOVE_ALL_MESSAGES, add_messages

    if isinstance(right, list):
        there = {m.id for m in left or []}
        right = [m for m in right if not (isinstance(m, RemoveMessage) and m.id != REMOVE_ALL_MESSAGES and m.id not in there)]
    return add_messages(left, right)


def _trim_history(state, new: list, keep: int = 0, tokens: int = 0, beside: bool = False) -> list:
    """The update of the shared `messages` history: `new`, and when the history would pass `keep` messages or about
    `tokens` tokens, the older ones are removed (the latest message always stays). Each limit comes from the node, else
    LLM_HISTORY_MESSAGES / LLM_HISTORY_TOKENS; neither = keep everything. It replaces the whole list; with `beside`
    (another node writes the history in the same step) it removes single messages, so the others' are not lost."""
    from langchain_core.messages import RemoveMessage
    from langgraph.graph.message import REMOVE_ALL_MESSAGES

    limits = []
    for name, own in (("LLM_HISTORY_MESSAGES", keep), ("LLM_HISTORY_TOKENS", tokens)):
        value = "" if own else os.environ.get(name, "").strip()
        if value:
            try:
                own = int(value)
            except ValueError:
                raise ValueError(f"{name} must be a whole number, got {value!r}") from None
            if own < 0:
                raise ValueError(f"{name} must not be negative, got {value!r}")
        limits.append(own)
    keep, tokens = limits
    if not keep and not tokens:
        return new
    messages = [*state.get("messages", []), *new]
    start = max(0, len(messages) - keep) if keep else 0
    if tokens:
        from langchain_core.messages.utils import count_tokens_approximately

        sizes = [count_tokens_approximately([m]) for m in messages[start:]]
        dropped, total = 0, sum(sizes)
        while dropped < len(sizes) - 1 and total > tokens:
            total -= sizes[dropped]
            dropped += 1
        start += dropped
    if not start:
        return new
    while start < len(messages) and getattr(messages[start], "type", "") == "tool":  # a tool result without its request is refused by providers
        start += 1
    if not beside:
        return [RemoveMessage(id=REMOVE_ALL_MESSAGES), *messages[start:]]
    old = len(messages) - len(new)
    gone = [RemoveMessage(id=m.id) for m in messages[:min(start, old)] if getattr(m, "id", None)]
    return [*gone, *messages[max(start, old):]]


def _guardrails(types: list, strategy: str = "", pattern: str = "") -> list:
    """Guardrails of an agent's model calls: personal data (email, credit_card, ip, mac_address, url) is redacted,
    masked, hashed or refused, and text matching `pattern` stops the run. Each comes from the node, else
    LLM_PII_TYPES / LLM_PII_STRATEGY / LLM_BLOCK_PATTERN; neither = off. Every message the model is given or answers
    with is checked, history included, and the arguments of the tools it asks for. State keys a run was given keep
    their text."""
    types = types or [t.strip() for t in os.environ.get("LLM_PII_TYPES", "").split(",") if t.strip()]
    strategy = strategy or os.environ.get("LLM_PII_STRATEGY", "").strip()
    pattern = pattern or os.environ.get("LLM_BLOCK_PATTERN", "")
    known = ("email", "credit_card", "ip", "mac_address", "url")
    for t in types:
        if t not in known:
            raise ValueError(f"LLM_PII_TYPES: {t!r} is not one of {', '.join(known)}")
    if strategy and strategy not in ("redact", "mask", "hash", "block"):
        raise ValueError(f"LLM_PII_STRATEGY must be redact, mask, hash or block, got {strategy!r}")
    if not types and not pattern:
        return []
    from langchain.agents.middleware import PIIMiddleware

    class _EveryMessage(PIIMiddleware):
        """PIIMiddleware checks only the latest user message and reply; earlier history would reach the model."""

        def _clean(self, state):
            changed = []
            for message in state["messages"]:
                blocks = message.content if isinstance(message.content, list) else [message.content]
                out, hit = [], False
                for block in blocks:
                    text = block if isinstance(block, str) else block.get("text") if isinstance(block, dict) else None
                    if text:
                        new, found = self._process_content(text)
                        if found:
                            block, hit = new if isinstance(block, str) else {**block, "text": new}, True
                    out.append(block)
                update = {"content": out if isinstance(message.content, list) else out[0]} if hit else {}
                calls = getattr(message, "tool_calls", None) or []
                cleaned = [{**call, "args": _guard_value(call["args"], [self])} for call in calls]
                if cleaned != calls:
                    update["tool_calls"] = cleaned
                if update:
                    changed.append(message.model_copy(update=update))
            return {"messages": changed} if changed else None

        def before_model(self, state, runtime):
            return self._clean(state)

        def after_model(self, state, runtime):
            return self._clean(state)

    how = {"strategy": strategy} if strategy else {}
    found = [_EveryMessage(t, **how) for t in types]
    if pattern:
        found.append(_EveryMessage("blocked_text", detector=pattern, strategy="block"))
    return found


def _guard(messages: list, guards: list) -> list:
    """`messages` as the guardrails leave them (they redact, or raise)."""
    for guard in guards:
        messages = [((guard._clean({"messages": [m]}) or {}).get("messages") or [m])[0] for m in messages]
    return messages


def _guard_value(value, guards: list):
    """`value` (text, or lists and dicts of it) as the guardrails leave the text in it."""
    from langchain_core.messages import AIMessage

    if isinstance(value, str):
        return _guard([AIMessage(value)], guards)[0].content if guards else value
    if isinstance(value, list):
        return [_guard_value(v, guards) for v in value]
    if isinstance(value, dict):
        return {k: _guard_value(v, guards) for k, v in value.items()}
    return value


def _summarization(model, after: int = 0, keep: int = 0) -> list:
    """Summarising of older messages: past `after` tokens they are replaced by a summary the agent's model writes,
    keeping the latest `keep` messages as they are.

    "Past `after`" counts what the model was sent: the tokens the provider reported for the last call (old tool
    results may have been cleared from it, see `_context_edits`) plus the messages added since. Without a reported
    number it is an estimate of the whole history.

    Each number comes from the node, else LLM_SUMMARIZE_AFTER / LLM_SUMMARIZE_KEEP. No `after` = off, no `keep` =
    LangChain's own default. `model` makes the model; it is called only when summarising is on.
    """

    def setting(name, own):
        if own:
            return own
        value = os.environ.get(name, "").strip()
        if not value:
            return 0
        try:
            number = int(value)
        except ValueError:
            raise ValueError(f"{name} must be a whole number, got {value!r}") from None
        if number < 0:
            raise ValueError(f"{name} must not be negative, got {value!r}")
        return number

    after = setting("LLM_SUMMARIZE_AFTER", after)
    if not after:
        return []
    from langchain.agents.middleware import SummarizationMiddleware
    from langchain_core.messages.utils import count_tokens_approximately

    class _KeepTaskSummarization(SummarizationMiddleware):
        """SummarizationMiddleware that cannot lose the task.

        The plain one sends the summary model only the last 4000 tokens of the older messages, starting at a user
        message. An agent's only user message is its task, at the start: with large tool results nothing is left, and
        the history, task included, is replaced by "too long to summarize" without a model call. Here the model reads
        all older messages, the latest user message stays word for word, and no summary is an error.
        """

        def before_model(self, state, runtime):
            update = super().before_model(state, runtime)
            if update is None:
                return None

            def asked(m):
                return m.type == "human" and m.additional_kwargs.get("lc_source") != "summarization"

            clear, *messages = update["messages"]
            if not any(map(asked, messages)):
                messages = [m for m in state["messages"] if asked(m)][-1:] + messages
            return {"messages": [clear, *messages]}

        def _should_summarize(self, messages, total_tokens):
            # the history keeps the full text of cleared tool results: go by what the provider was really sent
            for i in range(len(messages) - 1, -1, -1):
                usage = getattr(messages[i], "usage_metadata", None)
                if usage and usage.get("total_tokens"):
                    total_tokens = usage["total_tokens"] + count_tokens_approximately(messages[i + 1:])
                    break
            return super()._should_summarize(messages, total_tokens)

        def _create_summary(self, messages):
            # the full history can be far larger than what was sent: leave out old tool output until it fits `after`
            messages = list(messages)
            size = count_tokens_approximately(messages)
            for i, m in enumerate(messages):
                if size <= after:
                    break
                if m.type == "tool":
                    short = m.model_copy(update={"content": "[earlier tool output left out]"})
                    saved = count_tokens_approximately([m]) - count_tokens_approximately([short])
                    if saved > 0:
                        messages[i], size = short, size - saved
            summary = super()._create_summary(messages)
            if not summary.strip() or summary == "Previous conversation was too long to summarize.":
                raise RuntimeError("summarising gave no summary; unset LLM_SUMMARIZE_AFTER (or the node's setting) to turn it off")
            return summary

    keep = setting("LLM_SUMMARIZE_KEEP", keep)
    return [_KeepTaskSummarization(model=model(), trigger=("tokens", after), trim_tokens_to_summarize=None, **({"keep": ("messages", keep)} if keep else {}))]


def _model_fallback(make, models=()) -> list:
    """Model fallback: when a model call fails, the same call goes to each of these models in turn.

    `models` are the node's own (provider:model), else LLM_FALLBACK_MODELS (comma separated). None = off.
    `make(name)` builds one with the agent's own settings (temperature, reasoning, timeout).
    """
    names = [m for m in models if m] or [m.strip() for m in os.environ.get("LLM_FALLBACK_MODELS", "").split(",") if m.strip()]
    if not names:
        return []
    from langchain.agents.middleware import ModelFallbackMiddleware

    return [ModelFallbackMiddleware(*[make(name) for name in names])]


def _tool_approval(names) -> list:
    """Human approval of tool calls: a call to one of `names` stops the run (an interrupt) until a person answers
    approve, edit (run it with other arguments) or reject (the model reads the reason). Needs a checkpointer.
    """
    if not names:
        return []
    from langchain.agents.middleware import HumanInTheLoopMiddleware

    allowed = {"allowed_decisions": ["approve", "edit", "reject"]}
    return [HumanInTheLoopMiddleware(interrupt_on={name: allowed for name in names}, description_prefix="Approve this tool call")]


_STATE = contextvars.ContextVar("graphelier_state", default=None)
_WRITES = contextvars.ContextVar("graphelier_writes", default=None)


def _state() -> dict:
    """The workflow state for a tool that reads it: a copy of the state its agent was called with."""
    return dict(_STATE.get() or {})


def _write_state(key: str, value) -> None:
    """A tool sets a state key; the node that ran the tool returns it with its own update."""
    writes = _WRITES.get()
    if writes is None or key not in writes[0]:
        raise ValueError(f"this tool may not write state.{key}: name it in the tool's \"Writes state keys\"")
    writes[1].append((key, value))


@contextlib.contextmanager
def _tools_see(state, writes=()):
    """While an agent runs, its tools that read the state (`_state()`) see this one. Gives a dict that holds, once the
    block ends, what they wrote: the last value of a key wins, lists written to the same key are joined."""
    written, calls = {}, []
    token, token_w = _STATE.set(state), _WRITES.set((tuple(writes), calls))
    try:
        yield written
    finally:
        _STATE.reset(token)
        _WRITES.reset(token_w)
        for key, value in calls:
            old = written.get(key)
            written[key] = old + value if isinstance(old, list) and isinstance(value, list) else value


def _routes(reply, routes, router="") -> list:
    """The routes a reply names, for a router that may take several; the last route, with a note, when it names none."""
    text = str(reply or "").lower()
    found = [str(name) for name, _ in routes if re.search(r"(?<![\w-])" + re.escape(str(name).lower()) + r"(?![\w-])", text)]
    return found or [_route(reply, routes, router)]


def _ask_route(llm, prompt, routes, router="", instruction="", structured=False, several=False, send=None):
    """An LLM router's choice. The prompt gets the routes with their descriptions, then the instruction ({routes} = the
    names; empty = a default for the mode). `structured`: the model answers through a tool whose routes must be among the
    names (LangChain `with_structured_output`); otherwise its reply is read by `_route`. `several`: a list of routes,
    which run in parallel. `send`, as (state, key, {route: nodes}): the model gives each route it uses a task, and every
    node of that route runs once per task (LangGraph `Send`), the task in the state key."""
    prompt = _guard_value(prompt, _guardrails([]))
    names = [n for n, _ in routes]
    default = "Answer with exactly one of: {routes}"
    if several:
        default = "Answer with one or more of: {routes}, separated by commas."
    if send:
        default = "Give one task for each piece of work, choosing its route from: {routes}. A route may get several tasks."
    text = (instruction or default).replace("{routes}", ", ".join(names))
    prompt = prompt + "\n\nRoutes:\n" + "\n".join(f"- {n}: {d}" for n, d in routes) + "\n\n" + text
    if not structured and not send:
        reply = _text(_retried(llm, lambda: llm.invoke(prompt)).content)
        return _routes(reply, routes, router) if several else _route(reply, routes, router)
    one = {"type": "string", "enum": names}
    if send:
        task = {"type": "object", "properties": {"route": one, "input": {"type": "string", "description": "What this task is about."}}, "required": ["route", "input"]}
        title, fields = "choose_tasks", {"tasks": {"type": "array", "items": task, "minItems": 1}}
    elif several:
        title, fields = "choose_routes", {"routes": {"type": "array", "items": one, "minItems": 1}}
    else:
        title, fields = "choose_route", {"route": one}
    fields["reason"] = {"type": "string", "description": "One sentence: why."}
    schema = {"title": title, "description": "The route to take.", "type": "object", "properties": fields, "required": list(fields)}
    answer = _retried(llm, lambda: llm.with_structured_output(schema).invoke(prompt))
    answer = answer if isinstance(answer, dict) else {}
    if send:
        state, key, nodes = send
        sends = [Send(node, {**state, key: t.get("input", "")}) for t in answer.get("tasks") or [] for node in nodes.get(t.get("route"), [])]
        return sends or [_route("", routes, router)]
    if several:
        return [n for n in names if n in (answer.get("routes") or [])] or [_route("", routes, router)]
    return _route(answer.get("route", ""), routes, router)


def _mcp_url_problem(url):
    """Why the address of an HTTP MCP server is refused, or None. The editor has the same rules with the same words
    (`mcp::http_url_problem`)."""
    from ipaddress import IPv6Address, ip_address

    if any(c.isspace() for c in url) or "\\" in url:
        return "the URL contains whitespace or a backslash"
    scheme, found, rest = url.partition("://")
    scheme = scheme.lower()
    if not found or scheme not in ("http", "https"):
        return "the URL must use https, or http for a loopback server"
    authority = re.split(r"[/?#]", rest)[0]
    if not authority or "@" in authority:
        return "the URL needs a host and cannot contain user information"
    if "#" in url:
        return "the URL cannot contain a fragment"

    def port(text):
        return re.fullmatch(r"\+?0*[0-9]{1,5}", text) and 0 < int(text) <= 65535

    if authority.startswith("["):
        host, closed, tail = authority[1:].partition("]")
        try:
            IPv6Address(host)
        except ValueError:
            closed = ""
        if not closed or "%" in host:
            return "the URL has an invalid host"
        if tail and not (tail.startswith(":") and port(tail[1:])):
            return "the URL has an invalid port"
    else:
        host, colon, number = authority.partition(":")
        if colon and not port(number):
            return "the URL has an invalid port"
    if not host or "[" in host or "]" in host or host.startswith("."):
        return "the URL has an invalid host or port"
    host = host.rstrip(".").lower()
    loopback = host == "localhost" or host.endswith(".localhost")
    try:
        ip = ip_address(host)
        loopback = loopback or ip.is_loopback and (ip.version == 4 or str(ip) == "::1")
    except ValueError:
        pass
    if scheme == "http" and not loopback:
        return "remote MCP URLs must use https; http is allowed only for localhost or a loopback address"
    return None


_MCP_LISTED = {}
_MCP_SESSIONS = {}  # name -> (event loop on its own thread, session, its tools) of a server that keeps one session


def _mcp_tools(name, server):
    """The tools of MCP server `name` (LangChain's MCP adapters), listed once per process and made callable from
    synchronous nodes: each call opens a session, runs the tool and returns its text. `server`: {"transport": "stdio",
    "command", "args", "env": [names of variables passed on]} or {"transport": "http", "url", "headers": {header: value,
    $VAR read from the environment}}, and "tools": the ones to keep (empty = all). Optional: "session": one session
    for the whole process, opened again after its server has stopped; "resources" / "prompts": also a tool that reads the server's resources / fills its prompts."""
    import asyncio
    import concurrent.futures
    import math
    import sys
    import threading

    try:
        from langchain_mcp_adapters.client import MultiServerMCPClient
    except ImportError as e:
        raise ImportError("MCP servers need the package langchain-mcp-adapters (pip install langchain-mcp-adapters)") from e
    from langchain_core.tools import StructuredTool

    def run(coro, loop=None):
        raw = (os.environ.get("GRAPHLR_MCP_TIMEOUT") or os.environ.get("RELAY_MCP_TIMEOUT") or "60").strip()
        try:
            seconds = float(raw)
        except ValueError:
            seconds = 0
        if not math.isfinite(seconds) or not seconds > 0:
            coro.close()
            raise ValueError(f"MCP server {name}: GRAPHLR_MCP_TIMEOUT must be a number of seconds above 0, not {raw!r}")

        async def limited():
            clock = asyncio.get_running_loop().time
            started = clock()
            try:
                return await asyncio.wait_for(coro, seconds)
            except Exception as e:
                # a client stopped by the limit may raise an error of its own instead of the timeout
                late = clock() - started >= seconds
                if not late and not isinstance(e, asyncio.TimeoutError):
                    raise
                raise TimeoutError(f"MCP server {name} did not answer within {raw} seconds (GRAPHLR_MCP_TIMEOUT)") from None

        if loop is not None:  # a kept session lives on its own loop
            return asyncio.run_coroutine_threadsafe(limited(), loop).result()
        try:
            asyncio.get_running_loop()
        except RuntimeError:
            return asyncio.run(limited())
        with concurrent.futures.ThreadPoolExecutor(1) as pool:  # called from inside an event loop
            return pool.submit(asyncio.run, limited()).result()

    def need(k):
        if k not in os.environ:
            raise ValueError(f"MCP server {name}: {k} is not set")
        return os.environ[k]

    def text(out):
        out = out[0] if isinstance(out, tuple) else out
        if isinstance(out, list):
            return "\n".join(b.get("text", "") if isinstance(b, dict) else str(b) for b in out)
        return str(out)

    def connection():
        if server["transport"] == "http":
            problem = _mcp_url_problem(server["url"])
            if problem:
                raise ValueError(f"MCP server {name}: {problem}")
            headers = {k: re.sub(r"\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?", lambda m: need(m.group(1)), v) for k, v in server.get("headers", {}).items()}
            return {"transport": "streamable_http", "url": server["url"], "headers": headers}
        env = {k: need(k) for k in server.get("env", [])}
        return {"transport": "stdio", "command": server["command"], "args": list(server.get("args", [])), "env": env}

    def client():
        return MultiServerMCPClient({name: connection()})

    def kept():
        """The one session of this server, opened on first use and held until the process ends."""
        with _MCP_SESSIONS.setdefault("", threading.Lock()):
            if name not in _MCP_SESSIONS:
                opened, ready, loop = client(), concurrent.futures.Future(), asyncio.new_event_loop()
                threading.Thread(target=loop.run_forever, daemon=True).start()

                async def hold():
                    try:
                        async with opened.session(name) as session:
                            ready.set_result(session)
                            await asyncio.Event().wait()
                    except BaseException as e:  # noqa: BLE001 - reported to whoever asked for the session
                        if not ready.done():
                            ready.set_exception(e)

                asyncio.run_coroutine_threadsafe(hold(), loop)

                async def opening():
                    return await asyncio.wrap_future(ready)

                _MCP_SESSIONS[name] = (loop, run(opening()), {})
            return _MCP_SESSIONS[name]

    def alive(loop, session):
        """False once the kept session's server has gone. One that is only slow to answer counts as there."""

        async def ping():
            try:
                await asyncio.wait_for(session.send_ping(), 5)
            except asyncio.TimeoutError:
                return True
            except Exception as e:  # noqa: BLE001 - a closed stream, a session the server ended
                return getattr(getattr(e, "error", None), "code", None) == -32601  # the server has no ping
            return True

        return asyncio.run_coroutine_threadsafe(ping(), loop).result()

    def live():
        """The kept session, opened again when its server has stopped since it was last used."""
        entry = kept()
        if alive(entry[0], entry[1]):
            return entry
        with _MCP_SESSIONS[""]:
            if _MCP_SESSIONS.get(name) is entry:  # another thread may have opened the new one already
                del _MCP_SESSIONS[name]
                print(f"MCP server {name} stopped: opening a new session (what the old one held is gone)", file=sys.stderr, flush=True)
        return kept()

    def using(make):
        """Runs `make(session)` in this server's session: the kept one, else one of its own."""
        if server.get("session"):
            loop, session, _ = live()
            return run(make(session), loop)

        async def once():
            async with client().session(name) as session:
                return await make(session)

        return run(once())

    if name not in _MCP_LISTED:
        if server.get("session"):
            from langchain_mcp_adapters.tools import load_mcp_tools

            _MCP_LISTED[name] = using(load_mcp_tools)
        else:
            _MCP_LISTED[name] = run(client().get_tools(server_name=name))
    def call(tool, args):
        if not server.get("session"):
            return run(tool.ainvoke(args))
        # a listed tool is bound to the session it was listed in: take the one of the session that is open now
        loop, session, tools = live()
        if not tools:
            from langchain_mcp_adapters.tools import load_mcp_tools

            tools.update((t.name, t) for t in run(load_mcp_tools(session), loop))
        if tool.name not in tools:
            raise ValueError(f"MCP server {name}: it no longer has the tool {tool.name!r}")
        return run(tools[tool.name].ainvoke(args), loop)

    keep = set(server.get("tools") or [])
    out = [
        StructuredTool(name=t.name, description=t.description or t.name, args_schema=t.args_schema, func=(lambda t: lambda **kw: text(call(t, kw)))(t))
        for t in _MCP_LISTED[name]
        if not keep or t.name in keep
    ]
    if server.get("resources"):
        known = "".join(f"\n- {r.uri}: {r.description or r.name}" for r in using(lambda s: s.list_resources()).resources)

        def read_resource(uri: str) -> str:
            got = using(lambda s: s.read_resource(uri))
            return "\n".join(getattr(c, "text", None) or f"(binary content, {c.mimeType})" for c in got.contents)

        about = f"Read a resource of the {name} server by its URI." + (f" Resources:{known}" if known else "")
        out.append(StructuredTool.from_function(read_resource, name=f"{name}_read_resource", description=about))
    if server.get("prompts"):
        known = "".join(f"\n- {p.name}({', '.join(a.name for a in p.arguments or [])}): {p.description or ''}" for p in using(lambda s: s.list_prompts()).prompts)

        def get_prompt(prompt: str, arguments: dict | None = None) -> str:
            got = using(lambda s: s.get_prompt(prompt, {k: str(v) for k, v in (arguments or {}).items()}))
            return "\n".join(f"{m.role}: {getattr(m.content, 'text', None) or m.content}" for m in got.messages)

        about = f"Get a prompt of the {name} server, filled with its arguments." + (f" Prompts:{known}" if known else "")
        out.append(StructuredTool.from_function(get_prompt, name=f"{name}_get_prompt", description=about))
    return out


def _exceptions(names):
    """The exception classes a retry policy retries on, by name: built-in (`ValueError`) or `module.Class`."""
    import builtins
    import importlib

    found = []
    for name in names:
        module, _, cls = name.rpartition(".")
        try:
            e = getattr(importlib.import_module(module), cls, None) if module else getattr(builtins, name, None)
        except ImportError:
            e = None
        if not (isinstance(e, type) and issubclass(e, BaseException)):
            raise ValueError(f"retry on: “{name}” is not an exception class that can be imported")
        found.append(e)
    return tuple(found)


def _on_error(key, target):
    """A node's error handler: writes "<node>: <ErrorType>: <message>" into the state key and goes on at `target`."""
    from langgraph.errors import NodeError
    from langgraph.types import Command

    def handler(state, error: NodeError):
        return Command(update={key: f"{error.node}: {type(error.error).__name__}: {error.error}"}, goto=target)

    return handler


def _sync_also(t):
    """Lets an async tool (`async def`) run in a synchronous agent too: a call without a running event loop runs the
    coroutine to its end there, a call from inside one runs it in a worker thread."""
    import asyncio
    import concurrent.futures

    def call(**kwargs):
        try:
            asyncio.get_running_loop()
        except RuntimeError:
            return asyncio.run(t.coroutine(**kwargs))
        with concurrent.futures.ThreadPoolExecutor(1) as pool:
            return pool.submit(asyncio.run, t.coroutine(**kwargs)).result()

    t.func = call
    return t


def _bounded(fn, seconds=0.0):
    """A node function that LangGraph can run synchronously: an `async def` one runs its coroutine to the end, and
    with `seconds` a call gives up after that many seconds with TimeoutError (retries and "on failure" then apply).
    Async code is cancelled; synchronous code cannot be stopped, so it finishes in a background thread, unused."""
    import asyncio
    import contextvars
    import functools
    import inspect
    import threading

    def late():
        return TimeoutError(f"node {fn.__name__} took longer than {seconds:g} s")

    if inspect.iscoroutinefunction(fn):

        @functools.wraps(fn)
        def node(state):
            try:
                return asyncio.run(asyncio.wait_for(fn(state), seconds) if seconds else fn(state))
            except asyncio.TimeoutError:
                raise late() from None

        return node
    if not seconds:
        return fn

    @functools.wraps(fn)
    def node(state):
        box, ctx = {}, contextvars.copy_context()

        def work():
            try:
                box["value"] = ctx.run(fn, state)
            except BaseException as e:  # noqa: BLE001 - raised again in the caller
                box["error"] = e

        # a daemon thread: an abandoned call never keeps the process alive at exit
        t = threading.Thread(target=work, daemon=True)
        t.start()
        t.join(seconds)
        if t.is_alive():
            raise late()
        if "error" in box:
            raise box["error"]
        return box["value"]

    return node


def _subgraph_call(graph, state, inputs, outputs, start):
    """Runs a subgraph as one step: its input is `start` (its own initial values) with `inputs` [(its key, this
    workflow's key)] filled from the state; returns `outputs` [(this workflow's key, its key)] from its final state."""
    steps = [name for name in graph.nodes if name != "__start__"]  # the run log shows these under this node
    result = graph.invoke({**start, **{key: state[here] for key, here in inputs if here in state}}, {"metadata": {"graphelier_steps": steps}})
    return {here: result[key] for here, key in outputs if key in result}


def subgraph_keys(n, parent, child):
    """nodegen::subgraph_keys: the node's key pairs, else every key both workflows have (in the subgraph's field order)."""
    trimmed = lambda v: [(a.strip(), b.strip()) for a, b in v if a.strip() and b.strip()]  # noqa: E731
    shared = [k for k, _ in child if any(p == k for p, _ in parent)]
    ins, outs = trimmed(n.cfg["subgraph_inputs"]), trimmed(n.cfg["subgraph_outputs"])
    ins = ins if ins or n.cfg["subgraph_inputs"] else [(k, k) for k in shared]
    outs = outs if outs or n.cfg["subgraph_outputs"] else [(k, k) for k in shared]
    return ins, outs


def is_approval(value):
    """An interrupt of `_tool_approval` (LangChain's HITL request) rather than a question of a Human node."""
    return isinstance(value, dict) and isinstance(value.get("action_requests"), list)


def approval_text(value):
    """An approval request as one readable question (the run log, the --human error)."""
    calls = "; ".join(f"{a.get('name')}({_clip(json.dumps(a.get('args'), ensure_ascii=False, default=str), 300)})" for a in value["action_requests"])
    return (
        f"Approve the tool call {calls}? Reply approve (or yes) to run it, "
        '{"args": {...}} to run it with other arguments, or anything else to reject it (the model reads your reply as the reason).'
    )


APPROVE_WORDS = ("approve", "approved", "yes", "y", "ok", "okay")


def approval_answer(value, reply):
    """The resume value of an approval request, from a person's reply: approve / yes / ok approves every call,
    {"args": {..}} runs each call with these arguments, a list of LangChain decisions (or {"decisions": [..]}) is
    passed on as it is, anything else rejects every call with the reply as the reason (an empty one: "not approved")."""
    actions = value["action_requests"]
    if isinstance(reply, str) and reply.strip()[:1] in ("{", "["):
        try:
            reply = json.loads(reply)
        except ValueError:
            pass
    if isinstance(reply, dict) and isinstance(reply.get("decisions"), list):
        return reply
    if isinstance(reply, list):
        return {"decisions": reply}
    if isinstance(reply, dict) and isinstance(reply.get("args"), dict):
        return {"decisions": [{"type": "edit", "edited_action": {"name": a["name"], "args": reply["args"]}} for a in actions]}
    text = reply if isinstance(reply, str) else json.dumps(reply, ensure_ascii=False, default=str)
    if text.strip().lower().rstrip(".!") in APPROVE_WORDS:
        return {"decisions": [{"type": "approve"} for _ in actions]}
    return {"decisions": [{"type": "reject", "message": text.strip() or "not approved"} for _ in actions]}


def commands(n):
    """model::Node::commands: an Update-state node with branches picks its next node itself (Command)."""
    return n.kind == "update_state" and bool(n.rules)


def code_routes(n):
    """model::Node::code_routes: a Tool node whose code returns Command(goto=..)."""
    return n.kind == "tool" and n.cfg["goto_code"]


def _workflow_bytes(d, children=()) -> bytes:
    """What a run of definition `d` depends on, for `_cache_key`: everything but layout, notes and secret values; `children`
    are the same of its subgraph projects."""
    nodes = [[n.ident, n.kind, n.name, n.rules, n.cfg] for n in d.nodes]
    edges = [[e.src.ident, e.port, e.dst.ident, e.to_port, e.kind] for e in d.edges]
    tools = [{k: v for k, v in vars(t).items() if k not in ("origin", "library")} for t in d.tools]
    env = [[e["name"], "" if e["secret"] else e["value"]] for e in d.env]
    parts = [d.name, d.settings, env, d.mcp_servers, d.state, tools, nodes, edges]
    return json.dumps(parts, sort_keys=True, default=str).encode() + b"".join(children)


def reliability_options(d, n, CachePolicy, RetryPolicy, workflow=b""):
    """export::reliability_args: the add_node options of a node's retry, cache, defer and error-handler settings."""
    c, kw = n.cfg, {}
    if c["retry"] > 0:
        p = {"max_attempts": c["retry"]}
        for k, arg in (("retry_initial", "initial_interval"), ("retry_backoff", "backoff_factor"), ("retry_max_interval", "max_interval")):
            if c[k] > 0:
                p[arg] = c[k]
        if c["retry_no_jitter"]:
            p["jitter"] = False
        on = [e.strip() for e in c["retry_on"] if e.strip()]
        if on:
            p["retry_on"] = _exceptions(on)
        kw["retry_policy"] = RetryPolicy(**p)
    if c["cache"]:
        kw["cache_policy"] = CachePolicy(key_func=_cache_key(workflow), ttl=c["cache_ttl"] if c["cache_ttl"] > 0 else None)
    if c["defer"]:
        kw["defer"] = True
    target = c["on_error"].strip()
    if target:
        t = d.node(target)
        kw["error_handler"] = _on_error(error_key_of(c), "__end__" if t is not None and t.kind == "end" else target)
    return kw


def error_key_of(c):
    """model::error_key_of: the state key a node's error handler writes."""
    return c["error_key"].strip() or "error"


def reliability_problems(d, n):
    """model::Graph::reliability_issues: retry, cache and error-handler settings, the same texts."""
    c, out = n.cfg, []
    details = c["retry_initial"] > 0 or c["retry_backoff"] > 0 or c["retry_max_interval"] > 0 or c["retry_no_jitter"] or c["retry_on"]
    if details and c["retry"] == 0:
        out.append(f"{n.name}: retry settings are set but retry attempts is 0")
    if 0 < c["retry_backoff"] < 1:
        out.append(f"{n.name}: retry backoff must be at least 1")
    if c["retry_initial"] > 0 and 0 < c["retry_max_interval"] < c["retry_initial"]:
        out.append(f"{n.name}: the longest retry wait is shorter than the first one")
    for e in (x.strip() for x in c["retry_on"]):
        if not e or not all(is_py_ident(p) for p in e.split(".")):
            out.append(f"{n.name}: retry on “{e}” is not an exception name (ValueError, module.ErrorClass)")
    if not c["cache"] and c["cache_ttl"] > 0:
        out.append(f"{n.name}: a cache lifetime is set but caching is off")
    if c["timeout"] > 0 and n.kind == "human":
        out.append(f"{n.name}: a timeout does not apply to a human input node")
    if c["timeout"] > 0 and n.kind == "tool_node":
        out.append(f"{n.name}: a timeout does not apply to a tool node")
    if c["code_async"] and n.kind != "tool":
        out.append(f"{n.name}: only a Python step can have async code")
    target = c["on_error"].strip()
    if not target:
        if c["error_key"].strip():
            out.append(f"{n.name}: an error key is set but no node to go on at when it fails")
        return out
    t = next((x for x in d.nodes if x.ident == target), None)
    if t is None:
        out.append(f"{n.name}: on failure goes on at “{target}”, which is not a node of this workflow")
    elif t is n:
        out.append(f"{n.name}: on failure cannot go on at itself")
    elif t.kind in ("start", "conditional"):
        out.append(f"{n.name}: on failure goes on at “{target}”, which is a {KIND_LABELS[t.kind]} (pick a node that does work, or End)")
    k = c["error_key"].strip()
    if k and not is_py_ident(k):
        out.append(f"{n.name}: error key “{k}” is not a valid Python name")
    return out


def is_asked(d, n):
    """model::Graph::is_asked: an agent of this workflow asks `n`."""
    return n.kind == "agent" and any(a.kind == "agent" and n.ident in (s.strip() for s in a.cfg["subagents"]) for a in d.nodes)


def is_helper(d, n):
    """model::Graph::is_helper: asked, and no edge, handoff or "on failure" leads to or from it: only a tool."""
    return (is_asked(d, n)
            and not any(e.src is n or e.dst is n for e in d.edges)
            and not any(a.cfg["on_error"].strip() == n.ident or (a.kind == "agent" and n.ident in (h.strip() for h in a.cfg["handoffs"])) for a in d.nodes))


def _asks(d, start, target, seen):
    n = next((x for x in d.nodes if x.kind == "agent" and x.ident == start), None)
    for s in (s.strip() for s in (n.cfg["subagents"] if n else [])):
        if s == target:
            return True
        if s not in seen:
            seen.add(s)
            if _asks(d, s, target, seen):
                return True
    return False


def subagent_problems(d, n):
    """model::Graph::subagent_issues: same rules and texts."""
    out, seen = [], []
    for s in (s.strip() for s in n.cfg["subagents"]):
        t = next((x for x in d.nodes if x.ident == s), None)
        if s in seen:
            out.append(f"{n.name}: asks “{s}” twice")
        elif t is None:
            out.append(f"{n.name}: asks “{s}”, which is not a node of this workflow")
        elif t is n:
            out.append(f"{n.name}: cannot ask itself")
        elif t.kind != "agent":
            out.append(f"{n.name}: asks “{s}”, which is not an AI agent")
        elif _asks(d, s, n.ident, set()):
            out.append(f"{n.name}: asks “{s}”, which asks it back (a cycle)")
        if any(x.name == f"ask_{s}" for x in d.tools):
            out.append(f"{n.name}: the tool “ask_{s}” has the name Graphelier gives the sub-agent “{s}”")
        seen.append(s)
    if not is_asked(d, n):
        return out
    c = n.cfg
    if not c["ask_description"].strip():
        out.append(f"{n.name}: other agents ask it, so say when to ask it")
    if any(h.strip() for h in c["handoffs"]):
        out.append(f"{n.name}: an agent that is asked cannot hand off")
    if any(t.strip() for t in c["approve_tools"]):
        out.append(f"{n.name}: an agent that is asked cannot have “ask first” tools")
    settings = c["retry"] > 0 or c["cache"] or c["defer"] or c["timeout"] > 0 or c["on_error"].strip() or c["pause_before"] or c["pause_after"]
    if settings and is_helper(d, n):
        out.append(f"{n.name}: retry, cache, timeout, failure and pause settings do not apply to an agent that is only asked")
    return out


def handoff_problems(d, n):
    """model::Graph::handoff_issues: an agent hands off to other nodes that do work, each once."""
    out, seen = [], []
    for h in n.cfg["handoffs"]:
        h = h.strip()
        t = next((x for x in d.nodes if x.ident == h), None)
        if h in seen:
            out.append(f"{n.name}: hands off to “{h}” twice")
        elif t is None:
            out.append(f"{n.name}: hands off to “{h}”, which is not a node of this workflow")
        elif t is n:
            out.append(f"{n.name}: cannot hand off to itself")
        elif t.kind in ("start", "end", "conditional"):
            out.append(f"{n.name}: hands off to “{h}”, which is a {KIND_LABELS[t.kind]} (hand off to a node that does work)")
        seen.append(h)
    return out


def router_target_problems(d, n):
    """model::Graph::router_target_issues: in LangGraph a router is not a node, so no branch can lead to one; same text."""
    if n.kind != "conditional" and not commands(n):
        return []
    return [
        f"{n.name}: branch “{name}” goes straight to “{t.name}”, which is a {KIND_LABELS[t.kind]} (put a node between them, for example a Merge)"
        for port, (name, _) in enumerate(n.rules)
        for t in targets(d, n, port)
        if t.kind == "conditional"
    ]


def maps(n):
    """model::Node::maps: a rule router in "for each item" mode."""
    return n.kind == "conditional" and not n.cfg["llm_router"] and bool(n.cfg["map_over"].strip())


def map_problems(d, n):
    """model::Graph::map_issues: the keys, the two branches, and a reducer on what the workers write."""
    out, c = [], n.cfg
    lst, item = c["map_over"].strip(), c["map_as"].strip()
    for what, k in (("list key", lst), ("item key", item)):
        if not k:
            out.append(f"{n.name}: the {what} is empty")
        elif not is_py_ident(k):
            out.append(f"{n.name}: {what} “{k}” is not a valid Python name")
    if c["map_payload"].strip():
        try:
            ast.parse(py_expr(c["map_payload"].strip()), mode="eval")
        except SyntaxError as e:
            out.append(f"{n.name}: the worker input is not a Python expression: {e.msg}")
    if item and item == lst:
        out.append(f"{n.name}: the item key must differ from the list key “{lst}”")
    if len(n.rules) != 2:
        out.append(f"{n.name}: a “for each item” router has two branches: each item, then the default for an empty list")
        return out
    if len(targets(d, n, 1)) > 1:
        out.append(f"{n.name}: the branch for an empty list can go to one node only")
    types = all_state_fields(d)
    for w in targets(d, n, 0):
        if w.kind == "end":
            out.append(f"{n.name}: each item has to go to a node, not to End")
            continue
        for k in node_writes(d, w):
            if not any(f == k and has_reducer(t) for f, t in types):
                out.append(f"“{w.name}” runs once per item of “{lst}”, in parallel, and writes “{k}”: give “{k}” a reducer on State & tools "
                           f"(for example “list (each node appends)”)")
    return out


def returned_keys(code):
    """model::returned_keys: the state keys every `return {...}` of a tool's code (a function body) names. A return of
    anything else could be any keys, so then none are known; returns of functions defined inside are not the node's."""
    body = "\n".join("    " + line for line in code.split("\n"))
    try:
        tree = ast.parse(f"async def _():\n{body}\n    pass\n")
    except SyntaxError:
        return []
    known = None
    todo = list(tree.body[0].body)
    while todo:
        node = todo.pop(0)
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef, ast.Lambda)):
            continue
        if isinstance(node, ast.Return):
            value = node.value
            if value is None:
                keys = []
            elif isinstance(value, ast.Dict):
                keys = [k.value for k in value.keys if isinstance(k, ast.Constant) and isinstance(k.value, str)]
            else:
                return []
            known = keys if known is None else [k for k in known if k in keys]
        todo[:0] = list(ast.iter_child_nodes(node))
    return known or []


def tool_write_keys(d, n):
    """model::Graph::tool_write_keys: the state keys the tools of `n` may write."""
    names = [x.strip() for x in n.cfg["tools"]]
    return list(dict.fromkeys(k for name in names for t in d.tools if t.name == name for k in t.writes))


def node_writes(d, n):
    """model::Graph::node_writes: the state keys a node writes, as far as the definition tells."""
    c = n.cfg
    if n.kind == "agent":
        out = [c["output_key"].strip()] + (["messages"] if c["use_history"] else []) + ([conversation_key(n.ident)] if c["resume"] else [])
    elif n.kind == "model":
        out = [c["output_key"].strip(), "messages"]
    elif n.kind == "tool_node":
        out = ["messages"]
    elif n.kind == "human":
        out = [c["answer_key"].strip()]
    elif n.kind == "update_state":
        out = [k.strip() for k, _ in c["updates"]]
    elif n.kind == "tool":
        out = returned_keys(c["code"])
    elif n.kind == "subgraph":
        out = [k.strip() for k, _ in c["subgraph_outputs"]]
    else:
        out = []
    if n.kind in ("agent", "tool_node"):
        out += tool_write_keys(d, n)
    if c["on_error"].strip():
        out.append(error_key_of(c))
    return [k for i, k in enumerate(out) if k and (i == 0 or out[i - 1] != k)]


def _side_by_side(d):
    """model::Graph::side_by_side: (key, node index, node index) of every key that two nodes of different branches of a
    fan-out write in the same step. The same step-by-step walk."""
    seen = []
    for src in d.nodes:
        by_port = {}
        for e in d.edges:
            if e.src is src and e.kind != "dynamic":
                targets = by_port.setdefault(e.port, [])
                if e.dst not in targets:
                    targets.append(e.dst)
        for targets in (v for v in by_port.values() if len(v) > 1):
            frontier = [(t, b) for b, t in enumerate(targets)]
            for _ in range(len(d.nodes)):
                writers = [(k, d.nodes.index(n), b) for n, b in frontier for k in node_writes(d, n)]
                for i, (k, a, ba) in enumerate(writers):
                    for k2, b, bb in writers[i + 1:]:
                        if k == k2 and a != b and ba != bb:
                            item = (k, min(a, b), max(a, b))
                            if item not in seen:
                                seen.append(item)
                nxt = []
                for n, b in frontier:
                    if n.kind == "end":
                        continue
                    for e in d.edges:
                        if e.src is n and e.kind != "dynamic":
                            step = (e.dst, -1 if e.kind == "join" else b)
                            if step not in nxt:
                                nxt.append(step)
                if not nxt:
                    break
                frontier = nxt
    return sorted(seen, key=lambda x: (x[1], x[2], x[0]))


def sends_tasks(n):
    """model::Node::sends_tasks: an LLM router that hands each branch it uses one or more tasks."""
    return n.kind == "conditional" and n.cfg["llm_router"] and bool(n.cfg["router_send"].strip())


def picks_many(n):
    """model::Node::picks_many: an LLM router that can take several branches in one step."""
    return sends_tasks(n) or (n.kind == "conditional" and n.cfg["llm_router"] and n.cfg["router_multi"])


def send_problems(d, n):
    """model::Graph::send_issues, same texts."""
    out, key = [], n.cfg["router_send"].strip()
    if not is_py_ident(key):
        out.append(f"{n.name}: task key “{key}” is not a valid Python name")
    types = all_state_fields(d)
    for i in range(len(n.rules)):
        for w in targets(d, n, i):
            if w.kind == "end":
                out.append(f"{n.name}: a task has to go to a node, not to End")
                continue
            for k in node_writes(d, w):
                if not any(f == k and has_reducer(t) for f, t in types):
                    out.append(f"“{w.name}” runs once per task, in parallel, and writes “{k}”: give “{k}” a reducer on State & tools (for example “list (each node appends)”)")
    return out


def _history_beside(d, n):
    """model::Graph::writes_history_beside: `n` writes `messages` while another node does, so it never trims."""
    if "messages" not in node_writes(d, n):
        return False
    if any(n in targets(d, m, 0) for m in d.nodes if maps(m)) or any(n in targets(d, m, i) for m in d.nodes if sends_tasks(m) for i in range(len(m.rules))):
        return True
    i = d.nodes.index(n)
    return any(k == "messages" and i in (a, b) for k, a, b in _side_by_side(d))


def _trims_by_id(d):
    """model::Graph::trims_beside_by_id: nodes writing the history side by side may trim it by removing single messages:
    with the standard `messages` field, and no subgraph writing it beside them."""
    return any(k == "messages" and t == MESSAGES_TYPE for k, t in all_state_fields(d)) and not any(n.kind == "subgraph" and _history_beside(d, n) for n in d.nodes)


def _needs_tolerant_history(d):
    """model::Graph::needs_tolerant_history: some node that can trim writes the history beside another."""
    trims = lambda n: n.kind == "model" or (n.kind == "agent" and n.cfg["use_history"])
    return _trims_by_id(d) and any(trims(n) and _history_beside(d, n) for n in d.nodes)


def parallel_write_problems(d):
    """model::Graph::parallel_write_issues: two nodes side by side that write one key without a reducer (LangGraph's
    InvalidUpdateError), and a node that trims the history while another writes it. The same messages."""
    types = all_state_fields(d)
    reduced = lambda k: any(f == k and has_reducer(t) for f, t in types)  # noqa: E731
    out = []
    for n in d.nodes:
        keep = n.cfg["keep_history"] or n.cfg["keep_history_tokens"]
        if keep > 0 and (n.kind == "model" or (n.kind == "agent" and n.cfg["use_history"])) and _history_beside(d, n) and not _trims_by_id(d):
            out.append(f"{n.name}: limits the history but writes it beside another node, so trimming would lose messages: set the limit on a node that runs alone")
        if n.kind == "model" and n.cfg["summarize_after"] > 0 and _history_beside(d, n):
            out.append(f"{n.name}: summarises the history beside another node, so messages would be lost: set it on a node that runs alone")
    for k, a, b in _side_by_side(d):
        if reduced(k):
            continue
        out.append(f"“{d.nodes[a].name}” and “{d.nodes[b].name}” run in parallel and both write “{k}”: give “{k}” a reducer on State & tools "
                   f"(for example “list (each node appends)”), or let only one of them write it")
    return out


def guardrail_problems(n):
    """model::Graph::guardrail_issues, same texts."""
    out, c = [], n.cfg
    known = ("email", "credit_card", "ip", "mac_address", "url")
    for t in (t.strip() for t in c["pii_types"]):
        if t not in known:
            out.append(f"{n.name}: “{t}” is not a kind of personal data Graphelier can find; use one of {', '.join(known)}")
    strategy = c["pii_strategy"].strip()
    if strategy and strategy not in ("redact", "mask", "hash", "block"):
        out.append(f"{n.name}: “{strategy}” is not one of redact, mask, hash, block")
    return out


def approval_problems(n):
    c = n.cfg
    return [f"{n.name}: asks for approval of “{t}”, a tool it does not use" for t in (t.strip() for t in c["approve_tools"]) if not any(x.strip() == t for x in c["tools"])]


def fallback_problems(n):
    return [f"{n.name}: fallback model “{m}” is not provider:model or $VARIABLE" for m in (m.strip() for m in n.cfg["fallback_models"]) if not m or (not m.startswith("$") and ":" not in m)]


def node_key_and_rule_problems(n):
    """src/model.rs `Graph::node_key_and_rule_issues`: state keys a node writes are Python names, and a rule-based
    router's default branch is last and only last (the last branch is returned unconditionally). Expression syntax is
    checked by compiling the code units (`units`), which `problems_of` does afterwards."""
    out, c = [], n.cfg

    def key(what, k):
        k = k.strip()
        if k and not is_py_ident(k):
            out.append(f"{n.name}: {what} “{k}” is not a valid Python name")
        elif k == "remaining_steps":
            out.append(f"{n.name}: {what} “{k}” is set by LangGraph and can't be written")

    if n.kind == "agent":
        key("output key", c["output_key"])
        for k in c["context_keys"]:
            key("context key", k)
        out.extend(f"{n.name}: {p}" for p in answer_problems(c["answer_fields"]) + option_problems(c))
    elif n.kind == "model":
        key("output key", c["output_key"])
        out.extend(f"{n.name}: {p}" for p in option_problems(c))
        out.extend(guardrail_problems(n))
    elif n.kind == "human":
        key("answer key", c["answer_key"])
    elif n.kind == "update_state":
        for k, _ in c["updates"]:
            key("update key", k)
    elif n.kind == "subgraph":
        for a, b in c["subgraph_inputs"] + c["subgraph_outputs"]:
            key("subgraph key", a)
            key("subgraph key", b)
    if n.kind == "conditional" or commands(n):
        if not n.rules:
            out.append(f"{n.name} has no branches")
        elif maps(n):
            pass  # map_problems (it needs the graph)
        elif not c["llm_router"] or commands(n):
            last = len(n.rules) - 1
            for i, (name, expr) in enumerate(n.rules):
                if expr is None and i != last:
                    out.append(f"{n.name}: branch “{name}” has no condition (only the last branch, the default, may have none)")
                elif expr is not None and i == last:
                    out.append(f"{n.name}: the last branch “{name}” has a condition, but the last branch is the default and its condition is ignored")
    return out


def problems_of(d, check_env=True):
    """What is wrong with the workflow (src/model.rs `Graph::issues` plus a syntax check of every piece of code)."""
    out = []
    shared = d.settings["shared_prompt_file"].strip().replace("\\", "/")
    if shared.startswith("/") or shared[1:2] == ":" or ".." in shared.split("/"):
        out.append(f"The shared instructions file must be a path inside the project folder, not “{d.settings['shared_prompt_file'].strip()}”")
    starts = [n for n in d.nodes if n.kind == "start"]
    if not starts:
        out.append("No Start node")
    if not any(n.kind == "end" for n in d.nodes):
        out.append("No End node")
    for n in d.nodes:
        # a handoff, or another node's "on failure, go on at", is a way in
        handed = any((a.kind == "agent" and n.ident in (h.strip() for h in a.cfg["handoffs"])) or a.cfg["on_error"].strip() == n.ident for a in d.nodes)
        helper = is_helper(d, n)
        if n.inputs() > 0 and not any(e.dst is n for e in d.edges) and not handed and not helper:
            out.append(f"{n.name} has no incoming edge")
        for p in range(0 if helper else n.outputs()):
            if not any(e.src is n and e.port == p for e in d.edges):
                out.append(f"{n.name} has an unconnected output")
                break
        out.extend(router_target_problems(d, n))
        if n.kind in ("start", "end"):
            continue
        if not is_py_ident(n.ident):
            out.append(f"{n.name}: “{n.ident}” is not a valid Python name")
        c = n.cfg
        if n.kind == "agent":
            if not d.model_of(c["model"]):
                out.append(f"{n.name} has no model (set one, or settings.default_model)")
            if not c["output_key"].strip() and not helper:
                out.append(f"{n.name} has no output key")
            for t in c["tools"]:
                if t.startswith("mcp:"):
                    if not any(m["name"] == t[4:].strip() for m in d.mcp_servers):
                        out.append(f"{n.name} uses the unknown MCP server “{t[4:].strip()}”")
                elif not any(x.name == t for x in d.tools):
                    out.append(f"{n.name} uses the unknown tool “{t}”")
            if c["top_p"] is not None and not 0 <= c["top_p"] <= 1:  # model.rs, same texts
                out.append(f"{n.name}: top_p must be between 0 and 1")
            out.extend(approval_problems(n))
            out.extend(guardrail_problems(n))
            out.extend(fallback_problems(n))
        elif n.kind == "human" and not c["answer_key"].strip():
            out.append(f"{n.name} has no answer key")
        elif n.kind == "subgraph" and not c["subgraph"].strip():
            out.append(f"{n.name} has no subgraph project")
        elif n.kind == "conditional":
            names = []
            for name, _ in n.rules:
                if name in names:
                    out.append(f"{n.name} has two branches named “{name}”")
                names.append(name)
                if not name.strip():
                    out.append(f"{n.name} has an unnamed branch")
            if c["llm_router"] and not d.model_of(c["router_model"]):
                out.append(f"{n.name} has no router model")
        out.extend(node_key_and_rule_problems(n))
        if n.kind == "model":
            out.extend(fallback_problems(n))
        if n.kind == "tool_node":
            out.extend(approval_problems(n))
            if not n.cfg["tools"]:
                out.append(f"{n.name}: has no tools to run")
        if code_routes(n) and any(e.src is n and (e.kind == "join" or e.dst.kind == "conditional") for e in d.edges):
            out.append(f"{n.name}: its code picks the next node, so it cannot connect to a router or a join")
        if maps(n) and n.rules:
            out.extend(map_problems(d, n))
        if n.kind == "agent" and is_asked(d, n) and tool_write_keys(d, n):
            out.append(f"{n.name}: another agent asks it, so what its tools write to the state would be lost: remove “Writes state keys” from its tools")
        if sends_tasks(n):
            out.extend(send_problems(d, n))
        if n.kind == "agent":
            out.extend(handoff_problems(d, n))
            out.extend(subagent_problems(d, n))
        if n.kind not in ("start", "end", "conditional"):
            out.extend(reliability_problems(d, n))
        if commands(n) and any(e.src is n and e.kind == "join" for e in d.edges):
            out.append(f"{n.name}: a node that picks its next node cannot be one of the sources of a join")
    out.extend(parallel_write_problems(d))
    declared = []
    for k, t in d.state:
        k = k.strip()
        if not is_py_ident(k):
            out.append(f"State field “{k}” is not a valid Python name")
        if not type_allowed(t):
            out.append(f"State field “{k}” has a type Graphelier does not accept: use types such as str, list[str], Optional[int] or Annotated[list, operator.add]")
        if k in declared:
            out.append(f"Two state fields are named “{k}”")
        declared.append(k)
    seen = []
    for t in d.tools:
        if not is_py_ident(t.name):
            out.append(f"Tool “{t.name}” is not a valid Python name")
        if t.name in seen:
            out.append(f"Two tools are named “{t.name}”")
        seen.append(t.name)
        if not t.description.strip():
            out.append(f"Tool “{t.name}” needs a description (the model reads it)")
        out.extend(tool_option_problems(t))
    servers = []
    for m in d.mcp_servers:  # mcp.rs McpServer::problems, same texts
        nm = m["name"]
        if nm in servers:
            out.append(f"Two MCP servers are named “{nm}”")
        servers.append(nm)
        if not is_py_ident(nm):
            out.append(f"MCP server “{nm}” is not a valid name (letters, digits and _)")
        if m["transport"] == "stdio" and not m["command"].strip():
            out.append(f"MCP server “{nm}”: a stdio server needs a command")
        elif m["transport"] == "http" and not m["url"].strip():
            out.append(f"MCP server “{nm}”: an http server needs a URL")
        elif m["transport"] not in ("stdio", "http"):
            out.append(f"MCP server “{nm}”: transport “{m['transport']}” is not stdio or http")
        for v in m["env"]:
            if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", v.strip()):
                out.append(f"MCP server “{nm}”: “{v}” is not an environment variable name")
        for h in m["headers"]:
            if not h.strip() or ":" in h:
                out.append(f"MCP server “{nm}”: header “{h}” is not a header name")
        for h, v in m["headers"].items():
            if _literal_secret(h, v):
                var = re.sub(r"[^A-Za-z0-9]", "_", h.strip()).upper()
                var = "_" + var if var[:1].isdigit() else var
                out.append(f"MCP server “{nm}”: header “{h}” holds a literal secret; write it as $VARIABLE (it is saved as ${{{var}}})")
        if _url_secret(m["url"]):
            out.append(f"MCP server “{nm}”: the URL holds a secret; pass it in a header as $VARIABLE (it is left out of saved files)")
        if m["transport"] != "http":
            if Scrubber([]).prefixed.search(m["command"]):
                out.append(f"MCP server “{nm}”: the command holds a literal secret; pass it on as a variable (it is left out of saved files)")
            for i, arg in enumerate(m["args"]):
                if _secret_arg(m["args"][i - 1] if i else "", arg):
                    out.append(f"MCP server “{nm}”: argument {i + 1} holds a literal secret; pass it on as a variable (it is left out of saved files)")
        if m["transport"] == "http" and m["url"].strip():
            problem = _mcp_url_problem(m["url"])
            if problem:
                out.append(f"MCP server “{nm}”: {problem}")
    names = []
    for v in d.env:
        nm = v["name"].strip()
        if nm and not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", nm):
            out.append(f"Environment variable “{nm}” is not a valid name")
        if nm in names:
            out.append(f"Environment variable “{nm}” is defined twice")
        names.append(nm)
    if starts:
        seen_nodes, queue = [starts[0]], [starts[0]]
        while queue:
            cur = queue.pop()
            for e in d.edges:
                if e.src is cur and e.dst not in seen_nodes:
                    seen_nodes.append(e.dst)
                    queue.append(e.dst)
        for n in d.nodes:
            if n not in seen_nodes and n.inputs() > 0 and any(e.dst is n for e in d.edges):
                out.append(f"{n.name} can't be reached from Start")
    for u in units(d):
        try:
            u.compile()
        except DefinitionError as e:
            out.append(f"syntax error in {e}")
    try:
        import typing  # noqa: F401

        for k, t in all_state_fields(d):
            ast.parse(t.strip() or "str", mode="eval")
    except SyntaxError as e:
        out.append(f"state type can't be parsed: {e.msg}")
    if check_env:
        env = environment(d)
        out.extend(f"environment: {name} is not set (a secret the workflow lists; set it in the environment, in CI as a repository secret)" for name, secret, where in declared_env(d, env) if secret and where is None)
        out.extend(f"environment: {m} is not set" for m in missing_env(d, env))
    return out


def env_notes(d):
    """Non-fatal remarks about listed variables that have no value: they may be optional."""
    env = environment(d)
    return [f"environment: {name} is listed by the workflow but not set" for name, secret, where in declared_env(d, env) if not secret and where is None]


# ================================================================================================
# Output: events, log, summary, secrets
# ================================================================================================


PII_TYPES = ("email", "credit_card", "ip", "mac_address", "url")  # model::PII_TYPES


def _max_concurrency():
    """Most tasks of a run at the same time, from GRAPHLR_MAX_CONCURRENCY; None means no limit."""
    raw = os.environ.get("GRAPHLR_MAX_CONCURRENCY", "").strip()
    if not raw:
        return None
    if not raw.isdigit() or int(raw) < 1:
        raise ValueError(f"GRAPHLR_MAX_CONCURRENCY must be a whole number above 0, not {raw!r}")
    return int(raw)


def _stream_modes(limit, modes):
    """The modes a sync `stream()` can ask for when at most `limit` tasks may run at once. LangGraph waits for `custom`
    and `messages` output on one of those workers, so with a limit of 1 the run would never move."""
    if limit != 1:
        return modes
    left = [m for m in modes if m not in ("custom", "messages")]
    if left != modes:
        print("A parallel limit of 1 turns off live text and the events nodes publish: LangGraph cannot stream them with one worker.", file=sys.stderr, flush=True)
    return left


def _pii_redactors(types):
    """One function per known kind in `types` that replaces what it finds, with LangChain's own detectors. Unknown
    kinds are left to the guardrail, which refuses them; without LangChain there are no guardrails to mirror."""
    types = [t for t in dict.fromkeys(types) if t in PII_TYPES]
    if not types:
        return []
    try:
        from langchain.agents.middleware import PIIMiddleware
    except ImportError:
        print("personal data is not removed from the log: pip install langchain", file=sys.stderr)
        return []
    return [lambda s, m=PIIMiddleware(t): m._process_content(s)[0] for t in types]


class Scrubber:
    """Hides secrets in everything the runner writes (the log, events, summary and result). It narrows what can leak; it can't catch every format."""

    HIDDEN = "••••••"
    PREFIXES = (("sk-", 16), ("ghp_", 20), ("gho_", 20), ("github_pat_", 20), ("xoxb-", 10), ("xoxp-", 10), ("AKIA", 16), ("AIza", 30))

    def __init__(self, secrets, pii=()):
        self.pii = _pii_redactors(pii)  # personal data the guardrails name: kept out of the log and traces too
        self.secrets = sorted({s for s in secrets if len(s) >= 4}, key=len, reverse=True)
        pref = "|".join(f"{re.escape(p)}[A-Za-z0-9_\\-]{{{max(1, n - len(p))},}}" for p, n in self.PREFIXES)
        self.prefixed = re.compile(rf"(?<![A-Za-z0-9_\-])(?:{pref})")
        self.pem = re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----.*?(?:-----END [A-Z ]*PRIVATE KEY-----|\Z)", re.S)
        self.bearer = re.compile(r"(?i)\b(Bearer\s+)[A-Za-z0-9._~+/\-]{16,}=*")
        self.assign = re.compile(r"(?i)\b([\w.\-]*(?:password|passwd|secret|token|api[_\-]?key|credential|authorization)[\w.\-]*\s*[=:]\s*[\"']?)([^\s\"',;&]{4,})")

    @classmethod
    def from_environment(cls, d):
        secret_names = {v["name"].strip() for v in d.env if v["secret"]} if d is not None else set()
        vals = []
        for k, v in os.environ.items():
            n = re.sub(r"[_\-]", "", k).lower()
            if (k in secret_names or any(w in n for w in SECRET_ENV_WORDS) or (n.endswith("key") and len(n) > 3)) and len(v.strip()) >= 4:
                vals.append(v)
        # the guardrails' kinds of personal data: the variable, the nodes of the definition, and (runs started in Graphelier,
        # which have no definition here) GRAPHLR_PII_REDACT, which the app fills from the nodes
        named = [os.environ.get(k, "") for k in ("LLM_PII_TYPES", "GRAPHLR_PII_REDACT")]
        named += [t for n in (d.nodes if d is not None else []) for t in n.cfg.get("pii_types", [])]
        return cls(vals, [t.strip() for part in named for t in part.split(",") if t.strip()])

    def clean(self, s):
        for secret in self.secrets:
            if secret in s:
                s = s.replace(secret, self.HIDDEN)
        s = self.pem.sub(self.HIDDEN, s)
        s = self.prefixed.sub(self.HIDDEN, s)
        s = self.bearer.sub(lambda m: m.group(1) + self.HIDDEN, s)
        s = self.assign.sub(lambda m: m.group(1) + self.HIDDEN, s)
        for redact in self.pii:
            s = redact(s)
        return s

    def obj(self, v, levels=60):
        """`v` cleaned, and as JSON every reader takes: NaN and Infinity as text, what is nested deeper than `levels` as text
        too. Graphelier reads 64 levels (`json.rs`) and plain JSON: an event it cannot read is lost, and a lost `done` leaves
        the run on Running."""
        if isinstance(v, str):
            return self.clean(v)
        if levels == 0 and isinstance(v, (list, tuple, dict)):
            return self.clean(_clip(v, 0))
        if isinstance(v, list):
            return [self.obj(x, levels - 1) for x in v]
        if isinstance(v, dict):
            out = {}
            for k, x in v.items():
                n = re.sub(r"[_\-]", "", str(k)).lower()
                k = k if k is None or isinstance(k, (str, int, float)) else str(k)  # JSON has no other keys
                out[k] = self.HIDDEN if isinstance(x, str) and x and (any(w in n for w in SECRET_ENV_WORDS) or (n.endswith("key") and len(n) > 3)) else self.obj(x, levels - 1)
            return out
        if isinstance(v, float) and (v != v or v in (float("inf"), float("-inf"))):
            return "NaN" if v != v else "Infinity" if v > 0 else "-Infinity"
        if v is None or isinstance(v, (bool, int, float)):
            return v
        # a chat message or any other object: as the JSON text it becomes, or its secrets would be written after this
        return self.obj(list(v), levels) if isinstance(v, tuple) else self.obj(_plain(v), levels)


_SCHEMES = ("bearer", "basic", "token", "apikey", "key", "digest", "bot")


def _secret_name(name):
    n = re.sub(r"[_\-]", "", name).lower()
    return any(w in n for w in SECRET_ENV_WORDS) or (n.endswith("key") and len(n) > 3)


def _literal_secret(header, value):
    """A secret written out in an MCP header. The same rule as mcp.rs `literal_secret`."""
    if not value.strip():
        return False
    if Scrubber([]).prefixed.search(value):
        return True
    if not (_secret_name(header.strip()) or "auth" in header.lower()):
        return False
    rest, refs = re.subn(r"\$(?:\{[A-Za-z_][A-Za-z0-9_]*\}|[A-Za-z_][A-Za-z0-9_]*)", " ", value)
    return not (refs and all(w.endswith("=") or w.lower() in _SCHEMES for w in re.split(r"[\s;]+", rest) if w))


def _url_secret(url):
    """A secret written out in an MCP server's URL. The same rule as mcp.rs `clean_url`."""
    authority = re.match(r"[^/?#]*://([^/?#]*)", url)
    if (authority and "@" in authority.group(1)) or Scrubber([]).prefixed.search(url):
        return True
    query = url.split("?", 1)[1].split("#", 1)[0] if "?" in url else ""
    for pair in query.split("&"):
        k, _, v = pair.partition("=")
        if v and v != "REMOVED" and (_secret_name(k) or k.lower() in ("auth", "sig", "signature")):
            return True
    return False


_SECRET_FLAGS = ("password", "passwd", "secret", "token", "apikey", "accesskey", "privatekey", "secretkey", "authkey", "authorization")


def _secret_flag(flag):
    return re.sub(r"[_\-]", "", flag).lower().endswith(_SECRET_FLAGS)


def _literal_value(value):
    """Is it the secret itself, not a variable, the name of one, a file or a switch? The same rule as mcp.rs."""
    v = value.strip()
    if v in ("", "REMOVED", "true", "false") or v.startswith(("$", "/", "./", "../", "~")) or v.endswith((".json", ".pem", ".key", ".txt")):
        return False
    return not (_secret_name(v) and re.fullmatch(r"[A-Z0-9_]+", v))


def _secret_arg(before, arg):
    """A secret written out in an argument of a stdio MCP server; `before` is the argument before it. The same rule as
    mcp.rs `clean_arg`."""
    flag, eq, value = arg.partition("=")
    header = arg if before in ("-H", "--header") else value if flag == "--header" else ""
    name, colon, content = header.partition(":")
    if colon and _literal_secret(name, content):
        return True
    if eq and re.fullmatch(r"[A-Za-z0-9_\-]+", flag) and _secret_flag(flag) and _literal_value(value):
        return True
    if before.startswith("-") and "=" not in before and not arg.startswith("-") and _secret_flag(before) and _literal_value(arg):
        return True
    scheme, found, rest = arg.partition("://")
    if found:
        user, at, _ = re.split(r"[/?#]", rest)[0].rpartition("@")
        _, colon, password = user.partition(":")
        web = scheme.lower().endswith(("http", "https"))
        if at and (not password.startswith("$") if colon else web and not user.startswith("$")):
            return True
        if _url_secret(scheme + "://" + rest.replace(user + "@", "", 1) if at else arg):
            return True
    return bool(Scrubber([]).prefixed.search(arg))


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


def _clip(value, limit=600):
    """`value` as text, cut to `limit` characters (0 = not cut)."""
    if not isinstance(value, str):
        try:
            value = json.dumps(value, default=_plain, ensure_ascii=False)
        except Exception:  # noqa: BLE001
            value = repr(value)
    value = value.strip()
    return value if not limit or len(value) <= limit else value[:limit] + "…"


def _event_chars(default=600):
    """How much of a prompt, reply, tool input or output an event carries: `GRAPHLR_EVENT_CHARS` (0 = all of it),
    else `default`. A value that is not a number counts as unset. Graphelier sets 0 for its own runs."""
    try:
        return max(0, int(os.environ.get("GRAPHLR_EVENT_CHARS", "").strip()))
    except ValueError:
        return default


def _content_text(content):
    if isinstance(content, list):
        return " ".join(b.get("text", "") if isinstance(b, dict) else str(b) for b in content)
    return content if isinstance(content, str) else _clip(content)


class Reporter:
    """Receives every event of a run: writes the events file, the log on stderr and keeps the figures for the summary."""

    def __init__(self, scrub, events_path=None, quiet=False):
        self.scrub, self.quiet, self.t0 = scrub, quiet, time.monotonic()
        self.lock = threading.Lock()
        self.events = open(events_path, "w", encoding="utf-8") if events_path else None
        self.nodes = {}  # ident -> {runs, ms, calls, tin, tout, errors}
        self.tools = {}
        self.order = []
        self.error = None

    def stat(self, node):
        if node not in self.nodes:
            self.nodes[node] = {"runs": 0, "ms": 0, "calls": 0, "tin": 0, "tout": 0, "errors": 0}
            self.order.append(node)
        return self.nodes[node]

    def say(self, text, always=False):
        if self.quiet and not always:
            return
        s = int(time.monotonic() - self.t0)
        with self.lock:
            print(f"[{s // 60:02d}:{s % 60:02d}] {self.scrub.clean(text)}", file=sys.stderr, flush=True)

    def emit(self, **event):
        event = self.scrub.obj(event)
        with self.lock:
            if self.events:
                self.events.write(json.dumps(event, default=_plain, ensure_ascii=False) + "\n")
                self.events.flush()
        kind, node = event.get("event"), event.get("node")
        if node == "__start__" and kind in ("node_start", "node_end"):
            return
        if kind == "node_start":
            self.stat(node)["runs"] += 1
            self.say(f"> {node}")
        elif kind == "node_end":
            self.stat(node)["ms"] += event.get("ms") or 0
            self.say(f"< {node} {(event.get('ms') or 0) / 1000:.1f}s")
        elif kind == "node_error":
            self.stat(node)["errors"] += 1
            self.say(f"! {node} failed: {event.get('message')}", always=True)
        elif kind == "llm_end":
            s = self.stat(node)
            s["calls"] += 1
            s["tin"] += event.get("input_tokens") or 0
            s["tout"] += event.get("output_tokens") or 0
            tools = f"  calls {', '.join(event['tool_calls'])}" if event.get("tool_calls") else ""
            self.say(f"    model {event.get('model') or '-'} {(event.get('ms') or 0) / 1000:.1f}s  in {event.get('input_tokens', '-')} out {event.get('output_tokens', '-')}{tools}")
        elif kind == "tool_end":
            self.tools[event.get("tool")] = self.tools.get(event.get("tool"), 0) + 1
            self.say(f"    tool {event.get('tool')} {event.get('ms')}ms")
        elif kind in ("llm_error", "tool_error"):
            self.say(f"    {kind.replace('_', ' ')} in {node}: {event.get('message')}", always=True)
        elif kind == "interrupt":
            self.say("? waiting for a human answer")
        elif kind == "custom":
            self.say(f"    event {_clip(json.dumps(event.get('data'), default=_plain, ensure_ascii=False), 300)}")

    def tokens(self):
        return sum(s["tin"] for s in self.nodes.values()), sum(s["tout"] for s in self.nodes.values())

    def close(self):
        if self.events:
            self.events.close()


def _error_text(error) -> str:
    """An error for the log, with the reason a model server gave. A client library leaves the reason out of its message
    when the server words it in its own way ({"error": "text"}): "Error code: 400" and nothing else."""
    text = f"{type(error).__name__}: {error}"
    body = getattr(error, "body", None)
    reason = body.get("message") if isinstance(body, dict) else body
    if isinstance(reason, str) and reason.strip() and reason.strip() not in text:
        text += f" - {_clip(reason.strip(), 500)}"
    return text


_reporter = None


def emit(**event):
    if _reporter is not None:
        _reporter.emit(**event)


# (value, node) of what nodes published and the stream has not delivered yet. Bounded: a value published inside a graph
# the node runs by itself never comes out of this stream.
_PUBLISHED = collections.deque(maxlen=1000)


def track_publishers():
    """Make `get_stream_writer()` remember which node published each value, because LangGraph's `custom` stream does not
    say. Call before the workflow's code is loaded: it keeps the function it imports."""
    import langgraph.config as config

    if getattr(config.get_stream_writer, "graphelier_tracked", False):
        return
    original = config.get_stream_writer

    def get_stream_writer():
        write = original()
        # "node:task" per level, the graph's own node first; read now, since the writer may be called from another thread
        ns = str(config.get_config().get("configurable", {}).get("checkpoint_ns", ""))
        node = ns.split("|")[0].split(":")[0]

        def tracked(data):
            _PUBLISHED.append((data, node))
            write(data)

        return tracked

    get_stream_writer.graphelier_tracked = True
    config.get_stream_writer = get_stream_writer


def custom_event(data):
    """What a node published with `get_stream_writer()(..)` (LangGraph's `custom` stream mode), as an event, with the
    node that published it; in a CI log it is one line, and `--events` has the whole value."""
    node = ""
    for i, (value, publisher) in enumerate(_PUBLISHED):
        if value is data:
            node = publisher
            del _PUBLISHED[i]
            break
    emit(event="custom", data=data, **({"node": node} if node else {}))


def make_tracer():
    """A LangChain callback handler that reports node, model and tool activity as events.

    Work is attributed to the top-level graph node it happened in: a chain whose name equals its
    `langgraph_node` metadata and that has no node ancestor is a node; everything below it (also the
    inner graph of an agent) belongs to that node. What a sub-agent does inside an `ask_*` call also carries
    `agent` (its ident) and `via` (the id of that tool call). Never raises: a bug here must not break a run.
    """
    from langchain_core.callbacks import BaseCallbackHandler

    class Tracer(BaseCallbackHandler):
        def __init__(self):
            self.owner = {}  # run_id -> top-level node it belongs to (None outside any node)
            self.started = {}  # run_id -> time.monotonic()
            self.kind = {}  # run_id -> "node" | "llm" | "tool"
            self.names = {}  # run_id -> model / tool name
            self.prompted = set()  # nodes whose current execution already reported its system / user prompts
            self.cleared = {}  # run_id of a model call -> tool results the context editing replaced in what it was sent
            self.streamed = {}  # run_id of a model call -> text that arrived and was not sent yet (llm_token)
            self.sub = {}  # run_id -> {"agent", "via"} of the sub-agent it runs in ({} outside one)
            self.asking = {}  # run_id of an ask_* call -> what runs below it gets

        def _begin(self, run_id, parent_run_id, kind, name=""):
            owner = self.owner.get(parent_run_id)
            self.owner[run_id] = owner
            self.started[run_id] = time.monotonic()
            self.kind[run_id] = kind
            self.names[run_id] = name
            self.sub[run_id] = self.asking.get(parent_run_id) or self.sub.get(parent_run_id) or {}
            return owner

        def _end(self, run_id):
            t0 = self.started.pop(run_id, None)
            owner = self.owner.pop(run_id, None)
            self.kind.pop(run_id, None)
            self.sub.pop(run_id, None)
            self.asking.pop(run_id, None)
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
                    self.prompted -= {p for p in self.prompted if p[0] == name}
                    emit(event="node_start", node=name)
                meta = metadata or {}
                if owner and name == meta.get("langgraph_node") and name in (own_meta(meta, "steps") or ()):
                    # a node of a subgraph; a chain of the same name inside it is not a second step
                    if self.names.get(parent_run_id) != name:
                        self.kind[run_id], self.names[run_id] = "step", name
                        self.started[run_id] = time.monotonic()
                        emit(event="step_start", node=owner, name=name)
            except Exception:  # noqa: BLE001
                pass

        def on_chain_end(self, outputs, *, run_id, **kwargs):
            try:
                was = self.kind.get(run_id)
                owner, name, ms = self._end(run_id)
                if was == "node":
                    emit(event="node_end", node=name, ms=ms)
                elif was == "step":
                    update = outputs.update if type(outputs).__name__ == "Command" else outputs  # a Command carries the update
                    emit(event="step_end", node=owner, name=name, ms=ms, output=_clip(update, _event_chars()) if update else "")
            except Exception:  # noqa: BLE001
                pass

        def on_chain_error(self, error, *, run_id, **kwargs):
            try:
                was = self.kind.get(run_id)
                was_node = was == "node"
                owner, name, ms = self._end(run_id)
                if was == "step" and type(error).__name__ != "ParentCommand" and "Interrupt" not in type(error).__name__:
                    emit(event="step_error", node=owner, name=name, ms=ms, message=_error_text(error))
                # A pause (interrupt) is not a failure; the runner reports it on its own. Neither is a handoff: an agent's
                # transfer_to_* tool ends the node with LangGraph's ParentCommand, and the run goes on at its target.
                if was_node and type(error).__name__ == "ParentCommand":
                    emit(event="node_end", node=name, ms=ms)
                elif was_node and "Interrupt" not in type(error).__name__:
                    emit(event="node_error", node=name, ms=ms, message=_error_text(error))
            except Exception:  # noqa: BLE001
                pass

        # ---- model calls -------------------------------------------------------------------
        def _llm_start(self, serialized, run_id, parent_run_id, metadata, prompt, kwargs, given=None):
            model = (metadata or {}).get("ls_model_name") or ((serialized or {}).get("kwargs") or {}).get("model") or ((serialized or {}).get("kwargs") or {}).get("model_name") or ""
            owner = self._begin(run_id, parent_run_id, "llm", model)
            sub = self.sub.get(run_id, {})
            seen = (owner, sub.get("via"))  # each sub-agent call reports what it was asked, once
            extra = {}
            if given and owner is not None and seen not in self.prompted:
                self.prompted.add(seen)
                extra = {k: _clip(v, _event_chars(20000)) for k, v in given.items() if v}
            emit(event="llm_start", node=owner, model=model, prompt=_clip(prompt, _event_chars()), **extra, **sub)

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
                cleared = sum(1 for m in (messages[0] if messages else []) if getattr(m, "type", "") == "tool" and m.content == CLEARED_PLACEHOLDER)
                if cleared:
                    self.cleared[run_id] = cleared
                self._llm_start(serialized, run_id, parent_run_id, metadata, _content_text(last), kwargs, given)
            except Exception:  # noqa: BLE001
                pass

        def on_llm_start(self, serialized, prompts, *, run_id, parent_run_id=None, metadata=None, **kwargs):
            try:
                self._llm_start(serialized, run_id, parent_run_id, metadata, prompts[-1] if prompts else "", kwargs)
            except Exception:  # noqa: BLE001
                pass

        def on_llm_new_token(self, token, *, run_id, **kwargs):
            """A streamed piece of a reply (only when the model streams: the in-app run asks LangGraph for its
            `messages` mode). Sent in small batches as `llm_token`; the whole answer still comes with `llm_end`."""
            try:
                text = token if isinstance(token, str) else ""
                if not text or run_id not in self.started or self.sub.get(run_id):  # parallel sub-agents would interleave
                    return
                buf = self.streamed.get(run_id, "") + text
                if len(buf) >= 12 or "\n" in text:
                    emit(event="llm_token", node=self.owner.get(run_id), text=buf)
                    buf = ""
                self.streamed[run_id] = buf
            except Exception:  # noqa: BLE001
                pass

        def on_llm_end(self, response, *, run_id, **kwargs):
            try:
                self.streamed.pop(run_id, None)
                sub = self.sub.get(run_id, {})
                owner, model, ms = self._end(run_id)
                info = dict(sub)
                cleared = self.cleared.pop(run_id, 0)
                if cleared:
                    info["cleared"] = cleared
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
                if isinstance(cached, int) and cached >= 0:
                    info["cached_tokens"] = cached  # 0 is reported too: a cache that stopped matching is worth seeing
                reasoning = (usage.get("output_token_details") or {}).get("reasoning")
                if isinstance(reasoning, int) and reasoning > 0:
                    info["reasoning_tokens"] = reasoning
                calls = [c.get("name") for c in (getattr(msg, "tool_calls", None) or []) if isinstance(c, dict)]
                if calls:
                    info["tool_calls"] = calls
                emit(event="llm_end", node=owner, model=model, ms=ms, text=_clip(text, _event_chars()), **info)
            except Exception:  # noqa: BLE001
                pass

        def on_llm_error(self, error, *, run_id, **kwargs):
            try:
                self.cleared.pop(run_id, None)
                self.streamed.pop(run_id, None)
                sub = self.sub.get(run_id, {})
                owner, model, ms = self._end(run_id)
                emit(event="llm_error", node=owner, model=model, ms=ms, message=_error_text(error), **sub)
            except Exception:  # noqa: BLE001
                pass

        # ---- tools -------------------------------------------------------------------------
        def on_tool_start(self, serialized, input_str, *, run_id, parent_run_id=None, **kwargs):
            try:
                name = kwargs.get("name") or (serialized or {}).get("name") or "tool"
                owner = self._begin(run_id, parent_run_id, "tool", name)
                sub = self.sub.get(run_id, {})
                asked = own_meta(kwargs.get("metadata"), "agent")
                if asked:
                    self.asking[run_id] = {"agent": asked, "via": str(run_id)}
                emit(event="tool_start", node=owner, tool=name, id=str(run_id), input=_clip(kwargs.get("inputs") or input_str, _event_chars()), **sub)
            except Exception:  # noqa: BLE001
                pass

        def on_tool_end(self, output, *, run_id, **kwargs):
            try:
                sub = self.sub.get(run_id, {})
                owner, name, ms = self._end(run_id)
                out = getattr(output, "content", output)
                out = _content_text(out) if isinstance(out, list) else out
                full = out if isinstance(out, str) else _clip(out, 0)
                # `chars`: the size of the whole result the model reads (the event may carry only its start)
                limit = _event_chars()
                emit(event="tool_end", node=owner, tool=name, id=str(run_id), ms=ms, output=_clip(out, limit), chars=len(full.strip()), truncated=bool(limit) and len(full.strip()) > limit, **sub)
            except Exception:  # noqa: BLE001
                pass

        def on_tool_error(self, error, *, run_id, **kwargs):
            try:
                sub = self.sub.get(run_id, {})
                owner, name, ms = self._end(run_id)
                emit(event="tool_error", node=owner, tool=name, id=str(run_id), ms=ms, message=f"{type(error).__name__}: {error}", **sub)
            except Exception:  # noqa: BLE001
                pass

    return Tracer()


def install_mock_llm():
    """Offline fake chat model: `--mock` runs the whole workflow without keys or network."""
    from langchain_core.language_models.chat_models import BaseChatModel
    from langchain_core.messages import AIMessage
    from langchain_core.outputs import ChatGeneration, ChatResult
    import langchain.chat_models as chat_models

    class MockChat(BaseChatModel):
        label: str = "mock"
        handoffs: list = []  # names of the bound transfer_to_* tools

        @property
        def _llm_type(self) -> str:
            return "graphelier-mock"

        @property
        def _identifying_params(self) -> dict:
            # Tracers (Langfuse) read the model name from here. "mock" keeps it from being priced as the real model.
            return {"model_name": f"mock {self.label}"}

        answer: dict = {}  # the bound structured-answer tool: {"name", "properties"}
        approval: dict = {}  # the first bound tool that waits for approval: {"name", "properties"}
        route_names: list = []  # an LLM router's choose_route(s) / choose_tasks tool: the allowed route names
        route_tool: str = ""

        def bind_tools(self, tools, **kwargs):
            from langchain_core.utils.function_calling import convert_to_openai_tool

            specs = [convert_to_openai_tool(t)["function"] for t in tools]
            names = [f["name"] for f in specs]
            answer = next(({"name": f["name"], "properties": (f.get("parameters") or {}).get("properties") or {}} for f in specs if f["name"].endswith("_answer")), {})
            marked = [f for t, f in zip(tools, specs) if own_meta(getattr(t, "metadata", None), "approval")]
            approval = {"name": marked[0]["name"], "properties": (marked[0].get("parameters") or {}).get("properties") or {}} if marked else {}
            routing = next((f for f in specs if f["name"] in ("choose_route", "choose_routes", "choose_tasks")), None)
            route_names, route_tool = [], ""
            if routing:
                route_tool = routing["name"]
                p = (routing.get("parameters") or {}).get("properties", {})
                one = p.get("route") or (p.get("routes") or {}).get("items") or (p.get("tasks") or {}).get("items", {}).get("properties", {}).get("route") or {}
                route_names = list(one.get("enum") or [])
            return self.model_copy(update={"handoffs": [f["name"] for f in specs if f["name"].startswith("transfer_to_") or (f["name"].startswith("ask_") and list((f.get("parameters") or {}).get("properties") or {}) == ["task"])], "answer": answer, "approval": approval, "route_names": route_names, "route_tool": route_tool})

        def _generate(self, messages, stop=None, run_manager=None, **kwargs):
            if "unavailable" in self.label:  # a way to try model fallbacks offline
                raise RuntimeError(f"mock model {self.label} is unavailable (in mock runs a model whose name contains “unavailable” fails)")
            last = messages[-1].content if messages else ""
            if isinstance(last, list):
                last = " ".join(b.get("text", "") if isinstance(b, dict) else str(b) for b in last)
            marker = "Answer with exactly one of:"
            # an agent whose prompt names one of its handoff tools hands off to the first one named (deterministic)
            named = sorted((last.find(h), h) for h in self.handoffs if h in last)  # transfer_to_* and ask_* tools
            if named and messages[-1].type == "human":
                call = {"name": named[0][1], "args": {"task": f"[mock {'handoff' if named[0][1].startswith('transfer_to_') else 'task'}] {last.strip()[:120]}"}, "id": "mock-handoff", "type": "tool_call"}
                return ChatResult(generations=[ChatGeneration(message=AIMessage(content="", tool_calls=[call]))])
            fill = {"string": lambda f: f"[mock {f}]", "integer": lambda f: 0, "number": lambda f: 0.0, "boolean": lambda f: False, "array": lambda f: []}
            if self.approval and messages[-1].type == "human":  # a tool that waits for approval: call it once
                args = {f: fill.get(p.get("type"), lambda f: None)(f) for f, p in self.approval["properties"].items()}
                call = {"name": self.approval["name"], "args": args, "id": "mock-approval", "type": "tool_call"}
                return ChatResult(generations=[ChatGeneration(message=AIMessage(content="", tool_calls=[call]))])
            if self.answer and messages[-1].type in ("human", "tool"):  # a structured answer: fill each field with a placeholder
                def blank(name, p):  # nested objects and choices are filled too
                    if "enum" in p:
                        return p["enum"][0]
                    if p.get("type") == "object":
                        return {k: blank(k, v) for k, v in (p.get("properties") or {}).items()}
                    if (p.get("items") or {}).get("type") == "object":
                        return [blank(name, p["items"])]
                    return fill.get(p.get("type"), lambda f: None)(name)

                args = {f: blank(f, p) for f, p in self.answer["properties"].items()}
                call = {"name": self.answer["name"], "args": args, "id": "mock-answer", "type": "tool_call"}
                return ChatResult(generations=[ChatGeneration(message=AIMessage(content="", tool_calls=[call]))])
            if self.route_names:  # a structured LLM router: choose the first route through its tool
                args = {"route": self.route_names[0]}
                if self.route_tool == "choose_routes":  # two, to show them running side by side
                    args = {"routes": self.route_names[:2]}
                elif self.route_tool == "choose_tasks":
                    args = {"tasks": [{"route": r, "input": f"[mock task for {r}]"} for r in self.route_names[:2]]}
                call = {"name": self.route_tool, "args": {**args, "reason": "[mock] the first route"}, "id": "mock-route", "type": "tool_call"}
                return ChatResult(generations=[ChatGeneration(message=AIMessage(content="", tool_calls=[call]))])
            several = "Answer with one or more of:"
            if several in last:  # a router that may take several: the first two
                names = last.split(several, 1)[1].split(", separated")[0]
                return ChatResult(generations=[ChatGeneration(message=AIMessage(content=", ".join(n.strip() for n in names.split(",")[:2])))])
            if marker not in last and "\n\nRoutes:\n- " in last:  # an LLM router with its own instruction: the first route listed
                marker, last = "Answer with exactly one of:", "Answer with exactly one of: " + last.split("\n\nRoutes:\n- ", 1)[1].split(":", 1)[0] + ","
            if marker in last:  # an LLM router: pick the first route
                text = last.split(marker, 1)[1].split(",")[0].strip()
            else:
                text = f"[mock {self.label}] {last.strip()[:120]}"
            return ChatResult(generations=[ChatGeneration(message=AIMessage(content=text))])

        def _stream(self, messages, stop=None, run_manager=None, **kwargs):
            """Streams the same answer in pieces of 4 characters, about a token each (used when the caller streams, as the
            in-app run does)."""
            from langchain_core.messages import AIMessageChunk
            from langchain_core.outputs import ChatGenerationChunk

            msg = self._generate(messages, stop, run_manager, **kwargs).generations[0].message
            if msg.tool_calls:
                calls = [{"name": c["name"], "args": json.dumps(c["args"]), "id": c["id"], "index": i, "type": "tool_call_chunk"} for i, c in enumerate(msg.tool_calls)]
                yield ChatGenerationChunk(message=AIMessageChunk(content="", tool_call_chunks=calls))
                return
            words = re.findall(r".{1,4}", msg.content, re.S)
            for w in words:
                chunk = ChatGenerationChunk(message=AIMessageChunk(content=w))
                if run_manager:
                    run_manager.on_llm_new_token(w, chunk=chunk)
                yield chunk

    chat_models.init_chat_model = lambda model=None, *a, **k: MockChat(label=str(model))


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
    """GRAPHLR_OPENAI_RESPONSES=1: OpenAI models made with init_chat_model use the Responses API."""
    import langchain.chat_models as chat_models

    chat_models.init_chat_model = responses_wrapper(chat_models.init_chat_model)


SERVER_WAIT = 3  # seconds a server gets to accept a connection at the start of a run
MODEL_URLS = ("OPENAI_BASE_URL", "OPENAI_API_BASE", "ANTHROPIC_BASE_URL", "ANTHROPIC_API_URL")


def server_problem(url):
    """Why nothing accepts connections at `url` ("http://host:port can't be reached (reason)"), or None when something
    does or it cannot be told: not an http(s) address, or requests to it go through a proxy. Sends no request."""
    import socket
    from urllib.parse import urlsplit
    from urllib.request import getproxies, proxy_bypass

    try:
        parts = urlsplit(url.strip())
        scheme, host, port = parts.scheme, parts.hostname, parts.port
    except ValueError:
        return None
    if scheme not in ("http", "https") or not host:
        return None
    proxies = getproxies()
    if (proxies.get(scheme) or proxies.get("all")) and not proxy_bypass(host):
        return None
    result = [f"no answer within {SERVER_WAIT} seconds"]

    def connect():
        try:
            with socket.create_connection((host, port or (443 if scheme == "https" else 80)), timeout=SERVER_WAIT):
                result[0] = None
        except socket.gaierror:
            result[0] = "the name was not found"
        except TimeoutError:
            pass
        except OSError as e:
            result[0] = e.strerror or type(e).__name__

    # looking up a name has no time limit of its own, so the wait is limited here
    t = threading.Thread(target=connect, daemon=True)
    t.start()
    t.join(SERVER_WAIT + 0.5)
    why = result[0]
    # rebuilt from its parts: an address can hold a user name and password
    name = f"[{host}]" if ":" in host else host
    return why and f"{scheme}://{name}{f':{port}' if port else ''} can't be reached ({why})"


def warn_unreachable_models():
    """Name each model server address of the environment that nothing answers at. Only a note, and in the background:
    the run may not use that provider, and a call to an unreachable server can hang for minutes without a word."""

    def check(name, url):
        problem = server_problem(url)
        if problem:
            print(f"{name}: {problem}. Model calls to it will wait and then fail: check the network or the address.", file=sys.stderr, flush=True)

    seen = set()
    for name in MODEL_URLS:
        url = os.environ.get(name, "").strip()
        if url and url not in seen:
            seen.add(url)
            threading.Thread(target=check, args=(name, url), daemon=True).start()


def langfuse_callbacks(scrub=None):
    """The Langfuse LangChain handler when it is configured, else []. Never raises. With guardrails on, `scrub` also
    cleans what is sent to Langfuse; if that cannot be set up, nothing is traced."""
    if os.environ.get("GRAPHLR_LANGFUSE") == "0":
        return []
    if not (os.environ.get("LANGFUSE_PUBLIC_KEY") and os.environ.get("LANGFUSE_SECRET_KEY")):
        return []
    # Checked first: the exporter would retry for the whole run and only say that a batch of "spans" failed.
    problem = server_problem(os.environ.get("LANGFUSE_BASE_URL") or os.environ.get("LANGFUSE_HOST") or "https://cloud.langfuse.com")
    if problem:
        print(f"Langfuse tracing is off for this run: {problem}. Check the network or LANGFUSE_BASE_URL; GRAPHLR_LANGFUSE=0 turns tracing off.", file=sys.stderr)
        return []
    try:
        from langfuse.langchain import CallbackHandler
    except ImportError:
        print("Langfuse keys are set but the langfuse package is missing: pip install langfuse", file=sys.stderr)
        return []
    try:
        if scrub is not None and scrub.pii:
            from langfuse import Langfuse

            # the client the handler uses; `default=_plain` turns message objects into text the scrubber can read
            Langfuse(mask=lambda data, **_: scrub.obj(json.loads(json.dumps(data, default=_plain))))
        handler = CallbackHandler()
    except Exception as e:  # noqa: BLE001 - tracing must never break a run
        print(f"Langfuse tracing is off: {type(e).__name__}: {e}", file=sys.stderr)
        return []
    print("Langfuse tracing is on", file=sys.stderr)
    return [handler]


def langfuse_metadata(name=None):
    """Run config metadata the Langfuse handler turns into trace tags: `graphelier` and `graphelier-workflow:<name>` (the Run
    viewer lists a workflow's traces by that tag). `name` is the definition's; GRAPHLR_WORKFLOW (set by Graphelier) wins."""
    name = os.environ.get("GRAPHLR_WORKFLOW") or name
    return {"langfuse_tags": ["graphelier"] + ([f"graphelier-workflow:{name}"] if name else [])}


def flush_langfuse():
    if "langfuse" not in sys.modules:
        return
    try:
        from langfuse import get_client

        get_client().flush()
    except Exception as e:  # noqa: BLE001
        print(f"Langfuse flush failed: {type(e).__name__}: {e}", file=sys.stderr)


def write_summary(d, rep, status, state, error, mock):
    path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not path:
        return
    tin, tout = rep.tokens()
    lines = [f"## {d.name}", "", f"**{status}** · {time.monotonic() - rep.t0:.1f}s · {'offline mock model' if mock else 'real models'} · tokens in {tin} / out {tout}", ""]
    if error:
        lines += ["```", rep.scrub.clean(str(error))[:2000], "```", ""]
    if rep.nodes:
        lines += ["| Node | Runs | Time | Model calls | Tokens in / out |", "| --- | ---: | ---: | ---: | ---: |"]
        for ident in rep.order:
            s = rep.nodes[ident]
            lines.append(f"| {ident}{' (failed)' if s['errors'] else ''} | {s['runs']} | {s['ms'] / 1000:.1f}s | {s['calls']} | {s['tin']} / {s['tout']} |")
        lines.append("")
    if state is not None:
        shown = rep.scrub.clean(json.dumps(state, default=_plain, indent=2, ensure_ascii=False))
        if len(shown) > 6000:
            shown = shown[:6000] + "\n… (shortened; the full state is in the result file)"
        lines += ["<details><summary>Final state</summary>", "", "```json", shown, "```", "", "</details>", ""]
    text = "\n".join(lines)
    try:
        with open(path, "a", encoding="utf-8") as f:
            f.write(text[:900_000] + "\n")
    except OSError as e:
        print(f"couldn't write the job summary: {e}", file=sys.stderr)


def annotate_error(msg):
    if os.environ.get("GITHUB_ACTIONS") == "true":
        text = msg.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
        print(f"::error title=Graphelier workflow failed::{text[:1500]}", file=sys.stderr)


# ================================================================================================
# Commands
# ================================================================================================


def parse_input(args, d):
    state = default_input(d)
    if args.input_file:
        try:
            state.update(json.loads(Path(args.input_file).read_text(encoding="utf-8")))
        except (OSError, ValueError) as e:
            raise DefinitionError(f"--input-file: {e}") from None
    if args.input:
        try:
            v = json.loads(args.input)
        except ValueError as e:
            raise DefinitionError(f"--input is not valid JSON ({e})") from None
        if not isinstance(v, dict):
            raise DefinitionError("--input must be a JSON object, like {\"input\": \"…\"}")
        state.update(v)
    for kv in args.set or []:
        k, sep, val = kv.partition("=")
        if not sep or not k.strip():
            raise DefinitionError(f"--set expects key=value, got “{kv}”")
        state[k.strip()] = val
    return state


class HumanPolicy:
    def __init__(self, spec):
        self.mode, self.answers = "fail", {}
        if spec in ("fail", "default"):
            self.mode = spec
        elif spec.startswith("file:"):
            self.mode = "file"
            try:
                self.answers = json.loads(Path(spec[5:]).read_text(encoding="utf-8"))
            except (OSError, ValueError) as e:
                raise DefinitionError(f"--human {spec}: {e}") from None
            if not isinstance(self.answers, dict):
                raise DefinitionError("the answers file must be a JSON object: {\"node name\": answer}")
        else:
            raise DefinitionError("--human must be fail, default or file:PATH")

    def answer(self, d, node, question):
        """(True, answer) or (False, why not)."""
        if self.mode == "default":
            return True, ""
        if self.mode == "file":
            n = d.node(node) if node else None
            for key in (node, n.cfg["answer_key"] if n else None, "*"):
                if key and key in self.answers:
                    return True, self.answers[key]
            return False, f"the answers file has no answer for “{node}” (keys: its name, its answer key, or \"*\")"
        return False, "human input is not available in this run (use --human file:answers.json, or --human default for an empty answer)"


def resume_command(app, config, thread):
    """(what to stream, the state so far) to continue thread `thread` from its saved checkpoint: the answers to its open
    questions are given by the loop that follows (an empty resume is replaced by the --human answers), a run that stopped
    between steps goes on from there. A thread with nothing left to do is an error."""
    from langgraph.types import Command

    snap = app.get_state(config)
    if not snap.values and not snap.next:
        raise DefinitionError(f"thread {thread} has no saved checkpoint in CHECKPOINT_URL")
    if not snap.next:
        raise DefinitionError(f"thread {thread} already finished: start a new run (or a new --thread-id)")
    if any(getattr(t, "interrupts", ()) for t in snap.tasks):
        return RESUME_ASK, snap.values
    return None, snap.values


# `cmd_run` sees this and asks the --human policy for the open questions before streaming (no input is sent again).
RESUME_ASK = object()


def pending_interrupts(app, config, fallback):
    """[(node, interrupt id, question)] of the run that stopped."""
    out = []
    try:
        for task in app.get_state(config).tasks:
            for it in getattr(task, "interrupts", ()) or ():
                out.append((task.name, getattr(it, "id", None), getattr(it, "value", it)))
    except Exception:  # noqa: BLE001
        pass
    return out or [(None, getattr(i, "id", None), getattr(i, "value", i)) for i in fallback]


def cmd_run(args):
    global _reporter
    d = load_definition(args.workflow)
    for w in d.warnings:
        print(f"warning: {w}", file=sys.stderr)
    mock = args.mock or bool(os.environ.get("GRAPHLR_MOCK_LLM"))
    probs = problems_of(d, check_env=not mock)
    if probs:
        print(f"{d.name}: {len(probs)} problem(s) stop the run:", file=sys.stderr)
        for p in probs:
            print(f"  - {p}", file=sys.stderr)
        return EXIT_BAD
    policy = HumanPolicy(args.human)
    state_in = parse_input(args, d)
    env = environment(d)
    applied = [k for k in env if k not in os.environ]
    os.environ.update({k: env[k] for k in applied})  # defaults written in the definition; everything else is already in the process environment
    listed = sum(1 for k in applied if not (k.startswith("GRAPHLR_") and "RELAY_" + k.split("_", 1)[1] in applied))  # one with two names counts once
    if not mock:
        for note in env_notes(d):
            print(f"warning: {note}", file=sys.stderr)
    if mock:
        for n in d.nodes:
            for spec in (n.cfg["model"], n.cfg["router_model"], d.settings["default_model"]):
                mv = model_var(d.model_of(spec))
                if mv and not os.environ.get(mv[0]) and not mv[1]:
                    os.environ[mv[0]] = "mock:offline"
    rep = _reporter = Reporter(Scrubber.from_environment(d), args.events, args.quiet)
    status, error, final, code = "failed", None, None, EXIT_FAILED

    def finish(code_):
        rep.close()
        flush_langfuse()
        write_summary(d, rep, status, final, error, mock)
        if status != "succeeded" and error:
            annotate_error(rep.scrub.clean(str(error)))
        return code_

    if args.timeout:
        def expired():
            nonlocal status, error
            status, error = "timed out", f"the run did not finish within {args.timeout} seconds"
            rep.say(f"! {error}", always=True)
            emit(event="error", message=error)
            finish(EXIT_TIMEOUT)
            sys.stderr.flush()
            os._exit(EXIT_TIMEOUT)

        timer = threading.Timer(args.timeout, expired)
        timer.daemon = True
        timer.start()
    try:
        if mock:
            install_mock_llm()
        elif os.environ.get("GRAPHLR_OPENAI_RESPONSES") == "1":
            install_responses_api()
        if not mock:
            warn_unreachable_models()
        has_breakpoints = any(n.cfg["pause_before"] or n.cfg["pause_after"] for n in d.nodes)
        if has_breakpoints:
            print("warning: pause before / after are ignored in this runner (there is nobody to continue)", file=sys.stderr)
        track_publishers()
        app = build_app(d, ignore_breakpoints=True)
        rep.say(f"{d.name}: {len(d.nodes)} nodes, {'offline mock model' if mock else 'real models'}" + (f", {listed} variable(s) from the definition" if applied else ""), always=True)
        emit(event="start", graph=d.name, controls=False)
        durable = durable_checkpoints()
        if args.resume and not durable:
            raise DefinitionError("--resume needs a durable CHECKPOINT_URL (sqlite:PATH or postgresql://...): an in-memory checkpoint ends with the process")
        if args.resume and not args.thread_id:
            raise DefinitionError("--resume needs --thread-id (the id an earlier run printed)")
        # a durable store and no id: a new thread per run (a fixed id would make every run continue the same thread)
        thread = args.thread_id or (uuid.uuid4().hex if durable else "graphelier")
        if durable:
            rep.say(f"thread id: {thread}", always=True)
        config = {"recursion_limit": args.recursion_limit or d.settings["recursion_limit"], "max_concurrency": d.settings["max_concurrency"] or _max_concurrency(), "configurable": {"thread_id": thread}}
        callbacks = langfuse_callbacks(rep.scrub)
        try:
            callbacks.append(make_tracer())
        except Exception as e:  # noqa: BLE001 - detail events are optional
            print(f"Run details are off: {type(e).__name__}: {e}", file=sys.stderr)
        config["callbacks"] = callbacks
        if any(type(c).__module__.startswith("langfuse") for c in callbacks):
            config["metadata"] = langfuse_metadata(d.name)
        from langgraph.types import Command

        cmd, last = state_in, state_in
        if args.resume:
            cmd, last = resume_command(app, config, thread)
        modes = _stream_modes(config["max_concurrency"], ["updates", "values", "custom"])
        while True:
            found = []
            if cmd is RESUME_ASK:  # resuming a run that stopped at a question: answer it first
                found, cmd = [None], None
            for mode, chunk in (() if found else app.stream(cmd, config, stream_mode=modes)):
                if mode == "values":
                    last = chunk
                    continue
                if mode == "custom":
                    custom_event(chunk)
                    continue
                for node, update in chunk.items():
                    if node == "__interrupt__":
                        found = list(update)
                    else:
                        emit(event="update", node=node, update=update)
            if not found:
                break
            pend = pending_interrupts(app, config, found)
            emit(event="interrupt", value=[approval_text(q) if is_approval(q) else q for _, _, q in pend])
            resume = {}
            for node, iid, question in pend:
                ok, got = policy.answer(d, node, question)
                if not ok:
                    error = f"human input needed at “{node}”: {_clip(approval_text(question) if is_approval(question) else question, 400)}\n{got}"
                    if durable:
                        error += f"\nThe run is saved: answer it later with --thread-id {thread} --resume --human file:answers.json"
                    status, final = "waiting for a human answer", last
                    emit(event="error", message=error)
                    print(f"error: {error}", file=sys.stderr)
                    return finish(EXIT_HUMAN)
                rep.say(f"  answering “{node}” from {'the answers file' if policy.mode == 'file' else 'the default'}", always=True)
                resume[iid] = approval_answer(question, got) if is_approval(question) else got
            cmd = Command(resume=next(iter(resume.values())) if len(resume) == 1 or None in resume else resume)
        final, status, code = last, "succeeded", 0
        emit(event="done", state=final)
        text = json.dumps(rep.scrub.obj(final, 300), default=_plain, indent=2, ensure_ascii=False) + "\n"
        if args.output:
            Path(args.output).write_text(text, encoding="utf-8")
        else:
            _out.write(text)
            _out.flush()
    except DefinitionError as e:
        error, code = str(e), EXIT_BAD
        print(f"error: {error}", file=sys.stderr)
    except SystemExit as e:
        error = str(e.code) if e.code else "exited"
        emit(event="error", message=error)
        print(f"error: {error}", file=sys.stderr)
    except BaseException as e:  # noqa: BLE001 - report everything, with the traceback of the user's own file
        error = _error_text(e)
        emit(event="error", message=error, trace=traceback.format_exc())
        rep.say(f"! {error}", always=True)
        print(rep.scrub.clean(traceback.format_exc()), file=sys.stderr)
    return finish(code)


def show(text):
    """A result for the person (or script) that ran the command: stdout, while the workflow's own prints go to stderr."""
    _out.write(text + "\n")
    _out.flush()


def cmd_validate(args):
    d = load_definition(args.workflow)
    mock = args.mock or bool(os.environ.get("GRAPHLR_MOCK_LLM"))
    probs = problems_of(d, check_env=not mock)
    for w in d.warnings + ([] if mock else env_notes(d)):
        show(f"warning: {w}")
    for p in probs:
        show(f"problem: {p}")
    show(f"{d.name}: {len(d.nodes)} nodes, {len(d.edges)} edges, {len(d.tools)} tools, needs runtime {d.runtime} or newer (this runner: {RUNTIME_VERSION}), {len(probs)} problem(s)")
    return EXIT_BAD if probs else 0


def cmd_graph(args):
    d = load_definition(args.workflow)
    if args.format == "json":
        data = {"name": d.name, "nodes": [{"ident": n.ident, "kind": n.kind, "name": n.name} for n in d.nodes],
                "edges": [{"from": e.src.ident, "to": e.dst.ident, "port": e.port, "label": e.src.rules[e.port][0] if e.src.kind == "conditional" else None, "kind": e.kind} for e in d.edges]}
        show(json.dumps(data, indent=2, ensure_ascii=False))
        return 0
    q = lambda s: s.replace('"', "'")  # noqa: E731
    lines = ["flowchart TD"]
    for n in d.nodes:
        i = f"n_{re.sub(r'[^A-Za-z0-9_]', '_', n.ident)}"
        lines.append({"start": f'  {i}(("{q(n.name)}"))', "end": f'  {i}(("{q(n.name)}"))', "conditional": f'  {i}{{"{q(n.name)}"}}'}.get(n.kind, f'  {i}["{q(n.name)}"]'))
    for e in d.edges:
        a, b = (f"n_{re.sub(r'[^A-Za-z0-9_]', '_', x.ident)}" for x in (e.src, e.dst))
        label = f"|{q(e.src.rules[e.port][0])}|" if e.src.kind == "conditional" else ""
        lines.append(f"  {a} {'-.->' if e.kind == 'dynamic' else '-->'}{label} {b}")
    show("\n".join(lines))
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser(prog=os.path.basename(sys.argv[0]) or "graphelier_run.py", description="Run a Graphelier workflow folder.")
    ap.add_argument("--version", action="version", version=f"graphelier runtime {RUNTIME_VERSION}")
    sub = ap.add_subparsers(dest="cmd", required=True)
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("workflow", metavar="WORKFLOW", help="the workflow definition file (graphelier.workflow.json)")
    r = sub.add_parser("run", parents=[common], help="run the workflow")
    r.add_argument("--input", help="initial state as a JSON object")
    r.add_argument("--input-file", help="initial state from a JSON file")
    r.add_argument("--set", action="append", metavar="KEY=VALUE", help="set one state key to a text value (repeatable)")
    r.add_argument("--mock", action="store_true", help="offline fake model (no keys, no network)")
    r.add_argument("--recursion-limit", type=int, help="most steps a run may take (default: the workflow's setting)")
    r.add_argument("--human", default="fail", help="fail (default), default (empty answers) or file:answers.json ({node name: answer})")
    r.add_argument("--output", help="write the final state here instead of stdout")
    r.add_argument("--events", help="write every event as a JSON line to this file")
    r.add_argument("--timeout", type=float, help="stop with exit code 4 after this many seconds")
    r.add_argument("--quiet", action="store_true", help="log only failures")
    r.add_argument("--thread-id", help="the conversation thread; with a durable CHECKPOINT_URL a run with the same id continues it (default: a new id per run, printed)")
    r.add_argument("--resume", action="store_true", help="continue --thread-id from its saved checkpoint (answering open questions with --human) instead of starting from the input")
    v = sub.add_parser("validate", parents=[common], help="check the definition and its code without running it")
    v.add_argument("--mock", action="store_true", help="do not require model names and API keys")
    g = sub.add_parser("graph", parents=[common], help="print the graph")
    g.add_argument("--format", choices=("mermaid", "json"), default="mermaid")
    sub.add_parser("defaults", help=argparse.SUPPRESS)
    args = ap.parse_args(argv)
    try:
        if args.cmd == "defaults":
            show(json.dumps({"cfg": CFG_DEFAULTS, "settings": SETTINGS_DEFAULTS}, indent=2))
            return 0
        return {"run": cmd_run, "validate": cmd_validate, "graph": cmd_graph}[args.cmd](args)
    except DefinitionError as e:
        print(f"error: {e}", file=sys.stderr)
        return EXIT_BAD
    except ImportError as e:
        print(f"error: {e}\nInstall the packages of runner/requirements.txt (pip install -r runner/requirements.txt).", file=sys.stderr)
        return EXIT_BAD


if __name__ == "__main__":
    sys.exit(main())
