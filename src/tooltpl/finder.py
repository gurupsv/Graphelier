import difflib


def entries(folder, limit=15):
    """The names in a folder, folders first and marked with /, cut after `limit`."""
    names = sorted((n for n in os.listdir(folder) if n.lower() != ".git"), key=lambda n: (not os.path.isdir(os.path.join(folder, n)), n.lower()))
    names = [n + "/" if os.path.isdir(os.path.join(folder, n)) else n for n in names]
    return ", ".join(names[:limit]) + (f", ... ({len(names) - limit} more)" if len(names) > limit else "")


def suggest(full):
    """What to try instead of a path that does not exist: the closest existing folder, or similar names."""
    folder = os.path.dirname(full)
    top = folder
    while not os.path.isdir(top) and top != root:
        top = os.path.dirname(top)
    if top != folder:
        return f" {relative(top)}/ is the closest folder that exists; it has: {entries(top)}."
    close = difflib.get_close_matches(os.path.basename(full), [n for n in os.listdir(folder) if n.lower() != ".git"], n=3, cutoff=0.6)
    return " Did you mean: " + ", ".join(relative(os.path.join(folder, n)) for n in close) + "?" if close else ""
