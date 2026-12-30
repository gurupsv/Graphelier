import io
import shutil
import subprocess
import tempfile
import threading
import time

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

    def capped(keep, *args, env=None, skip=0):
        """(exit code, the first `keep` characters of git's output after its first `skip` lines, the length of all after them,
        errors). The rest is only counted: one huge line (a minified or generated file) has few changed lines and must still
        not be held in memory."""
        kept, total = "", 0
        with tempfile.TemporaryFile() as errors:
            proc = subprocess.Popen(command + list(args), cwd=root, env={**safe_env, **(env or {})}, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=errors)
            late = threading.Event()
            timer = threading.Timer(60, lambda: (late.set(), proc.kill()))
            timer.start()
            try:
                with io.TextIOWrapper(proc.stdout, errors="replace") as out:
                    while chunk := out.read(65536):
                        if skip:
                            ends = chunk.count("\n")
                            if ends < skip:
                                skip -= ends
                                continue
                            at = -1
                            for _ in range(skip):
                                at = chunk.index("\n", at + 1)
                            chunk, skip = chunk[at + 1:], 0
                        total += len(chunk)
                        kept += chunk[:keep - len(kept)]
                proc.wait()
            finally:
                timer.cancel()
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()
            if late.is_set():
                raise ValueError("git did not answer within 60 seconds")
            errors.seek(0)
            return proc.returncode, kept, total, errors.read(2000).decode("utf-8", "replace")

    inside_tree = git("rev-parse", "--is-inside-work-tree")
    if inside_tree.returncode != 0:
        return "error: " + (inside_tree.stderr.strip() or "the project directory is not a git repository")[:300]
    # Programs that the repository's own config names for clean/smudge filters would run during a diff: turn them into `cat`.
    configured = git("config", "--get-regexp", r"^filter\..*\.(clean|smudge|process)$").stdout.splitlines()
    for key in sorted({line.split(None, 1)[0].rsplit(".", 1)[0] for line in configured if line.strip()}):
        command += ["-c", f"{key}.clean=cat", "-c", f"{key}.smudge=cat", "-c", f"{key}.process=cat", "-c", f"{key}.required=false"]
    specs = [relative(resolve(p)) for p in paths] if paths else ["."]
    names = git("ls-files", "-z", "--cached", "--others", "--exclude-standard").stdout.split("\0")
    left_out = [":(exclude)*.pyc", ":(exclude)**/__pycache__/**"] + [f":(exclude,literal){n}" for n in names if n and (is_secret(n.rsplit("/", 1)[-1]) or in_secret_folder(n) or is_settings(os.path.join(root, n)))]
    flags = ["--no-ext-diff", "--no-textconv", "--relative"]
    lines = env_limit("GRAPHLR_GIT_DIFF_LINES", 3000)

    def huge(what, specs, exclude, env):
        """Files whose change has more changed lines than `lines`: their diff is not fetched whole (a new 50 MB log would all
        come back before the output cap applied)."""
        rows = git(*what, *flags, "--numstat", "-z", "--no-renames", "--", *specs, *exclude, env=env)
        big = []
        for row in rows.stdout.split("\0"):
            parts = row.split("\t", 2)
            if len(parts) == 3 and parts[0].isdigit() and parts[1].isdigit() and int(parts[0]) + int(parts[1]) > lines:
                big.append(parts[2])
        return big

    try:
        with os.scandir(tempfile.gettempdir()) as entries:  # one at a time: a temp folder can hold a very long list
            for old in entries:
                try:
                    if old.name.startswith("relay-index-") and time.time() - old.stat().st_mtime > 3600:  # left by a call that was killed
                        shutil.rmtree(old.path, ignore_errors=True)
                except OSError:
                    continue
    except OSError:
        pass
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
            # Without `left_out`: git 2.54 (Apple's) adds nothing when a file is named next to exclude patterns. The diff leaves those out.
            git("add", "-N", "--", *specs, env=env)
            has_head = git("rev-parse", "--verify", "-q", "HEAD").returncode == 0
            what = ["diff", "HEAD" if has_head else empty_tree]
        big = [] if stat or paths else huge(what, specs, left_out, env)  # asked for by path: shown, capped like any other
        budget = env_limit("GRAPHLR_GIT_DIFF_CHARS", 8000)
        first = max(1, start_line)  # the line of the output this answer starts at: a cut answer is continued from there
        code, out, total, errors = capped(budget, *what, *flags, *(["--stat"] if stat else []), "--", *specs, *left_out, *[f":(exclude,literal){p}" for p in big], env=env, skip=first - 1)
        if code != 0:
            return f"error: git diff failed (exit code {code}): {(errors or out).strip()[:500]}"
        out = out or ("(no changes)" if first == 1 else f"(nothing from line {first} on: the diff is shorter)")
        note = ""
        if big:
            note = ("" if out == "(no changes)" else "\n") + f"...[left out: {len(big)} file{'s' if len(big) > 1 else ''} with more than {lines} changed lines: {', '.join(big[:10])}. Call again with paths=[...] for one of them]"
        total = max(total, len(out)) + len(note)
        if total > budget and not stat:
            out += note
            # the list of changed files comes with the first part only
            summary = "" if first > 1 else git(*what, *flags, "--stat", "--", *specs, *left_out, env=env).stdout.rstrip()[:env_limit("GRAPHLR_GIT_DIFF_SUMMARY_CHARS", 1500)]
            keep = max(0, budget - len(summary) - 200)
            cut = out.rfind("\n", 0, keep)
            keep = cut if cut > keep // 2 else keep  # end on a line boundary when one is near
            shown = out[:keep].count("\n")  # whole lines in this answer, less the last one when it ends on a line boundary
            if keep == cut:
                after = first + shown + 1
            elif shown:
                after = first + shown  # the last line is only partly shown: the next answer starts with it
            else:
                after = first + 1  # one line longer than a whole answer: its start is all there is to see
            listed = f" Changed files:\n{summary}" if summary else ""
            return out[:keep] + f"\n...[diff truncated: {total - keep} more characters. For the rest, call again with the same arguments and start_line={after}; or with paths=[...] for specific files, or stat=True.{listed}]"
        if total > budget:
            return out[:budget] + f"\n...[truncated {total - budget} characters]"
        return out + note
    finally:
        shutil.rmtree(scratch, ignore_errors=True)
