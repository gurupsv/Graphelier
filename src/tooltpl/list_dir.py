def run():
    target = resolve(path)
    if not os.path.exists(target):
        return f"error: folder not found: {path}." + suggest(target)
    if not os.path.isdir(target):
        return f"error: {path} is a file, not a folder"
    names = [n for n in os.listdir(target) if n.lower() != ".git"]
    names.sort(key=lambda n: (not os.path.isdir(os.path.join(target, n)), n.lower()))
    rows = [n + "/" if os.path.isdir(os.path.join(target, n)) else n for n in names]
    if not rows:
        return "(empty folder)"
    shown = "\n".join(rows[:300])
    if len(rows) > 300:
        shown += f"\n...[{len(rows) - 300} more entries: list a narrower folder]"
    return clip(shown)
