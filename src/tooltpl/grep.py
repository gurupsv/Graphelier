import json
import subprocess
import sys
import threading
import time

lock_files = ("package-lock.json", "npm-shrinkwrap.json", "yarn.lock", "pnpm-lock.yaml", "Cargo.lock", "poetry.lock", "Pipfile.lock", "composer.lock", "Gemfile.lock", "go.sum", "*.min.js", "*.min.css", "*.map")
# A pattern with a repeat can backtrack for hours on one line, and a running match cannot be interrupted. Such a search
# is matched in a child Python, which is stopped at the deadline. It reads the pattern, then one file text per line.
matcher = "\n".join((
    "import json, re, sys",
    "job = json.loads(sys.stdin.readline())",
    "rx = re.compile(job['pattern'])",
    "quick = re.compile(job['pattern'], re.MULTILINE) if job['quick'] else None",
    "for row in sys.stdin:",
    "    text = json.loads(row)",
    "    found = []",
    "    if not quick or quick.search(text):",
    "        lines = text.split(chr(10))",
    "        if lines[-1] == '':",
    "            lines.pop()",
    "        found = [n for n, line in enumerate(lines, 1) if rx.search(line)][:job['most']]",
    "    print(json.dumps(found), flush=True)",
))


class Child:
    """The matcher process of one search, killed `seconds` after it started."""

    def __init__(self, job, seconds):
        self.proc = subprocess.Popen([sys.executable, "-I", "-c", matcher], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8")
        self.timer = threading.Timer(seconds, self.proc.kill)
        self.timer.start()
        self.send(job)

    def send(self, value):
        try:
            self.proc.stdin.write(json.dumps(value) + "\n")
            self.proc.stdin.flush()
        except (OSError, ValueError):
            raise TimeoutError

    def find(self, text):
        self.send(text)
        answer = self.proc.stdout.readline()
        if not answer:
            raise TimeoutError
        return json.loads(answer)

    def close(self):
        self.timer.cancel()
        self.proc.kill()
        self.proc.communicate()


def braces(g):
    """`*.{ts,tsx}` -> [`*.ts`, `*.tsx`]; fnmatch has no braces."""
    m = re.search(r"\{([^{}]*)\}", g)
    if not m:
        return [g]
    return [x for alt in m.group(1).split(",") for x in braces(g[:m.start()] + alt + g[m.end():])]


def run():
    start = resolve_read(path)
    if not os.path.exists(start):
        return f"error: path not found: {path}." + missing(start)
    # `a\|b` is grep's alternation; in a Python regex it would match a literal pipe, so read it as `a|b`.
    fixed = re.sub(r"(?<!\\)((?:\\\\)*)\\\|", r"\1|", pattern)
    note = "[note: `\\|` was read as `|` (alternation: this is a Python regex, not grep's basic syntax). For a literal pipe write `[|]`.]\n" if fixed != pattern else ""
    try:
        rx = re.compile(fixed)
    except re.error as e:
        return f"error: invalid regular expression ({e}). This is a Python regex: escape a literal ( ) [ ] {{ }} . * + ? | ^ $ with a backslash."
    # A whole-file pre-check skips the files without a hit in one C-level search (about 20x faster on big trees).
    # Patterns whose meaning differs between one line and the whole text skip it.
    quick = None if re.search(r"\\[AZnr]|\(\?>|[*+?}]\+", fixed) else re.compile(fixed, re.MULTILINE)
    wide = max(0, min(context, 5))
    globs = [g[2:] if g.startswith("./") else g for g in braces(glob.strip() or "*")]

    def wanted(rel_root, rel_start, name):
        for g in globs:
            if "/" in g:
                bare = g.replace("**/", "")
                if any(fnmatch.fnmatchcase(r, p) for r in (rel_root, rel_start) for p in (g, bare)):
                    return True
            elif fnmatch.fnmatchcase(name, g):
                return True
        return False

    max_hits, line_chars = env_limit("GRAPHLR_GREP_HITS", 60), env_limit("GRAPHLR_GREP_LINE_CHARS", 200)
    timeout = env_limit("GRAPHLR_GREP_TIMEOUT", 30)
    repeats = bool(re.search(r"[*+{]", fixed))

    def search(base, budget, ctx, seconds):
        """(output pieces, hits, why it stopped, files seen, files that passed the glob, secrets skipped, big files skipped, other worktrees skipped)"""
        single = os.path.isfile(base)
        walked = [(os.path.dirname(base), [], [os.path.basename(base)])] if single else os.walk(base)
        out, used, hits, stop = [], 0, 0, ""
        allowed = inside if inside(base) else in_roots  # a link never leads from one to the other
        seen = kept = secret = skipped = worktrees = 0
        deadline = time.monotonic() + seconds
        late = f"...[search stopped after {seconds}s: narrow path/glob or simplify the pattern]"
        child = Child({"pattern": fixed, "quick": quick is not None, "most": max_hits}, seconds) if repeats else None
        for folder, dirs, files in walked:
            dirs[:] = sorted(d for d in dirs if d not in skip_dirs)  # sorted: the cut-off after max_hits is the same every time
            others = {d for d in dirs if other_worktree(os.path.join(folder, d))}
            worktrees += len(others)
            dirs[:] = [d for d in dirs if d not in others]
            for name in sorted(files):
                if stop:
                    break
                seen += 1
                full = os.path.join(folder, name)
                if not wanted(shown(full), name if single else os.path.relpath(full, base).replace(os.sep, "/"), name):
                    continue
                kept += 1
                if time.monotonic() > deadline:
                    stop = late
                    break
                if is_secret(name) or in_secret_folder(shown(full)) or is_settings(full):
                    secret += 1
                    continue
                try:
                    # the cheap checks first: resolving every path costs more than asking for its size
                    if not single and (any(fnmatch.fnmatch(name, g) for g in lock_files) or os.path.getsize(full) > 2_000_000):
                        skipped += 1
                        continue
                    if not allowed(os.path.realpath(full)):  # a link that leads out of the project or the read folders
                        continue
                    with open(full, "rb") as f:
                        raw = f.read()
                except OSError:
                    continue
                if b"\0" in raw[:8192]:
                    continue
                text = raw.decode("utf-8", "replace").replace("\r\n", "\n")
                if child:
                    try:
                        found = child.find(text)
                    except TimeoutError:
                        stop = late
                        break
                elif quick and not quick.search(text):
                    continue
                lines = text.split("\n")
                if lines and lines[-1] == "":
                    lines.pop()
                if not child:
                    found = [n for n, line in enumerate(lines, 1) if rx.search(line)]
                found = found[:max_hits - hits]
                rel = shown(full)
                if not ctx:
                    pieces = [(f"{rel}:{n}:{lines[n - 1].strip()[:line_chars]}", 1) for n in found]
                else:
                    blocks = []  # hits whose context windows touch share one block, so no line is shown twice
                    for n in found:
                        if blocks and n - ctx <= blocks[-1][-1] + ctx + 1:
                            blocks[-1].append(n)
                        else:
                            blocks.append([n])
                    pieces = []
                    for b in blocks:
                        lo, hi = max(1, b[0] - ctx), min(len(lines), b[-1] + ctx)
                        rows = "\n".join(f"{k:>5}{'>' if k in b else '→'}{lines[k - 1][:line_chars]}" for k in range(lo, hi + 1))
                        pieces.append((f"--- {rel}:{','.join(map(str, b))}\n{rows}", len(b)))
                for piece, count in pieces:
                    if used + len(piece) + 1 > budget:
                        if not out:  # one block bigger than the whole budget: show its start rather than "No matches."
                            out.append(piece[:budget - 200])
                            hits += count
                        stop = f"...[output limit reached after {hits} hits: narrow pattern/path/glob, or lower `context`]"
                        break
                    out.append(piece)
                    used += len(piece) + 1
                    hits += count
                    if hits >= max_hits:
                        stop = f"...[{max_hits} hit limit: narrow pattern/path/glob]"
                        break
            if stop:
                break
        if child:
            child.close()
        return out, hits, stop, seen, kept, secret, skipped, worktrees

    out, hits, stop, seen, kept, secret, skipped, worktrees = search(start, env_limit("GRAPHLR_GREP_CHARS", 7700), wide, timeout)
    left_out = []
    if skipped:
        left_out.append(f"({skipped} lock, minified or oversized files not searched; grep one by its path to include it)")
    if secret:
        left_out.append(f"({secret} secrets files such as .env or *.pem not searched)")
    if worktrees and not seen:  # said only when nothing else is there: naming them on every search invites the model to look
        left_out.append(f"({path} holds only other git worktrees of this project, which are not searched: they are other branches)")
    if stop:
        left_out.append(stop)
    if seen and not kept:
        return note + f"No files matched glob {glob!r} under {path!r} ({seen} files there). A glob without `/` matches file names (like *.py or *.{{ts,tsx}}); one with `/` matches paths (like src/**/*.py)."
    if not hits:
        elsewhere = ""
        if start != root and inside(start):  # the same search over the whole project, in case the path was the mistake
            wider = search(root, 1500, 0, min(3, timeout))  # only a hint, so it gets little time
            if wider[1]:
                elsewhere = "\nElsewhere in the project:\n" + "\n".join("  " + p for p in wider[0][:6])
        return note + "\n".join(["No matches.", *left_out]) + elsewhere
    return clip(note + "\n".join(out + left_out))
