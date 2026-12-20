def line_count(text):
    return text.count("\n") + (0 if text.endswith("\n") or not text else 1)


def run():
    target = resolve(path)
    if os.path.isdir(target):
        return f"error: {path} is a folder, not a file"
    os.makedirs(os.path.dirname(target), exist_ok=True)
    with locked(os.path.dirname(target)):
        before = None
        if os.path.exists(target):
            with open(target, "rb") as f:
                try:
                    before = f.read().decode("utf-8")
                except UnicodeDecodeError:
                    pass  # a binary or legacy file is simply replaced
        was, now = line_count(before or ""), line_count(content)
        # write_file replaces the WHOLE file: a model that meant to change one function and sent only that
        # function would delete the rest. A big shrink must be asked for.
        if before is not None and was >= 30 and now < was * 0.5 and not allow_shrink:
            return f"error: nothing was written. write_file REPLACES the whole file: {path} has {was} lines and your content has {now}, so it would delete {was - now}. To change part of a file use edit_file. If you really mean to replace it with this shorter content, send the same call with allow_shrink=true."
        write_atomic(target, content.encode("utf-8"))
    warning = ""
    if (broken := parse_error(target, content)) and (before is None or parse_error(target, before) is None):
        warning = f"\nWARNING: {os.path.basename(target)} no longer parses ({broken}). Fix it before moving on."
    what = f"replaced the previous {was} lines" if before is not None else "new file"
    return f"Wrote {path} ({now} lines, {len(content)} characters; {what}){warning}"
