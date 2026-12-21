#!/usr/bin/env python3
"""Ground-truth check of the importer/exporter against real LangGraph.

Needs `pip install langgraph` and a built binary (`cargo build`). Run from the repo root:

    python tools/check_langgraph.py [--bin target/debug/relay] [fixtures/*.py]

For every fixture it checks that
  1. `relay --dump` finds the same edges as `app.get_graph()`, and
  2. `relay --export` output compiles and yields the same graph again.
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

KNOWN_GAPS = {"literal_router.py"}  # edges added inside a `for` loop


def load(path: pathlib.Path):
    spec = importlib.util.spec_from_file_location("m_" + path.stem.replace(".", "_"), path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    obj = getattr(mod, "relay_app", None) or getattr(mod, "app", None) or getattr(mod, "graph")
    g = obj.get_graph()
    # get_graph() leaves out a node's static edges once the node declares `destinations=` (a drawing choice: the edge
    # still runs), so the builder's own static edges are part of the real graph too
    static = getattr(getattr(obj, "builder", None), "edges", None) or set()
    return {(e.source, e.target) for e in g.edges} | {(a, b) for a, b in static}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", default="target/debug/relay")
    ap.add_argument("files", nargs="*")
    args = ap.parse_args()
    files = [pathlib.Path(f) for f in args.files] or sorted(pathlib.Path("fixtures").glob("*.py"))
    failures = 0
    with tempfile.TemporaryDirectory() as td:
        for f in files:
            expected_gap = f.name in KNOWN_GAPS
            truth = load(f)
            dump = subprocess.run([args.bin, "--dump", str(f)], capture_output=True, text=True, check=True).stdout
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
