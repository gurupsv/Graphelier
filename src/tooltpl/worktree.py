def git_store(folder):
    """The repository a checkout folder belongs to (its common .git folder), or None when `folder` is not a checkout."""
    dot = os.path.join(folder, ".git")
    if os.path.isdir(dot):
        return os.path.realpath(dot)
    try:
        with open(dot, encoding="utf-8", errors="replace") as f:
            first = f.read(4096).strip()
    except OSError:
        return None
    if not first.startswith("gitdir:"):
        return None
    store = os.path.realpath(os.path.join(folder, first[len("gitdir:"):].strip()))
    up = os.path.dirname(store)
    return os.path.dirname(up) if os.path.basename(up) == "worktrees" else store  # else a submodule, a repository of its own


def own_store():
    """The repository the project folder is in. None without one, and for a folder that only holds the worktrees of a bare
    repository: there the worktrees are the project."""
    folder = root
    while True:
        store = git_store(folder)
        if store:
            break
        if os.path.dirname(folder) == folder:
            return None
        folder = os.path.dirname(folder)
    try:
        with open(os.path.join(store, "config"), encoding="utf-8", errors="replace") as f:
            bare = re.search(r"^\s*bare\s*=\s*true\b", f.read(), re.I | re.M)
    except OSError:
        return store
    return None if bare and not is_linked(folder) else store


def is_linked(folder):
    """True for a worktree made with `git worktree add` (its .git is a file; so is a submodule's, which is not one)."""
    try:
        with open(os.path.join(folder, ".git"), encoding="utf-8", errors="replace") as f:
            return os.path.basename(os.path.dirname(f.read(4096).strip().replace("\\", "/"))) == "worktrees"
    except OSError:
        return False


def other_worktree(folder):
    """True for a folder below the project that is another worktree of the project's own repository: the files of another
    branch, often an older or unfinished version of the same work, so a search of the project leaves it out."""
    return is_linked(folder) and os.path.realpath(folder) != root and git_store(folder) == own_store()
