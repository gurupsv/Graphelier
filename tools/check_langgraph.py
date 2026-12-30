#!/usr/bin/env python3
"""Ground-truth check of the importer/exporter against real LangGraph.

Needs `pip install langgraph` and a built binary (`cargo build`). Run from the repo root:

    python tools/check_langgraph.py [--bin target/debug/graphlr] [fixtures/*.py]

For every fixture it checks that
  1. `graphlr --dump` finds the same edges as `app.get_graph()`, and
  2. `graphlr --export` output compiles and yields the same graph again.
A module written with the functional API (`@entrypoint` / `@task`) has no graph of tasks to compare: there the task
names LangGraph knows must be Graphelier's nodes, and the export (a StateGraph sketch) must compile.
A fixture in CUSTOM_FRAMEWORK imports a framework that is not installed, so LangGraph cannot load it: there its export
(plain LangGraph) must load and have the edges `graphlr --dump` finds, the decided-at-run-time ones left out.
The fixtures below in KNOWN_GAPS use syntax the importer deliberately reports instead of
understanding; a difference there is expected and does not fail the run.
"""
import argparse
import importlib.util
import pathlib
import py_compile
import subprocess
import sys
import tempfile

KNOWN_GAPS = set()  # fixtures whose edges the importer is known not to read
CUSTOM_FRAMEWORK = {"workflow_object.py"}  # a `Workflow(agents=.., routes=..)` object


def module(path: pathlib.Path):
    spec = importlib.util.spec_from_file_location("m_" + path.stem.replace(".", "_"), path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def task_names(mod):
    """The `@task` names of a functional-API module (a task's name is its function's `__name__`), else None."""
    tasks = [v for v in vars(mod).values() if type(v).__name__ == "_TaskFunction"]
    return {t.func.__name__ for t in tasks} if tasks else None


def load(path: pathlib.Path):
    mod = module(path)
    obj = getattr(mod, "graphelier_app", None) or getattr(mod, "relay_app", None) or getattr(mod, "app", None) or getattr(mod, "graph")
    g = obj.get_graph()
    # get_graph() leaves out a node's static edges once the node declares `destinations=` (a drawing choice: the edge
    # still runs), so the builder's own static edges are part of the real graph too
    static = getattr(getattr(obj, "builder", None), "edges", None) or set()
    return {(e.source, e.target) for e in g.edges} | {(a, b) for a, b in static}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", default="target/debug/graphlr")
    ap.add_argument("files", nargs="*")
    args = ap.parse_args()
    files = [pathlib.Path(f) for f in args.files] or sorted(pathlib.Path("fixtures").glob("*.py"))
    failures = 0
    with tempfile.TemporaryDirectory() as td:
        for f in files:
            expected_gap = f.name in KNOWN_GAPS
            dump = subprocess.run([args.bin, "--dump", str(f)], capture_output=True, text=True, check=True).stdout
            if f.name in CUSTOM_FRAMEWORK:
                edges = [l.split("\t")[1:4] for l in dump.splitlines() if l.startswith("edge\t")]
                mine = {(a, b) for a, b, kind in edges if kind != "dynamic"}
                out = pathlib.Path(td) / f.name
                out.write_text(subprocess.run([args.bin, "--export", str(f)], capture_output=True, text=True, check=True).stdout)
                try:
                    exported = load(out)
                    ok = exported == mine
                    detail = "" if ok else f"missing={sorted(mine - exported)} extra={sorted(exported - mine)}"
                except Exception as e:  # noqa: BLE001
                    ok, detail = False, repr(e)
                print("ok  " if ok else "FAIL", "export ", f.name, "(custom framework)", detail)
                failures += not ok
                continue
            tasks = task_names(module(f))
            if tasks is not None:
                mine = {l.split("\t")[1] for l in dump.splitlines() if l.startswith("node\t") and l.split("\t")[2] not in ("Start", "End")}
                same = mine == tasks
                print("ok  " if same else "FAIL", "tasks  ", f.name, "" if same else f"missing={sorted(tasks - mine)} extra={sorted(mine - tasks)}")
                failures += not same
                out = pathlib.Path(td) / f.name
                out.write_text(subprocess.run([args.bin, "--export", str(f)], capture_output=True, text=True, check=True).stdout)
                try:
                    py_compile.compile(str(out), doraise=True)
                    ok = True
                except Exception as e:  # noqa: BLE001
                    ok, _ = False, print("      ", repr(e))
                print("ok  " if ok else "FAIL", "export ", f.name, "(compiles)")
                failures += not ok
                continue
            truth = load(f)
            mine = {tuple(l.split("\t")[1:3]) for l in dump.splitlines() if l.startswith("edge\t")}
            same = mine == truth
            print(("ok  " if same else ("gap " if expected_gap else "FAIL")), "import ", f.name,
                  "" if same else f"missing={sorted(truth - mine)} extra={sorted(mine - truth)}")
            failures += (not same) and not expected_gap

            out = pathlib.Path(td) / f.name
            exp = subprocess.run([args.bin, "--export", str(f)], capture_output=True, text=True, check=True)
            out.write_text(exp.stdout)
            try:
                py_compile.compile(str(out), doraise=True)
                ok = load(out) == truth
            except Exception as e:  # noqa: BLE001
                ok, _ = False, print("      ", repr(e))
            print("ok  " if ok else "FAIL", "export ", f.name)
            failures += not ok
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
