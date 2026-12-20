import ast
import json
import tempfile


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
    """Write through a temp file and a rename, so a crash never leaves half a file. An existing file keeps its permission bits."""
    mode = os.stat(target).st_mode & 0o7777 if os.path.exists(target) else 0o644
    fd, tmp = tempfile.mkstemp(dir=os.path.dirname(target), prefix="." + os.path.basename(target) + ".relay-", suffix=".tmp")
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(data)
        os.chmod(tmp, mode)
        os.replace(tmp, target)
    except BaseException:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise
