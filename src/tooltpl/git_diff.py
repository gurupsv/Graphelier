import shutil
import subprocess
import tempfile

empty_tree = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"


def run():
    # git gets no API keys (only what it needs to run), and never runs hooks, fsmonitor or external diff programs.
    safe_env = {k: v for k, v in os.environ.items() if k in ("PATH", "HOME", "USER", "LANG", "LC_ALL", "TMPDIR", "SYSTEMROOT")}
    safe_env.update(GIT_TERMINAL_PROMPT="0", GIT_OPTIONAL_LOCKS="0")
    command = ["git", "-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-c", "core.pager=cat", "-c", "protocol.ext.allow=never"]

    def git(*args, env=None):
        try:
            return subprocess.run(command + list(args), cwd=root, env={**safe_env, **(env or {})}, stdin=subprocess.DEVNULL, capture_output=True, text=True, errors="replace", timeout=60)
        except FileNotFoundError:
            raise ValueError("git is not installed on this computer")
        except subprocess.TimeoutExpired:
            raise ValueError("git did not answer within 60 seconds")

    inside_tree = git("rev-parse", "--is-inside-work-tree")
    if inside_tree.returncode != 0:
        return "error: " + (inside_tree.stderr.strip() or "the project directory is not a git repository")[:300]
    # Programs that the repository's own config names for clean/smudge filters would run during a diff: turn them into `cat`.
    configured = git("config", "--get-regexp", r"^filter\..*\.(clean|smudge|process)$").stdout.splitlines()
    for key in sorted({line.split(None, 1)[0].rsplit(".", 1)[0] for line in configured if line.strip()}):
        command += ["-c", f"{key}.clean=cat", "-c", f"{key}.smudge=cat", "-c", f"{key}.process=cat", "-c", f"{key}.required=false"]
    specs = [relative(resolve(p)) for p in paths] if paths else ["."]
    names = git("ls-files", "-z", "--cached", "--others", "--exclude-standard").stdout.split("\0")
    left_out = [":(exclude)*.pyc", ":(exclude)**/__pycache__/**"] + [f":(exclude,literal){n}" for n in names if n and is_secret(n.rsplit("/", 1)[-1])]
    flags = ["--no-ext-diff", "--no-textconv", "--relative"]
    scratch = tempfile.mkdtemp(prefix="relay-index-")
    try:
        env = None
        if staged:
            what = ["diff", "--staged"]
        else:
            # New files only show up in a diff once git knows them. Tell a throw-away copy of the index, never the real one.
            index = os.path.join(root, git("rev-parse", "--git-path", "index").stdout.strip() or ".git/index")
            if os.path.isfile(index):
                shutil.copy2(index, os.path.join(scratch, "index"))
            env = {"GIT_INDEX_FILE": os.path.join(scratch, "index")}
            git("add", "-N", "--", *specs, *left_out, env=env)
            has_head = git("rev-parse", "--verify", "-q", "HEAD").returncode == 0
            what = ["diff", "HEAD" if has_head else empty_tree]
        done = git(*what, *flags, *(["--stat"] if stat else []), "--", *specs, *left_out, env=env)
        if done.returncode != 0:
            return f"error: git diff failed (exit code {done.returncode}): {(done.stderr or done.stdout).strip()[:500]}"
        out = done.stdout or "(no changes)"
        budget = env_limit("RELAY_GIT_DIFF_CHARS", 8000)
        if len(out) > budget and not stat:
            summary = git(*what, *flags, "--stat", "--", *specs, *left_out, env=env).stdout.rstrip()[:1500]
            keep = max(0, budget - len(summary) - 200)
            cut = out.rfind("\n", 0, keep)
            keep = cut if cut > keep // 2 else keep  # end on a line boundary when one is near
            return out[:keep] + f"\n...[diff truncated: {len(out) - keep} more characters. Call again with paths=[...] for specific files, or stat=True. Changed files:\n{summary}]"
        return clip(out)
    finally:
        shutil.rmtree(scratch, ignore_errors=True)
