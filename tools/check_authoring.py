"""Ground-truth check for workflows authored in Relay (needs `cargo build` and `pip install langgraph langchain`).

For every fixtures/*.relay.json and workflows/*.relay.json project it
  1. exports Python with `relay --export`,
  2. imports the module with real LangGraph and checks that it compiles and that the compiled graph's
     nodes and edges match the project,
  3. runs it through tools/relay_runner.py with the offline mock model (answering human-input pauses).
"""
import glob
import json
import os
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RELAY = os.path.join(ROOT, "target", "debug", "relay")
failures = 0


def check(cond, msg):
    global failures
    print(("ok   " if cond else "FAIL ") + msg)
    if not cond:
        failures += 1


for proj_path in sorted(glob.glob(os.path.join(ROOT, "fixtures", "*.relay.json")) + glob.glob(os.path.join(ROOT, "workflows", "*.relay.json"))):
    proj = json.load(open(proj_path))
    name = os.path.basename(proj_path)
    code = subprocess.run([RELAY, "--export", proj_path], capture_output=True, text=True)
    check(code.returncode == 0, f"{name}: relay --export succeeds {code.stderr.strip()}")
    tmp = tempfile.mkdtemp(prefix="relay-check-")
    mod_path = os.path.join(tmp, "workflow.py")
    open(mod_path, "w").write(code.stdout)

    # 2. compile with real LangGraph and compare the structure
    sys.path.insert(0, tmp)
    import importlib

    sys.modules.pop("workflow", None)
    os.environ["RELAY_MOCK_LLM"] = "1"
    import langchain.chat_models as cm
    from langchain_core.language_models.chat_models import BaseChatModel  # noqa: F401

    mod = importlib.import_module("workflow")
    drawn = mod.app.get_graph()
    by_id = {n["id"]: n for n in proj["nodes"]}
    code_nodes = {n["ident"] for n in proj["nodes"] if n["kind"] not in ("start", "end", "conditional")}
    check(code_nodes <= set(drawn.nodes), f"{name}: compiled graph has every node ({sorted(code_nodes - set(drawn.nodes))} missing)")
    # edges: flatten routers (a -> router -> b) the way LangGraph reports conditional edges
    def key(i):
        k = by_id[i]["kind"]
        return "__start__" if k == "start" else "__end__" if k == "end" else by_id[i]["ident"]

    want = set()
    for e in proj["edges"]:
        src, dst = by_id[e["from"]], by_id[e["to"]]
        if src["kind"] == "conditional":
            continue
        if dst["kind"] == "conditional":
            for o in proj["edges"]:
                if o["from"] == dst["id"]:
                    want.add((key(e["from"]), key(o["to"])))
        else:
            want.add((key(e["from"]), key(e["to"])))
    got = {(e.source, e.target) for e in drawn.edges}
    check(want == got, f"{name}: edges match (missing {sorted(want - got)}, extra {sorted(got - want)})")
    sys.path.remove(tmp)

    # 3. run with the mock model
    state = {}
    for f in proj["state"]:
        state[f["name"]] = 0 if f["type"] == "int" else ""
    state.setdefault("input", "What is LangGraph?")
    state["input"] = "What is LangGraph?"
    state["messages"] = []
    p = subprocess.Popen([sys.executable, os.path.join(ROOT, "tools", "relay_runner.py"), mod_path, "--mock", "--input", json.dumps(state)],
                         stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    events = []
    for line in p.stdout:
        ev = json.loads(line)
        events.append(ev)
        if ev["event"] in ("interrupt", "breakpoint"):
            p.stdin.write("approved\n")
            p.stdin.flush()
    p.wait(timeout=60)
    kinds = [e["event"] for e in events]
    check("error" not in kinds and kinds[-1] == "done", f"{name}: mock run finishes ({kinds})")

print("\nall good" if not failures else f"\n{failures} failure(s)")
sys.exit(1 if failures else 0)
