import shutil
import subprocess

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


def cli(*args, cap=9000, timeout=60):
    """Answer of a read-only codegraph query over the project's index. An existing index is brought up to date first (an
    incremental sync, well under a second for a few changed files): edits made by other tools would otherwise give wrong
    answers. The index is never built here: that is the user's decision."""
    cap = env_limit("RELAY_CODEGRAPH_CHARS", cap)
    timeout = env_limit("RELAY_CODEGRAPH_TIMEOUT", timeout)  # seconds for the query (fallback: this template's)
    exe = shutil.which("codegraph") or shutil.which("codegraph", path="/opt/homebrew/bin:/usr/local/bin")
    if not exe:
        return "error: the codegraph command is not installed on this computer. Use grep and read_file instead."
    index = os.path.join(root, ".codegraph")
    if not os.path.isdir(index):
        return f"error: {root} has no CodeGraph index. Ask the user to run `codegraph init` in that folder, or use grep and read_file instead."
    with locked(index):  # two syncs at once fail with a lock error
        code, out = exec_cli(exe, ["sync", root], env_limit("RELAY_CODEGRAPH_SYNC_TIMEOUT", 120))
        note = f"[note: the index could not be brought up to date ({out[:200]}); results may be out of date]\n" if code != 0 else ""
        code, out = exec_cli(exe, list(args), timeout)
    if code != 0:
        return f"error: codegraph failed (exit code {code}): {out[:600]}"
    if len(out) > cap:
        out = out[:cap].rstrip() + f"\n...[output cut at {cap} characters: ask something narrower]"
    if not out or re.search(r"\b(no results|not found|no symbols?|0 results)\b", out[:300], re.I):
        out = (out or "No results.") + "\n" + static_note
    return note + out
