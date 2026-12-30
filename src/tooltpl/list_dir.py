def run():
    target = resolve(path)
    if not os.path.exists(target):
        return f"error: folder not found: {path}." + suggest(target)
    if not os.path.isdir(target):
        return f"error: {path} is a file, not a folder"
    names = [n for n in os.listdir(target) if n.lower() != ".git"]
    names.sort(key=lambda n: (not os.path.isdir(os.path.join(target, n)), n.lower()))
    rows = [n + "/" if os.path.isdir(os.path.join(target, n)) else n for n in names]
    rows = [r + "  (another git worktree: a different branch, not part of this project's files)" if r.endswith("/") and other_worktree(os.path.join(target, r[:-1])) else r for r in rows]
    if not rows:
        return "(empty folder)"
    most = env_limit("GRAPHLR_LIST_DIR_ENTRIES", 300)
    shown = "\n".join(rows[:most])
    if len(rows) > most:
        shown += f"\n...[{len(rows) - most} more entries: list a narrower folder]"
    return clip(shown, env_limit("GRAPHLR_LIST_DIR_CHARS", 8000))
