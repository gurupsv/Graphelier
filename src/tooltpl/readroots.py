# Folders outside the project that may be READ, such as where the dependencies' sources are: RELAY_READ_ROOTS, absolute
# (or ~) paths separated like PATH. Unset: none. Writing tools never look here.
read_roots = [os.path.realpath(p) for p in (os.path.expanduser(x.strip()) for x in os.environ.get("RELAY_READ_ROOTS", "").split(os.pathsep)) if os.path.isabs(p)]


def in_roots(full):
    """True when an absolute, resolved path is one of the read folders or below it."""
    for base in read_roots:
        up = os.path.relpath(full, base)
        if up != ".." and not up.startswith(".." + os.sep):
            return True
    return False


def shown(full):
    """How a path is written in an answer: project-relative, else absolute (with ~ for the home folder). Both can be given back."""
    if inside(full):
        return relative(full)
    home = os.path.realpath(os.path.expanduser("~"))
    return ("~" + full[len(home):] if full.startswith(home + os.sep) else full).replace(os.sep, "/")


def resolve_read(rel):
    """`resolve` for the tools that only read: a path in a read folder is allowed too, under the same secrets and .git rules."""
    rel = rel.strip().strip("\"'`") or "."
    full = os.path.realpath(os.path.join(root, os.path.expanduser(rel)))
    if inside(full) or not in_roots(full):
        try:
            return resolve(rel)
        except ValueError as e:
            if read_roots and "outside the project" in str(e):
                raise ValueError(f"{e} and the read folders ({', '.join(shown(r) for r in read_roots)})") from None
            raise
    if "\n" in rel or len(rel) > 400:
        raise ValueError("`path` must be one path (no file contents, line numbers or second path)")
    if any(part.lower() == ".git" for part in full.split(os.sep)):
        raise ValueError(f"access to .git is not allowed: {rel}")
    if is_settings(full):
        raise ValueError(f"{rel} is Relay's settings file (it holds API keys), so it is not read here")
    if is_secret(os.path.basename(full)) or is_secret(os.path.basename(rel.rstrip("/"))) or in_secret_folder(full):
        raise ValueError(f"{rel} looks like a secrets file (keys or credentials), so it is not read here")
    return full


def missing(full):
    """`suggest` for a path that may be in a read folder: nothing above the read folders is ever listed."""
    if inside(full):
        return suggest(full)
    top = full
    while in_roots(top) and not os.path.isdir(top):
        top = os.path.dirname(top)
    return f" {shown(top)}/ is the closest folder that exists; it has: {entries(top)}." if in_roots(top) else ""
