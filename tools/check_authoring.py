"""Ground-truth check for workflows authored in Graphelier (needs `cargo build` and `pip install langgraph langchain`).

For every fixtures/*.relay.json and workflows/*.relay.json project it
  1. exports Python with `graphlr --export`,
  2. imports the module with real LangGraph and checks that it compiles and that the compiled graph's
     nodes and edges match the project,
  3. runs it through tools/graphelier_runner.py with the offline mock model (answering human-input pauses),
  4. parity with the standalone runtime: exports the same project as a folder (`graphlr --export-project`), builds the graph
     with the folder's runner/graphelier_run.py and checks that it has the same State, nodes and edges as the generated module,
     then runs it with the mock model and checks that the same nodes ran in the same order with the same updates and the
     same final state.
"""
import atexit
import glob
import json
import os
import shutil
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
GRAPHLR = os.path.join(ROOT, "target", "debug", "graphlr")
failures = 0


def check(cond, msg):
    global failures
    print(("ok   " if cond else "FAIL ") + msg)
    if not cond:
        failures += 1


for proj_path in sorted(glob.glob(os.path.join(ROOT, "fixtures", "*.relay.json")) + glob.glob(os.path.join(ROOT, "workflows", "*.relay.json"))):
    proj = json.load(open(proj_path))
    name = os.path.basename(proj_path)
    code = subprocess.run([GRAPHLR, "--export", proj_path], capture_output=True, text=True)
    check(code.returncode == 0, f"{name}: graphlr --export succeeds {code.stderr.strip()}")
    tmp = tempfile.mkdtemp(prefix="graphelier-check-")
    atexit.register(shutil.rmtree, tmp, ignore_errors=True)  # also when a check stops the script
    mod_path = os.path.join(tmp, "workflow.py")
    open(mod_path, "w").write(code.stdout)

    # 2. compile with real LangGraph and compare the structure
    sys.path.insert(0, tmp)
    import importlib

    sys.modules.pop("workflow", None)
    os.environ["GRAPHLR_MOCK_LLM"] = "1"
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
    # A shared instructions file belongs to the repository a workflow works on, not to the workflow: give both runs a
    # stand-in, so their system prompts (and results) can be compared.
    run_env = dict(os.environ)
    shared = proj.get("settings", {}).get("shared_prompt_file")
    if shared:
        root = os.path.join(tmp, "project")
        os.makedirs(os.path.dirname(os.path.join(root, shared)), exist_ok=True)
        open(os.path.join(root, shared), "w").write("Follow the project's conventions.\n")
        run_env["GRAPHLR_PROJECT_DIR"] = root
    p = subprocess.Popen([sys.executable, os.path.join(ROOT, "tools", "graphelier_runner.py"), mod_path, "--mock", "--input", json.dumps(state)],
                         stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=run_env)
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

    # 4. the standalone runtime must agree with the generated module
    folder = os.path.join(tmp, "folder")
    done = subprocess.run([GRAPHLR, "--export-project", proj_path, folder], capture_output=True, text=True)
    check(done.returncode == 0, f"{name}: graphlr --export-project succeeds {done.stderr.strip()}")
    sys.path.insert(0, os.path.join(folder, "runner"))
    sys.modules.pop("graphelier_run", None)
    import graphelier_run
    import typing

    defn = graphelier_run.load_definition(folder)
    problems = graphelier_run.problems_of(defn, check_env=False)
    check(not problems, f"{name}: the runtime finds no problems in the folder" + "".join(f"\n       {p}" for p in problems))
    rt_app = graphelier_run.build_app(defn)
    rt_drawn = rt_app.get_graph()
    check(set(rt_drawn.nodes) == set(drawn.nodes), f"{name}: runtime graph has the same nodes ({set(rt_drawn.nodes) ^ set(drawn.nodes)})")
    check({(e.source, e.target, e.conditional) for e in rt_drawn.edges} == {(e.source, e.target, e.conditional) for e in drawn.edges},
          f"{name}: runtime graph has the same edges")
    want_hints = {k: repr(v) for k, v in typing.get_type_hints(mod.State, include_extras=True).items()}
    got_hints = {k: repr(v) for k, v in typing.get_type_hints(graphelier_run.state_class(defn), include_extras=True).items()}
    check(want_hints == got_hints, f"{name}: runtime State matches ({set(want_hints.items()) ^ set(got_hints.items())})")
    sys.path.remove(os.path.join(folder, "runner"))

    answers = {n["ident"]: "approved" for n in proj["nodes"] if n["kind"] == "human"}
    answers_path = os.path.join(tmp, "answers.json")
    json.dump(answers, open(answers_path, "w"))
    events_path = os.path.join(tmp, "events.jsonl")
    env = dict(run_env)
    for k in ("GITHUB_STEP_SUMMARY", "GITHUB_ACTIONS"):
        env.pop(k, None)
    rt = subprocess.run([sys.executable, os.path.join(folder, "runner", "graphelier_run.py"), "run", os.path.join(folder, "graphelier.workflow.json"), "--mock", "--quiet", "--human", f"file:{answers_path}",
                         "--events", events_path, "--input", json.dumps(state)], capture_output=True, text=True, env=env, cwd=folder)
    check(rt.returncode == 0, f"{name}: runtime mock run exits 0 ({rt.returncode})" + ("" if rt.returncode == 0 else f" {rt.stderr[-300:]}"))
    rt_events = [json.loads(line) for line in open(events_path)] if os.path.exists(events_path) else []
    gui_updates = [(e["node"], e["update"]) for e in events if e["event"] == "update"]
    rt_updates = [(e["node"], e["update"]) for e in rt_events if e["event"] == "update"]
    check([n for n, _ in gui_updates] == [n for n, _ in rt_updates], f"{name}: runtime ran the same nodes in the same order ({[n for n, _ in rt_updates]} vs {[n for n, _ in gui_updates]})")
    check(gui_updates == rt_updates, f"{name}: runtime made the same updates")
    gui_done = next((e["state"] for e in events if e["event"] == "done"), None)
    rt_done = json.loads(rt.stdout or "null")
    # the runtime starts every state key (also the ones only nodes use) at its empty value; the module leaves them unset
    if isinstance(rt_done, dict) and isinstance(gui_done, dict):
        extra = {k: v for k, v in rt_done.items() if k not in gui_done}
        if not any(extra.values()):
            rt_done = {k: v for k, v in rt_done.items() if k in gui_done}
    check(rt_done == gui_done, f"{name}: runtime final state equals the generated module's"
          + ("" if rt_done == gui_done else f"\n   runtime: {json.dumps(rt_done, sort_keys=True)[:400]}\n   module:  {json.dumps(gui_done, sort_keys=True)[:400]}"))

print("\nall good" if not failures else f"\n{failures} failure(s)")
sys.exit(1 if failures else 0)
