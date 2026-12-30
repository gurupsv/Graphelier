"""Graphelier Run viewer provider for Langfuse (standard library only).

Graphelier starts this script with the workflow's Python (`python -I -c <this file>`), writes one JSON request to stdin and
reads one JSON answer from stdout. The keys and the address come from the environment, never from the command line:
LANGFUSE_PUBLIC_KEY, LANGFUSE_SECRET_KEY, LANGFUSE_BASE_URL.

Requests
  {"op": "list", "from": <unix seconds or null>, "workflow": <name or null>, "limit": 50}
  {"op": "get", "id": "<trace id>"}

Answers
  list -> {"runs": [{"id", "unix", "label", "detail", "status"}]}          newest first
  get  -> {"run": {"title", "workflow", "input", "output_texts", "unix", "status", "headline", "detail", "seconds", "tokens": {...},
                    "model_calls", "tool_calls", "model", "link", "passes": [...], "calls": [...], "activity": [...],
                    "steps": [...], "dropped", "final_state"}}
  any failure -> {"error": "what went wrong"} and exit code 1

`status` is one of completed, failed, running, stopped, unknown. Everything but the id and the status may be left out.
Traces of a workflow carry the tag `graphelier-workflow:<name>` (written by the runtime), older ones
`relay-workflow:<name>`: both are listed.

Two server APIs are read. `/api/public/traces` first; a Langfuse v4 server in events-only mode has removed it and says
so, and then everything comes from `/api/public/v2/observations`, where a trace is its observations and the root one
stands for the trace.
"""
import base64
import json
import os
import sys
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timezone

TAG_PREFIXES = ("graphelier-workflow:", "relay-workflow:")  # as written now, and before Relay became Graphelier
TIMEOUT = 20
TEXT_CAP = 4000
TITLE_CAP = 1000
# The steps of one trace: Graphelier reads at most 8 MB, so the texts share a budget and the longest ones are cut.
MAX_STEPS = 2000
STEP_TEXT_CAP = 20000
STEP_BUDGET = 2_000_000


def fail(msg):
    print(json.dumps({"error": str(msg)}))
    sys.exit(1)


class EventsOnly(Exception):
    """The server only has the observations API."""


def env(name):
    v = os.environ.get(name, "").strip()
    if not v:
        fail(f"{name} is not set")
    return v


def api(path, missing="Langfuse has no such trace (HTTP 404)", **query):
    host = env("LANGFUSE_BASE_URL").rstrip("/")
    token = base64.b64encode(f"{env('LANGFUSE_PUBLIC_KEY')}:{env('LANGFUSE_SECRET_KEY')}".encode()).decode()
    q = {k: v for k, v in query.items() if v is not None}
    url = f"{host}/api/public/{path}" + (("?" + urllib.parse.urlencode(q)) if q else "")
    req = urllib.request.Request(url, headers={"Authorization": f"Basic {token}", "Accept": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=TIMEOUT) as r:
            return json.loads(r.read().decode("utf-8", "replace"))
    except urllib.error.HTTPError as e:
        if e.code in (401, 403):
            fail("Langfuse refused the keys (HTTP %d): check LANGFUSE_PUBLIC_KEY and LANGFUSE_SECRET_KEY" % e.code)
        if e.code == 404:
            try:
                why = e.read(4000).decode("utf-8", "replace")
            except OSError:
                why = ""
            if "events_only" in why:
                raise EventsOnly from None
            fail(missing)
        fail(f"Langfuse answered HTTP {e.code}")
    except urllib.error.URLError as e:
        fail(f"cannot reach {host}: {e.reason}")
    except (ValueError, OSError) as e:
        fail(f"unreadable answer from {host}: {e}")


def parse_time(s):
    """ISO 8601 text -> unix seconds (float), or None."""
    if not isinstance(s, str) or not s:
        return None
    try:
        d = datetime.fromisoformat(s.replace("Z", "+00:00"))
    except ValueError:
        return None
    return (d if d.tzinfo else d.replace(tzinfo=timezone.utc)).timestamp()


def iso(unix):
    return datetime.fromtimestamp(unix, timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.000Z")


def text_of(v):
    if v is None:
        return ""
    s = v if isinstance(v, str) else json.dumps(v, ensure_ascii=False, default=str)
    return s[:TEXT_CAP]


def usage_of(o):
    """(input, cached, output, reasoning) of a model call. Langfuse's `input` counts the cache reads for some providers
    and not for others (Anthropic reports them next to it): when the cached part is larger than the input, it was not."""
    d = o.get("usageDetails") or {}
    legacy = o.get("usage") or {}

    def num(*keys):
        for k in keys:
            for src in (d, legacy):
                v = src.get(k)
                if isinstance(v, (int, float)):
                    return int(v)
        return 0

    inp = num("input", "promptTokens")
    out = num("output", "completionTokens")
    cached = num("input_cache_read", "cache_read_input_tokens", "input_cached_tokens", "cached_tokens")
    if cached > inp:
        inp += cached
    return inp, cached, out, num("output_reasoning", "reasoning_tokens")


def whole(v):
    """Any value as readable text: a mapping as one `key: value` per field."""
    if v is None:
        return ""
    if isinstance(v, str):
        return v
    if isinstance(v, dict) and v:
        out = []
        for k, x in v.items():
            x = x if isinstance(x, str) else json.dumps(x, ensure_ascii=False, default=str)
            out.append(f"{k}:\n{x}" if "\n" in x else f"{k}: {x}")
        return "\n".join(out)
    return json.dumps(v, ensure_ascii=False, indent=2, default=str)


def content_of(m):
    """The text of a chat message, whether its content is a string or a list of blocks."""
    if isinstance(m, str):
        return m
    if not isinstance(m, dict):
        return whole(m)
    c = m.get("content", m)
    if isinstance(c, list):
        return "\n".join(b if isinstance(b, str) else str(b.get("text") or "") if isinstance(b, dict) else "" for b in c).strip()
    return whole(c)


def messages_of(v):
    """[(role, text)] of a model call's input."""
    if isinstance(v, dict) and isinstance(v.get("messages"), list):
        v = v["messages"]
    if isinstance(v, list) and len(v) == 1 and isinstance(v[0], list):
        v = v[0]
    if not isinstance(v, list):
        return [("user", whole(v))] if v else []
    return [(str(m.get("role") or m.get("type") or ""), content_of(m)) for m in v if isinstance(m, dict)]


def asked_tools(out):
    """Names of the tools a model's reply asks for."""
    if not isinstance(out, dict):
        return []
    calls = out.get("tool_calls") or (out.get("additional_kwargs") or {}).get("tool_calls") or []
    names = [c.get("name") or (c.get("function") or {}).get("name") for c in calls if isinstance(c, dict)]
    return [str(n) for n in names if n]


def first_line(s):
    return next((line.strip() for line in s.splitlines() if line.strip()), "")


def took(secs):
    if secs < 1:
        return f"{secs * 1000:.0f}ms"
    return f"{secs:.1f}s" if secs < 60 else f"{int(secs) // 60}m {int(secs) % 60:02d}s"


def count_text(n):
    return str(n) if n < 1000 else f"{n / 1000:.1f}k" if n < 1_000_000 else f"{n / 1_000_000:.1f}M"


def steps_of(obs, by_id, pass_of, t0, running):
    """The model calls, tool calls and errors of a trace, as the Activity view lists them."""
    ordered = sorted(obs, key=lambda o: o.get("startTime") or "")

    def ancestors(o):
        for _ in range(50):
            o = by_id.get(o.get("parentObservationId"))
            if o is None:
                return
            yield o

    # A failure shows on every span around it: only the innermost one is a row of its own.
    covered = {a.get("id") for o in ordered if o.get("level") == "ERROR" for a in ancestors(o)}
    asked, prompted, depth_at, steps = set(), set(), {}, []
    for o in ordered:
        kind, failed = o.get("type"), o.get("level") == "ERROR"
        if kind == "EVENT":
            row = "note"
        elif kind in ("GENERATION", "TOOL"):
            row = "model" if kind == "GENERATION" else "tool"
        elif failed and o.get("id") not in covered and o.get("parentObservationId"):
            row = "error"
        else:
            continue
        s, e = parse_time(o.get("startTime")), parse_time(o.get("endTime"))
        if s is None:
            continue
        index = pass_of(o)
        # Inside a tool call (a sub-agent) everything sits below that call.
        outer = next((a.get("id") for a in ancestors(o) if a.get("type") == "TOOL"), None)
        depth = depth_at.get(outer, -1) + 1
        figures, blocks = [], []
        step = {"pass": index, "kind": row, "depth": depth, "start": max(0.0, s - t0), "failed": failed, "figures": figures, "blocks": blocks}
        if e is not None and row != "note":
            step["secs"] = max(0.0, e - s)
            figures.append(["Took", took(step["secs"])])
        elif e is None and running and row in ("model", "tool"):
            step["running"] = True
        name = str(o.get("name") or "")
        if row == "model":
            asked.add((index, outer))
            sent = messages_of(o.get("input"))
            if (index, outer) not in prompted:
                prompted.add((index, outer))
                blocks.append(["System prompt", "\n\n".join(t for r, t in sent if r == "system")])
                blocks.append(["User prompt", "\n\n".join(t for r, t in sent if r in ("user", "human"))])
            elif sent:
                blocks.append(["Last message sent", sent[-1][1]])
            out = o.get("output")
            reply = content_of(out) if out is not None else ""
            names = asked_tools(out)
            if names and not reply:
                reply = "calls " + ", ".join(names)
            blocks.insert(0, ["Reply", reply])
            step["title"] = first_line(reply) or str(o.get("model") or name or "model call")
            i, c, n, r = usage_of(o)
            if i:
                figures.extend([["Input tokens", count_text(i)], ["Cached", f"{min(c, i) * 100 // i}%"]])
            if n:
                figures.append(["Output tokens", count_text(n)])
            if r:
                figures.append(["Thinking", count_text(r)])
            if o.get("model"):
                figures.append(["Model", str(o["model"])])
        elif row == "tool":
            step["depth"] = depth + ((index, outer) in asked)
            depth_at[o.get("id")] = step["depth"]
            given = o.get("input")
            values = list(given.values()) if isinstance(given, dict) else [given]
            step["title"] = f"{name or 'tool'}  {' '.join(whole(v)[:200] for v in values if v is not None)}".strip()
            result = content_of(o.get("output")) if o.get("output") is not None else ""
            code = result.rstrip().rpartition("[exit code ")[2]
            if result.rstrip().endswith("]") and code[:-1].lstrip("-").isdigit():
                figures.append(["Exit code", code[:-1]])
                step["failed"] = failed or code[:-1] != "0"
            blocks.extend([["Input", whole(given)], ["Output", result]])
        elif row == "note":
            step["title"] = name or "event"
            blocks.append(["Text", whole(o.get("input") if o.get("input") is not None else o.get("output"))])
        else:
            step["title"] = f"{name or 'step'} failed"
        if failed and o.get("statusMessage"):
            blocks.append(["Message", str(o["statusMessage"])])
            if row == "error":
                step["title"] = f"{step['title']}: {first_line(str(o['statusMessage']))}"
        step["title"] = step["title"][:200]
        steps.append(step)
    return steps


def fit(texts):
    """The longest length each text may keep for all of them to fit the budget."""
    lengths = [min(len(t), STEP_TEXT_CAP) for t in texts]
    low, high = 200, STEP_TEXT_CAP
    while low < high:
        mid = (low + high + 1) // 2
        if sum(min(n, mid) for n in lengths) <= STEP_BUDGET:
            low = mid
        else:
            high = mid - 1
    return low


def cut(s, cap):
    return s if len(s) <= cap else s[:cap] + "\n… (cut: open the trace in Langfuse for the rest)"


def status_of_trace(t, obs):
    if any((o.get("level") == "ERROR") for o in obs if not o.get("parentObservationId")):
        return "failed"
    if obs and any(o.get("endTime") is None for o in obs if not o.get("parentObservationId")):
        return "running"
    return "completed"


def title_texts(v):
    """What a title is looked for in: the texts of a state, each cut short. The whole state cut at TEXT_CAP would no
    longer be JSON."""
    if isinstance(v, dict):
        return json.dumps({k: x[:TITLE_CAP] for k, x in v.items() if isinstance(x, str) and x.strip()}, ensure_ascii=False)
    return text_of(v)


def workflow_of(tags):
    """The workflow a trace belongs to, from its tag; empty when it has none."""
    tags = [t for t in tags or [] if isinstance(t, str)]
    return next((t[len(p):] for p in TAG_PREFIXES for t in tags if t.startswith(p)), "")


def decoded(v):
    """The observations API sends input and output as text; JSON in it becomes a value again."""
    if isinstance(v, str) and v.lstrip()[:1] in ("{", "["):
        try:
            return json.loads(v)
        except ValueError:
            return v
    return v


def observations(wanted, **query):
    """Rows of the observations API, page by page, until `wanted` of them or the end. A page may be empty and still
    have a next one."""
    rows, cursor = [], None
    for _ in range(20):
        data = api("v2/observations", missing="Langfuse has no observations API at this address (HTTP 404)", cursor=cursor, **query)
        rows.extend(o for o in data.get("data") or [] if isinstance(o, dict))
        cursor = (data.get("meta") or {}).get("cursor")
        if not cursor or len(rows) >= wanted:
            break
    return rows


def roots_as_traces(tags, limit, start):
    """The newest traces, from their root observations, shaped like the rows of `/api/public/traces`."""
    flt = json.dumps([{"type": "arrayOptions", "column": "tags", "operator": "any of", "value": tags}]) if tags else None
    roots = observations(limit, fields="core,basic,metrics,trace_context", isRootObservation="true", limit=limit, fromStartTime=start, filter=flt)
    traces = {}
    for o in roots:
        if o.get("traceId"):
            traces.setdefault(o["traceId"], {"id": o["traceId"], "name": o.get("traceName") or o.get("name"), "timestamp": o.get("startTime"), "latency": o.get("latency")})
    return list(traces.values())[:limit]


def trace_from_observations(trace_id):
    """One trace in the shape of `/api/public/traces/{id}`."""
    obs = observations(MAX_STEPS * 2, fields="core,basic,io,model,usage,metrics,trace_context", traceId=trace_id, limit=1000)
    if not obs:
        fail("Langfuse has no such trace")
    for o in obs:
        o["input"], o["output"] = decoded(o.get("input")), decoded(o.get("output"))
    root = min((o for o in obs if not o.get("parentObservationId")), key=lambda o: o.get("startTime") or "", default={})
    return {"id": trace_id, "name": root.get("traceName") or root.get("name"), "timestamp": root.get("startTime"), "latency": root.get("latency"), "input": root.get("input"), "output": root.get("output"), "tags": root.get("tags"), "project": root.get("projectId"), "observations": obs}


def list_runs(req):
    tags = [p + req["workflow"] for p in TAG_PREFIXES] if req.get("workflow") else []
    limit = max(1, min(int(req.get("limit") or 50), 100))
    start = iso(req["from"]) if req.get("from") else None
    try:
        # one request per tag: several tags in one request mean "all of them"
        found = {}
        for tag in tags or [None]:
            for t in api("traces", missing="Langfuse has no traces API at this address (HTTP 404)", limit=limit, orderBy="timestamp.desc", tags=tag, fromTimestamp=start).get("data", []):
                found.setdefault(t.get("id"), t)
        traces = sorted(found.values(), key=lambda t: parse_time(t.get("timestamp")) or 0, reverse=True)[:limit]
    except EventsOnly:
        traces = roots_as_traces(tags, limit, start)
    runs = []
    for t in traces:
        unix = parse_time(t.get("timestamp"))
        if unix is None or not t.get("id"):
            continue
        lat = t.get("latency")
        bits = [t.get("name") or "trace"]
        if isinstance(lat, (int, float)):
            bits.append(f"{lat:.0f}s")
        runs.append({"id": t["id"], "unix": int(unix), "label": "", "detail": " · ".join(bits), "status": "unknown"})
    return {"runs": runs}


def observations_of(t):
    obs = t.get("observations") or []
    if obs and all(isinstance(o, str) for o in obs):  # an API that lists ids only
        data = api("observations", traceId=t["id"], limit=100)
        obs = data.get("data", [])
    return [o for o in obs if isinstance(o, dict)]


def get_run(req):
    try:
        t = api("traces/" + urllib.parse.quote(str(req["id"]), safe=""))
    except EventsOnly:
        t = trace_from_observations(str(req["id"]))
    obs = observations_of(t)
    by_id = {o.get("id"): o for o in obs}
    t0 = parse_time(t.get("timestamp")) or min((parse_time(o.get("startTime")) or 1e18 for o in obs), default=0)

    def top_of(o):
        """The node a deeper observation belongs to: the child of the root that is its ancestor."""
        seen = 0
        while o.get("parentObservationId") in by_id and seen < 50:
            parent = by_id[o["parentObservationId"]]
            if not parent.get("parentObservationId"):
                return o
            o, seen = parent, seen + 1
        return o

    roots = [o for o in obs if not o.get("parentObservationId")]
    root_id = roots[0].get("id") if roots else None
    nodes = sorted((o for o in obs if o.get("parentObservationId") == root_id and o.get("type") in ("SPAN", "CHAIN", "AGENT") and not str(o.get("name", "")).startswith("__")), key=lambda o: o.get("startTime") or "")
    passes, index = [], {}
    for n, o in enumerate(nodes, 1):
        s, e = parse_time(o.get("startTime")), parse_time(o.get("endTime"))
        p = {"agent": o.get("name") or f"step {n}", "result": "done", "start": max(0.0, (s or t0) - t0), "secs": max(0.0, (e - s)) if s and e else 0.0, "tools": 0, "input": 0, "cached": 0, "output": 0}
        if e is None:
            p["result"] = "running"
        index[o.get("id")] = p
        passes.append(p)

    number = {key: n for n, key in enumerate(index)}

    def pass_of(o):
        return number.get(top_of(o).get("id"))

    for o in nodes:
        if o.get("output") is not None:
            index[o.get("id")]["update"] = whole(o.get("output"))

    calls, activity, model = [], [], None
    totals = [0, 0, 0, 0]
    for o in sorted(obs, key=lambda o: o.get("startTime") or ""):
        top = top_of(o)
        p = index.get(top.get("id"))
        if o.get("level") == "ERROR" and p is not None:
            p["result"] = "failed"
        s = parse_time(o.get("startTime"))
        if o.get("type") == "GENERATION":
            i, c, out, r = usage_of(o)
            for k, v in enumerate((i, c, out, r)):
                totals[k] += v
            calls.append({"input": i, "cached": c})
            model = o.get("model") or model
            if p is not None:
                p["input"] += i
                p["cached"] += c
                p["output"] += out
        elif o.get("type") == "TOOL":
            if p is not None:
                p["tools"] += 1
            if s:
                activity.append({"t": max(0.0, s - t0), "pass": pass_of(o), "agent": (p or {}).get("agent", ""), "text": f"Called {o.get('name') or 'a tool'}"})
        if o.get("level") == "ERROR" and s:
            activity.append({"t": max(0.0, s - t0), "pass": pass_of(o), "agent": (p or {}).get("agent", ""), "text": text_of(o.get("statusMessage") or f"{o.get('name')} failed")[:200]})
    for n, p in enumerate(passes):
        activity.append({"t": p["start"] + p["secs"], "pass": n, "agent": p["agent"], "text": "Failed" if p["result"] == "failed" else "Finished" if p["result"] == "done" else "Started"})
    activity.sort(key=lambda a: -a["t"])

    status = "failed" if any(p["result"] == "failed" for p in passes) else status_of_trace(t, obs)
    lat = t.get("latency")
    seconds = float(lat) if isinstance(lat, (int, float)) else (max((p["start"] + p["secs"] for p in passes), default=0.0) or None)
    host = env("LANGFUSE_BASE_URL").rstrip("/")
    page = f"project/{urllib.parse.quote(str(t['project']), safe='')}/traces" if t.get("project") else "trace"
    steps = steps_of(obs, by_id, pass_of, t0, status == "running")
    dropped = len(steps) > MAX_STEPS
    steps = steps[-MAX_STEPS:]
    cap = fit([b[1] for s in steps for b in s["blocks"]] + [p["update"] for p in passes if "update" in p])
    for s in steps:
        s["blocks"] = [[label, cut(text, cap)] for label, text in s["blocks"] if text]
    for p in passes:
        if "update" in p:
            p["update"] = cut(p["update"], cap)
    final = t.get("output")
    if final is not None and len(json.dumps(final, default=str)) > STEP_TEXT_CAP * 5:
        final = None
    return {"run": {
        "title": "", "workflow": workflow_of(t.get("tags")), "input": title_texts(t.get("input")),
        "output_texts": title_texts(t.get("output")) if isinstance(t.get("output"), dict) else "", "name": t.get("name") or "", "unix": int(t0) if t0 else None,
        "status": status, "seconds": seconds,
        "tokens": {"input": totals[0], "cached": totals[1], "output": totals[2], "reasoning": totals[3]} if calls else None,
        "model_calls": len(calls) if calls else None, "tool_calls": sum(p["tools"] for p in passes), "model": model,
        "output": text_of(t.get("output")), "link": f"{host}/{page}/{urllib.parse.quote(str(t['id']), safe='')}",
        "passes": passes, "calls": calls, "activity": activity[:30],
        "steps": steps, "dropped": dropped, "final_state": final,
    }}


def main():
    try:
        req = json.loads(sys.stdin.read() or "{}")
    except ValueError:
        fail("the request is not JSON")
    op = req.get("op")
    if op == "list":
        out = list_runs(req)
    elif op == "get" and req.get("id"):
        out = get_run(req)
    else:
        fail(f"unknown request '{op}'")
    print(json.dumps(out, ensure_ascii=False))


if __name__ == "__main__":
    main()
