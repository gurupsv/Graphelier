import glob
import shlex
import signal
import subprocess
import sys
import threading
import time

# Everything here is configured from the environment (the workflow's Environment table), nothing is baked in:
#   GRAPHLR_SHELL_TIMEOUT (default 180 s), GRAPHLR_SHELL_MAX_TIMEOUT (900 s), GRAPHLR_SHELL_POLICY=off, GRAPHLR_SHELL_DENY_EXTRA (comma separated regexes
#   matched against the whole command), GRAPHLR_SHELL_KEEP_ENV (comma separated names of variables the command may see),
#   GRAPHLR_SHELL_TEST_TIMEOUT (off): the most seconds a run of selected tests may take, whatever the model asks for: a few
#   tests that take minutes hang. A whole suite keeps the limits above.
#   GRAPHLR_SHELL_HEAD_BYTES (16000) / GRAPHLR_SHELL_TAIL_BYTES (48000): how much of the output the model sees.
#   GRAPHLR_SHELL_LINE_CHARS (1500): a longer line keeps its start and its end (a compiler prints its whole command in one).
#   GRAPHLR_SHELL_REPEAT (3): the same command run this many times with no file changed, and the next one is not run; 0 = off.
#   The same command: also when only the names of the temporary files it writes differ, if the output stayed the same.
#   GRAPHLR_SHELL_SAME_FAILURE (4): a failure that comes back in this many runs, with files changed in between, gets a note
#   to stop trying variations and trace the value to the line that builds it; 0 = off.
head_bytes, tail_bytes = env_limit("GRAPHLR_SHELL_HEAD_BYTES", 16000), env_limit("GRAPHLR_SHELL_TAIL_BYTES", 48000)
line_chars = env_limit("GRAPHLR_SHELL_LINE_CHARS", 1500)
git_allowed = {"status", "diff", "log", "show", "blame", "ls-files", "grep", "rev-parse", "describe", "shortlog", "cat-file", "ls-tree", "show-ref", "rev-list", "name-rev", "diff-tree", "diff-index", "check-ignore", "version", "help"}
git_opts_with_arg = {"-C", "--git-dir", "--work-tree", "--namespace"}
git_bad_opts = ("-c", "--config-env", "--exec-path")
git_bad_subopts = ("--output", "--ext-diff", "--open-files-in-pager")
deny_bins = {"gh", "hub", "sudo", "su", "curl", "wget", "nc", "ncat", "ssh", "scp", "sftp", "codesign", "notarytool", "stapler", "productsign", "security", "osascript", "launchctl", "doas", "pkexec"}
wrappers = {"command": set(), "exec": {"-a"}, "time": set(), "nohup": set(), "env": {"-u", "--unset", "-C", "--chdir", "-S", "--split-string"},
            "xcrun": {"-sdk", "--sdk", "-toolchain", "--toolchain", "--log"}, "nice": {"-n", "--adjustment"}, "caffeinate": {"-t", "-w"},
            "stdbuf": {"-i", "-o", "-e"}, "xargs": {"-I", "-n", "-P", "-L", "-d", "-E", "-s"},
            "timeout": {"-s", "--signal", "-k", "--kill-after"}, "gtimeout": {"-s", "--signal", "-k", "--kill-after"},
            "arch": {"-arch", "-d", "-e"}, "ionice": {"-c", "--class", "-n", "--classdata"},
            "chrt": {"-T", "-P", "-D", "--sched-runtime", "--sched-period", "--sched-deadline"}, "taskset": set(),
            "watch": {"-n", "--interval", "-d"}, "script": {"-c", "--command", "-t", "-T", "-I", "-O", "-B", "-E"},
            "unbuffer": set(), "flock": {"-w", "--timeout", "-E", "--conflict-exit-code", "-c", "--command"},
            "setsid": set(), "parallel": {"-j", "--jobs", "-S", "--sshlogin", "--joblog", "--results", "--delay"}}
wrapper_positionals = {"timeout": 1, "gtimeout": 1, "flock": 1, "script": 1, "taskset": 1, "chrt": 1}
wrapper_shell_opts = {"env": {"-S", "--split-string"}, "script": {"-c", "--command"}, "flock": {"-c", "--command"}}
shell_string_wrappers = {"watch"}
shells = {"bash", "sh", "zsh", "dash", "ksh"}
cred_paths = re.compile(r"(\.ssh\b|\.aws\b|\.config/gh\b|\.netrc\b|\.gnupg\b|\.git-credentials|\.docker/config|\.kube/|\.config/gcloud|Library/Keychains|\bid_(rsa|ed25519|ecdsa)\b|(?i:application\\?[ ]support/(?:relay|graphelier))\b|\.config/(?:relay|graphelier)\b|(~\w*|\$\{?HOME\}?[\"']?|/(Users|home)/[^/\s\"']+|/root)/\.(?:relay|graphelier)(?![\w.-])|\.(?:relay|graphelier)/settings\b|\b(?:GRAPHLR_|RELAY_)CONFIG_DIR\b)")
git_state_paths = re.compile(r"\.git(/(config|hooks|info)\b|attributes\b|modules\b)", re.IGNORECASE)
write_hint = re.compile(r"(>|\btee\b|\bsed\b.*\s-i|\bcp\b|\bmv\b|\bln\b|\btouch\b|\bchmod\b|\binstall\b|\bdd\b|\bmkdir\b|\bgit\s+(-C\s+\S+\s+)?config\b|\b(python3?|perl|ruby|node|php|awk|sh|bash|zsh|dash|ksh)\b)")
secret_word = re.compile(r"(KEY|TOKEN|SECRET|PASSW|CREDENTIAL|AUTH|COOKIE|DSN|DATABASE_URL)", re.I)
env_allow = {"PATH", "HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "TMP", "TEMP", "PWD", "LANG", "TERM", "TZ", "CI", "DEVELOPER_DIR", "SDKROOT", "TOOLCHAINS", "JAVA_HOME", "GOPATH", "GOROOT", "CARGO_HOME", "RUSTUP_HOME", "NVM_DIR", "VIRTUAL_ENV", "PYENV_ROOT", "HOMEBREW_PREFIX", "HOMEBREW_CELLAR", "HOMEBREW_REPOSITORY", "COLUMNS", "LINES"}
env_allow_prefix = ("LC_", "XDG_", "SWIFT_", "SWIFTPM_", "XCODE_", "RUNNER_OS", "RUNNER_ARCH", "RUNNER_TEMP", "RUNNER_TOOL_CACHE")
noise = re.compile(r"^\s*(?:\[\d+\s*/\s*\d+\]|Test Case '.*' (?:started|passed)\b|\[\s*\d+%\]|Compiling\b|Linking\b|Building for\b|(?:PASS|ok)\s+\S+.*\(\d+(?:\.\d+)?\s*m?s\)\s*$|.*\bPASSED\b\s*(?:\[\s*\d+%\])?\s*$)")

# A command that changes files is refused: file changes go through edit_file / write_file, which check the result.
# Heuristic, on the command's shell surface (quoted text and heredoc bodies removed), so `print(a > b.c)` is no redirect.
surface_writes = [
    (re.compile(r"\bsed\s+(?:-[^\s]+\s+)*(?:-i|--in-place)|\bsed\s+-\w*i\b"), "`sed -i` edits the file in place"),
    (re.compile(r"\bperl\s+(?:-\w*i|--in-place)"), "`perl -i` edits the file in place"),
    (re.compile(r"\bplutil\b(?=.*\s-(?:insert|replace|remove|convert)\b)(?!.*\s-o\s)"), "`plutil -insert/-replace/-remove/-convert` rewrites the whole file in place"),
    (re.compile(r"\btee\s+(?:-[^\s]+\s+)*(?!-|/dev/|/tmp/)[\w.]"), "`tee` writes the file"),
    (re.compile(r"\bdd\b[^\n]*\bof="), "`dd ... of=...` changes the output file"),
]
# `>`, `>>`, `>|`, `2>`, `&>`: the target decides. `->`, `=>`, `<>` and `>&2` are no file.
redirect = re.compile(r"(?<![<=>-])(?:\d+|&)?>>?\|?[ \t]*(?![&(])([^\s;&|()<>]+)")
redirect_exempt = re.compile(r"(?:/dev/|/tmp/|\.build/|build/|\$\{?TMPDIR\b)|.*\.log$")
arithmetic = re.compile(r"\(\(.*?\)\)|\[\[.*?\]\]")  # `(( a > b ))` compares, it writes nothing
# Commands that change files when they are what is run. As an argument (`npm install`, `man mv`, `pytest -k touch`) they are words.
copying = {"cp", "mv", "install", "ln"}
mutating = {"touch", "truncate", "chmod", "chown", "chgrp", "unlink", "rename", "patch"}
keywords = {"do", "then", "else", "elif", "if", "while", "until", "!", "{"}


def command_writes(words):
    """What a simple command does to files, going by its name and options, or None."""
    while words and words[0] in keywords:
        words = words[1:]
    words, _ = strip_wrappers(words, 1)
    if not words:
        return None
    head, args = os.path.basename(words[0]), words[1:]
    short = "".join(a[1:] for a in args if a.startswith("-") and not a.startswith("--"))
    if head in copying:
        return "a copy/move/install/link command changes files"
    if head in mutating and not (head == "patch" and "--dry-run" in args):
        return "a file-mutating command changes files"
    if head == "sort" and ("o" in short or any(a.startswith("--output") for a in args)):
        return "`sort -o` writes the file"
    if head == "tar" and args and ("x" in short or "--extract" in args or "--get" in args or re.fullmatch(r"[A-Za-z]*x[A-Za-z]*", args[0])) and "O" not in short:
        return "`tar x` writes the files of the archive"
    if head == "unzip" and not set(short) & set("lptvZ"):
        return "`unzip` writes the files of the archive"
    if head == "find":
        for i, a in enumerate(args[:-1]):
            if a in ("-exec", "-execdir", "-ok", "-okdir"):
                return command_writes(args[i + 1:])
    return None


script_writes = re.compile(
    r"\.write_(?:text|bytes)\(|\b(?:open|io\.open)\([^)]*,\s*[\"'][wax]\+?b?[\"']|\.open\(\s*[\"'][wax]"
    r"|\.?(?:touch|unlink|rmdir|mkdir|makedirs|chmod|chown|rename|replace)\("
    r"|(?:os|shutil)\.(?:remove|unlink|rename|replace|chmod|chown|mkdir|makedirs|rmdir|copy(?:file|2)?|move|rmtree)\("
    r"|fs\.(?:writeFile(?:Sync)?|appendFile(?:Sync)?|unlink(?:Sync)?|rename(?:Sync)?|mkdir(?:Sync)?|rm(?:Sync)?|copyFile(?:Sync)?)"
    r"|\bjson\.dump\((?![^)]*sys\.std)")
segment_split = re.compile(r"\n|;|&&|\|\|?")
heredoc_body = re.compile(r"(<<-?\s*(['\"]?)(\w+)\2[^\n]*\n).*?^\s*\3\s*$", re.S | re.M)
quoted = re.compile(r"'[^']*'|\"(?:\\.|[^\"\\])*\"")


def write_reason(cmd):
    literals = []

    def hide(m):
        literals.append(m.group(0)[1:-1])
        return f"\x00{len(literals) - 1}\x00"

    def show(text):
        return re.sub("\x00(\\d+)\x00", lambda m: literals[int(m.group(1))], text)

    surface = quoted.sub(hide, heredoc_body.sub(r"\1", cmd))
    for m in redirect.finditer(arithmetic.sub(" ", surface)):
        target = show(m.group(1))
        if not redirect_exempt.match(target):
            return f"a `>`/`>>` redirect writes {target}"
    for seg in segment_split.split(surface):
        for rx, what in surface_writes:
            if rx.search(seg) and "/tmp/" not in seg:
                return what
    for seg in split_segments(surface):
        what = command_writes(tokens(seg))
        if what and "/tmp/" not in show(seg):
            return what
    for line in cmd.split("\n"):
        if script_writes.search(line) and "/tmp/" not in line:
            return "a script writes the file"
    return None


def escaped_quote(cmd):
    """True when a `\\"` stands outside quotes: the shell then passes a literal quote character, so `grep -E \\"a|b\\"` is split in pieces.
    It comes from a command that was escaped twice. Quoted text and commands with a heredoc are left alone."""
    if "<<" in cmd:
        return False
    quote, i = "", 0
    while i < len(cmd):
        c = cmd[i]
        if quote == "'":
            quote = "" if c == "'" else quote
        elif c == "\\":
            if not quote and cmd[i + 1:i + 2] == '"':
                return True
            i += 1
        elif quote == '"':
            quote = "" if c == '"' else quote
        elif c in "'\"":
            quote = c
        i += 1
    return False


def split_segments(cmd):
    """Simple commands of a command line: split on unquoted ; & | newline ( ) and around $( ) / backticks. Quoted text stays whole,
    substitutions inside double quotes are still split out (the shell runs them). A substitution that is (part of) the command name
    becomes a `$(...)` segment, which is refused: the command name is unknowable."""
    segs, cur, word, stack, q, i = [], [], [], [], None, 0

    def flush():
        s = "".join(cur).strip()
        if s:
            segs.append(s)
        cur.clear()

    def add(t):
        cur.append(t)
        word.append(t)

    while i < len(cmd):
        c = cmd[i]
        if c == "\\" and q != "'":
            add(cmd[i:i + 2])
            i += 2
            continue
        if q == "'":
            add(c)
            q = None if c == "'" else q
            i += 1
            continue
        if c == "'" and q is None:
            q = "'"
            add(c)
            i += 1
            continue
        if c == '"':
            q = None if q == '"' else '"'
            add(c)
            i += 1
            continue
        if cmd.startswith("$(", i) or c == "`":
            closing = c == "`" and bool(stack) and stack[-1][0] == "`"
            flush()
            if closing:
                _, q, word = stack.pop()
                word.append("X")
            else:
                if names_command("".join(word), q):
                    segs.append("$(...)")
                stack.append(("`" if c == "`" else "(", q, word))
                q = None
                word = []
            i += 1 if c == "`" else 2
            continue
        if q is None:
            if c == ")":
                flush()
                if stack and stack[-1][0] == "(":
                    _, q, word = stack.pop()
                    word.append("X")
                else:
                    word = []
                i += 1
                continue
            if c in ";&|\n(":
                flush()
                word = []
                i += 1
                continue
        add(c)
        i += 1
    flush()
    return segs


def names_command(prefix, q):
    text = prefix + ('"' if q == '"' else "")
    glued = bool(text) and not text[-1].isspace()
    toks, _ = strip_wrappers(tokens(text), 1)
    return len(toks) == 1 if glued else not toks


def tokens(seg):
    try:
        return shlex.split(seg)
    except ValueError:
        return seg.split()


def strip_wrappers(toks, depth):
    """Drop VAR=x prefixes and wrapper commands with their flags: (remaining tokens, refusal or None)."""
    while toks:
        if re.match(r"^\w+=", toks[0]):
            toks = toks[1:]
            continue
        base = os.path.basename(toks[0])
        if base not in wrappers:
            break
        toks = toks[1:]
        if base == "command" and toks and toks[0] in ("-v", "-V"):
            return [], None
        shell_opts = wrapper_shell_opts.get(base, set())

        def options(rest):
            while rest and (rest[0].startswith("-") or re.match(r"^\w+=", rest[0])):
                flag, rest = rest[0], rest[1:]
                name, eq, value = flag.partition("=")
                if eq and name in shell_opts:
                    inner = check_policy(value, depth + 1)
                    if inner:
                        return [], inner
                elif flag in wrappers[base] and rest:
                    if flag in shell_opts:
                        inner = check_policy(rest[0], depth + 1)
                        if inner:
                            return [], inner
                    rest = rest[1:]
            return rest, None

        toks, bad = options(toks)
        if bad:
            return [], bad
        toks = toks[wrapper_positionals.get(base, 0):]
        if base in ("flock", "script"):
            toks, bad = options(toks)
            if bad:
                return [], bad
        if base in shell_string_wrappers and toks:
            return [], check_policy(" ".join(toks), depth + 1)
        if base == "parallel" and toks and toks[0] in (":::", "::::", ":::+"):
            for arg in toks[1:]:
                inner = check_policy(arg, depth + 1)
                if inner:
                    return [], inner
            return [], None
    return toks, None


def path_problem(t):
    """Why a path operand of a destructive command is off limits: "outside" the project, its "root" (or all of it, `./*`), "git"; else None."""
    if t.startswith(("/", "~", "$")):
        return "outside"
    parts = os.path.normpath(t).split(os.sep)
    if ".." in t.split("/") or (parts and parts[0] == ".."):
        return "outside"
    if os.path.normpath(t) in (".", "*", ".*"):
        return "root"
    if parts and parts[0].lower() == ".git":
        return "git"
    return None


def cd_problem(target):
    if target is None:
        return "`cd` without a directory goes to $HOME, outside the project"
    if target == "-" or "$" in target or "`" in target or target.startswith(("+", "~")):
        return f"`cd {target}` goes to a directory that cannot be checked"
    full = os.path.realpath(target)
    if os.path.isabs(target) and inside(full):  # the project's own path written out: judged like the relative one
        target = os.path.relpath(full, root)
    kind = path_problem(target)
    if kind == "outside":
        return f"`cd {target}` leaves the project; later paths would no longer be checked against it. Use a project-relative subdirectory (`cd src && ...`) or pass the path to the command instead"
    if kind == "git":
        return "`cd` into .git is not allowed"
    return None


def check_cd(head, toks, seg):
    if head in ("cd", "pushd", "chdir"):
        args = [t for t in toks[1:] if t not in ("-L", "-P", "-e", "-@", "-n", "--")]
        return cd_problem(args[0] if args else None)
    raw = tokens(seg)
    for i, t in enumerate(raw):
        if os.path.basename(t) != "env":
            continue
        for j in range(i + 1, len(raw)):
            a = raw[j]
            if a in ("-C", "--chdir"):
                return cd_problem(raw[j + 1] if j + 1 < len(raw) else None)
            if a.startswith("--chdir="):
                return cd_problem(a.split("=", 1)[1])
            if a.startswith("-C") and len(a) > 2:
                return cd_problem(a[2:])
            if not a.startswith("-") and not re.match(r"^\w+=", a):
                break
    return None


def operands(toks, opts_with_arg=frozenset()):
    out, i, dashdash = [], 1, False
    while i < len(toks):
        t = toks[i]
        if not dashdash and t == "--":
            dashdash = True
        elif not dashdash and t.startswith("-") and t != "-":
            i += 1 if t in opts_with_arg else 0
        else:
            out.append(t)
        i += 1
    return out


# Search programs, and their options that take a value (the value is not a path the program searches).
search_bins = {"grep", "egrep", "fgrep", "rg", "ag", "ack"}
grep_value_letters, rg_value_letters = "efmABCdD", "efmABCgtTMjE"
search_value_longs = {"--regexp", "--file", "--max-count", "--include", "--exclude", "--exclude-dir", "--exclude-from", "--directories", "--glob", "--type", "--type-not", "--context", "--after-context", "--before-context", "--max-depth"}
# `ps` options that take a value, so that `-o user` is not read as the letters u, s, e, r.
ps_value_letters, ps_bsd_value_letters = "oOpCuUgGtsqN", "oOptUqN"  # in BSD style, `u` takes none (`ps auxe`)
ps_value_longs = {"--sort", "--pid", "--ppid", "--user", "--User", "--group", "--Group", "--tty", "--sid", "--format", "--cols", "--columns", "--rows", "--lines", "--width"}


def ps_shows_env(args):
    """True for `ps e` / `ps auxe` / `ps eww` (BSD letters) and `-E` (macOS): they print environments. `-e` alone lists every process."""
    i = 0
    while i < len(args):
        a, i = args[i], i + 1
        if a.startswith("--"):
            i += a in ps_value_longs
            continue
        dash = a.startswith("-")
        letters = a[1:] if dash else a
        if not letters.isalpha():
            continue
        for k, c in enumerate(letters):
            if c == "E" or (c == "e" and not dash):
                return True
            if c in (ps_value_letters if dash else ps_bsd_value_letters):  # the rest of the word, or else the next word, is the value
                i += k == len(letters) - 1
                break
    return False


def search_args(head, toks):
    """(flags as (name, value) pairs, indices of pattern / filter words, operands that are searched) of a grep-like command."""
    letters = grep_value_letters if head.endswith("grep") else rg_value_letters
    flags, words, paths, given, i = [], set(), [], False, 1
    while i < len(toks):
        t = toks[i]
        if t == "--":
            paths += range(i + 1, len(toks))
            break
        name, value, at = None, "", i
        if t.startswith("--"):
            name, eq, value = t.partition("=")
            if not eq and name in search_value_longs and i + 1 < len(toks):
                i, at, value = i + 1, i + 1, toks[i + 1]
            flags.append((name, value))
        elif t.startswith("-") and t != "-":
            for k, c in enumerate(t[1:], 1):
                name, value = "-" + c, ""
                if c in letters:
                    value = t[k + 1:]
                    if not value and i + 1 < len(toks):
                        i, at, value = i + 1, i + 1, toks[i + 1]
                    flags.append((name, value))
                    break
                flags.append((name, value))
        else:
            paths.append(i)
        if name in ("-e", "--regexp", "-f", "--file"):
            given = True
        if name in ("-e", "--regexp", "--exclude", "--exclude-dir"):
            words.add(at)  # a pattern or a filter, not a file that is read
        i += 1
    if paths and not given:
        words.add(paths.pop(0))
    return flags, words, [toks[j] for j in paths]


def filter_words(head, toks):
    """Indices of the words that only name what to look for or to leave out, so `.git` there reads nothing."""
    if head in search_bins:
        return search_args(head, toks)[1]
    if head == "git" and "grep" in toks:
        at = toks.index("grep")
        return {at + j for j in search_args("grep", toks[at:])[1]}
    if head == "find":
        out = set()
        for i, t in enumerate(toks[:-1]):
            if t in ("-name", "-iname", "-path", "-ipath", "-wholename") and (toks[i - 1] in ("-not", "!") or toks[i + 2:i + 3] == ["-prune"]):
                out.add(i + 1)
        return out
    return set()


def names_git(t):
    """True for a path into .git, a wildcard that reaches into it (`.g?t/config`) included."""
    parts = t.lower().split("/")
    return ".git" in parts or any(p.startswith(".") and re.search(r"[*?\[]", p) and fnmatch.fnmatchcase(".git", p) for p in parts[:-1])


def recursive_search_problem(head, toks, cwd):
    """A recursive grep names no file, so look at what it would read: .git and secrets files must be left out of it."""
    flags, _, paths = search_args(head, toks)
    names = {n for n, _ in flags}
    if head.endswith("grep"):
        recursive = names & {"-r", "-R", "--recursive", "--dereference-recursive"} or any(n in ("-d", "--directories") and v == "recurse" for n, v in flags)
        if not recursive:
            return None
        hidden = True
    else:  # rg, ag, ack search folders by default, and skip hidden files unless told otherwise
        hidden = bool(names & {"--hidden", "-.", "--unrestricted"}) or [n for n, _ in flags].count("-u") > 1
    globs = [v for n, v in flags if n in ("-g", "--glob")]
    includes = [v for n, v in flags if n == "--include"] + [g for g in globs if not g.startswith("!")]
    excludes = [v for n, v in flags if n == "--exclude"] + [g[1:] for g in globs if g.startswith("!")]
    skip_named = [v.rstrip("/") for n, v in flags if n == "--exclude-dir"] + [g.strip("!/*") for g in globs if g.startswith("!")]

    def matches(name, patterns):
        return any(fnmatch.fnmatchcase(name, p) for p in patterns)

    def read(name):
        return not matches(name, excludes) and (not includes or matches(name, includes))

    def why(what, fix):
        return f"this search would also read {what}. Use the grep tool, which leaves it out, or add {fix}"

    seen = 0
    for p in paths or ["."]:
        start = os.path.join(cwd, os.path.expanduser(os.path.expandvars(p)))
        for base in (glob.glob(start) if re.search(r"[*?\[]", p) else [start]):
            if not inside(os.path.realpath(base)):
                continue
            for folder, dirs, files in os.walk(base):
                if ".git" in dirs and hidden and not matches(".git", skip_named) and read("config"):
                    return why(".git (its config can hold tokens)", "--exclude-dir=.git")
                dirs[:] = [d for d in dirs if d not in skip_dirs and not matches(d, skip_named) and (hidden or not d.startswith("."))]
                if head.endswith("grep"):  # the others follow .gitignore and the like, which is not read here
                    for d in dirs:
                        if other_worktree(os.path.join(folder, d)):
                            return why(f"{d}, another git worktree of this project (a different branch)", f"--exclude-dir={shlex.quote(d)}")
                for f in files:
                    if (is_secret(f) or is_settings(os.path.join(folder, f))) and read(f) and (hidden or not f.startswith(".")):
                        return why(f"the secrets file {f}", f"--exclude={shlex.quote(f)}")
                seen += len(files) + 1
                if seen > 20000:  # a guard rail: a huge tree is not listed to its end
                    return None
    return None


def check_git(toks):
    i = 1
    while i < len(toks) and toks[i].startswith("-"):
        o = toks[i]
        if o in git_bad_opts or o.startswith(("--config-env=", "--exec-path=", "-c")):
            return f"`git {o}` can run arbitrary commands and is not allowed"
        i += 2 if o in git_opts_with_arg else 1
    sub = toks[i] if i < len(toks) else ""
    if sub not in git_allowed:
        return f"`git {sub}` is not allowed: git is read-only here. Allowed git subcommands: {', '.join(sorted(git_allowed))}"
    for r in toks[i + 1:]:
        if r.startswith(git_bad_subopts) or (sub == "grep" and r.startswith("-O")):
            return f"`git {sub} {r}` can write files or run programs and is not allowed"
    return None


def check_policy(cmd, depth=0):
    """A refusal reason, or None when the command is allowed."""
    if setting("GRAPHLR_SHELL_POLICY").lower() in ("off", "0", "false", "no"):
        return None
    if depth > 4:
        return "commands nested too deeply to check"
    if depth == 0:
        for rx in filter(None, (r.strip() for r in setting("GRAPHLR_SHELL_DENY_EXTRA").split(","))):
            if re.search(rx, cmd):
                return f"matches GRAPHLR_SHELL_DENY_EXTRA pattern {rx!r}"
        for t in tokens(cmd):
            if t.startswith(("--exclude=", "--exclude-dir=", "--glob=!", "!")):
                continue  # leaving a secrets file out of a search reads nothing
            name = os.path.basename(t.strip("\"'`;&|()<>"))
            if name and (is_secret(name) or is_settings(os.path.join(root, os.path.expanduser(t.strip("\"'`;&|()<>"))))):
                return f"{name} looks like a secrets file (keys or credentials); use its template (for example .env.example) to learn the variable names"
    if cred_paths.search(cmd):
        return "access to credential files (ssh/aws/gh/gpg/netrc/Graphelier settings/...) is not allowed"
    if re.search(r"/proc/[^\s;&|]*environ\b", cmd):
        return "reading /proc/<pid>/environ shows the environment of a process (it holds API keys), which is not allowed"
    if git_state_paths.search(cmd) and write_hint.search(cmd):
        return "writing .git config, hooks or attributes is not allowed (git would run what is written there)"
    cwd = root
    for seg in split_segments(cmd):
        # the same rule as the file tools (resolve): .git/config often holds a remote URL with a token
        words = [w for t in tokens(seg) for w in re.split(r"[<>]+", t) if w]
        bare_words, bad = strip_wrappers(words, depth)
        if bad:
            return bad
        skipped = {len(words) - len(bare_words) + i for i in filter_words(os.path.basename(bare_words[0]), bare_words)} if bare_words else set()
        for i, w in enumerate(words):
            w = w.strip("\"'`;&|()")
            if "/proc/" in w and re.search(r"[*?\[{]", w):
                return "a wildcard under /proc can reach the environment of a process (it holds API keys), which is not allowed"
            if i not in skipped and names_git(w):
                return "access to .git is not allowed (its config can hold tokens), as for the file tools. Allowed: git status, diff, log, show, ..."
        toks, bad = strip_wrappers(tokens(seg), depth)
        if bad:
            return bad
        if not toks:
            continue
        head = os.path.basename(toks[0])
        names = [os.path.basename(t) for t in toks]
        if "$" in toks[0] or "`" in toks[0]:
            return "the command name comes from a variable/substitution, which cannot be checked"
        if head == "eval":
            inner = check_policy(" ".join(toks[1:]), depth + 1)
            if inner:
                return inner
        if head in shells:
            clusters = [i for i, t in enumerate(toks[1:], 1) if re.fullmatch(r"-[A-Za-z]*c[A-Za-z]*", t)]
            payloads = [toks[clusters[0] + 1]] if clusters and clusters[0] + 1 < len(toks) else []
            payloads += [toks[i + 1] for i, t in enumerate(toks) if t == "<<<" and i + 1 < len(toks)]
            for p in payloads:
                inner = check_policy(p, depth + 1)
                if inner:
                    return inner
            if not clusters and not any(not t.startswith("-") and t != "<<<" for t in toks[1:]):
                return "a shell reading commands from stdin cannot be checked"
        bad = check_cd(head, toks, seg)
        if bad:
            return bad
        if head in deny_bins:
            return f"`{head}` is not allowed (no network/GitHub/signing/privileged tools)"
        if head == "ps" and ps_shows_env(toks[1:]):
            return "`ps` with e or -E (ps eww, ps auxe, ps -E) prints the environment of other processes, which holds API keys"
        if head in search_bins:
            bad = recursive_search_problem(head, toks, cwd)
            if bad:
                return bad
        if head in ("cd", "pushd"):
            cwd = os.path.join(cwd, next((t for t in toks[1:] if not t.startswith("-")), "."))
        if any(n.startswith("build_production") for n in names):
            return "production builds are not allowed"
        if head == "git":
            bad = check_git(toks)
            if bad:
                return bad
        if head in ("rm", "rmdir", "unlink", "shred"):
            if any(path_problem(t) for t in operands(toks)):
                return f"refusing destructive {head} outside the project, of the project root, or of .git"
        if head == "mv":
            ops = operands(toks) + [t.split("=", 1)[1] for t in toks if t.startswith("--target-directory=")]
            if any(path_problem(t) == "git" for t in ops):
                return "refusing to move or overwrite .git"
            if any(path_problem(t) in ("root", "outside") and t.startswith((".", "*")) for t in ops[:-1]):
                return "refusing to move the project root or a parent directory"
        if head in ("cp", "ln", "install", "rsync"):
            ops = operands(toks, frozenset({"-t", "--target-directory", "-S", "--suffix", "-m", "--mode", "-o", "-g", "--owner", "--group", "-e"}))
            dest = next((toks[i + 1] for i, t in enumerate(toks[:-1]) if t in ("-t", "--target-directory")), None)
            dest = dest or next((t.split("=", 1)[1] for t in toks if t.startswith("--target-directory=")), None)
            dest = dest or (ops[-1] if len(ops) > 1 else None)
            if dest and path_problem(dest) == "git":
                return f"refusing {head} into .git (git would read or run what is written there)"
        if head == "find":
            starts = []
            for t in toks[1:]:
                if t in ("-H", "-L", "-P"):
                    continue
                if t.startswith(("-", "(", "!", ")")):
                    break
                starts.append(t)
            execs = [os.path.basename(toks[i + 1]) for i, t in enumerate(toks[:-1]) if t in ("-exec", "-execdir", "-ok", "-okdir")]
            if "-delete" in toks or any(e in ("rm", "rmdir", "unlink", "shred", "mv") for e in execs):
                if any(path_problem(t) in ("outside", "git") for t in starts):
                    return "refusing find that deletes or moves files outside the project or in .git"
            for i, t in enumerate(toks):
                if t in ("-exec", "-execdir", "-ok", "-okdir"):
                    j = i + 1
                    while j < len(toks) and toks[j] not in (";", "+"):
                        j += 1
                    inner = check_policy(shlex.join(toks[i + 1:j]), depth + 1)
                    if inner:
                        return inner
    return None


def seconds(name, default):
    """`90`, `90s` or `15m` from the environment."""
    raw = setting(name).strip().lower()
    m = re.fullmatch(r"(\d+(?:\.\d+)?)\s*([sm]?)", raw)
    return float(m.group(1)) * (60 if m.group(2) == "m" else 1) if m else default


def child_env():
    """An allowlist: toolchain variables only, so API keys and tokens never reach the command (a name that looks secret is dropped even if
    allowed). GRAPHLR_SHELL_KEEP_ENV=NAME1,NAME2 adds variables the command needs."""
    keep = {k.strip() for k in setting("GRAPHLR_SHELL_KEEP_ENV").split(",") if k.strip()}
    env = {k: v for k, v in os.environ.items() if k in keep or ((k in env_allow or k.startswith(env_allow_prefix)) and not secret_word.search(k))}
    for k, v in (("NO_COLOR", "1"), ("CI", "1"), ("GIT_TERMINAL_PROMPT", "0"), ("GIT_PAGER", "cat"), ("PAGER", "cat")):
        env.setdefault(k, v)
    here = os.path.dirname(sys.executable)  # inside a virtualenv `python` means the interpreter running this workflow
    if sys.prefix != sys.base_prefix and here:
        env["PATH"] = here + os.pathsep + env.get("PATH", "")
    return env


def short_line(line):
    """A line of output (bytes) with the middle left out when it is very long."""
    if len(line) <= line_chars:
        return line
    text = line.decode("utf-8", "replace")
    body = text.rstrip("\r\n")
    if len(body) <= line_chars:
        return line
    last = line_chars // 3
    first = line_chars - last
    return f"{body[:first]} ...[{len(body) - first - last} characters of this line left out]... {body[len(body) - last:]}{text[len(body):]}".encode("utf-8")


# (a test command, what in it selects some of the tests); matched against one simple command without its wrappers
cargo_values = r"(?:-p|--package|-F|--features|--target|--target-dir|--profile|-j|--jobs|--manifest-path|--color|--message-format|--exclude)"
test_commands = [(re.compile(a), re.compile(b)) for a, b in (
    (r"swift test\b", r"\s(?:--filter|--specifier|-s)\b"),
    (r"xcodebuild\b.*\stest(?:-without-building)?\b", r"\s-only-testing"),
    (r"cargo (?:\+\S+ )?(?:test|t|nextest run)\b", rf"\s--test\b|\s(?:test|t|run)(?:\s+{cargo_values}\s+\S+|\s+(?!{cargo_values}\s)-\S+)*\s+[^-\s]"),
    (r"(?:python[\d.]* -m |uv run |poetry run )*pytest\b", r"\s-k\b|\.py\b|::"),
    (r"go test\b", r"\s-(?:test\.)?run\b"),
    (r"(?:(?:npx|bunx|bundle exec) )?(?:jest|vitest|mocha|rspec)\b|(?:npm|pnpm|yarn|bun)(?: run)? test\b", r"\s(?:-t|-g|-e|--grep|--testNamePattern|--testPathPatterns?)\b|[._/](?:test|spec)s?[._/]\S"),
    (r"(?:gradlew?|mvnw?|dotnet)\b.*\stest\b", r"\s--tests\b|\s-Dtest=|\s--filter\b"),
)]


def test_run(cmd):
    """"some" when the command runs selected tests, "all" when it runs a whole suite, else None."""
    found = None
    for seg in split_segments(cmd):
        toks, _ = strip_wrappers(tokens(seg), 1)
        while toks and toks[0] in keywords:
            toks, _ = strip_wrappers(toks[1:], 1)
        if not toks:
            continue
        line = " ".join([os.path.basename(toks[0])] + toks[1:])
        for runs, selects in test_commands:
            if runs.match(line):
                if not selects.search(line):
                    return "all"
                found = "some"
    return found


def own_timeout(cmd):
    """The seconds of a `timeout N` the command itself starts with or contains, or None."""
    m = re.search(r"\bg?timeout\s+(?:-\S+\s+)*(\d+(?:\.\d+)?)([smh]?)\s", cmd)
    return float(m[1]) * {"": 1, "s": 1, "m": 60, "h": 3600}[m[2]] if m else None


def hang_note(tests, limit):
    """What to do about a test run that was stopped: the usual answer, the same run with more time, costs that time again."""
    if tests == "some":
        return ("\n[note: selected tests that do not finish within " + f"{limit:g}" + " seconds are most likely hanging, not slow: something is awaited that never comes (a task that waits for itself, "
                "a lock, an expectation nobody fulfils) or a loop never ends. More time will not help, so do not run this again as it is. Read the test and the code it waits on, "
                "find what should end the wait, fix that, then run ONE of these tests. Only if the output shows that it was still compiling: run the build on its own first.]")
    return ("\n[note: the test run did not finish. Do not run it again with more time. If this suite finished before your change, the change probably made a test hang or run far too much work: "
            "run the test files that touch the changed code one at a time, look at how long each takes, and fix the cause.]")


# what stands at the end of a pipe and holds back lines until its input ends
filters = {"grep", "egrep", "fgrep", "rg", "head", "tail", "sed", "awk", "gawk", "sort", "uniq", "cut", "tr", "tee", "cat", "wc"}


def family(leader):
    """{pid: program name} of a running command: its process group and every descendant, since some test runners start the
    tests in a group of their own (`swift test` does), where a signal to the command's group does not reach them."""
    try:
        listing = subprocess.run(["ps", "-A", "-o", "pid=,ppid=,pgid=,comm="], capture_output=True, text=True, errors="replace", timeout=5).stdout
    except (OSError, subprocess.SubprocessError):
        return {}
    rows = [(int(r[0]), int(r[1]), int(r[2]), os.path.basename(r[3].strip()).lstrip("-")) for r in (line.split(None, 3) for line in listing.splitlines()) if len(r) == 4 and r[0].isdigit()]
    found, size = {pid: name for pid, _, group, name in rows if pid == leader or group == leader}, -1
    while len(found) != size:
        size = len(found)
        found.update((pid, name) for pid, parent, _, name in rows if parent in found)
    return found


def execute(cmd, limit):
    """(why it ended early or "", exit code, output with the middle dropped when long). Memory stays bounded: a runaway `yes` must not fill RAM."""
    proc = subprocess.Popen(cmd, shell=True, cwd=root, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=child_env(), start_new_session=(os.name == "posix"))
    head, tail, total, pend, skipped = bytearray(), bytearray(), [0], bytearray(), [0, 0]

    def keep(b):
        room = head_bytes - len(head)
        if room > 0:
            head.extend(b[:room])
            b = b[room:]
        if b:
            tail.extend(b)
            if len(tail) > 2 * tail_bytes:
                del tail[:-tail_bytes]

    def keep_line(line):
        kept = short_line(line)
        skipped[1] += len(line) - len(kept)  # said in the line itself, so not part of the dropped middle
        keep(kept)

    def feed(block):
        full = len(head) >= head_bytes
        for line in block.splitlines(keepends=True):
            if full and noise.match(line.decode("utf-8", "replace")):  # progress lines must not push the failures out of the tail
                skipped[0] += 1
                skipped[1] += len(line)
            else:
                keep_line(line)

    def pump():
        try:
            while True:
                chunk = os.read(proc.stdout.fileno(), 65536)
                if not chunk:
                    break
                total[0] += len(chunk)
                pend.extend(chunk)
                cut = pend.rfind(b"\n") + 1
                if cut:
                    block = bytes(pend[:cut])
                    del pend[:cut]
                    feed(block)
                elif len(pend) > 65536:
                    keep_line(bytes(pend))
                    pend.clear()
            if pend:
                block = bytes(pend)
                pend.clear()
                feed(block)
        except (OSError, ValueError):
            pass

    def kill():
        try:
            if os.name == "posix":
                os.killpg(proc.pid, signal.SIGKILL)
            else:  # Windows has no process group to signal: end the tree
                subprocess.run(["taskkill", "/F", "/T", "/PID", str(proc.pid)], capture_output=True)
                proc.kill()
        except (ProcessLookupError, PermissionError):
            pass

    def stop():
        """Ends a command that ran out of time. The programs go first and the filters they pipe into a moment later, so that
        `| grep ...` still prints what it had: without it a hang often shows no output at all. The shell is held meanwhile,
        or it would start the next command of the line."""
        members = family(proc.pid) if os.name == "posix" else {}

        def send(names, sig):
            for pid, name in members.items():
                if names(name):
                    try:
                        os.kill(pid, sig)
                    except (ProcessLookupError, PermissionError):
                        pass

        if any(name in filters for name in members.values()):
            send(lambda name: name in shells, signal.SIGSTOP)
            send(lambda name: name not in shells and name not in filters, signal.SIGKILL)
            time.sleep(1)
        kill()
        if members:
            send(lambda name: True, signal.SIGKILL)

    reader = threading.Thread(target=pump, daemon=True)
    reader.start()
    deadline = time.monotonic() + limit
    ended = ""
    try:
        while True:
            try:
                proc.wait(timeout=0.5)
                break
            except subprocess.TimeoutExpired:
                if time.monotonic() > deadline:
                    ended = f"timed out after {limit:g} seconds"
                    stop()
                    break
    finally:
        kill()  # also what the command left running in the background (it would hold the pipe open)
        reader.join(2)
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            pass
    last = bytes(tail[-tail_bytes:]) + bytes(pend)
    dropped = total[0] - len(head) - len(last) - skipped[1]
    text = head.decode("utf-8", "replace")
    if dropped > 0:
        text += f"\n...[{dropped} bytes of output dropped]...\n"
    if skipped[0]:
        text += f"...[{skipped[0]} progress / passing-test lines omitted]\n"
    return ended, proc.returncode, text + last.decode("utf-8", "replace")


def out_of_reach(args, may_read):
    """True when a path argument is one the file tools refuse: outside the project (and, for the reading tools, outside the
    read folders). Only arguments that look like a path out of the project and exist count, so a search pattern does not."""
    for arg in args:
        arg = os.path.expanduser(os.path.expandvars(arg))
        if not (os.path.isabs(arg) or arg.startswith("..")) or arg.startswith("/dev/"):
            continue
        fixed = re.split(r"[*?\[]", arg)[0]  # a wildcard: judge the folder before it
        full = os.path.realpath(os.path.join(root, fixed if fixed == arg else os.path.dirname(fixed)))
        if os.path.exists(full) and not inside(full) and not (may_read and in_roots(full)):
            return True
    return False


def better_tool(cmd):
    """The dedicated tool for a command that only reads (a hint: the command still runs), or None.
    Only the first command of each pipeline counts: what a pipe feeds into (`| grep`, `| tail`) just filters."""
    for part in re.split(r"&&|\|\||;|\n", cmd):
        toks, _ = strip_wrappers(tokens(part.split("|")[0]), 1)
        if not toks:
            continue
        name, args = os.path.basename(toks[0]), toks[1:]
        files = [a for a in args if not a.startswith("-")]
        if name != "git" and out_of_reach(files, may_read=name not in ("ls", "find", "tree")):
            continue
        if name == "git":
            rest = list(args)
            while rest and rest[0].startswith("-"):
                rest = rest[2:] if rest[0] in ("-C", "-c") else rest[1:]
            sub = rest[0] if rest else ""
            if sub == "diff" or (sub == "show" and not any(":" in a for a in rest[1:])):
                return "git_diff (stat=True for the list of files, then paths=[...]): its output is capped and it includes new files"
        elif files and (name in ("cat", "head", "tail", "less", "more", "nl") or (name == "sed" and "-n" in args)):
            return "read_file (path, start_line, end_line): numbered lines, capped, with a hint where to continue"
        elif name in ("grep", "egrep", "rg", "ag", "ack"):
            return "grep (pattern, path, glob, context): it skips build folders and secrets files"
        elif name in ("ls", "find", "tree"):
            return "list_dir"
    return None


def workspace():
    """The repository's uncommitted state (commit, changed and new files with their size and time), or None when it cannot
    be told: not a git repository. Ignored files (build output) do not count."""

    def git(*args):
        env = dict(child_env(), GIT_OPTIONAL_LOCKS="0")
        return subprocess.run(["git", "-c", "core.fsmonitor=false", *args], cwd=root, env=env, stdin=subprocess.DEVNULL, capture_output=True, timeout=30, check=True).stdout

    try:
        top = git("rev-parse", "--show-toplevel").decode("utf-8", "surrogateescape").rstrip("\n")
        try:
            head = git("rev-parse", "HEAD")
        except subprocess.CalledProcessError:
            head = b""  # no commit yet
        state = [head]
        for entry in git("status", "--porcelain", "-z", "--no-renames", "--untracked-files=all").split(b"\0"):
            if entry:
                try:
                    st = os.lstat(os.path.join(top, entry[3:].decode("utf-8", "surrogateescape")))
                    state.append((entry, st.st_size, st.st_mtime_ns))
                except OSError:
                    state.append((entry,))
        return tuple(state)
    except (OSError, ValueError, subprocess.SubprocessError):
        return None


def scratch_names(cmd):
    """`cmd` with the temporary files it writes itself named by position: a model that repeats itself often picks a new
    name each time. A temporary file it only reads keeps its name."""
    made = re.findall(r"""(?:>>?\|?|\btee(?:\s+-\S+)*)\s*["']?((?:(?:/private)?/tmp/|\$TMPDIR/|\$\{TMPDIR\}/)[^\s"';&|()<>]+)""", cmd)
    for i, name in enumerate(dict.fromkeys(made)):
        cmd = re.sub(re.escape(name) + r"(?![\w./-])", f"<scratch {i}>", cmd)
    return cmd


# a line that names one failure: a place in a file or a test. Summaries ("error: Build failed") name none and would
# make different errors look alike.
failure_line = re.compile(r"(?:\.\w+:\d+(?::\d+)?:.*\b(?:error|failure)\b)|^\s*FAILED \S+::|^\s*--- FAIL: |\bpanicked at \S+:\d+|^\s*test \S+ \.\.\. FAILED", re.IGNORECASE)


def stuck_note(out, state):
    """A note when one failure has come back again and again although files changed in between: each try was a new one, so
    the repeat guards see nothing, yet none of the edits reached the cause."""
    limit = int(seconds("GRAPHLR_SHELL_SAME_FAILURE", 4))
    if not limit or state is None:  # not a git repository: edits cannot be told apart from reruns
        return ""
    seen = sys.__dict__.setdefault("_relay_shell_failures", {})
    stuck = None
    for line in dict.fromkeys(line.strip() for line in out.splitlines() if failure_line.search(line)):
        key = (root, re.sub(r"\d+(?:\.\d+)?", "#", line)[:400])  # line numbers and times move with every edit
        count, before = seen.get(key, (0, None))
        if before == state:
            continue
        seen[key] = (count + 1, state)
        if (count + 1) % limit == 0 and stuck is None:
            stuck = (count + 1, line)
    if not stuck:
        return ""
    return (f"\n[note: this failure has now come back in {stuck[0]} runs with files changed in between: {stuck[1][:300]}\n"
            "Your edits are not reaching its cause. Stop trying variations. Read the whole function that produces the wrong result, "
            "not only the lines you have been changing, then follow the wrong value back to the line that builds it and fix that line.]")


def run():
    cmd = command.strip()
    if not cmd:
        raise ValueError("`command` is empty")
    reason = check_policy(cmd)
    if reason:
        return f"error: refused by shell policy: {reason}"
    what = write_reason(cmd)
    if what and setting("GRAPHLR_SHELL_POLICY").lower() not in ("off", "0", "false", "no"):
        return f"error: refused: this command changes files ({what}). Nothing was run. Change files with edit_file or write_file, which check the result; to check a file use a command that only reads it."
    if escaped_quote(cmd):
        return "error: not run: the command has a backslash before a double quote outside quotes (\\\"). The shell passes that as a literal quote character and splits the arguments (`grep -E \\\"a|b\\\"` becomes several words). Write plain quotes: `grep -E \"a|b\"` or `grep -E 'a|b'`."
    limit = max(1, min(timeout or seconds("GRAPHLR_SHELL_TIMEOUT", 180), seconds("GRAPHLR_SHELL_MAX_TIMEOUT", 900)))
    tests = test_run(cmd)
    if tests == "some" and (most := seconds("GRAPHLR_SHELL_TEST_TIMEOUT", 0)):
        limit = max(1, min(limit, most))
    seen = sys.__dict__.setdefault("_relay_shell_history", {})  # per process: the same command again and again is a loop
    again = seconds("GRAPHLR_SHELL_REPEAT", 3)
    key = (root, scratch_names(cmd), limit)
    last = seen.get(key)  # the last few commands are remembered, so that two that take turns are seen too
    before = workspace() if again and last else None  # only a repeat needs it
    unchanged = before is not None and last["state"] == before
    # written the same way: every run counts, whatever it returned; under other file names: only runs with the same result
    if unchanged and last["runs" if last["cmd"] == cmd else "same"] >= again:
        return (
            f"error: not run: this command has already run {last['runs']} times and no file has changed since (git-ignored files do not count; another temporary file name does not make it a new command). "
            "Another run will tell you nothing new. Change a file first, or run a different command. If you filter a build or test with grep, "
            "add `error:` to the pattern or use `2>&1 | tail -n 80`: no result line usually means the build failed."
            f"\nThe end of the last result:\n{last['out'][-1500:]}\n[exit code {last['code']}]"
        )
    started = time.monotonic()
    ended, code, out = execute(cmd, limit)
    took = time.monotonic() - started
    text = f"{ended}. Partial output:\n{out.strip() or '(none)'}" if ended else out.strip() or "(no output)"
    # The last part is how dash, the `sh` of Debian and Ubuntu, words it: `/bin/sh: 1: name: not found`.
    if code == 0 and not ended and re.search(r"(?m)command not found|: No such file or directory|\bsyntax error\b|^\S*sh: \d+: (?:.*: not found$|Syntax error)", out):
        text += "\n[note: the output shows an error although the exit code is 0: a pipeline (`a | b`) reports only the last command's code. Fix the command before relying on this result.]"
    n = last["n"] + 1 if last and last["out"] == text else 1
    state = workspace() if again or seconds("GRAPHLR_SHELL_SAME_FAILURE", 4) else None
    shape = (code, re.sub(r"\d+", "#", text))  # the result up to times and counts
    seen.pop(key, None)
    seen[key] = {"cmd": cmd, "out": text, "code": code, "n": n, "runs": last["runs"] + 1 if unchanged else 1,
                 "same": last["same"] + 1 if unchanged and last["shape"] == shape else 1, "shape": shape, "state": state}
    while len(seen) > 6:
        del seen[next(iter(seen))]
    # commands written differently that keep returning one result: they cannot be refused beforehand, so say it
    streaks = sys.__dict__.setdefault("_relay_shell_streak", {})
    result, before_that = (code, text), streaks.get(root)
    streak = before_that[2] + 1 if state is not None and before_that and before_that[:2] == (result, state) else 1
    streaks[root] = (result, state, streak)
    if again and n < again <= streak and out.strip():
        text += f"\n[note: the last {streak} commands returned exactly this output and no file has changed. Another way of asking will not change it: change a file, look at something else, or finish with what you have.]"
    if again and n >= again:
        text += f"\n[note: this command has now run {n} times with the same output. Running it again changes nothing: change the command, fix what it checks, or finish with what you have.]"
    if tests:
        own = own_timeout(cmd)
        if ended:
            text += hang_note(tests, limit)
        elif own and took >= own:  # stopped by its own `timeout N`: behind a pipe that ends with exit code 0 and no word
            text += f"\n[note: stopped by its own `timeout` after {own:g} seconds.]" + hang_note(tests, own)
    tool = better_tool(cmd)
    if not tool:  # a search may print old failure lines from a file
        text += stuck_note(out, state)
    if tool:
        text += f"\n[note: this command only reads. If you have {tool.split(' ')[0]}, use it instead of run_shell: {tool}. Every character of shell output stays in the conversation.]"
    return f"{text}\n[exit code {code}]"
