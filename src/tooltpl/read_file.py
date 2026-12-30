def read_one(name, start, end, budget):
    """One range of one file: (text for the model, size of the numbered rows, stopped by the size limit)."""
    target = resolve_read(name)
    if not os.path.exists(target):
        return f"error: file not found: {name}." + missing(target), 0, False
    if os.path.isdir(target):
        return f"error: {name} is a folder, not a file. It has: {entries(target)}", 0, False
    largest, line_chars = env_limit("GRAPHLR_READ_FILE_MAX_BYTES", 20_000_000), env_limit("GRAPHLR_READ_FILE_LINE_CHARS", 2000)
    if os.path.getsize(target) > largest:
        return f"error: {name} is larger than {largest} bytes; search it with a grep tool instead", 0, False
    first = max(start, 1)
    window, most = env_limit("GRAPHLR_READ_FILE_LINES", 300), env_limit("GRAPHLR_READ_FILE_MAX_LINES", 400)
    stop = first + window - 1 if end == 0 else end if end > 0 else first + most - 1
    stop = min(stop, first + most - 1)
    if stop < first:
        return f"error: end_line ({end}) is before start_line ({first})", 0, False
    rows, used, shown_to, total, full = [], 0, first - 1, 0, False
    with open(target, "rb") as f:
        if b"\0" in f.read(8192):
            return f"error: {name} is a binary file, so it is not shown", 0, False
        f.seek(0)
        for number, raw in enumerate(f, 1):
            total = number
            if number > stop or full:  # only the number of lines is still wanted: count the rest in large blocks
                last = raw[-1:]
                while block := f.read(1 << 20):
                    total += block.count(b"\n")
                    last = block[-1:]
                total += last != b"\n"
                if last != b"\n" and raw[-1:] != b"\n":
                    total -= 1
                break
            if number < first:
                continue
            line = raw.decode("utf-8", "replace").rstrip("\r\n")
            if len(line) > line_chars:
                line = line[:line_chars] + f"...[+{len(line) - line_chars} characters on this line]"
            row = f"{number:>5}→{line}"
            if rows and used + len(row) + 1 > budget:  # stop on a line boundary and say where to go on
                full = True
                continue
            rows.append(row)
            used += len(row) + 1
            shown_to = number
    if total == 0:
        return f"(empty file: {name})", 0, False
    if first > total:
        return f"error: start_line {first} is past the end of the file ({total} lines)", 0, False
    more = ""
    if shown_to < total:
        more = f"\n...[file has {total} lines; showing {first}-{shown_to}; ask for another range" + (f" (size limit reached: continue at start_line={shown_to + 1})" if full else "") + "]"
    return "\n".join(rows) + more, used, full


def wanted(entry):
    """`path`, `path:start`, `path:start-end`, or `start-end` / `:start-end` / `:start` of the file given as `path`."""
    entry = entry.strip().strip("\"'`")
    bare = re.fullmatch(r":?(\d+)-(-?\d+)|:(\d+)", entry)
    if bare:
        if not path.strip():
            raise ValueError(f"the range {entry} names no file: write it as <path>:{entry.lstrip(':')}, or give `path`")
        return path, int(bare[1] or bare[3]), int(bare[2] or 0)
    named = re.fullmatch(r"(.+?):(\d+)(?:-(-?\d+))?", entry)
    return (named[1], int(named[2]), int(named[3] or 0)) if named else (entry, 0, 0)


def run():
    budget = env_limit("GRAPHLR_READ_FILE_CHARS", 19000)
    if not ranges:
        if not path.strip():
            return "error: give `path`, or `ranges`"
        return read_one(path, start_line, end_line, budget)[0]
    if start_line != 1 or end_line != 0:
        return "error: with `ranges`, put the line numbers into each entry (path:start-end), not into start_line / end_line"
    most = env_limit("GRAPHLR_READ_FILE_RANGES", 8)
    shown, skipped, full = [], list(ranges[most:]), False
    for entry in ranges[:most]:
        if full or budget <= 0:
            skipped.append(entry)
            continue
        label = entry
        try:  # one bad entry must not lose the others
            name, start, end = wanted(entry)
            label = f"{name}:{start}-{end}" if end else f"{name}:{start}" if start else name
            text, used, full = read_one(name, start, end, budget)
            budget -= used
        except (ValueError, OSError) as e:
            text = f"error: {getattr(e, 'strerror', None) or e}"
        shown.append(f"=== {label} ===\n{text}")
    if skipped:
        shown.append(f"...[not read, ask again: {', '.join(skipped)}]")
    return "\n\n".join(shown)
