"""End-to-end check of the project file tools (list_dir, read_file, grep, git_diff, edit_file, write_file, run_shell, code_explore, code_search, code_node, code_calls, code_tests).

Run by `tooltpl::tests::the_project_tools_work_on_real_files` as `python3 -c <this file> <folder>`, where <folder> holds
`project_tools.py`, the module Graphelier generates for a workflow that has all these tools. Every tool is called through
LangChain (`tool.invoke`) on a scratch project, a real git repository and a threaded race. Failures are collected and
printed together; the exit code is 1 when there is any.
"""
import json
import os
import re
import shutil
import stat as stat_module
import subprocess
import sys
import tempfile
import threading

here = sys.argv[1]
sys.path.insert(0, here)
import project_tools as m  # noqa: E402

proj = os.path.join(here, "project")
outside = os.path.join(here, "outside")
os.makedirs(proj)
os.makedirs(outside)
os.environ["GRAPHLR_PROJECT_DIR"] = proj
failures = []


def ok(cond, label, got=""):
    if not cond:
        failures.append(f"{label}\n      got: {str(got)[:700]!r}")


def call(tool, **kw):
    return getattr(m, tool).invoke(kw)


def put(rel, text="", binary=False, base=None):
    p = os.path.join(base or proj, rel)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "wb" if binary else "w", **({} if binary else {"newline": ""})) as f:
        f.write(text)
    return p


def get(rel):
    with open(os.path.join(proj, rel), "rb") as f:
        return f.read().decode("utf-8")


def git(*args, cwd=None):
    env = {**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@example.com", "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@example.com"}
    return subprocess.run(["git", *args], cwd=cwd or proj, env=env, capture_output=True, text=True)


# ------------------------------------------------------------------------------------------------ the project
APP = """import os


def main():
    print("start")
    helper()


def helper():
    return os.getcwd()
"""
put("README.md", "# Demo\n")
put("notes.txt", "alpha\nbeta\ngamma\n")
put("src/app.py", APP)
put("src/util.py", "def helper_two():\n    return 2\n")
put("src/deep/inner.py", "def inner():\n    return 1\n")
put(".env", "API_KEY=sk-secret-123\n")
put(".env.example", "API_KEY=\n")
put("deploy.pem", "-----BEGIN PRIVATE KEY-----\nabc\n")
put("node_modules/pkg/index.js", "needle in node_modules\n")
put("package-lock.json", "needle in a lock file\n")
put("data.bin", b"\0\1needle\0", binary=True)
put("big.txt", "".join(f"line {n}\n" for n in range(1, 501)))
put("wide.txt", "".join("x" * 1000 + "\n" for _ in range(100)))
put("longline.txt", "y" * 5000 + "\n")
put("empty.txt", "")
put("crlf.txt", "a\r\nb\r\nc\r\n")
put("many.txt", "hit\n" * 100)
put("outside.txt", "outside text\n", base=outside)
os.makedirs(os.path.join(proj, "emptydir"))
os.makedirs(os.path.join(proj, "manyfiles"))
for n in range(350):
    put(f"manyfiles/f{n:03}.txt", "")
os.symlink(outside, os.path.join(proj, "linkout"))
os.symlink(os.path.join(outside, "outside.txt"), os.path.join(proj, "link.txt"))

ok(sorted(t.name for t in (m.list_dir, m.read_file, m.grep, m.git_diff, m.edit_file, m.write_file, m.run_shell, m.code_explore, m.code_search, m.code_node, m.code_calls, m.code_tests)) == sorted(["edit_file", "git_diff", "grep", "list_dir", "read_file", "write_file", "run_shell", "code_explore", "code_search", "code_node", "code_calls", "code_tests"]), "twelve tools")
ok(set(m.write_file.args) == {"path", "content", "allow_shrink"}, "write_file arguments", list(m.write_file.args))
ok(set(m.edit_file.args) >= {"path", "new", "old", "replace_all", "expected_count", "start_line", "end_line", "first_line", "last_line", "insert_after_line", "after_text", "append", "edits"}, "edit_file arguments", list(m.edit_file.args))
ok(set(m.git_diff.args) == {"staged", "paths", "stat", "start_line"}, "git_diff arguments", list(m.git_diff.args))

git("init", "-q")
git("add", "-A")
git("reset", "-q", ".env")  # a secrets file that is not committed and not ignored
ok(git("commit", "-q", "-m", "base").returncode == 0, "test repository commit")

# ------------------------------------------------------------------------------------------------ list_dir
top = call("list_dir").split("\n")
ok(top[:3] == ["emptydir/", "linkout/", "manyfiles/"] and ".git" not in top and ".git/" not in top, "list_dir: folders first, .git hidden", top)
ok("src/" in top and "notes.txt" in top and top.index("src/") < top.index("README.md"), "list_dir root", top)
ok(call("list_dir", path="src") == "deep/\napp.py\nutil.py", "list_dir src", call("list_dir", path="src"))
ok(call("list_dir", path="emptydir") == "(empty folder)", "list_dir empty folder")
os.environ["GRAPHLR_LIST_DIR_ENTRIES"] = "1"
r = call("list_dir", path="src")
ok(r.startswith("deep/\n...[2 more entries"), "GRAPHLR_LIST_DIR_ENTRIES limits the listing", r)
os.environ["GRAPHLR_LIST_DIR_ENTRIES"] = "lots"
ok(call("list_dir", path="src") == "deep/\napp.py\nutil.py", "a limit that is not a number falls back to the template's")
del os.environ["GRAPHLR_LIST_DIR_ENTRIES"]
os.environ["GRAPHLR_READ_FILE_LINES"] = "1"
r = call("read_file", path="src/app.py")
ok(r.count("→") == 1, "GRAPHLR_READ_FILE_LINES sets the default window", r)
del os.environ["GRAPHLR_READ_FILE_LINES"]
ok(call("list_dir", path='"src"') == "deep/\napp.py\nutil.py", "list_dir: a quoted path is accepted")
r = call("list_dir", path="sr")
ok(r.startswith("error: folder not found: sr.") and "Did you mean: src" in r, "list_dir did-you-mean", r)
r = call("list_dir", path="src/nope/deeper")
ok("src/ is the closest folder that exists" in r and "app.py" in r, "list_dir closest folder", r)
ok("is a file, not a folder" in call("list_dir", path="notes.txt"), "list_dir on a file")
ok("outside the project directory" in call("list_dir", path=".."), "list_dir ..")
ok("outside the project directory" in call("list_dir", path=outside), "list_dir absolute path outside")
ok("outside the project directory" in call("list_dir", path="linkout"), "list_dir symlink leading out")
ok("access to .git is not allowed" in call("list_dir", path=".git"), "list_dir .git")
ok("access to .git is not allowed" in call("list_dir", path="src/../.GIT/hooks"), "list_dir .GIT/hooks")
r = call("list_dir", path="manyfiles")
ok("...[50 more entries" in r and r.count("\n") == 300, "list_dir caps at 300 entries", r[-200:])

# ------------------------------------------------------------------------------------------------ read_file
ok(call("read_file", path="notes.txt") == "    1→alpha\n    2→beta\n    3→gamma", "read_file whole file", call("read_file", path="notes.txt"))
ok(call("read_file", path="notes.txt", start_line=2, end_line=3) == "    2→beta\n    3→gamma", "read_file range")
r = call("read_file", path="notes.txt", start_line=2, end_line=2)
ok(r == "    2→beta\n...[file has 3 lines; showing 2-2; ask for another range]", "read_file footer", r)
r = call("read_file", path="big.txt")
ok(r.count("\n") == 300 and "showing 1-300" in r and r.split("\n")[299] == "  300→line 300", "read_file default window is 300 lines", r[-120:])
r = call("read_file", path="big.txt", end_line=-1)
ok("showing 1-400" in r and r.split("\n")[399] == "  400→line 400", "read_file -1 is still one window of 400", r[-120:])
r = call("read_file", path="big.txt", start_line=401)
ok(r.split("\n")[0] == "  401→line 401" and "...[" not in r and r.endswith("500→line 500"), "read_file last window", r[-80:])
r = call("read_file", path="wide.txt")
ok(len(r) < 20500 and "size limit reached: continue at start_line=" in r, "read_file size limit says where to continue", r[-160:])
ok("[+3000 characters on this line]" in call("read_file", path="longline.txt"), "read_file long line")
ok("binary file" in call("read_file", path="data.bin"), "read_file binary")
r = call("read_file", ranges=["notes.txt:1-1", "big.txt:10-11", "notes.txt:3", "crlf.txt"])
ok(r.split("\n\n")[0] == "=== notes.txt:1-1 ===\n    1→alpha\n...[file has 3 lines; showing 1-1; ask for another range]", "read_file ranges: first entry", r)
ok("=== big.txt:10-11 ===\n   10→line 10\n   11→line 11\n" in r and "=== notes.txt:3 ===\n    3→gamma" in r and r.endswith("=== crlf.txt ===\n    1→a\n    2→b\n    3→c"), "read_file ranges over several files", r)
r = call("read_file", path="notes.txt", ranges=["1-1", "3-3"])
ok("    1→alpha" in r and "    3→gamma" in r and "beta" not in r, "read_file ranges of one file", r)
r = call("read_file", path="notes.txt", ranges=[":1-1", ":3"])
ok("    1→alpha" in r and "    3→gamma" in r and "beta" not in r and "error" not in r, "read_file ranges with a leading colon", r)
ok("write it as <path>:1-2" in call("read_file", ranges=[":1-2"]), "read_file a colon range that names no file")
r = call("read_file", ranges=["nope.txt", ".env:1-2", "../outside/outside.txt", "1-2", "notes.txt:2-2"])
ok("file not found" in r and "secrets file" in r and "sk-secret-123" not in r and "outside the project" in r and "names no file" in r and "    2→beta" in r, "read_file ranges: a bad entry does not lose the others", r)
r = call("read_file", ranges=["wide.txt", "notes.txt"])
ok(len(r) < 21000 and "size limit reached" in r and r.endswith("...[not read, ask again: notes.txt]"), "read_file ranges share the size limit", r[-200:])
os.environ["GRAPHLR_READ_FILE_RANGES"] = "1"
r = call("read_file", ranges=["notes.txt", "crlf.txt"])
ok("=== crlf.txt" not in r and r.endswith("...[not read, ask again: crlf.txt]"), "GRAPHLR_READ_FILE_RANGES limits the entries", r)
del os.environ["GRAPHLR_READ_FILE_RANGES"]
os.environ["RELAY_READ_FILE_LINES"] = "1"
ok(call("read_file", path="crlf.txt").count("→") == 1, "the earlier name of a variable still works", call("read_file", path="crlf.txt"))
os.environ["GRAPHLR_READ_FILE_LINES"] = "2"
ok(call("read_file", path="crlf.txt").count("→") == 2, "the new name wins over the earlier one", call("read_file", path="crlf.txt"))
del os.environ["RELAY_READ_FILE_LINES"], os.environ["GRAPHLR_READ_FILE_LINES"]
ok("not into start_line" in call("read_file", path="notes.txt", start_line=2, ranges=["1-1"]), "read_file ranges with start_line")
ok(call("read_file") == "error: give `path`, or `ranges`", "read_file without arguments", call("read_file"))
r = call("read_file", path=".env")
ok("secrets file" in r and "sk-secret-123" not in r, "read_file refuses .env", r)
ok("secrets file" in call("read_file", path="deploy.pem"), "read_file refuses .pem")
ok(call("read_file", path=".env.example") == "    1→API_KEY=", "read_file reads .env.example")
ok("past the end of the file (3 lines)" in call("read_file", path="notes.txt", start_line=99), "read_file past the end")
ok("before start_line" in call("read_file", path="notes.txt", start_line=5, end_line=3), "read_file end before start")
ok(call("read_file", path="empty.txt") == "(empty file: empty.txt)", "read_file empty file")
ok(call("read_file", path="crlf.txt") == "    1→a\n    2→b\n    3→c", "read_file hides \\r", call("read_file", path="crlf.txt"))
ok("Did you mean: notes.txt" in call("read_file", path="notes.tx"), "read_file did-you-mean")
ok("is a folder" in call("read_file", path="src") and "app.py" in call("read_file", path="src"), "read_file on a folder")
ok(call("read_file", path='"notes.txt"').startswith("    1→alpha"), "read_file quoted path")
ok("access to .git" in call("read_file", path=".git/config"), "read_file .git/config")
ok("outside the project directory" in call("read_file", path="../outside/outside.txt"), "read_file ../")
ok("outside the project directory" in call("read_file", path="link.txt"), "read_file symlink to a file outside")
ok("not a project-relative path" not in call("read_file", path="notes.txt") and "one project-relative path" in call("read_file", path="a\nb"), "read_file multi-line path")
if hasattr(os, "geteuid") and os.geteuid() != 0:
    locked_file = put("locked.txt", "x")
    os.chmod(locked_file, 0)
    r = call("read_file", path="locked.txt")
    ok(r.startswith("error: Permission denied"), "read_file permission error comes back as text", r)
    os.chmod(locked_file, 0o644)

# ------------------------------------------------------------------------------------------------ grep
r = call("grep", pattern="def ", path="src")
ok(r.split("\n") == ["src/app.py:4:def main():", "src/app.py:9:def helper():", "src/util.py:1:def helper_two():", "src/deep/inner.py:1:def inner():"], "grep hits: sorted, a folder's files before its subfolders", r)
ok(call("grep", pattern="beta", path="notes.txt") == "notes.txt:2:beta", "grep single file", call("grep", pattern="beta", path="notes.txt"))
ok(call("grep", pattern="def inner", glob="*.py").strip() == "src/deep/inner.py:1:def inner():", "grep glob by name")
ok(call("grep", pattern="def ", glob="src/**/*.py").count("\n") == 3, "grep glob with path", call("grep", pattern="def ", glob="src/**/*.py"))
ok(call("grep", pattern="def ", glob="**/inner.py") == "src/deep/inner.py:1:def inner():", "grep **/name glob")
r = call("grep", pattern="beta|# Demo", glob="*.{txt,md}")
ok("notes.txt:2:beta" in r and "README.md:1:# Demo" in r, "grep brace glob", r)
r = call("grep", pattern="needle")
ok(r.startswith("No matches.") and "node_modules" not in r and "package-lock" not in r and "data.bin" not in r, "grep skips node_modules, lock files and binaries", r)
r = call("grep", pattern="sk-secret|PRIVATE")
ok(r.startswith("No matches.") and "secrets files" in r and "123" not in r.replace("(2 secrets", ""), "grep never searches secrets files", r)
ok("secrets file" in call("grep", pattern="API", path=".env"), "grep refuses .env as a path")
r = call("grep", pattern="def helper_two", path="src/deep")
ok(r.startswith("No matches.") and "Elsewhere in the project:" in r and "src/util.py:1:def helper_two():" in r, "grep points at where the pattern is", r)
r = call("grep", pattern="def main", path="src", context=1)
ok(r == "--- src/app.py:4\n    3→\n    4>def main():\n    5→    print(\"start\")", "grep context", r)
r = call("grep", pattern="def ", path="src/app.py", context=3)
ok(r.startswith("--- src/app.py:4,9\n") and r.count("def ") == 2 and r.count("→import os") == 1 and r.count("→    return os.getcwd()") == 1, "grep merges touching windows", r)
r = call("grep", pattern="alpha\\|gamma", path="notes.txt")
ok("notes.txt:1:alpha" in r and "notes.txt:3:gamma" in r and "was read as `|`" in r, "grep reads \\| as alternation", r)
ok(call("grep", pattern="a[|]b", path="notes.txt").startswith("No matches."), "grep literal pipe")
r = call("grep", pattern="(")
ok(r.startswith("error: invalid regular expression"), "grep bad regex", r)
r = call("grep", pattern="hit", path="many.txt")
ok(r.count("many.txt:") == 60 and "60 hit limit" in r, "grep stops at 60 hits", r[-100:])
put("slow/one.txt", "a" * 60 + "!\n")
os.environ["GRAPHLR_GREP_TIMEOUT"] = "2"
import time as clock  # noqa: E402

t0 = clock.monotonic()
r = call("grep", pattern=r"(\w+\s?)*$", path="slow")
ok("search stopped after 2s" in r and clock.monotonic() - t0 < 10, "grep stops a match that backtracks for ever", r)
del os.environ["GRAPHLR_GREP_TIMEOUT"]
os.environ["GRAPHLR_GREP_HITS"] = "3"
ok(call("grep", pattern="h+it", path="many.txt").count("many.txt:") == 3, "GRAPHLR_GREP_HITS moves the hit limit", call("grep", pattern="h+it", path="many.txt"))
del os.environ["GRAPHLR_GREP_HITS"]
put("cfg/secrets/prod.txt", "needle-secret\n")
put("cfg/secrets/load.py", "needle = 1\n")
r = call("grep", pattern="needle", path="cfg")
ok("needle-secret" not in r and "load.py" in r, "a file in a secrets folder is left out, source code is not", r)
ok("looks like a secrets file" in call("read_file", path="cfg/secrets/prod.txt"), "read_file refuses a file in a secrets folder")
shutil.rmtree(os.path.join(proj, "slow"))
shutil.rmtree(os.path.join(proj, "cfg"))
os.environ["GRAPHLR_LIST_DIR_ENTRIES"] = "\u00b2"
ok("...[50 more entries" in call("list_dir", path="manyfiles"), "a limit written as a superscript digit is ignored", call("list_dir", path="manyfiles")[-200:])
del os.environ["GRAPHLR_LIST_DIR_ENTRIES"]
os.environ["GRAPHLR_READ_FILE_LINES"] = "2"
for text, total in (("1\n2\n3\n4\n", 4), ("1\n2\n3\n4", 4), ("1\n2\n3\n", 3)):
    put("count.txt", text)
    ok(f"file has {total} lines" in call("read_file", path="count.txt"), f"read_file counts {text!r}", call("read_file", path="count.txt"))
del os.environ["GRAPHLR_READ_FILE_LINES"]
os.remove(os.path.join(proj, "count.txt"))
ok(call("grep", pattern="x", path="src", glob="*.rs").startswith("No files matched glob '*.rs'"), "grep glob matches nothing")
ok("Did you mean: src" in call("grep", pattern="x", path="sr"), "grep did-you-mean")
ok("outside the project directory" in call("grep", pattern="x", path=".."), "grep ..")
ok(call("grep", pattern="^b$", path="crlf.txt") == "crlf.txt:2:b", "grep on a CRLF file", call("grep", pattern="^b$", path="crlf.txt"))
ok("outside" not in call("grep", pattern="outside text"), "grep does not follow a link out of the project", call("grep", pattern="outside text"))

# ------------------------------------------------------------------------------------------------ git_diff
base_status = git("status", "--porcelain").stdout
put("src/app.py", APP.replace('print("start")', 'print("started")'))
put("src/new_mod.py", "NEW = 1\n")
put(".env", "API_KEY=sk-secret-456\n")
put("deploy.pem", "-----BEGIN PRIVATE KEY-----\nchanged\n")
put("src/util.py", "def helper_two():\n    return 22\n")
d = call("git_diff")
ok("diff --git a/src/app.py b/src/app.py" in d and '+    print("started")' in d, "git_diff shows a modified file", d)
ok("+++ b/src/new_mod.py" in d and "new file mode" in d, "git_diff shows a new, untracked file", d)
ok("sk-secret" not in d and "PRIVATE KEY" not in d and ".env" not in d and "deploy.pem" not in d, "git_diff leaves out secrets files, tracked or not", d)
ok(git("diff", "--cached", "--name-only").stdout == "" and "?? src/new_mod.py" in git("status", "--porcelain").stdout, "git_diff leaves the real index alone", git("status", "--porcelain").stdout)
st = call("git_diff", stat=True)
ok("src/app.py" in st and "src/new_mod.py" in st and "+++" not in st, "git_diff stat", st)
one = call("git_diff", paths=["src/app.py"])
ok("src/app.py" in one and "new_mod" not in one and "util.py" not in one, "git_diff paths", one)
git("add", "src/util.py")
staged = call("git_diff", staged=True)
ok("src/util.py" in staged and "src/app.py" not in staged, "git_diff staged", staged)
# A file git does not track yet, asked for by its path or its folder (git 2.54 ignored `add -N` with exclude patterns).
os.makedirs(os.path.join(proj, "fresh"), exist_ok=True)
put("fresh/new.txt", "brand new line\n")
put("fresh/.env", "KEY=hidden-value\n")
for where in ("fresh/new.txt", "fresh"):
    r = call("git_diff", paths=[where])
    ok("+brand new line" in r and "hidden-value" not in r and ".env" not in r, f"git_diff shows a new file for paths=[{where!r}], and no secrets file", r)
ok("?? fresh/" in git("status", "--porcelain").stdout, "git_diff leaves the real index alone for a new folder", git("status", "--porcelain").stdout)
shutil.rmtree(os.path.join(proj, "fresh"))
ok("secrets file" in call("git_diff", paths=[".env"]), "git_diff refuses a secrets path")
ok("outside the project directory" in call("git_diff", paths=["../x"]), "git_diff refuses ../")
put("src/big_change.txt", "".join(f"changed line {n} " + "z" * 40 + "\n" for n in range(1, 600)))
r = call("git_diff")
ok(len(r) <= 8100 and "...[diff truncated:" in r and "Changed files:" in r and "src/big_change.txt" in r, "git_diff output is capped and says what else changed", r[-300:])
# A cut answer is continued: the parts, put together, are the whole diff
parts, at = [], 1
for _ in range(20):
    part = call("git_diff", paths=["src/big_change.txt"], start_line=at)
    body, _, note = part.partition("\n...[diff truncated:")
    parts.append(body)
    ok(len(part) <= 8100, "git_diff keeps every part under the cap", len(part))
    if not note:
        break
    at = int(note.split("start_line=")[1].split(";")[0])
whole = "\n".join(parts)
ok(len(parts) > 2 and all(f"+changed line {n} z" in whole for n in range(1, 600)) and whole.count("+changed line ") == 599, "git_diff parts add up to the whole diff, no line lost or repeated", f"{len(parts)} parts, {whole.count('+changed line ')} lines")
ok("shorter" in call("git_diff", paths=["src/big_change.txt"], start_line=5000), "git_diff past the end says so")
os.remove(os.path.join(proj, "src/big_change.txt"))

# A file with a huge change is not fetched whole: it is left out and named (the diff of a new 50 MB log would fill the memory)
put("src/huge.log", "".join(f"row {n} of a long build log\n" for n in range(1, 4001)))
r = call("git_diff")
ok("left out: 1 file with more than 3000 changed lines: src/huge.log" in r and "row 1 of" not in r and len(r) <= 8100, "git_diff leaves out a huge change and names it", r[-300:])
os.environ["GRAPHLR_GIT_DIFF_LINES"] = "5000"
ok("row 1 of" in call("git_diff") and "left out" not in call("git_diff"), "GRAPHLR_GIT_DIFF_LINES moves the limit", call("git_diff")[:120])
del os.environ["GRAPHLR_GIT_DIFF_LINES"]
one = call("git_diff", paths=["src/huge.log"])
ok("row 1 of" in one and "diff truncated" in one, "git_diff shows a huge change on its own, capped", one[-200:])
os.remove(os.path.join(proj, "src/huge.log"))
put("src/min.js", "x" * 3_000_000)  # one line, so the line limit does not leave it out: it is read and counted, not held
import tracemalloc  # noqa: E402

tracemalloc.start()
r = call("git_diff", paths=["src/min.js"])
peak = tracemalloc.get_traced_memory()[1]
tracemalloc.stop()
ok("diff truncated: 29" in r and len(r) <= 8100 and peak < 2_000_000, "git_diff holds only the start of a huge one-line change", f"peak {peak}: {r[-200:]}")
crowded = os.path.join(here, "crowded")  # a temp folder with a very long list: the leftovers of killed calls are found without holding it
os.makedirs(crowded)
for i in range(4000):
    open(os.path.join(crowded, f"{i:0200}"), "w").close()
for name in ("relay-index-old", "relay-index-new", "other-old"):
    os.makedirs(os.path.join(crowded, name))
    if name.endswith("old"):
        os.utime(os.path.join(crowded, name), (1, 1))
tempfile.tempdir = crowded
tracemalloc.start()
call("git_diff", paths=["src/min.js"], stat=True)
peak = tracemalloc.get_traced_memory()[1]
tracemalloc.stop()
tempfile.tempdir = None
ok(peak < 500_000, "git_diff does not hold the list of a crowded temp folder", f"peak {peak}")
left = sorted(n for n in os.listdir(crowded) if not n.isdigit())
ok(left == ["other-old", "relay-index-new"], "git_diff removes only its own old leftovers from the temp folder", left)
at = int(r.split("start_line=")[1].split(";")[0])
r = call("git_diff", paths=["src/min.js"], start_line=at)
ok(r.startswith("+xxx") and int(r.split("start_line=")[1].split(";")[0]) > at, "git_diff moves past a line longer than one answer", r[-300:])
os.remove(os.path.join(proj, "src/min.js"))

# git never runs programs the repository names: clean filters, textconv drivers, external diff tools
mark = os.path.join(here, "ran-clean-filter")
script = os.path.join(here, "mark.sh")
put("mark.sh", f"#!/bin/sh\ntouch '{mark}'\ncat\n", base=here)
os.chmod(script, 0o755)
git("config", "filter.evil.clean", script)
git("config", "filter.evil.smudge", "cat")
git("config", "diff.external", script)
put(".gitattributes", "*.txt filter=evil\n*.py diff=evil\n")
git("config", "diff.evil.textconv", script)
put("notes.txt", "alpha\nbeta changed\ngamma\n")
subprocess.run(["git", "diff"], cwd=proj, capture_output=True)  # without the protection git runs the program: the check below means something
had_effect = os.path.exists(mark)
if had_effect:
    os.remove(mark)
call("git_diff")
call("git_diff", staged=True)
ok(not os.path.exists(mark), "git_diff does not run clean filters, textconv or external diff programs", had_effect)
for key in ("filter.evil.clean", "filter.evil.smudge", "diff.external", "diff.evil.textconv"):
    git("config", "--unset", key)
os.remove(os.path.join(proj, ".gitattributes"))
put("notes.txt", "alpha\nbeta\ngamma\n")

# other repositories: nothing changed, no commit yet, no repository at all
clean = os.path.join(here, "clean-repo")
os.makedirs(clean)
git("init", "-q", cwd=clean)
put("a.txt", "a\n", base=clean)
git("add", "-A", cwd=clean)
git("commit", "-q", "-m", "x", cwd=clean)
os.environ["GRAPHLR_PROJECT_DIR"] = clean
ok(call("git_diff") == "(no changes)", "git_diff with no changes", call("git_diff"))
fresh = os.path.join(here, "fresh-repo")
os.makedirs(fresh)
git("init", "-q", cwd=fresh)
put("first.txt", "hello\n", base=fresh)
os.environ["GRAPHLR_PROJECT_DIR"] = fresh
r = call("git_diff")
ok("+++ b/first.txt" in r and "+hello" in r, "git_diff in a repository without commits", r)
plain = os.path.join(here, "not-a-repo")
os.makedirs(plain)
os.environ["GRAPHLR_PROJECT_DIR"] = plain
r = call("git_diff")
ok(r.startswith("error: ") and "not a git repository" in r, "git_diff outside a repository", r)
sub_repo = os.path.join(clean, "pkg")
os.makedirs(sub_repo)
put("in_pkg.txt", "p\n", base=sub_repo)
put("outside_pkg.txt", "o\n", base=clean)
os.environ["GRAPHLR_PROJECT_DIR"] = sub_repo
r = call("git_diff")
ok("+++ b/in_pkg.txt" in r and "outside_pkg" not in r, "git_diff in a folder of a repository shows paths relative to it", r)
os.environ["GRAPHLR_PROJECT_DIR"] = proj

# ------------------------------------------------------------------------------------------------ other git worktrees
# A folder with another branch of the same repository, often an older or unfinished version of the same work: once an
# agent found one below the project and copied its solution. A submodule looks alike (its .git is a file too) but is
# part of the project.
trees = os.path.join(here, "trees")
os.makedirs(trees)
git("init", "-q", cwd=trees)
put("main.py", "marker = 'main'\n", base=trees)
put("pkg/mod.py", "marker = 'pkg'\n", base=trees)
git("add", ".", cwd=trees)
git("commit", "-qm", "x", cwd=trees)
for where in (".claude/worktrees/other", "pkg/beside"):
    git("worktree", "add", "-q", "-b", where.replace("/", "-").strip("."), where, cwd=trees)
    put("only_there.py", "marker = 'other'\n", base=os.path.join(trees, where))
put("sub/.git", "gitdir: ../.git/modules/sub\n", base=trees)
put("sub/lib.py", "marker = 'submodule'\n", base=trees)
os.environ["GRAPHLR_PROJECT_DIR"] = trees
r = call("grep", pattern="marker")
ok(sorted(r.split("\n")) == ["main.py:1:marker = 'main'", "pkg/mod.py:1:marker = 'pkg'", "sub/lib.py:1:marker = 'submodule'"], "grep leaves out other worktrees, not submodules, and does not name them", r)
r = call("grep", pattern="marker", path=".claude/worktrees")
ok(r.startswith("No matches.") and "only other git worktrees" in r, "grep says why a folder of worktrees has no hits", r)
r = call("grep", pattern="marker", path=".claude/worktrees/other", glob="only_there.py")
ok(r == ".claude/worktrees/other/only_there.py:1:marker = 'other'", "a worktree can still be searched by its own path", r)
r = call("list_dir", path="pkg").split("\n")
ok(r[0].startswith("beside/  (another git worktree") and r[1:] == ["mod.py"], "list_dir marks another worktree", r)
ok("worktree" not in call("list_dir", path="."), "list_dir does not mark a submodule or an ordinary folder", call("list_dir"))
for cmd, tree in (("grep -rn marker . --exclude-dir=.git", "other"), ("grep -rn marker pkg", "beside")):
    r = call("run_shell", command=cmd)
    ok(r.startswith("error: refused by shell policy: ") and "another git worktree" in r and f"--exclude-dir={tree}" in r, f"run_shell refuses `{cmd}` over a worktree", r)
r = call("run_shell", command="grep -rn marker . --exclude-dir=.git --exclude-dir=.claude --exclude-dir=beside")
ok("refused" not in r and "main.py:1:" in r, "run_shell searches when the worktrees are left out", r)
os.environ["GRAPHLR_PROJECT_DIR"] = os.path.join(trees, "pkg")
ok(call("grep", pattern="marker") == "mod.py:1:marker = 'pkg'", "a project in a folder of the repository leaves them out too", call("grep", pattern="marker"))
os.environ["GRAPHLR_PROJECT_DIR"] = os.path.join(trees, ".claude/worktrees/other")
r = call("grep", pattern="marker")
ok("only_there.py:1:" in r and "main.py:1:" in r and "pkg/mod.py:1:" in r, "a project that is itself a worktree is searched", r)
bare = os.path.join(here, "bare")  # a folder that only holds the worktrees of a bare repository: they are the project
os.makedirs(bare)
git("clone", "-q", "--bare", trees, os.path.join(bare, ".git"))
made = git("worktree", "add", "-q", "-b", "one", "one", cwd=bare)
os.environ["GRAPHLR_PROJECT_DIR"] = bare
r = call("grep", pattern="marker")
ok("one/main.py:1:" in r, "the worktrees of a bare repository are searched", (r, made.stderr))
os.environ["GRAPHLR_PROJECT_DIR"] = proj

# ------------------------------------------------------------------------------------------------ edit_file: text mode
PY = "def add(a, b):\n    return a + b\n\n\ndef sub(a, b):\n    return a - b\n"
put("edit/e1.py", PY)
put("edit/many.txt", "".join(f"row {i}\n" for i in range(1, 41)))
r = call("edit_file", path="edit/many.txt", edits=[{"old": "row 2\n", "new": "two\nextra\n"}, {"old": "row 30\n", "new": ""}, {"old": "extra", "new": "more"}])
ok(r.startswith("Edited edit/many.txt (3 edits)") and "    2→two" in r and "    3→more" in r and "  ---\n" in r and "row 30" not in get("edit/many.txt"), "edit several places at once", r)
was = get("edit/many.txt")
r = call("edit_file", path="edit/many.txt", edits=[{"old": "row 5\n", "new": "five\n"}, {"old": "no such text", "new": "x"}])
ok("edit 2 of 2" in r and "Nothing was written" in r and get("edit/many.txt") == was, "edits are all or nothing", r)
for bad, say in (([{"old": "row 5"}], "`new` is missing"), ([{"new": "x"}], "`old` is missing"), ([{"old": "row 5", "new": "x", "start_line": 2}], "unknown key start_line")):
    r = call("edit_file", path="edit/many.txt", edits=bad)
    ok(say in r and get("edit/many.txt") == was, "edits: a bad entry is refused", r)
r = call("edit_file", path="edit/many.txt", edits=[{"old_text": "row 6\n", "new_text": "six\n"}, {"old_string": "row 7\n", "new_string": "seven\n"}])
ok("(2 edits)" in r and "six\nseven\n" in get("edit/many.txt"), "edits take the key names of other editing tools", r)
was = get("edit/many.txt")
r = call("edit_file", path="edit/many.txt", edits=[{"old": "row 8", "old_text": "row 9", "new": "x"}])
ok("unknown key old_text" in r and get("edit/many.txt") == was, "edits: a key given under both names is refused", r)
r = call("edit_file", path="edit/many.txt", edits=[{"old": "row 1", "new": "ROW 1", "replace_all": True, "expected_count": 11}])
ok("edit 1 replaced 11 occurrences" in r, "edits with replace_all", r)
ok("replaces the other edit arguments" in call("edit_file", path="edit/many.txt", old="two", new="2", edits=[{"old": "two", "new": "2"}]), "edits beside old / new is refused")
was = get("edit/many.txt")
ok("`new` is missing" in call("edit_file", path="edit/many.txt", old="two") and get("edit/many.txt") == was, "old without new deletes nothing")
put("edit/many_crlf.txt", "a\r\nb\r\nc\r\n")
call("edit_file", path="edit/many_crlf.txt", edits=[{"old": "a\r\nb", "new": "A\r\nB"}, {"old": "c", "new": "C"}])
ok(get("edit/many_crlf.txt") == "A\r\nB\r\nC\r\n", "edits keep CRLF")

# ---- `edits` over several files
put("multi/a.py", "def load(x):\n    return x\n")
put("multi/b.py", "from a import load\nload(1)\n")
put("multi/c.txt", "one\r\ntwo\r\n")
r = call("edit_file", edits=[{"path": "multi/a.py", "old": "load(x)", "new": "load(x, y)"}, {"path": "multi/b.py", "old": "load(1)", "new": "load(1, 2)"}, {"path": "./multi/a.py", "old": "return x", "new": "return x + y"}, {"file_path": "multi/c.txt", "old": "two", "new": "TWO"}])
ok(r.startswith("3 files done.\n\n=== multi/a.py ===\nEdited multi/a.py (2 edits)") and "=== multi/b.py ===\nEdited multi/b.py (1 edit)" in r and "    2→load(1, 2)" in r, "edit several files in one call", r)
ok(get("multi/a.py") == "def load(x, y):\n    return x + y\n" and get("multi/b.py") == "from a import load\nload(1, 2)\n" and get("multi/c.txt") == "one\r\nTWO\r\n", "every file has its edits, CRLF kept")
r = call("edit_file", path="multi/a.py", edits=[{"old": "x + y", "new": "x * y"}, {"path": "multi/b.py", "old": "load(1, 2)", "new": "load(3, 4)"}])
ok(r.startswith("2 files done.") and "x * y" in get("multi/a.py") and "load(3, 4)" in get("multi/b.py"), "an entry without path takes the path beside edits", r)
r = call("edit_file", edits=[{"path": "multi/a.py", "old": "x * y", "new": "x - y"}, {"path": "multi/b.py", "old": "load(3, 4)", "new": "load(5, 6)"}, {"path": "multi/b.py", "old": "no such text", "new": "x"}, {"path": "multi/none.py", "old": "a", "new": "b"}])
ok(r.startswith("error: NOT edited: multi/b.py, multi/none.py. The other 1 of 3 files are done"), "a failed file is named first", r)
ok("edit 3 of 4" in r and "Nothing was written to this file: send its 2 edits again" in r and "file not found: multi/none.py" in r, "the answer says what to send again", r)
ok("x - y" in get("multi/a.py") and "load(3, 4)" in get("multi/b.py"), "the other file is edited and the failed one is left whole")
was = get("multi/a.py")
r = call("edit_file", edits=[{"path": "multi/a.py", "old": "x - y", "new": "x"}, {"old": "a", "new": "b"}])
ok("edit 2 of 2: `path` is missing" in r and get("multi/a.py") == was, "an entry without any path: nothing is written", r)
r = call("edit_file", edits=[{"path": "../outside.txt", "old": "a", "new": "b"}, {"path": ".env", "old": "sk", "new": "x"}])
ok(r.startswith("error: none of the 2 files was edited") and "outside the project" in r and "secrets file" in r and "sk-secret-123" not in r, "edits over several files keep the path rules", r)
r = call("edit_file", edits=[{"path": "multi/a.py", "old": "return x - y", "new": "return (x - y"}, {"path": "multi/c.txt", "old": "one", "new": "ONE"}])
ok(r.startswith("2 files done.") and "WARNING: a.py no longer parses" in r, "a file that stopped parsing is named", r)
ok("`path` is missing" in call("edit_file", old="a", new="b"), "a single edit needs a path")
if hasattr(os, "geteuid") and os.geteuid() != 0:
    put("multi/shut/d.txt", "d\n")
    os.chmod(os.path.join(proj, "multi/shut"), 0o555)
    r = call("edit_file", edits=[{"path": "multi/c.txt", "old": "ONE", "new": "1"}, {"path": "multi/shut/d.txt", "old": "d", "new": "D"}, {"path": "multi/b.py", "old": "load(3, 4)", "new": "load(7, 8)"}])
    os.chmod(os.path.join(proj, "multi/shut"), 0o755)
    ok("NOT edited: multi/shut/d.txt" in r and "Permission denied" in r and proj not in r and get("multi/c.txt").startswith("1\r\n") and "load(7, 8)" in get("multi/b.py"), "a file that cannot be written does not stop the others", r)

r = call("edit_file", path="edit/e1.py", old="return a + b", new="return a + b + 0")
ok(r.startswith("Edited edit/e1.py (lines 2-2). Now reads:\n") and "    2→    return a + b + 0" in r and get("edit/e1.py") == PY.replace("a + b", "a + b + 0"), "edit text", r)
put("edit/e1.py", PY)
r = call("edit_file", path="edit/e1.py", old="return a", new="return 0")
ok("matches 2 times" in r and "lines 2, 6" in r and get("edit/e1.py") == PY, "edit: an ambiguous old is refused and says where", r)
r = call("edit_file", path="edit/e1.py", old="(a, b)", new="(x, y)", replace_all=True, expected_count=3)
ok("occurs 2 times, not expected_count=3" in r and get("edit/e1.py") == PY, "edit: expected_count guards replace_all", r)
r = call("edit_file", path="edit/e1.py", old="(a, b)", new="(x, y)", replace_all=True, expected_count=2)
ok(r.startswith("Edited edit/e1.py: replaced 2 occurrences") is False and "replaced 2 occurrences" in r and get("edit/e1.py") == PY.replace("(a, b)", "(x, y)"), "edit replace_all", r)
put("edit/e1.py", PY)
r = call("edit_file", path="edit/e1.py", old="retrun a + b", new="x")
ok("was not found" in r and "The closest line is 2" in r and get("edit/e1.py") == PY, "edit: not found gives the closest line", r)
r = call("edit_file", path="edit/e1.py", old="return a + b", new="return a + b")
ok("identical" in r and get("edit/e1.py") == PY, "edit: old == new", r)
put("edit/e2.txt", "one\ntwo\nthree\n")
r = call("edit_file", path="edit/e2.txt", old="    2→two", new="    2→TWO")
ok(get("edit/e2.txt") == "one\nTWO\nthree\n" and "row prefixes" in r, "edit: row prefixes copied from read_file are removed", r)
put("edit/e2.txt", "one\ntwo\nthree\n")
r = call("edit_file", path="edit/e2.txt", old="two\n", new="two\n2.5\n")
ok(get("edit/e2.txt") == "one\ntwo\n2.5\nthree\n", "edit: a multi-line insert through old/new", get("edit/e2.txt"))

CLASS = "class A:\n    def f(self):\n        x = 1\n        return x\n"
put("edit/e3.py", CLASS)
r = call("edit_file", path="edit/e3.py", old="x = 1\nreturn x", new="x = 2\nif x:\n    return x * 2")
ok(get("edit/e3.py") == "class A:\n    def f(self):\n        x = 2\n        if x:\n            return x * 2\n" and "indentation" in r, "edit: old with too little indentation", (r, get("edit/e3.py")))
put("edit/e3.py", CLASS)
r = call("edit_file", path="edit/e3.py", old="            x = 1\n            return x", new="            x = 3\n            return x")
ok(get("edit/e3.py") == "class A:\n    def f(self):\n        x = 3\n        return x\n" and "indentation" in r, "edit: old with too much indentation", (r, get("edit/e3.py")))
put("edit/tabs.go", "func f() {\n\tif x {\n\t\treturn 1\n\t}\n}\n")
r = call("edit_file", path="edit/tabs.go", old="        return 1", new="        return 2")
ok("was not found" in r and get("edit/tabs.go").count("return 1") == 1, "edit: spaces for tabs are not guessed", r)
r = call("edit_file", path="edit/tabs.go", old="\t\treturn 1", new="\t\treturn 2")
ok("return 2" in get("edit/tabs.go"), "edit: tabs work when they match", r)

put("edit/crlf.txt", "a\r\nb\r\nc\r\n")
call("edit_file", path="edit/crlf.txt", old="b", new="B")
ok(get("edit/crlf.txt") == "a\r\nB\r\nc\r\n", "edit keeps CRLF", repr(get("edit/crlf.txt")))
call("edit_file", path="edit/crlf.txt", old="a\nB", new="a\nBB")
ok(get("edit/crlf.txt") == "a\r\nBB\r\nc\r\n", "edit: a multi-line old matches a CRLF file", repr(get("edit/crlf.txt")))
put("edit/exec.sh", "#!/bin/sh\necho 1\n")
os.chmod(os.path.join(proj, "edit/exec.sh"), 0o755)
call("edit_file", path="edit/exec.sh", old="echo 1", new="echo 2")
ok(stat_module.S_IMODE(os.stat(os.path.join(proj, "edit/exec.sh")).st_mode) == 0o755 and "echo 2" in get("edit/exec.sh"), "edit keeps the permission bits")
ok(not [n for n in os.listdir(os.path.join(proj, "edit")) if n.endswith(".tmp")], "edit leaves no temp files", os.listdir(os.path.join(proj, "edit")))
put("edit/latin.txt", b"caf\xe9\n", binary=True)
ok("not valid UTF-8" in call("edit_file", path="edit/latin.txt", old="caf", new="x") and open(os.path.join(proj, "edit/latin.txt"), "rb").read() == b"caf\xe9\n", "edit refuses a non-UTF-8 file")

# ---- parse warnings
put("edit/w.py", PY)
r = call("edit_file", path="edit/w.py", old="return a - b", new="return a - (b")
ok("WARNING: w.py no longer parses" in r, "edit warns when a Python file stops parsing", r)
r = call("edit_file", path="edit/w.py", old="return a + b", new="return a + b + 1")
ok("WARNING" not in r, "edit does not nag about a file that was already broken", r)
put("edit/w.json", '{"a": 1}\n')
ok("no longer parses" in call("edit_file", path="edit/w.json", old='"a": 1', new='"a": '), "edit warns for JSON")

# ---- refusals
for rel, label in ((".env", "a secrets file"), (".git/config", ".git"), ("../outside/outside.txt", "a path outside"), ("link.txt", "a link to a file outside"), ("edit", "a folder"), ("edit/missing.py", "a missing file")):
    r = call("edit_file", path=rel, old="a", new="b")
    ok(r.startswith("error: "), f"edit refuses {label}", r)
ok(get(".env") == "API_KEY=sk-secret-456\n" and open(os.path.join(outside, "outside.txt")).read() == "outside text\n", "refused edits changed nothing")
ok("Did you mean: edit/e1.py" in call("edit_file", path="edit/e1.p", old="a", new="b"), "edit did-you-mean")

# ---- line mode
L = "l1\nl2\nl3\nl4\nl5\n"
put("edit/l.txt", L)
r = call("edit_file", path="edit/l.txt", start_line=2, end_line=3, first_line="l2", last_line="l3", new="X\nY\nZ\n")
ok(get("edit/l.txt") == "l1\nX\nY\nZ\nl4\nl5\n" and "lines 2-3 replaced; the new text is lines 2-4" in r, "edit line mode", r)
put("edit/l.txt", L)
r = call("edit_file", path="edit/l.txt", start_line=2, first_line="l9", new="X")
ok("does not read 'l9'" in r and get("edit/l.txt") == L, "edit line mode: a stale line is refused", r)
r = call("edit_file", path="edit/l.txt", start_line=2, first_line="l5", new="X")
ok("That text is at line 5 now" in r and get("edit/l.txt") == L, "edit line mode: says where the text moved", r)
r = call("edit_file", path="edit/l.txt", start_line=2, new="X")
ok("needs first_line" in r and get("edit/l.txt") == L, "edit line mode needs first_line", r)
r = call("edit_file", path="edit/l.txt", start_line=2, end_line=4, first_line="l2", last_line="l5", new="X")
ok("does not read 'l5'" in r and get("edit/l.txt") == L, "edit line mode checks last_line", r)
r = call("edit_file", path="edit/l.txt", start_line=9, first_line="l9", new="X")
ok("invalid line range 9-9" in r, "edit line mode range", r)
call("edit_file", path="edit/l.txt", start_line=2, first_line="    2→l2", new="")
ok(get("edit/l.txt") == "l1\nl3\nl4\nl5\n", "edit line mode: delete, with a read_file row as first_line", get("edit/l.txt"))
put("edit/l.txt", L)
call("edit_file", path="edit/l.txt", start_line=5, first_line="l5", new="last")
ok(get("edit/l.txt") == "l1\nl2\nl3\nl4\nlast\n", "edit line mode: last line keeps the final newline", repr(get("edit/l.txt")))
put("edit/long.txt", "the quick brown fox jumps over the lazy dog\nnext\n")
call("edit_file", path="edit/long.txt", start_line=1, first_line="the quick brown fox jumps", new="short")
ok(get("edit/long.txt") == "short\nnext\n", "edit line mode: the start of a long line identifies it", get("edit/long.txt"))

# ---- line mode: an anchor that stands in several places nearby needs more lines
W = "def a():\n    x = 1\n    return\n\ndef b():\n    return\n"
put("edit/w.py", W)
r = call("edit_file", path="edit/w.py", start_line=6, first_line="return", new="    return 2")
ok("several places near line 6" in r and get("edit/w.py") == W, "edit line mode: a weak anchor is refused", r)
r = call("edit_file", path="edit/w.py", start_line=6, first_line="return\n    x = 1", new="    return 2")
ok("not the ones at line 6" in r and get("edit/w.py") == W, "edit line mode: every quoted line is compared", r)
call("edit_file", path="edit/w.py", start_line=5, end_line=6, first_line="def b():", last_line="return", new="def c():\n    return 3")
ok(get("edit/w.py").endswith("def c():\n    return 3\n"), "edit line mode: one telling anchor of two is enough", get("edit/w.py"))

# ---- insert mode
put("edit/l.txt", L)
r = call("edit_file", path="edit/l.txt", insert_after_line=2, after_text="l2", new="ins\n")
ok(get("edit/l.txt") == "l1\nl2\nins\nl3\nl4\nl5\n" and "1 line inserted after line 2" in r, "edit insert", r)
put("edit/l.txt", L)
call("edit_file", path="edit/l.txt", insert_after_line=0, new="top")
ok(get("edit/l.txt") == "top\n" + L, "edit insert at the top", get("edit/l.txt"))
r = call("edit_file", path="edit/l.txt", insert_after_line=3, after_text="nope", new="x")
ok("does not read 'nope'" in r and get("edit/l.txt") == "top\n" + L, "edit insert: stale after_text", r)
call("edit_file", path="edit/l.txt", append=True, new="end1\nend2")
ok(get("edit/l.txt") == "top\n" + L + "end1\nend2\n", "edit append", repr(get("edit/l.txt")))
put("edit/nonl.txt", "a\nb")
call("edit_file", path="edit/nonl.txt", append=True, new="c")
ok(get("edit/nonl.txt") == "a\nb\nc", "edit append to a file without a final newline", repr(get("edit/nonl.txt")))
put("edit/blank.txt", "")
call("edit_file", path="edit/blank.txt", append=True, new="first")
ok(get("edit/blank.txt") == "first\n", "edit append to an empty file", repr(get("edit/blank.txt")))
ok("outside the file" in call("edit_file", path="edit/l.txt", insert_after_line=99, new="x"), "edit insert out of range")
ok("needs the lines to insert" in call("edit_file", path="edit/l.txt", append=True, new=""), "edit insert without new")

# ---- mode mix-ups
put("edit/l.txt", L)
r = call("edit_file", path="edit/l.txt", old="l3", new="THREE", start_line=1, end_line=2)
ok(get("edit/l.txt") == "l1\nl2\nTHREE\nl4\nl5\n" and "were ignored" in r, "edit: old wins over line arguments", r)
ok("nothing to do" in call("edit_file", path="edit/l.txt", new="x"), "edit without a mode")
r = call("edit_file", path="edit/l.txt", old="l1", new="l1")
ok("identical" in r, "edit no-op")
r = call("edit_file", path="edit/l.txt", start_line=1, first_line="l1", new="l1")
ok(r.startswith("No change made"), "edit line mode: writing the same text changes nothing", r)

# ---- two parallel edits of one file must both land (the model sends parallel tool calls)
put("edit/race.txt", "A0\nB0\n")
os.environ["GRAPHLR_EDIT_REPEAT"] = "0"  # this counts up 40 times on purpose
lost = []
for n in range(40):
    gate = threading.Barrier(2)

    def go(old, new):
        gate.wait()
        call("edit_file", path="edit/race.txt", old=old, new=new)

    threads = [threading.Thread(target=go, args=(f"A{n}", f"A{n + 1}")), threading.Thread(target=go, args=(f"B{n}", f"B{n + 1}"))]
    [t.start() for t in threads]
    [t.join() for t in threads]
    if get("edit/race.txt") != f"A{n + 1}\nB{n + 1}\n":
        lost.append(n)
        put("edit/race.txt", f"A{n + 1}\nB{n + 1}\n")
ok(not lost, "parallel edits of one file are not lost", lost)
os.environ.pop("GRAPHLR_EDIT_REPEAT")


# ---- number-only edits of the same lines: a loop that renumbers a debug print before every rerun
def bump(n, **kw):
    return call("edit_file", path="edit/probe.py", old=f'print("PROBE{n} a")\nprint("PROBE{n} b")', new=f'print("PROBE{n + 1} a")\nprint("PROBE{n + 1} b")', **kw)


put("edit/probe.py", 'print("PROBE1 a")\nprint("PROBE1 b")\nlimit = 1\n')
done = [bump(n) for n in (1, 2, 3)]
ok(all(r.startswith("Edited") for r in done), "three number-only edits are applied", done)
r = bump(4)
ok(r.startswith("error: not edited") and "PROBE4 a" in get("edit/probe.py"), "the fourth is refused and nothing is written", r)
r = call("edit_file", path="edit/probe.py", start_line=1, end_line=2, first_line='print("PROBE4 a")', last_line='print("PROBE4 b")', new='print("PROBE9 a")\nprint("PROBE9 b")')
ok(r.startswith("error: not edited"), "line mode is the same edit", r)
r = call("edit_file", path="edit/probe.py", old="limit = 1", new="limit = 2")
ok(r.startswith("Edited"), "other lines of the file have their own count", r)
ok(call("edit_file", path="edit/probe.py", old="limit = 2", new="limit = None").startswith("Edited"), "a real edit")
r = bump(4)
ok(r.startswith("Edited"), "a real edit starts the count again", r)
os.environ["GRAPHLR_EDIT_REPEAT"] = "0"
done = [bump(n) for n in range(5, 12)]
ok(all(r.startswith("Edited") for r in done), "GRAPHLR_EDIT_REPEAT=0 turns the refusal off", done)
os.environ.pop("GRAPHLR_EDIT_REPEAT")

# ---- a debug marker renumbered around other edits: taking the print out does not start its count again
put("edit/mark.swift", "let a = 1\nreturn a\n")


def mark(n):
    r = call("edit_file", path="edit/mark.swift", old="return a", new=f'print("DEBUG{n} a=\\(a)")\nreturn a')
    if r.startswith("Edited"):
        call("edit_file", path="edit/mark.swift", old=f'print("DEBUG{n} a=\\(a)")\n', new="")
    return r


done = [mark(n) for n in (1, 2, 3, 4)]
ok(all(r.startswith("Edited") for r in done), "a marker may be written with four numbers", done)
r = mark(5)
ok(r.startswith("error: not edited") and "`debug`" in r, "a fifth is refused although the print was removed in between", r)
ok(mark(4).startswith("Edited"), "a number already used is not a new one")

# ------------------------------------------------------------------------------------------------ write_file
r = call("write_file", path="out/new/hello.txt", content="hi\nthere\n")
ok(r == "Wrote out/new/hello.txt (2 lines, 9 characters; new file)" and get("out/new/hello.txt") == "hi\nthere\n", "write_file creates a file and its folders", r)
ok(stat_module.S_IMODE(os.stat(os.path.join(proj, "out/new/hello.txt")).st_mode) == 0o644, "write_file: new files are 0644")
r = call("write_file", path="out/new/hello.txt", content="replaced")
ok("replaced the previous 2 lines" in r and get("out/new/hello.txt") == "replaced", "write_file replaces a file", r)
put("out/exec.sh", "#!/bin/sh\necho 1\n")
os.chmod(os.path.join(proj, "out/exec.sh"), 0o755)
call("write_file", path="out/exec.sh", content="#!/bin/sh\necho 2\n")
ok(stat_module.S_IMODE(os.stat(os.path.join(proj, "out/exec.sh")).st_mode) == 0o755, "write_file keeps the permission bits of a file it replaces")
ok(not [n for n in os.listdir(os.path.join(proj, "out")) if n.endswith(".tmp")], "write_file leaves no temp files")
BIG = "".join(f"row {n}\n" for n in range(1, 61))
put("out/big.txt", BIG)
r = call("write_file", path="out/big.txt", content="just one function\n")
ok("REPLACES the whole file" in r and "has 60 lines and your content has 1" in r and get("out/big.txt") == BIG, "write_file refuses to shrink a big file by accident", r)
r = call("write_file", path="out/big.txt", content="short\n", allow_shrink=True)
ok(r.startswith("Wrote out/big.txt") and get("out/big.txt") == "short\n", "write_file: allow_shrink goes ahead", r)
put("out/small.txt", "".join(f"{n}\n" for n in range(10)))
ok(call("write_file", path="out/small.txt", content="x\n").startswith("Wrote"), "write_file: a small file may shrink freely")
r = call("write_file", path="out/bad.py", content="def f(:\n")
ok("WARNING: bad.py no longer parses" in r, "write_file warns about a new Python file that does not parse", r)
r = call("write_file", path="out/bad.py", content="def g(:\n")
ok("WARNING" not in r, "write_file does not nag about a file that was already broken", r)
ok("WARNING" in call("write_file", path="out/x.json", content="{"), "write_file warns for JSON")
put("out/latin.txt", b"caf\xe9\n", binary=True)
ok(call("write_file", path="out/latin.txt", content="plain\n").startswith("Wrote") and get("out/latin.txt") == "plain\n", "write_file replaces a non-UTF-8 file")
for rel, label in ((".env", "a secrets file"), ("deploy.pem", "a key file"), (".git/hooks/pre-commit", ".git"), ("../outside/new.txt", "a path outside"), ("link.txt", "a link to a file outside"), ("linkout/new.txt", "a folder link leading out"), ("out", "a folder"), ("notes.txt/sub.txt", "a file used as a folder")):
    r = call("write_file", path=rel, content="x")
    ok(r.startswith("error: "), f"write_file refuses {label}", r)
ok(get(".env") == "API_KEY=sk-secret-456\n" and not os.path.exists(os.path.join(outside, "new.txt")) and open(os.path.join(outside, "outside.txt")).read() == "outside text\n" and not os.path.exists(os.path.join(proj, ".git/hooks/pre-commit")), "refused writes changed nothing")
ok(call("write_file", path=".env.example", content="API_KEY=\n").startswith("Wrote"), "write_file may write .env.example")
put("out/race.txt", "")
errors = []
def writer(n):
    call("write_file", path="out/race.txt", content=f"writer {n}\n" * 200)
threads = [threading.Thread(target=writer, args=(n,)) for n in range(8)]
[t.start() for t in threads]
[t.join() for t in threads]
final = get("out/race.txt")
ok(final.count("\n") == 200 and len(set(final.split("\n")) - {""}) == 1, "parallel writes never mix their content", final[:80])

# ------------------------------------------------------------------------------------------------ Graphelier's own settings
put("cfg/settings.json", '{"k": "sk-cfg-789"}\n')
put("app-cfg/settings.json", '{"k": "ordinary-project-file"}\n')
os.symlink(os.path.join(proj, "cfg/settings.json"), os.path.join(proj, "cfg-link.txt"))
for config_var in ("RELAY_CONFIG_DIR", "GRAPHLR_CONFIG_DIR"):
    os.environ[config_var] = os.path.join(proj, "cfg")
    for tool, kw in (("read_file", {"path": "cfg/settings.json"}), ("read_file", {"path": "cfg-link.txt"}), ("write_file", {"path": "cfg/settings.json", "content": "x"}), ("edit_file", {"path": "cfg/settings.json", "old": "789", "new": "x"}), ("run_shell", {"command": "cat cfg/settings.json"})):
        r = call(tool, **kw)
        ok(r.startswith("error:") and "sk-cfg" not in r, f"{tool} refuses Graphelier's settings file ({config_var})", r)
    r = call("grep", pattern="sk-cfg|ordinary-project")
    ok("sk-cfg" not in r and "ordinary-project-file" in r, "grep leaves out Graphelier's settings file only", r)
    r = call("git_diff")
    ok("sk-cfg" not in r, "git_diff leaves out Graphelier's settings file", r)
    r = call("run_shell", command="grep -rn sk-cfg cfg")
    ok(r.startswith("error: refused by shell policy"), "a recursive search over the settings folder is refused", r)
    ok(get("cfg/settings.json") == '{"k": "sk-cfg-789"}\n', "the settings file is unchanged")
    del os.environ[config_var]
os.remove(os.path.join(proj, "cfg-link.txt"))
shutil.rmtree(os.path.join(proj, "cfg"))
shutil.rmtree(os.path.join(proj, "app-cfg"))

# ------------------------------------------------------------------------------------------------ read folders
deps = os.path.join(here, "deps")
dep = put("lib/code.rs", "pub struct Wheel;\n", base=deps)
put("lib/.env", "TOKEN=sk-dep\n", base=deps)
os.symlink(os.path.join(outside, "outside.txt"), os.path.join(deps, "lib", "out.txt"))
ok("outside the project directory" in call("read_file", path=dep), "no read folders by default")
r = call("run_shell", command=f"cat {dep}")
ok("this command only reads" not in r, "no hint for a file the tools cannot open", r)
os.environ["GRAPHLR_READ_ROOTS"] = deps
r = call("read_file", path=dep)
ok("pub struct Wheel;" in r, "read_file in a read folder", r)
r = call("grep", pattern="Wheel|outside text|sk-dep", path=deps)
ok("code.rs:1:pub struct Wheel;" in r and "outside text" not in r and "sk-dep" not in r, "grep in a read folder: no secrets, no links out", r)
ok("secrets file" in call("read_file", path=os.path.join(deps, "lib", ".env")), "secrets stay refused")
ok("outside" in call("read_file", path=os.path.join(outside, "outside.txt")), "other folders stay refused")
r = call("grep", pattern="x", path=os.path.join(deps, "nope", "src"))
ok("closest folder that exists" in r, "a wrong path in a read folder is helped", r)
ok("outside" in call("write_file", path=dep, content="x") and "outside" in call("list_dir", path=deps), "read folders are for grep and read_file only")
r = call("run_shell", command=f"grep -rn Wheel {deps}")
ok("If you have grep" in r, "hint for a read folder", r)
r = call("run_shell", command=f"ls {deps}")
ok("this command only reads" not in r, "list_dir cannot open a read folder", r)
del os.environ["GRAPHLR_READ_ROOTS"]

# ------------------------------------------------------------------------------------------------ code graph tools
noindex = os.path.join(here, "no-index")
os.makedirs(noindex)
os.environ["GRAPHLR_PROJECT_DIR"] = noindex
for tool, kw in (("code_explore", {"query": "x"}), ("code_search", {"query": "x"}), ("code_node", {"symbol": "x"}), ("code_calls", {"symbol": "x"}), ("code_tests", {"paths": ["a.py"]})):
    r = call(tool, **kw)
    built_one = os.path.isfile(os.path.join(noindex, ".codegraph", "codegraph.db"))
    ok((built_one and not r.startswith("error: codegraph init")) or "not installed" in r, f"{tool} without an index builds one", r)
    shutil.rmtree(os.path.join(noindex, ".codegraph"), ignore_errors=True)
cg_exe = shutil.which("codegraph") or shutil.which("codegraph", path="/opt/homebrew/bin:/usr/local/bin")
if cg_exe:
    cg = os.path.join(here, "cg-project")
    put("app/pricing.py", "class Discount:\n    def apply(self, total):\n        return total\n\n\nclass SeasonalDiscount(Discount):\n    def apply(self, total):\n        return total * 0.9\n\n\ndef compute_total(items, discount):\n    return discount.apply(sum(i.price for i in items))\n", base=cg)
    put("app/checkout.py", "from app.pricing import compute_total, SeasonalDiscount\n\n\ndef checkout(cart):\n    return compute_total(cart, SeasonalDiscount())\n", base=cg)
    put("tests/test_checkout.py", "from app.checkout import checkout\n\n\ndef test_checkout():\n    assert checkout([]) == 0\n", base=cg)
    put(".env", "TOKEN=sk-cg-secret\n", base=cg)
    built = subprocess.run([cg_exe, "init", "--local-only", "-y", cg], capture_output=True, text=True, env={**os.environ, "DO_NOT_TRACK": "1"})
    ok(built.returncode == 0, "test index could be built", built.stderr)
    os.environ["GRAPHLR_PROJECT_DIR"] = cg
    r = call("code_explore", query="compute total checkout")
    ok("Exploration" in r and "def compute_total(items, discount):" in r, "code_explore", r)
    r = call("code_search", query="compute_total")
    ok("function    compute_total" in r and "app/pricing.py:11" in r, "code_search", r)
    r = call("code_search", query="Discount", kind="class", limit="1")
    ok("class       Discount" in r and "function" not in r, "code_search kind and limit", r)
    r = call("code_search", query="nothingthere")
    ok("No results found" in r and "Static index" in r, "code_search: an empty answer says the index is static", r)
    ok("Usage:" not in call("code_search", query="--help"), "code_search: a query that looks like an option is not one")
    r = call("code_node", symbol="compute_total")
    ok("Called by" in r and "checkout" in r and "def compute_total" in r, "code_node symbol", r)
    r = call("code_node", file="app/pricing.py")
    ok("5 symbols" in r and "SeasonalDiscount" in r, "code_node file outline", r)
    ok("give `symbol` or `file`" in call("code_node"), "code_node needs one of them")
    r = call("code_calls", symbol="compute_total")
    ok("checkout" in r and "app/checkout.py:5" in r, "code_calls callers", r)
    ok("compute_total" in call("code_calls", symbol="checkout", direction="callees"), "code_calls callees")
    r = call("code_calls", symbol="compute_total", direction="impact", depth="2")
    ok("tests/test_checkout.py" in r and "affected symbols" in r, "code_calls impact", r)
    ok("SeasonalDiscount" in call("code_calls", symbol="Discount", direction="implementations"), "code_calls implementations")
    ok("direction must be one of" in call("code_calls", symbol="x", direction="sideways"), "code_calls bad direction")
    ok(call("code_tests", paths=["app/pricing.py"]) == "tests/test_checkout.py", "code_tests", call("code_tests", paths=["app/pricing.py"]))
    ok("`paths` is empty" in call("code_tests", paths=[]), "code_tests without paths")
    for tool, kw in (("code_node", {"file": ".env"}), ("code_calls", {"symbol": "x", "file": "../x.py"}), ("code_tests", {"paths": ["deploy.pem"]})):
        r = call(tool, **kw)
        ok(r.startswith("error: ") and ("secrets file" in r or "outside" in r), f"{tool} refuses a secrets or outside file", r)
    ok("must be one short line" in call("code_search", query="a\nb"), "code_search: one line only")
    ok("`query` is empty" in call("code_explore", query="  "), "code_explore: empty query")
    # An edit made after the index was built is found at once: the index is synced before the query.
    call("write_file", path="app/pricing.py", content=open(os.path.join(cg, "app/pricing.py")).read() + "\n\ndef apply_coupon(total, code):\n    return total - 5\n")
    r = call("code_search", query="apply_coupon")
    ok("apply_coupon" in r and "app/pricing.py:15" in r, "the index is synced before a query", r)
    # Queries from parallel tool calls must not fail on the index lock.
    answers = []
    pool = [threading.Thread(target=lambda: answers.append(call("code_search", query="compute_total"))) for _ in range(8)]
    [t.start() for t in pool]
    [t.join() for t in pool]
    ok(len(answers) == 8 and all("app/pricing.py:11" in a and "could not be brought up to date" not in a for a in answers), "parallel queries", answers)
else:
    print("note: the codegraph command is not installed, so the code graph tools were only checked without an index")
os.environ["GRAPHLR_PROJECT_DIR"] = proj

# ------------------------------------------------------------------------------------------------ run_shell
import time as time_module

os.environ["GRAPHLR_PROJECT_DIR"] = proj
put(".env.example", "TOKEN=\n")
put("sh/data.txt", "alpha\nbeta\n")
r = call("run_shell", command="echo hi")
ok(r == "hi\n[exit code 0]", "run_shell prints the output and the exit code", r)
ok(call("run_shell", command="sh -c 'exit 3'").endswith("[exit code 3]"), "run_shell reports a failing exit code")
r = call("run_shell", command="pwd")
ok(os.path.realpath(r.split("\n")[0]) == os.path.realpath(proj) and "[exit code 0]" in r, "run_shell runs in the project directory", r)
r = call("run_shell", command="echo out; echo err 1>&2; echo out2")
ok(r.startswith("out\nerr\nout2\n"), "run_shell merges stderr in order", r)
t0 = time_module.monotonic()
r = call("run_shell", command="cat")
ok(r == "(no output)\n[exit code 0]" and time_module.monotonic() - t0 < 5, "run_shell has no stdin: a command that reads it ends at once", r)
ok("`command` is empty" in call("run_shell", command="  "), "run_shell needs a command")
# read-only commands get a pointer to the dedicated tool; builds, tests and filters after a pipe do not
r = call("run_shell", command="git diff --stat")
ok("use it instead of run_shell: git_diff" in r and r.endswith("[exit code 0]"), "git diff in the shell points to git_diff", r)
ok("git_diff" in call("run_shell", command="git -C . show"), "git show of the working change points to git_diff")
ok("[note:" not in call("run_shell", command="git show HEAD:sh/data.txt | grep -c a"), "git show of an old file version is fine")
ok("read_file" in call("run_shell", command="head -n 2 sh/data.txt"), "head of a file points to read_file")
ok("[note:" not in call("run_shell", command="echo a | grep a"), "grep after a pipe only filters")
ok("grep (pattern" in call("run_shell", command="grep -rn a sh"), "a shell grep points to grep")
ok("list_dir" in call("run_shell", command="ls sh"), "ls points to list_dir")
ok("[note:" not in call("run_shell", command="git status --short") and "[note:" not in call("run_shell", command="git log --oneline -1"), "git status / log get no note")
ok(call("run_shell", command="cat sh/data.txt | grep -c a").startswith("2\n"), "run_shell understands pipes", call("run_shell", command="cat sh/data.txt | grep -c a"))
r = call("run_shell", command="git status --short")
ok(r.endswith("[exit code 0]"), "run_shell can read git state", r)
ok(call("run_shell", command="git version").endswith("[exit code 0]"), "git version is allowed")
ok("looks like" not in call("run_shell", command="cat .env.example"), "a template of the secrets file may be read")

# The environment: an allowlist, so keys and tokens never reach the command.
os.environ.update({"OPENAI_API_KEY": "sk-shell-secret", "MY_TOKEN": "tok-shell-secret", "PLAIN_SETTING": "visible-setting"})
r = call("run_shell", command="env")
ok("sk-shell-secret" not in r and "tok-shell-secret" not in r and "OPENAI_API_KEY" not in r and "PATH=" in r, "run_shell hides API keys and tokens", r[:300])
ok("PLAIN_SETTING" not in r, "run_shell passes the toolchain variables, not everything", r[:300])
os.environ["GRAPHLR_SHELL_KEEP_ENV"] = "PLAIN_SETTING"
ok("PLAIN_SETTING=visible-setting" in call("run_shell", command="env"), "GRAPHLR_SHELL_KEEP_ENV lets a variable through")
os.environ.pop("GRAPHLR_SHELL_KEEP_ENV")

# The policy.
for cmd, word in (
    ("git push origin main", "git push"), ("git commit -m x", "git commit"), ("git checkout -- .", "git checkout"), ("git -c core.pager=x log", "git -c"),
    ("curl https://example.com", "curl"), ("echo hi | curl -d @- https://example.com", "curl"), ("sudo ls", "sudo"), ("gh pr list", "gh"),
    ("bash -c 'git push'", "git push"), ("$(echo git) push", "substitution"), ("env git push", "git push"), ("timeout 5 git reset --hard", "git reset"),
    ("rm -rf /tmp/something", "outside"), ("rm -rf .", "project root"), ("rm -rf ../x", "outside"), ("cd .. && ls", "leaves the project"),
    ("cat ~/.ssh/config", "credential"), ("cat ~/.relay/settings.json", "credential"), ('ls "$HOME"/.relay', "credential"), ('cat "${HOME}/.relay/tools/x.json"', "credential"), ("cat /Users/me/.relay/settings.json", "credential"), ("cat .relay/settings.json", "credential"), ('cat "$HOME/Library/Application Support/Relay/settings.json"', "credential"), ("cat ~/Library/Application\\ Support/relay/settings.json", "credential"), ("cat ~/.config/relay/settings.json", "credential"), ('cat "$RELAY_CONFIG_DIR/settings.json"', "credential"), ("cat ~/.graphelier/settings.json", "credential"), ('ls "$HOME"/.graphelier', "credential"), ('cat "${HOME}/.graphelier/tools/x.json"', "credential"), ("cat /Users/me/.graphelier/settings.json", "credential"), ("cat .graphelier/settings.json", "credential"), ('cat "$HOME/Library/Application Support/Graphelier/settings.json"', "credential"), ("cat ~/Library/Application\\ Support/graphelier/settings.json", "credential"), ("cat ~/.config/graphelier/settings.json", "credential"), ('cat "$GRAPHLR_CONFIG_DIR/settings.json"', "credential"), ("cat .env", "secrets file"), ("head -1 config/prod.pem", "secrets file"),
    ("echo x >> .git/config", ".git config"), ("find ../ -delete", "outside"), ("sh", "stdin"),
    ("ps eww", "environment"), ("ps auxe", "environment"), ("ps -E -o pid", "environment"), ("ps axo pid e", "environment"), ("ps -o pid e", "environment"), ("cat /proc/$PPID/environ", "environ"),
    ("cat /proc/1/task/1/environ", "environ"), ("cat /proc/1//environ", "environ"), ("cat /proc/1/envir*", "wildcard under /proc"),
    ("cat<.git/config", "access to .git"), ("cat .g?t/config", "access to .git"), ("cat .gi*/config", "access to .git"), ("find . -path './.git/*' -exec cat {} +", "access to .git"),
    ("grep -r url .", "would also read"), ("grep -Rn url", "would also read"), ("rg --hidden url", "would also read"), ("cd sh && grep -r url ..", "would also read"),
    ("cat .git/config", "access to .git"), ("head -c 100 .git/FETCH_HEAD", "access to .git"), ("tar cf /tmp/x.tgz .git", "access to .git"),
):
    r = call("run_shell", command=cmd)
    ok(r.startswith("error: refused by shell policy: ") and word in r, f"run_shell refuses `{cmd}`", r)
ok(call("run_shell", command="ps aux | head -n 2").endswith("[exit code 0]"), "ps without e or E is fine", call("run_shell", command="ps aux | head -n 2"))
ok(call("run_shell", command="git status --short").endswith("[exit code 0]"), "git itself still reads the repository")
for cmd in (
    "find . -name '*.py' -not -path './.git/*'", "find . -path ./.git -prune -o -type f -name '*.md' -print", "grep -c '.git' README.md", "ls -a | grep -v '.git'",
    "grep -r Demo . --include='*.md'", "grep -rl Demo . --exclude-dir=.git --exclude='.env*' --exclude='*.pem'", "grep -rn a sh", "ps -ef | head -n 2", "ps -o user,pid | head -n 2", "ps -o etime | head -n 2",
):
    r = call("run_shell", command=cmd)
    ok("refused by shell policy" not in r, f"run_shell allows `{cmd}`", r)
ok(call("run_shell", command="grep curl sh/data.txt").endswith("[exit code 1]"), "the policy looks at the command, not at its arguments")
ok("refused" not in call("run_shell", command="echo 'git push' && ls sh"), "quoted text is not a command")

# `cd` with the project's own absolute path is not leaving it; a path beside it, or into .git, still is refused.
real = os.path.realpath(proj)
for cmd in (f"cd {proj} && ls sh", f"cd {real}/sh && ls", f'cd "{real}" && ls sh'):
    r = call("run_shell", command=cmd)
    ok("data.txt" in r and r.endswith("[exit code 0]"), f"run_shell runs `{cmd}`", r)
for cmd, word in ((f"cd {real}/.. && ls", "leaves the project"), (f"cd {real}-other && ls", "leaves the project"), ("cd /tmp && ls", "leaves the project"), (f"cd {real}/.git && ls", ".git")):
    r = call("run_shell", command=cmd)
    ok(r.startswith("error: refused by shell policy: ") and word in r, f"run_shell refuses `{cmd}`", r)

# One very long line (a compiler's command line) keeps its start and its end; the lines around it stay whole.
r = call("run_shell", command="python3 -c \"print('first'); print('START' + 'x' * 9000 + 'END'); print('last')\"")
ok(r.startswith("first\nSTARTx") and "characters of this line left out]" in r and "xEND\nlast\n" in r and len(r) < 1800 and "bytes of output dropped" not in r, "a very long line is shortened", r)
os.environ["GRAPHLR_SHELL_LINE_CHARS"] = "20000"
r = call("run_shell", command="python3 -c \"print('START' + 'y' * 9000 + 'END')\"")
ok("left out" not in r and len(r) > 9000, "GRAPHLR_SHELL_LINE_CHARS sets the limit", r[:200])
os.environ.pop("GRAPHLR_SHELL_LINE_CHARS")

# Commands that change files are refused: nothing runs.
for cmd in ("echo x > created.txt", "echo x >> sh/data.txt", "sed -i s/alpha/gamma/ sh/data.txt", "cp sh/data.txt copy.txt", "touch made.txt", "python3 -c \"open('w.txt', 'w').write('x')\"", "tee sh/t.txt < sh/data.txt"):
    r = call("run_shell", command=cmd)
    ok(r.startswith("error: refused: this command changes files") and "edit_file" in r, f"run_shell refuses `{cmd}`", r)
ok(not any(os.path.exists(os.path.join(proj, f)) for f in ("created.txt", "copy.txt", "made.txt", "w.txt", "sh/t.txt")) and open(os.path.join(proj, "sh/data.txt")).read() == "alpha\nbeta\n", "a refused command did not run")
ok(call("run_shell", command="python3 -c \"print(1 > 0)\"").startswith("True\n"), "a comparison inside quotes is no redirect")
ok(call("run_shell", command="ls sh > /dev/null").endswith("[exit code 0]"), "a redirect to /dev/null is fine")
for cmd in ("echo x > Makefile", "> Dockerfile", "ls 2> errors.txt", "ls 1> out.txt", "ls &> out.txt", "ls &>> out.txt", "echo x >| made", 'echo x > "my file"',
            "ls | tee --append out.txt", "sed --in-place s/a/b/ sh/data.txt", "perl --in-place x sh/data.txt", "patch -p1 < fix.diff", "sort -o s.txt sh/data.txt",
            "tar xf a.tar", "tar -xzf a.tgz", "unzip a.zip", "for f in sh/*; do mv $f made; done", "find sh -name data.txt -exec cp {} made ;"):
    r = call("run_shell", command=cmd)
    ok(r.startswith("error: refused: this command changes files"), f"run_shell refuses `{cmd}`", r)
for cmd in ("echo npm install", "grep -c install README.md", "echo pip install requests", "git log --grep=touch -1", "echo man mv", "echo pytest -k touch",
            "(( 2 > 1 )) && echo yes", "echo a 2>&1", "echo a > /tmp/graphelier-check-out", "tar tf nothing.tar", "unzip -l nothing.zip", "sort sh/data.txt"):
    r = call("run_shell", command=cmd)
    ok(not r.startswith("error: refused"), f"run_shell runs `{cmd}`", r)
# commands that take turns are a loop too
for n in range(4):
    for word in ("turn-a", "turn-b"):
        r = call("run_shell", command=f"echo {word}")
    ok(("times with the same output" in r) == (n == 2) or "not run" in r, f"alternating commands, round {n + 1}", r)
# A backslash before a double quote outside quotes (a command escaped twice) is refused with the fix; the same in quotes is fine.
r = call("run_shell", command='cat sh/data.txt | grep -E \\"alpha|beta\\" | tail -n 3')
ok(r.startswith("error: not run:") and "plain quotes" in r and "[exit code" not in r, "run_shell refuses a command with \\\" outside quotes", r)
ok(call("run_shell", command='echo "a \\"b\\" c"').startswith('a "b" c\n'), "an escaped quote inside double quotes is fine")
ok(call("run_shell", command="echo '\\\"x'").startswith('\\"x\n'), "a backslash and quote inside single quotes is fine")
# A pipeline hides a failing command behind the last one's exit code: say so.
r = call("run_shell", command="nosuchprogram_xyz 2>&1 | tail -n 1")
ok("[exit code 0]" in r and "pipeline" in r and "reports only the last command" in r, "run_shell points out an error that a pipeline's exit code hides", r)
if shutil.which("dash"):  # the `sh` of Debian and Ubuntu words its errors differently
    for bad in ("nosuchprogram_xyz", "if"):
        r = call("run_shell", command=f"dash -c '{bad}' 2>&1 | tail -n 1")
        ok("[exit code 0]" in r and "reports only the last command" in r, f"run_shell points out dash's error for `{bad}` too", r)
r = call("run_shell", command="echo 'page: not found' | tail -n 1")
ok("reports only the last command" not in r, "ordinary output that says `not found` gets no note", r)
# The same command again and again with no file changed: a note, then it is not run.
for n in (1, 2, 3):
    r = call("run_shell", command="echo same-output-loop")
    ok("run 3 times" in r if n == 3 else "times with the same output" not in r, f"repeat note, call {n}", r)
r = call("run_shell", command="echo same-output-loop")
ok(r.startswith("error: not run:") and "no file has changed" in r and "`error:`" in r and "same-output-loop" in r and "[exit code 0]" in r, "run_shell does not run a fourth time, and shows the last result", r)
with open(os.path.join(proj, "sh/data.txt"), "a") as f:
    f.write("gamma\n")
r = call("run_shell", command="echo same-output-loop")
ok(r.startswith("same-output-loop"), "after a file change the command runs again", r)
clock = "python3 -c \"import time; print(time.time_ns())\""
runs = [call("run_shell", command=clock) for _ in range(4)]
ok(all("[exit code 0]" in r for r in runs[:3]) and runs[3].startswith("error: not run:"), "output that differs every time is refused too", runs[3])
ok(call("run_shell", command="echo other-output-loop").startswith("other-output-loop"), "another command runs")
ok(call("run_shell", command=clock).endswith("[exit code 0]"), "and resets the count")
# A new temporary file name each time is still the same command; a filter written another way only gets a note.
for name in ("u1", "v1", "w1"):
    r = call("run_shell", command=f"echo scratch-loop > /tmp/graphelier-check-{name}; cat /tmp/graphelier-check-{name}")
ok("run 3 times" in r, "new temporary file names still count as repeats", r)
r = call("run_shell", command="echo scratch-loop > /tmp/graphelier-check-x1; cat /tmp/graphelier-check-x1")
ok(r.startswith("error: not run:") and "scratch-loop" in r, "and the fourth is not run", r)
for name in ("y1", "y2", "y3", "y4", "y5"):
    r = call("run_shell", command=f"python3 -c 'import uuid; print(uuid.uuid4().hex)' | tee /tmp/graphelier-check-{name}")
    ok(not r.startswith("error: not run:"), "a command whose result changes under each new name is not refused", r)
for name in ("p", "q", "r", "s"):
    with open(f"/tmp/graphelier-check-in-{name}", "w") as f:
        f.write("read-only-input\n")
    r = call("run_shell", command=f"cat /tmp/graphelier-check-in-{name}")
    ok(not r.startswith("error: not run:"), "a temporary file that is only read keeps its name", r)
for word in ("one", "two", "three"):
    r = call("run_shell", command=f"echo same-answer # {word}")
ok("last 3 commands returned exactly this output" in r, "differently written commands with one result get a note", r)
r = [call("run_shell", command=f"true # {word}") for word in ("one", "two", "three")][-1]
ok("returned exactly this output" not in r, "commands without output get no such note", r)
os.environ["GRAPHLR_SHELL_REPEAT"] = "0"
r = "".join(call("run_shell", command="echo other-output-loop") for _ in range(5))
ok("times with the same output" not in r and "not run" not in r, "GRAPHLR_SHELL_REPEAT=0 turns the note and the refusal off", r)
os.environ.pop("GRAPHLR_SHELL_REPEAT")
# One failure that comes back although files change in between: a note to trace it, whatever the command looks like.
boom = "printf '%s\\n' 'Tests/a.swift:80: error: XCTAssertEqual failed' 'error: Build failed'"
for n in (1, 2, 3, 4):
    put("sh/probe.txt", "x" * n)
    r = call("run_shell", command=f"{boom}; true {n}")
    ok(("come back in 4 runs" in r and "Tests/a.swift:80" in r) if n == 4 else "come back in" not in r, f"same failure, run {n}", r)
for n in range(5, 12):
    r = call("run_shell", command=f"{boom}; true {n}")
ok("come back in" not in r, "runs with no file changed are not counted", r)
os.environ["GRAPHLR_SHELL_SAME_FAILURE"] = "0"
for n in range(6):
    put("sh/probe.txt", "y" * (n + 1))
    r = call("run_shell", command=f"printf '%s\\n' 'b.py:1: error: nope'; true {n}")
ok("come back in" not in r, "GRAPHLR_SHELL_SAME_FAILURE=0 turns the note off", r)
os.environ.pop("GRAPHLR_SHELL_SAME_FAILURE")
os.environ["GRAPHLR_PROJECT_DIR"] = plain
r = [call("run_shell", command="echo no-git-loop") for _ in range(5)][-1]
ok(r.startswith("no-git-loop") and "times with the same output" in r, "outside a git repository the command only gets the note", r)
os.environ["GRAPHLR_PROJECT_DIR"] = proj
os.environ["GRAPHLR_SHELL_DENY_EXTRA"] = "forbidden-word, other"
ok("GRAPHLR_SHELL_DENY_EXTRA" in call("run_shell", command="echo forbidden-word"), "GRAPHLR_SHELL_DENY_EXTRA adds patterns")
_new = os.environ.pop("GRAPHLR_SHELL_DENY_EXTRA", None)
os.environ["RELAY_SHELL_DENY_EXTRA"] = "forbidden-word"
ok("matches GRAPHLR_SHELL_DENY_EXTRA" in call("run_shell", command="echo forbidden-word"), "a safety setting under its earlier name is not ignored")
os.environ.pop("RELAY_SHELL_DENY_EXTRA")
if _new is not None:
    os.environ["GRAPHLR_SHELL_DENY_EXTRA"] = _new
os.environ.pop("GRAPHLR_SHELL_DENY_EXTRA")
os.environ["GRAPHLR_SHELL_POLICY"] = "off"
r = call("run_shell", command="echo off > policy_off.txt && cat policy_off.txt")
ok(r.startswith("off\n") and os.path.exists(os.path.join(proj, "policy_off.txt")), "GRAPHLR_SHELL_POLICY=off turns the policy off", r)
os.environ.pop("GRAPHLR_SHELL_POLICY")
os.remove(os.path.join(proj, "policy_off.txt"))

# Time and size limits.
t0 = time_module.monotonic()
r = call("run_shell", command="sleep 30", timeout=1)
ok(r.startswith("timed out after 1 seconds") and time_module.monotonic() - t0 < 12, "run_shell stops a command at its timeout", r)
os.environ["GRAPHLR_SHELL_TIMEOUT"] = "1s"
t0 = time_module.monotonic()
r = call("run_shell", command="sleep 30")
ok(r.startswith("timed out after 1 seconds") and time_module.monotonic() - t0 < 12, "GRAPHLR_SHELL_TIMEOUT sets the default", r)
os.environ["GRAPHLR_SHELL_MAX_TIMEOUT"] = "1"
ok(call("run_shell", command="sleep 30", timeout=500).startswith("timed out after 1 seconds"), "GRAPHLR_SHELL_MAX_TIMEOUT caps what the model asks for")
for k in ("GRAPHLR_SHELL_TIMEOUT", "GRAPHLR_SHELL_MAX_TIMEOUT"):
    os.environ.pop(k)

# ---- test runs that hang: stand-ins for the real tools, which start the "tests" in a process group of their own
if os.name == "posix":
    from concurrent.futures import ThreadPoolExecutor

    fakes = tempfile.mkdtemp(prefix="graphelier-fake-tools-")
    for name in ("swift", "cargo", "pytest", "go", "npx", "xcodebuild"):
        with open(os.path.join(fakes, name), "w") as f:
            f.write(f"#!{sys.executable}\nimport subprocess, sys\nprint('Test Case one started')\np = subprocess.Popen(['sleep', '60'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)\nprint('child', p.pid, flush=True)\np.wait()\n")
        os.chmod(f.name, 0o755)
    # `timeout` is not on every Mac, so the checks bring their own.
    with open(os.path.join(fakes, "timeout"), "w") as f:
        f.write(f"#!{sys.executable}\nimport subprocess, sys\ntry:\n    sys.exit(subprocess.run(sys.argv[2:], timeout=float(sys.argv[1])).returncode)\nexcept subprocess.TimeoutExpired:\n    sys.exit(124)\n")
    os.chmod(f.name, 0o755)
    old_path = os.environ["PATH"]
    os.environ["PATH"] = fakes + os.pathsep + old_path
    os.environ["GRAPHLR_SHELL_TEST_TIMEOUT"] = "1"
    selected = ["swift test --filter Icon", "for i in 1 2; do timeout 50 swift test --filter Icon; done", "cd src && swift test --filter=Icon", "cargo test --release -p graphlr icon", "cargo test -- icon", "cargo test --test ui",
                "pytest tests/test_a.py", "pytest -k icon", "go test ./... -run TestIcon", "npx vitest src/a.test.ts", "xcodebuild -scheme App test -only-testing:AppTests/Icon"]
    whole = ["swift test", "cargo test", "cargo test --release -p graphlr", "cargo test -- --nocapture", "pytest -q", "go test ./...", "npx jest", "swift test --filter Icon && swift test"]
    others = ["swift build", "cargo build --release", "cd src && swift run test"]
    with ThreadPoolExecutor(6) as pool:
        got = dict(zip(selected + whole + others, pool.map(lambda c: call("run_shell", command=c, timeout=2), selected + whole + others)))
    ok(all(got[c].startswith("timed out after 1 seconds") and "run ONE of these tests" in got[c] for c in selected), "GRAPHLR_SHELL_TEST_TIMEOUT limits a run of selected tests", {c: got[c][:60] for c in selected})
    ok(all(got[c].startswith("timed out after 2 seconds") and "the test run did not finish" in got[c] for c in whole), "a whole suite keeps the limit asked for", {c: got[c][:60] for c in whole})
    ok(all(got[c].startswith("timed out after 2 seconds") and "[note" not in got[c] for c in others), "other commands are left alone", {c: got[c][:60] for c in others})
    r = call("run_shell", command="swift test --filter Icon 2>&1 | grep -E 'Case|child' | tail -n 5; echo NEXT", timeout=50)
    ok("Test Case one started" in r and "NEXT" not in r, "a pipe still shows what it had, and the next command is not started", r)
    child = int(re.search(r"child (\d+)", r)[1])
    time_module.sleep(0.3)
    ok(subprocess.run(["ps", "-o", "stat=", "-p", str(child)], capture_output=True, text=True).stdout.strip()[:1] in ("", "Z"), "tests in a process group of their own are stopped too", child)
    os.environ.pop("GRAPHLR_SHELL_TEST_TIMEOUT")
    ok(call("run_shell", command="swift test --filter Icon", timeout=2).startswith("timed out after 2 seconds"), "without the variable there is no extra limit")
    with open(os.path.join(fakes, "timeout"), "w") as f:  # not every system has one
        f.write(f"#!{sys.executable}\nimport subprocess, sys\ntry:\n    subprocess.run(sys.argv[2:], timeout=float(sys.argv[1]))\nexcept subprocess.TimeoutExpired:\n    sys.exit(124)\n")
    os.chmod(f.name, 0o755)
    r = call("run_shell", command="timeout 1 swift test --filter Icon 2>&1 | tail -n 5", timeout=20)
    ok("stopped by its own `timeout` after 1 seconds" in r and r.endswith("[exit code 0]"), "a run stopped by its own timeout is named, though the pipe ends with 0", r)
    os.environ["PATH"] = old_path
    shutil.rmtree(fakes)

t0 = time_module.monotonic()
r = call("run_shell", command="sleep 30 > /dev/null 2>&1 & echo started", timeout=20)
ok(r.startswith("started") and time_module.monotonic() - t0 < 10, "a background process does not keep the call waiting", r)
r = call("run_shell", command="seq 1 300000")
ok(r.startswith("1\n2\n") and "300000\n[exit code 0]" in r and "bytes of output dropped" in r and len(r) < 70000, "a long output keeps its start and its end", r[:100] + "..." + r[-100:])
r = call("run_shell", command="python3 -c \"print(('a' * 99 + chr(10)) * 400, end=''); print(chr(10).join('Compiling module%d' % i for i in range(5000))); print('FAIL: boom')\"")
ok("progress / passing-test lines omitted" in r and "FAIL: boom" in r and "Compiling module4999" not in r, "progress lines are dropped, the failure stays", r[-300:])

# ------------------------------------------------------------------------------------------------ the project folder comes from the environment
os.environ["GRAPHLR_PROJECT_DIR"] = os.path.join(proj, "src")
ok(call("list_dir") == "deep/\napp.py\nnew_mod.py\nutil.py", "GRAPHLR_PROJECT_DIR decides the folder", call("list_dir"))
ok("outside the project directory" in call("read_file", path="../notes.txt"), "the folder is a sandbox for read_file too")
del os.environ["GRAPHLR_PROJECT_DIR"]
os.chdir(os.path.join(proj, "emptydir"))
ok(call("list_dir") == "(empty folder)", "without GRAPHLR_PROJECT_DIR the current folder is used", call("list_dir"))

# What a killed write left behind goes with the next write once it is an hour old; a newer one may be in use
for name, age in ((".left.txt.relay-old.tmp", 7200), (".left.txt.relay-new.tmp", 0)):
    put(name, "x")
    then = os.path.getmtime(os.path.join(proj, name)) - age
    os.utime(os.path.join(proj, name), (then, then))
os.environ["GRAPHLR_PROJECT_DIR"] = proj
call("write_file", path="left.txt", content="y")
ok(not os.path.exists(os.path.join(proj, ".left.txt.relay-old.tmp")) and os.path.exists(os.path.join(proj, ".left.txt.relay-new.tmp")), "stale temp files are removed")
os.remove(os.path.join(proj, ".left.txt.relay-new.tmp"))
os.remove(os.path.join(proj, "left.txt"))

# The index is synced when the files changed since the last sync, not before every query
if os.name == "posix":
    fake, synced = os.path.join(here, "fake-cg"), os.path.join(here, "cg-calls")
    put("codegraph", f'#!/bin/sh\necho "$2" >> "{synced}"\necho answer\n', base=fake)
    os.chmod(os.path.join(fake, "codegraph"), 0o755)
    counted = os.path.join(here, "counted")
    put(".codegraph/codegraph.db", "x", base=counted)
    put("a.py", "one = 1\n", base=counted)
    was = os.environ["PATH"]
    os.environ["PATH"], os.environ["GRAPHLR_PROJECT_DIR"] = fake + os.pathsep + was, counted
    for change in (None, None, "two = 22\n", None):
        if change:
            put("a.py", change, base=counted)
        call("code_search", query="one")
    os.environ["PATH"], os.environ["GRAPHLR_PROJECT_DIR"] = was, proj
    ran = open(synced).read().split()
    ok(ran == ["sync", "query", "query", "sync", "query", "query"], "codegraph syncs only after a change", ran)

if failures:
    print(f"{len(failures)} check(s) failed:\n")
    print("\n\n".join(" - " + f for f in failures))
    sys.exit(1)
print("all project tool checks passed")
