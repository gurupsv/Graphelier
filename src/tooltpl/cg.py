import shutil
import subprocess
import sys

ansi = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")
static_note = "(Static index: an empty or partial answer is not proof. Dynamic calls, macros and generated code are not in it; confirm with grep before concluding something is unused or missing.)"
# The codegraph program gets what it needs to run, never API keys or tokens, and does not phone home.
cli_env = {k: v for k, v in os.environ.items() if k in ("PATH", "HOME", "USER", "LANG", "LC_ALL", "TMPDIR", "SYSTEMROOT")}
cli_env["DO_NOT_TRACK"] = "1"


def one_line(value, what):
    """`value` stripped; ValueError unless it is one short line (it goes to the program as a separate argument, never through a shell)."""
    value = (value or "").strip()
    if not value:
        raise ValueError(f"`{what}` is empty")
    if "\n" in value or len(value) > 300:
        raise ValueError(f"`{what}` must be one short line (a name or a project-relative path)")
    return value


def exec_cli(exe, args, timeout):
    try:
        done = subprocess.run([exe, "--no-color", *args], cwd=root, env=cli_env, stdin=subprocess.DEVNULL, capture_output=True, text=True, errors="replace", timeout=timeout)
    except subprocess.TimeoutExpired:
        return 124, f"timed out after {timeout} seconds"
    err = ("\n" + done.stderr) if done.returncode != 0 and done.stderr else ""
    return done.returncode, ansi.sub("", (done.stdout or "") + err).strip()


unindexed = {".git", ".codegraph", ".relay", ".graphelier", "node_modules", "target", ".venv", "venv", "__pycache__", "DerivedData"}


def tree_state():
    """A digest of the names, sizes and times of the project's files, or None for a tree too big to be worth listing."""
    rows = []
    for folder, dirs, files in os.walk(root):
        dirs[:] = sorted(d for d in dirs if d not in unindexed)
        for name in sorted(files):
            try:
                st = os.lstat(os.path.join(folder, name))
            except OSError:
                continue
            rows.append((folder, name, st.st_size, st.st_mtime_ns))
        if len(rows) > 50000:
            return None
    return hash(tuple(rows))


def cli(*args, cap=9000, timeout=60):
    """Answer of a read-only codegraph query over the project's index. A missing index is built first (`codegraph init`, kept
    out of git). An existing one is brought up to date (an incremental sync, well under a second for a few changed files):
    edits made by other tools would otherwise give wrong answers."""
    cap = env_limit("GRAPHLR_CODEGRAPH_CHARS", cap)
    timeout = env_limit("GRAPHLR_CODEGRAPH_TIMEOUT", timeout)  # seconds for the query (fallback: this template's)
    exe = shutil.which("codegraph") or shutil.which("codegraph", path="/opt/homebrew/bin:/usr/local/bin")
    if not exe:
        return "error: the codegraph command is not installed on this computer. Use grep and read_file instead."
    index = os.path.join(root, ".codegraph")
    database = os.path.join(index, "codegraph.db")
    note = ""
    if not os.path.isfile(database):
        with locked(root):  # parallel calls: the first builds the index, the others wait for it
            if not os.path.isfile(database):
                code, out = exec_cli(exe, ["init", "--local-only", "-y", root], env_limit("GRAPHLR_CODEGRAPH_SYNC_TIMEOUT", 600))
                if code != 0 or not os.path.isfile(database):
                    return f"error: {root} has no CodeGraph index and `codegraph init` failed (exit code {code}): {out[-600:]}\nUse grep and read_file instead."
                note = "[note: this project had no CodeGraph index, so one was built with `codegraph init`]\n"
    with locked(index):  # two syncs at once fail with a lock error
        synced = sys.__dict__.setdefault("_relay_codegraph_synced", {})  # per process: the files as they were at the last sync
        state = tree_state()  # taken before the sync, so that a change made during it is synced next time
        if state is None or synced.get(root) != state:
            code, out = exec_cli(exe, ["sync", root], env_limit("GRAPHLR_CODEGRAPH_SYNC_TIMEOUT", 120))
            if code != 0:
                note += f"[note: the index could not be brought up to date ({out[:200]}); results may be out of date]\n"
            else:
                synced[root] = state
        code, out = exec_cli(exe, list(args), timeout)
    if code != 0:
        return f"error: codegraph failed (exit code {code}): {out[:600]}"
    if len(out) > cap:
        out = out[:cap].rstrip() + f"\n...[output cut at {cap} characters: ask something narrower]"
    if not out or re.search(r"\b(no results|not found|no symbols?|0 results)\b", out[:300], re.I):
        out = (out or "No results.") + "\n" + static_note
    return note + out
