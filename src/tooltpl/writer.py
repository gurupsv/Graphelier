import ast
import json
import tempfile
import time


def parse_error(name, text):
    """'line N: message' when a Python or JSON file does not parse; None for anything else."""
    try:
        if name.endswith((".py", ".pyi")):
            ast.parse(text)
        elif name.endswith(".json"):
            json.loads(text)
    except (SyntaxError, json.JSONDecodeError) as e:
        return f"line {e.lineno}: {e.msg}"
    except (ValueError, RecursionError, MemoryError):
        pass
    return None


def write_atomic(target, data):
    """Write through a temp file, flushed to the disk, and a rename, so a crash never leaves half a file. An existing file
    keeps its permission bits and, where the system allows it, its owner. Other hard links keep the old content."""
    old = os.stat(target) if os.path.exists(target) else None
    mode = old.st_mode & 0o7777 if old else 0o644
    folder, prefix = os.path.dirname(target), "." + os.path.basename(target) + ".relay-"
    for name in os.listdir(folder):  # left by a write that was killed
        if name.startswith(prefix) and name.endswith(".tmp"):
            try:
                if time.time() - os.path.getmtime(os.path.join(folder, name)) > 3600:
                    os.unlink(os.path.join(folder, name))
            except OSError:
                pass
    fd, tmp = tempfile.mkstemp(dir=folder, prefix=prefix, suffix=".tmp")
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        if old and hasattr(os, "chown"):
            try:
                os.chown(tmp, old.st_uid, old.st_gid)
            except OSError:
                pass
        os.chmod(tmp, mode)
        os.replace(tmp, target)
    except BaseException:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise
