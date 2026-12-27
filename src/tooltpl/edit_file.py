row_prefix = re.compile(r"^ *\d+[→>]")  # what read_file / grep put in front of a line


def bare(line):
    """A line as the model quotes it: without a row prefix and without surrounding whitespace."""
    return row_prefix.sub("", line.rstrip("\r\n"), count=1).strip()


def indent_of(line):
    return line[:len(line) - len(line.lstrip(" \t"))]


def count_all(text, want):
    """How often `want` occurs, overlapping occurrences included (str.count calls "aa" unique in "aaa")."""
    n, at = 0, text.find(want)
    while at != -1 and n < 1000:
        n += 1
        at = text.find(want, at + 1)
    return n


def unnumbered(want, repl):
    """`want` and `repl` without row prefixes, when every non-empty line of `want` has one (the model copied the tool output whole)."""
    rows = [l for l in want.split("\n") if l.strip()]
    if not rows or not all(row_prefix.match(l) for l in rows):
        return None
    strip = lambda s: "\n".join(row_prefix.sub("", l, count=1) for l in s.split("\n"))
    return strip(want), strip(repl)


def reindented(tl, want, repl):
    """(first line index, line count, new lines) when `want` differs from exactly one place in the file only by a constant
    indentation shift (models copy code with extra or missing leading spaces) or by trailing whitespace; else None."""
    ol, nl = want.split("\n"), repl.split("\n")
    hits = []
    for i in range(len(tl) - len(ol) + 1):
        if tl[i].strip() != ol[0].strip():
            continue
        fw, ow = indent_of(tl[i]), indent_of(ol[0])
        if fw.endswith(ow):  # the file is deeper (or equal): add the missing prefix to every line
            add, pre = True, fw[:len(fw) - len(ow)]
        elif ow.endswith(fw):  # `old` is deeper: take the extra prefix off every line
            add, pre = False, ow[:len(ow) - len(fw)]
        else:  # different indentation characters (tabs against spaces): not this case
            continue
        same = True
        for a, b in zip(ol, tl[i:i + len(ol)]):
            if not a.strip() and not b.strip():
                continue
            shift_ok = indent_of(b) == pre + indent_of(a) if add else indent_of(a) == pre + indent_of(b)
            same = same and a.strip() == b.strip() and shift_ok
        if same:
            hits.append((i, add, pre))
    if len(hits) != 1:
        return None
    i, add, pre = hits[0]
    shifted = []
    for l in nl:
        if not l.strip():
            shifted.append(l)
        elif add:
            shifted.append(pre + l)
        elif l.startswith(pre):
            shifted.append(l[len(pre):])
        else:  # `new` is shallower than the shift: it cannot be applied safely
            return None
    return i, len(ol), shifted


def near_miss(tl, want):
    """Where the first line of a `want` that was not found is closest to a real line."""
    first = next((l.strip() for l in want.split("\n") if l.strip()), "")
    close = difflib.get_close_matches(first, [l.strip() for l in tl], n=1, cutoff=0.6) if first else []
    if not close:
        return ""
    at = next(i for i, l in enumerate(tl, 1) if l.strip() == close[0])
    return f" The closest line is {at}: {close[0][:100]!r}."


def check_line(tl, n, quoted, which):
    """Raises ValueError unless line n (1-indexed) still reads `quoted`; several quoted lines are fine (first_line: the first
    one is line n, otherwise the last one is) and all of them are compared. A stale line number is caught here instead of
    editing the wrong lines. True when the same text stands elsewhere nearby, so that it proves little on its own."""
    quoted_lines = [bare(l) for l in quoted.split("\n") if l.strip()]
    want = quoted_lines[0 if which == "first_line" else -1] if quoted_lines else ""
    if not want:
        raise ValueError(f"this edit needs {which}: the current text of line {n}, as read_file showed it")
    have = bare(tl[n - 1])
    def same(line, quote):  # a long line need not be retyped: its start identifies it
        return line == quote or (len(quote) >= 20 and line.startswith(quote))

    if same(have, want):
        step = 1 if which == "first_line" else -1
        rows = [(i, bare(tl[i])) for i in range(max(0, n - 21), min(len(tl), n + 20)) if tl[i].strip()]
        texts = [t for _, t in rows][::step]
        at = [i for i, _ in rows][::step].index(n - 1)
        block = quoted_lines[::step]

        def stands(k):
            return len(texts) - k >= len(block) and all(map(same, texts[k:], block))

        if not stands(at) and len(block) > 1:
            raise ValueError(f"the lines of {which} are not the ones at line {n}: the file changed since you read it, or the line numbers are off. Read the region again and retry with the current numbers.")
        return sum(stands(k) for k in range(len(texts))) > 1
    near = sorted((i + 1 for i in range(max(0, n - 200), min(len(tl), n + 200)) if bare(tl[i]) == want), key=lambda m: abs(m - n))
    where = f" That text is at line {near[0]} now." if near else " That text is not near there."
    raise ValueError(f"line {n} does not read {want[:80]!r} ({which}): the file changed since you read it, or the line numbers are off.{where} Read the region again and retry with the current numbers.")


def replace_text(text, tl, want, repl, everywhere, expected):
    """TEXT mode: (new text, first changed line, new line count, how) or ValueError."""
    if want == repl:
        raise ValueError("`old` and `new` are identical, so the edit would change nothing")
    note = ""
    n = count_all(text, want)
    if n == 0 and (plain := unnumbered(want, repl)):
        want, repl = plain
        n = count_all(text, want)
        note = "; the row prefixes (`12→`) were removed from `old` and `new`"
    if n == 0 and not everywhere:
        w, r = (want[:-1], repl[:-1]) if want.endswith("\n") and repl.endswith("\n") else (want, repl)
        found = reindented(tl, w, r) if w.strip() else None
        if found:
            i, k, lines = found
            return "\n".join(tl[:i] + lines + tl[i + k:]), i + 1, len(lines), f"lines {i + 1}-{i + len(lines)}; `old` was off by a constant indentation or by trailing whitespace and was corrected"
    if n == 0:
        again = " NOTE: `new` already appears in the file: this edit was probably applied already." if repl and repl in text else ""
        raise ValueError(f"`old` was not found. Copy it exactly from read_file output (only the text after the arrow, indentation included).{near_miss(tl, want)}{again}")
    sites = []
    at = text.find(want)
    while at != -1 and len(sites) < 8:
        sites.append(text.count("\n", 0, at) + 1)
        at = text.find(want, at + 1)
    if everywhere:
        n = text.count(want)  # replace_all replaces non-overlapping occurrences, like str.replace
        if expected and n != expected:
            raise ValueError(f"`old` occurs {n} times, not expected_count={expected}; nothing was changed. It starts at lines {', '.join(map(str, sites))}.")
        return text.replace(want, repl), sites[0], repl.count("\n") + 1, f"replaced {n} occurrence{'s' if n > 1 else ''}, the first at line {sites[0]} (starts at lines {', '.join(map(str, sites))}, numbered before the edit)"
    if n > 1:
        raise ValueError(f"`old` matches {n} times (must be exactly 1), at lines {', '.join(map(str, sites))}. Add more surrounding text to make it unique, or pass replace_all=True to change every one.")
    at = text.index(want)
    first = text.count("\n", 0, at) + 1
    return text[:at] + repl + text[at + len(want):], first, repl.count("\n") + 1, f"lines {first}-{first + repl.count(chr(10))}{note}"


def replace_lines(tl, repl, start, end, first_text, last_text):
    """LINE mode: lines start..end (1-indexed, inclusive) become `repl`; "" deletes them."""
    total = len(tl) - 1 if tl[-1] == "" else len(tl)  # the final newline does not start another line
    end = end or start
    if start < 1 or end < start or end > total:
        raise ValueError(f"invalid line range {start}-{end}: the file has {total} lines (1-indexed, end_line inclusive)")
    weak = check_line(tl, start, first_text, "first_line")
    if end > start:
        weak = check_line(tl, end, last_text, "last_line") and weak
    if weak:
        raise ValueError(f"{first_text.strip()[:60]!r} stands in several places near line {start}, so it does not show that the number is current: send first_line with two or three lines (line {start} and those after it)")
    if repl and (plain := unnumbered(repl, repl)):
        repl = plain[0]
    lines = (repl[:-1] if repl.endswith("\n") else repl).split("\n") if repl else []
    how = f"deleted lines {start}-{end}" if not lines else f"lines {start}-{end} replaced; the new text is lines {start}-{start + len(lines) - 1}"
    return "\n".join(tl[:start - 1] + lines + tl[end:]), start, len(lines), how


def insert_lines(tl, repl, after, anchor, at_end):
    """INSERT mode: `repl` goes after line `after` (0 = before line 1), or at the end of the file."""
    total = len(tl) - 1 if tl[-1] == "" else len(tl)
    if at_end:
        after = total
    if after < 0 or after > total:
        raise ValueError(f"insert_after_line={after} is outside the file (it has {total} lines; 0 inserts before line 1; append=true adds at the end)")
    if after and not at_end:
        if check_line(tl, after, anchor, "after_text"):
            raise ValueError(f"{anchor.strip()[:60]!r} stands in several places near line {after}, so it does not show that the number is current: send after_text with two or three lines (line {after} and those before it)")
    if repl and (plain := unnumbered(repl, repl)):
        repl = plain[0]
    body = repl[:-1] if repl.endswith("\n") else repl
    if not body:
        raise ValueError("insert mode needs the lines to insert in `new`")
    lines = body.split("\n")
    return "\n".join(tl[:after] + lines + tl[after:]), after + 1, len(lines), f"{len(lines)} line{'s' if len(lines) > 1 else ''} inserted after line {after}; the new text is lines {after + 1}-{after + len(lines)}"


def snippet(result, first, count):
    """The edited lines with two lines of context on each side, so the file need not be read again to check the edit."""
    rl = result.split("\n")
    total = len(rl) - 1 if rl[-1] == "" else len(rl)
    lo, hi = max(1, first - 2), min(total, first + count + 1)
    row = lambda n: f"{n:>5}→{rl[n - 1].rstrip(chr(13))[:200]}"
    if hi - lo <= 16:
        shown = "\n".join(row(n) for n in range(lo, hi + 1))
    else:  # a big edit shows its first and last rows: a broken edit (unclosed block, doubled line) shows at its edges
        shown = "\n".join(row(n) for n in range(lo, lo + 8)) + f"\n  ...[lines {lo + 8}-{hi - 8} of the edit not shown; read them to check]\n" + "\n".join(row(n) for n in range(hi - 7, hi + 1))
    return shown + (f"\n  [the file now has {total} lines]" if hi >= total - 12 else "")


# an output call whose text starts with a numbered marker: print("DEBUG14 ..."), log.info(f"TRACE_3 ...")
marker_line = re.compile(r"""^\s*(?:[\w.]*(?:print|println!|printf|log|debug|info|warn|trace|puts|echo)\w*!?)\s*\(?\s*[fr]?["'][\W_]*([A-Za-z]+)[_-]?(\d+)\b""", re.IGNORECASE)


def marker_loop(target, before, after):
    """A refusal when one debug marker of a file is written with yet another number. Unlike the count of number-only edits,
    other edits do not reset it: taking the print out and putting it back renumbered is the same loop."""
    raw = os.environ.get("RELAY_EDIT_REPEAT", "").strip()
    limit = int(raw) if raw.isdecimal() else 3
    seen = sys.__dict__.setdefault("_relay_edit_markers", {})
    old = set(before.split("\n"))
    new = {(m[1].lower(), m[2]) for m in (marker_line.match(line) for line in after.split("\n") if line not in old) if m}
    fresh = {}
    for word, number in sorted(new):
        numbers, edits = seen.get((target, word), (set(), 0))
        if number not in numbers:
            fresh.setdefault(word, set()).add(number)
        if limit and word in fresh and edits > limit:
            return (f"error: not edited: this file has had the debug marker `{word}` written with a new number {edits} times. "
                    "Renumbering a print will not tell you anything new, also not after removing it. Read the whole function "
                    "that produces the wrong result and follow the wrong value back to the line that builds it.")
    for word, numbers in fresh.items():
        had, edits = seen.get((target, word), (set(), 0))
        seen[(target, word)] = (had | numbers, edits + 1)  # one edit counts once, however many numbered prints it adds
    return None


def number_loop(target, before, after):
    """A refusal when this edit is one more in a row that changes only the numbers of the same lines, else None. That is
    the shape of a loop (a debug marker or a value bumped before every rerun): each one changes the file, so nothing else
    sees that nothing is tried. RELAY_EDIT_REPEAT (3) such edits are applied; 0 = off. Any other edit of the file starts
    the count again. The counts live as long as the process."""
    raw = os.environ.get("RELAY_EDIT_REPEAT", "").strip()
    limit = int(raw) if raw.isdecimal() else 3
    seen = sys.__dict__.setdefault("_relay_edit_numbers", {})
    shape = lambda s: re.sub(r"\d+", "#", s)
    if shape(before) != shape(after):
        seen.pop(target, None)
        return None
    changed = tuple((i, shape(b)) for i, (a, b) in enumerate(zip(before.split("\n"), after.split("\n"))) if a != b)
    places = seen.setdefault(target, {})
    if limit and places.get(changed, 0) >= limit:
        return (f"error: not edited: the last {places[changed]} edits of these lines changed only numbers, and so does this one. "
                "Renumbering a debug print or trying one value after another will not tell you anything new. Look at what the last "
                "run printed and change the logic it points to, or remove the debug lines and finish by reporting what still fails.")
    places[changed] = places.get(changed, 0) + 1
    return None


# names other editing tools use for the same keys: a model that knows those tools writes them by habit
edit_keys = {"old_text": "old", "old_string": "old", "new_text": "new", "new_string": "new", "file_path": "path"}


def plain_keys(item):
    """An `edits` entry with its keys under their own names. A key given twice stays as it is, so it is refused."""
    entry = dict(item)
    for other, key in edit_keys.items():
        if other in entry and key not in entry:
            entry[key] = entry.pop(other)
    return entry


def replace_many(text, items, crlf, total):
    """`edits` mode, one file: the text replacements of `items` [(number in the call, entry)], each made on the result of
    the one before. (new text, notes), or ValueError naming the entry that failed: the caller then does not write the file."""
    notes = []
    for number, item in items:
        try:
            extra = sorted(set(item) - {"path", "old", "new", "replace_all", "expected_count"})
            if extra:
                raise ValueError(f"unknown key {', '.join(extra)}: an entry takes path, old, new, replace_all, expected_count (line and insert edits go one per call)")
            want, repl = item.get("old"), item.get("new")
            if not isinstance(want, str) or not want:
                raise ValueError("`old` is missing: the exact text to replace")
            if not isinstance(repl, str):
                raise ValueError('`new` is missing: the replacement text ("" deletes `old`)')
            if crlf:
                want, repl = want.replace("\r\n", "\n"), repl.replace("\r\n", "\n")
            everywhere = item.get("replace_all") in (True, "true", "True", 1)
            expected = int(item.get("expected_count") or 0)
            text, _, _, how = replace_text(text, text.split("\n"), want, repl, everywhere, expected)
        except ValueError as e:
            if len(items) == total:
                again = f"Nothing was written: send all {total} edits again with this one fixed."
            else:
                again = f"Nothing was written to this file: send its {len(items)} edit{'s' if len(items) > 1 else ''} again with this one fixed."
            raise ValueError(f"edit {number} of {total}: {e} {again}") from None
        if everywhere:
            notes.append(f"edit {number} {how.split(',')[0]}")
        elif ";" in how:
            notes.append(f"edit {number}: {how.split('; ', 1)[1]}")
    return text, notes


def changed_snippets(before, after, most):
    """A snippet for each changed region (at most `most`), numbered as the file reads now; regions a few lines apart are shown as one."""
    old_lines, new_lines = before.split("\n"), after.split("\n")
    regions = []
    for tag, _, _, start, end in difflib.SequenceMatcher(None, old_lines, new_lines, autojunk=False).get_opcodes():
        if tag == "equal":
            continue
        if regions and start - regions[-1][1] <= 4:
            regions[-1][1] = end
        else:
            regions.append([start, end])
    shown = "\n  ---\n".join(snippet(after, start + 1, end - start) for start, end in regions[:most])
    return shown + (f"\n  ...[{len(regions) - most} more changed places not shown]" if len(regions) > most else "")


def edit_one(path, items=None, most=6):
    """Edit one file: the `edits` entries `items`, or without them the single edit the other arguments describe."""
    target = resolve(path)
    if os.path.isdir(target):
        return f"error: {path} is a folder, not a file. It has: {entries(target)}"
    if not os.path.isfile(target):
        return f"error: file not found: {path}." + suggest(target)
    with locked(os.path.dirname(target)):
        with open(target, "rb") as f:
            raw = f.read()
        try:
            before = raw.decode("utf-8")
        except UnicodeDecodeError:
            return f"error: {path} is not valid UTF-8 (binary or legacy encoding), so it cannot be edited here"
        # A CRLF file is edited as LF text and written back with CRLF, so the diff is only the change.
        crlf = "\r\n" in before and "\n" not in before.replace("\r\n", "")
        text = before.replace("\r\n", "\n") if crlf else before
        repl = (new or "").replace("\r\n", "\n") if crlf else new or ""
        tl = text.split("\n")
        line_args = bool(start_line or end_line)
        insert_args = insert_after_line >= 0 or append
        ignored = ""
        if items:
            result, notes = replace_many(text, items, crlf, len(edits))
            how = f"{len(items)} edit{'s' if len(items) > 1 else ''}" + "".join(f"; {n}" for n in notes)
        elif old:
            if line_args or insert_args:
                ignored = " (start_line/end_line/insert_after_line/append were ignored: `old` is set, so this is a text replace)"
            result, first, count, how = replace_text(text, tl, old.replace("\r\n", "\n") if crlf else old, repl, replace_all, expected_count)
        elif line_args:
            result, first, count, how = replace_lines(tl, repl, start_line, end_line, first_line, last_line)
        elif insert_args:
            result, first, count, how = insert_lines(tl, repl, insert_after_line, after_text, append)
        else:
            return "error: nothing to do. Send `old` (replace that text), start_line/end_line (replace lines you have read) or insert_after_line / append=true (add lines), together with `new`."
        if result == text:
            return f"No change made to {path}: the result is the text the file already has."
        if refused := number_loop(target, text, result) or marker_loop(target, text, result):
            return refused
        write_atomic(target, (result.replace("\n", "\r\n") if crlf else result).encode("utf-8"))
    warning = ""
    if (broken := parse_error(target, result)) and parse_error(target, text) is None:  # only when the file was fine before
        warning = f"\nWARNING: {os.path.basename(target)} no longer parses ({broken}). Fix it before moving on."
    shown = changed_snippets(text, result, most) if items else snippet(result, first, count)
    return f"Edited {path} ({how}){ignored}. Now reads:\n{shown}{warning}"


def edit_files():
    """`edits` mode: the entries grouped by file. Each file is written once with all of its edits, or left as it was when one
    of them fails; a file that fails does not hold back the others, so only its own edits have to be sent again."""
    files = {}
    for number, item in enumerate(edits, 1):
        item = plain_keys(item)
        name = item.get("path") or path
        if not isinstance(name, str) or not name.strip():
            return f"error: edit {number} of {len(edits)}: `path` is missing: give it in the entry, or once beside `edits` for every entry without one. Nothing was written."
        try:
            key = resolve(name)
        except ValueError:  # reported with the other results of the call, by edit_one
            key = name
        files.setdefault(key, (name, []))[1].append((number, item))
    if len(files) == 1:
        [(name, items)] = files.values()
        return edit_one(name, items)
    answers, failed = [], []
    for name, items in files.values():
        try:
            answer = edit_one(name, items, max(2, 12 // len(files)))
        except Exception as e:  # the files before this one are written: the model has to hear that too
            answer = f"error: {getattr(e, 'strerror', None) or e}"
        if answer.startswith("error:"):
            failed.append(name)
        answers.append(f"=== {name} ===\n{answer}")
    if len(failed) == len(files):
        head = f"error: none of the {len(files)} files was edited."
    elif failed:
        head = f"error: NOT edited: {', '.join(failed)}. The other {len(files) - len(failed)} of {len(files)} files are done: send only the edits of the failed file{'s' if len(failed) > 1 else ''} again."
    else:
        head = f"{len(files)} files done."
    return "\n\n".join([head] + answers)


def run():
    if edits:
        if old or new or start_line or end_line or insert_after_line >= 0 or append or replace_all or expected_count:
            return "error: `edits` replaces the other edit arguments: send `edits` only (and `path`), with `path`, `old` and `new` inside each entry"
        return edit_files()
    if not path.strip():
        return "error: `path` is missing: the project file to edit"
    if new is None:
        return "error: `new` is missing: send it with `old`, a line range or an insert position (new=\"\" deletes), or send `edits` for several replacements"
    return edit_one(path)
