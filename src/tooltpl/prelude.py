import fnmatch
import re


def setting(name):
    """An environment variable of these tools (GRAPHLR_...). Its earlier name, RELAY_..., still works."""
    return os.environ.get(name) or os.environ.get("RELAY_" + name.split("_", 1)[1], "")


# Every project tool works inside one folder: GRAPHLR_PROJECT_DIR (Graphelier sets it to the folder of the saved
# workflow), else the folder the process runs in. This is a guard rail, not a security boundary.
root = os.path.realpath(setting("GRAPHLR_PROJECT_DIR") or os.getcwd())
secret_names = (".env", ".env.*", "*.env", "*.pem", "*.key", "*.p12", "*.pfx", "*.jks", "*.keystore", "*.p8", "id_rsa*", "id_dsa*", "id_ecdsa*", "id_ed25519*", ".netrc", ".npmrc", ".pypirc", ".git-credentials", "credentials.json", "secrets.json", "secrets.yml", "secrets.yaml", "service-account*.json")
public_endings = (".example", ".sample", ".template", ".dist", ".defaults", ".pub", ".tmpl")
skip_dirs = {".git", ".relay", ".graphelier", ".codegraph", "node_modules", ".venv", "venv", "__pycache__", ".tox", ".mypy_cache", ".pytest_cache", ".ruff_cache", "dist", "build", "target", ".next", ".idea", ".build", "DerivedData", "Pods"}


def is_settings(full):
    """True for Graphelier's own settings file (it holds API keys), wherever it is kept, and its temporary copies.
    The folders of its earlier name, Relay, count too."""
    full = os.path.realpath(full)
    if "settings.json" not in os.path.basename(full).lower():
        return False
    env = os.environ.get
    folders = [env("GRAPHLR_CONFIG_DIR"), env("RELAY_CONFIG_DIR")]
    for app in ("Graphelier", "Relay"):
        folders += [f"~/.{app.lower()}", f"~/Library/Application Support/{app}", os.path.join(env("XDG_CONFIG_HOME") or "~/.config", app.lower()), env("APPDATA") and os.path.join(env("APPDATA"), app)]
    return os.path.dirname(full).lower() in {os.path.realpath(os.path.expanduser(d)).lower() for d in folders if d}


def is_secret(name):
    """True for a file name that usually holds credentials. Templates (.env.example) and public keys are fine."""
    name = name.lower()
    return not name.endswith(public_endings) and any(fnmatch.fnmatchcase(name, g) for g in secret_names)


secret_dirs = {"secrets", ".secrets", ".env"}
code_endings = (".py", ".rs", ".js", ".ts", ".tsx", ".jsx", ".go", ".java", ".kt", ".swift", ".rb", ".c", ".h", ".cpp", ".cs", ".md")


def in_secret_folder(rel):
    """True for a file inside a `secrets/` or `.env/` folder, unless it is source code (a module that handles secrets)."""
    parts = rel.lower().replace(os.sep, "/").split("/")
    return any(p in secret_dirs for p in parts[:-1]) and not parts[-1].endswith(code_endings + public_endings)


def inside(full):
    """True when an absolute, resolved path is the project directory or below it."""
    up = os.path.relpath(full, root)
    return up != ".." and not up.startswith(".." + os.sep)


def relative(full):
    return os.path.relpath(full, root).replace(os.sep, "/")


def resolve(rel):
    """The absolute path of a project-relative path. Raises ValueError for paths these tools may not touch."""
    rel = rel.strip().strip("\"'`") or "."
    if "\n" in rel or len(rel) > 400:
        raise ValueError("`path` must be one project-relative path (no file contents, line numbers or second path)")
    full = os.path.realpath(os.path.join(root, rel))
    if not inside(full):
        raise ValueError(f"{rel} is outside the project directory")
    if any(part.lower() == ".git" for part in relative(full).split("/")):
        raise ValueError(f"access to .git is not allowed: {rel}")
    if is_settings(full):
        raise ValueError(f"{rel} is Graphelier's settings file (it holds API keys), so it is not read or written here")
    if is_secret(os.path.basename(full)) or is_secret(os.path.basename(rel.rstrip("/"))) or in_secret_folder(relative(full)):
        raise ValueError(f"{rel} looks like a secrets file (keys or credentials), so it is not read or written here. Use its template (for example .env.example) to learn the variable names")
    return full


def env_limit(name, fallback):
    """A size limit: the environment variable `name` (the workflow's Environment table) when it is a positive whole number,
    else this template's fallback. Every output budget of these tools goes through here, so none is fixed."""
    raw = setting(name).strip().replace("_", "")
    return int(raw) if raw.isdecimal() and int(raw) > 0 else fallback


def clip(text, cap=8000):
    return text if len(text) <= cap else text[:cap] + f"\n...[truncated {len(text) - cap} characters]"
