def run():
    target = resolve_read(path)
    if not os.path.exists(target):
        return f"error: file not found: {path}." + missing(target)
    if os.path.isdir(target):
        return f"error: {path} is a folder, not a file. It has: {entries(target)}"
    if os.path.getsize(target) > 20_000_000:
        return f"error: {path} is larger than 20 MB; search it with a grep tool instead"
    first = max(start_line, 1)
    window, most = env_limit("RELAY_READ_FILE_LINES", 300), env_limit("RELAY_READ_FILE_MAX_LINES", 400)
    stop = first + window - 1 if end_line == 0 else end_line if end_line > 0 else first + most - 1
    stop = min(stop, first + most - 1)
    if stop < first:
        return f"error: end_line ({end_line}) is before start_line ({first})"
    rows, used, shown_to, total, full = [], 0, first - 1, 0, False
    with open(target, "rb") as f:
        if b"\0" in f.read(8192):
            return f"error: {path} is a binary file, so it is not shown"
        f.seek(0)
        for number, raw in enumerate(f, 1):
            total = number
            if number < first or number > stop or full:
                continue
            line = raw.decode("utf-8", "replace").rstrip("\r\n")
            if len(line) > 2000:
                line = line[:2000] + f"...[+{len(line) - 2000} characters on this line]"
            row = f"{number:>5}→{line}"
            if rows and used + len(row) + 1 > env_limit("RELAY_READ_FILE_CHARS", 19000):  # stop on a line boundary and say where to go on
                full = True
                continue
            rows.append(row)
            used += len(row) + 1
            shown_to = number
    if total == 0:
        return f"(empty file: {path})"
    if first > total:
        return f"error: start_line {first} is past the end of the file ({total} lines)"
    more = ""
    if shown_to < total:
        more = f"\n...[file has {total} lines; showing {first}-{shown_to}; ask for another range" + (f" (size limit reached: continue at start_line={shown_to + 1})" if full else "") + "]"
    return "\n".join(rows) + more
