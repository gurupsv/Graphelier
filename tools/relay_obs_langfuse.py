"""Relay Run viewer provider for Langfuse (standard library only).

Relay starts this script with the workflow's Python (`python -I -c <this file>`), writes one JSON request to stdin and
reads one JSON answer from stdout. The keys and the address come from the environment, never from the command line:
LANGFUSE_PUBLIC_KEY, LANGFUSE_SECRET_KEY, LANGFUSE_HOST.

Requests
  {"op": "list", "from": <unix seconds or null>, "workflow": <name or null>, "limit": 50}
  {"op": "get", "id": "<trace id>"}

Answers
  list -> {"runs": [{"id", "unix", "label", "detail", "status"}]}          newest first
  get  -> {"run": {"title", "input", "unix", "status", "headline", "detail", "seconds", "tokens": {...},
                    "model_calls", "tool_calls", "model", "link", "passes": [...], "calls": [...], "activity": [...]}}
  any failure -> {"error": "what went wrong"} and exit code 1

`status` is one of completed, failed, running, stopped, unknown. Everything but the id and the status may be left out.
Traces of a workflow carry the tag `relay-workflow:<name>` (written by relay_run.py).
"""
import base64
import json
import os
import sys
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timezone

TAG_PREFIX = "relay-workflow:"
TIMEOUT = 20
TEXT_CAP = 4000


def fail(msg):
    print(json.dumps({"error": str(msg)}))
    sys.exit(1)


def env(name):
    v = os.environ.get(name, "").strip()
    if not v:
        fail(f"{name} is not set")
    return v


def api(path, **query):
    host = env("LANGFUSE_HOST").rstrip("/")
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
            fail("Langfuse has no such trace (HTTP 404)")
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


def status_of_trace(t, obs):
    if any((o.get("level") == "ERROR") for o in obs if not o.get("parentObservationId")):
        return "failed"
    if obs and any(o.get("endTime") is None for o in obs if not o.get("parentObservationId")):
        return "running"
    return "completed"


def list_runs(req):
    tag = (TAG_PREFIX + req["workflow"]) if req.get("workflow") else None
    limit = max(1, min(int(req.get("limit") or 50), 100))
    data = api("traces", limit=limit, orderBy="timestamp.desc", tags=tag, fromTimestamp=iso(req["from"]) if req.get("from") else None)
    runs = []
    for t in data.get("data", []):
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
    t = api("traces/" + urllib.parse.quote(str(req["id"]), safe=""))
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
    nodes = sorted((o for o in obs if o.get("parentObservationId") == root_id and o.get("type") == "SPAN" and not str(o.get("name", "")).startswith("__")), key=lambda o: o.get("startTime") or "")
    passes, index = [], {}
    for n, o in enumerate(nodes, 1):
        s, e = parse_time(o.get("startTime")), parse_time(o.get("endTime"))
        p = {"agent": o.get("name") or f"step {n}", "result": "done", "start": max(0.0, (s or t0) - t0), "secs": max(0.0, (e - s)) if s and e else 0.0, "tools": 0, "input": 0, "cached": 0, "output": 0}
        if e is None:
            p["result"] = "running"
        index[o.get("id")] = p
        passes.append(p)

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
                activity.append({"t": max(0.0, s - t0), "agent": (p or {}).get("agent", ""), "text": f"Called {o.get('name') or 'a tool'}"})
        if o.get("level") == "ERROR" and s:
            activity.append({"t": max(0.0, s - t0), "agent": (p or {}).get("agent", ""), "text": text_of(o.get("statusMessage") or f"{o.get('name')} failed")[:200]})
    for p in passes:
        activity.append({"t": p["start"] + p["secs"], "agent": p["agent"], "text": "Failed" if p["result"] == "failed" else "Finished" if p["result"] == "done" else "Started"})
    activity.sort(key=lambda a: -a["t"])

    status = "failed" if any(p["result"] == "failed" for p in passes) else status_of_trace(t, obs)
    lat = t.get("latency")
    seconds = float(lat) if isinstance(lat, (int, float)) else (max((p["start"] + p["secs"] for p in passes), default=0.0) or None)
    host = env("LANGFUSE_HOST").rstrip("/")
    return {"run": {
        "title": "", "input": text_of(t.get("input")), "name": t.get("name") or "", "unix": int(t0) if t0 else None,
        "status": status, "seconds": seconds,
        "tokens": {"input": totals[0], "cached": totals[1], "output": totals[2], "reasoning": totals[3]} if calls else None,
        "model_calls": len(calls) if calls else None, "tool_calls": sum(p["tools"] for p in passes), "model": model,
        "output": text_of(t.get("output")), "link": f"{host}/trace/{urllib.parse.quote(str(t['id']), safe='')}",
        "passes": passes, "calls": calls, "activity": activity[:30],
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
