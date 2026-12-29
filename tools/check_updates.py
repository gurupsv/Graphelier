#!/usr/bin/env python3
"""List Cargo crates used by this project that have a newer version on crates.io, with their changelogs.

Run from the repository root (or anywhere; the repo is found next to this script unless --manifest-path is given):

    python3 tools/check_updates.py                 # all locked crates (direct + transitive)
    python3 tools/check_updates.py --direct        # only the root package's direct dependencies
    python3 tools/check_updates.py --no-changelog  # versions only, no network beyond the crates.io index
    python3 tools/check_updates.py --fail-on-update  # exit 1 when an update is available (for CI)

The script uses only the Python standard library:
  * `cargo metadata --locked` gives the resolved packages and their repository URLs (no downloads are required when the
    lockfile and sources are cached; the lockfile is never modified).
  * Latest versions come from the crates.io sparse index (index.crates.io), yanked versions folded out.
  * Changelogs are fetched from the repository on GitHub (raw.githubusercontent.com, default branch via `HEAD`) when
    the package metadata names one. Only the sections for versions between the locked version and the latest one are
    printed; if no matching section headings are found, the link is printed instead.

Exit status: 0 on success (also with updates, unless --fail-on-update), 1 for updates with --fail-on-update, 2 when
metadata cannot be read or no crate could be checked.
"""
from __future__ import annotations

import argparse
import concurrent.futures
import json
import pathlib
import re
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

USER_AGENT = "graphelier-check-updates/1.0 (+https://github.com/gurupsv/Graphelier)"
TIMEOUT = 20.0

# The crates.io sparse index path for a crate name (lower-case; see the registry index layout).
def index_path(name: str) -> str:
    n = name.lower()
    if len(n) == 1:
        return f"1/{n}"
    if len(n) == 2:
        return f"2/{n}"
    if len(n) == 3:
        return f"3/{n[0]}/{n}"
    return f"{n[:2]}/{n[2:4]}/{n}"


def get(url: str, timeout: float = TIMEOUT, retries: int = 2) -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    last: Exception | None = None
    for attempt in range(retries + 1):
        try:
            with urllib.request.urlopen(req, timeout=timeout) as r:
                return r.read()
        except urllib.error.HTTPError as e:
            if e.code == 404:
                raise
            last = e
        except (urllib.error.URLError, TimeoutError, OSError) as e:
            last = e
        if attempt < retries:
            time.sleep(0.5 * (attempt + 1))
    assert last is not None
    raise last


# ---- semver ------------------------------------------------------------------------------------------

def parse_version(text: str):
    """(core tuple, prerelease tuple) for a SemVer string, or None when it is not one."""
    s = text.strip()
    if s[:1] in ("v", "V"):
        s = s[1:]
    s = s.split("+", 1)[0]
    core, _, pre = s.partition("-")
    parts = core.split(".")
    if not 1 <= len(parts) <= 3 or not all(p.isdigit() for p in parts):
        return None
    nums = tuple(int(p) for p in parts) + (0,) * (3 - len(parts))
    pre_parts = tuple(pre.split(".")) if pre else ()
    if any(not p for p in pre_parts):
        return None
    return nums, pre_parts


def cmp_version(a, b) -> int:
    (ac, ap), (bc, bp) = a, b
    if ac != bc:
        return -1 if ac < bc else 1
    if not ap and not bp:
        return 0
    if not ap:
        return 1
    if not bp:
        return -1
    for x, y in zip(ap, bp):
        if x == y:
            continue
        xn, yn = x.isdigit(), y.isdigit()
        if xn and yn:
            return -1 if int(x) < int(y) else 1
        if xn != yn:
            return -1 if xn else 1  # numeric identifiers sort before alphanumeric ones
        return -1 if x < y else 1
    if len(ap) == len(bp):
        return 0
    return -1 if len(ap) < len(bp) else 1


def newer(a: str, b: str) -> bool:
    pa, pb = parse_version(a), parse_version(b)
    return pa is not None and pb is not None and cmp_version(pa, pb) > 0


# ---- crates.io index ---------------------------------------------------------------------------------

def latest_versions(name: str):
    """(latest stable or None, latest any or None, error or None) for a crate name."""
    url = f"https://index.crates.io/{index_path(name)}"
    try:
        data = get(url).decode("utf-8", "replace")
    except Exception as e:  # noqa: BLE001 - reported per crate so one failure does not stop the scan
        return None, None, f"{type(e).__name__}: {e}"
    stable = None
    any_ = None
    any_parsed = stable_parsed = None
    for line in data.splitlines():
        if not line.strip():
            continue
        try:
            entry = json.loads(line)
        except json.JSONDecodeError:
            continue
        if entry.get("yanked"):
            continue
        vers = entry.get("vers")
        if not isinstance(vers, str):
            continue
        parsed = parse_version(vers)
        if parsed is None:
            continue
        if any_parsed is None or cmp_version(parsed, any_parsed) > 0:
            any_, any_parsed = vers, parsed
        if not parsed[1] and (stable_parsed is None or cmp_version(parsed, stable_parsed) > 0):
            stable, stable_parsed = vers, parsed
    return stable, any_, None


# ---- changelogs --------------------------------------------------------------------------------------

CHANGELOG_FILES = ("CHANGELOG.md", "Changelog.md", "CHANGES.md", "changes.md", "HISTORY.md", "CHANGELOG.rst", "CHANGELOG")


def github_repo(url: str):
    """(owner, repo, ref or None, subdir or None) for a GitHub URL, else None."""
    if not url:
        return None
    try:
        p = urllib.parse.urlparse(url)
    except ValueError:
        return None
    if p.netloc.lower() not in ("github.com", "www.github.com"):
        return None
    parts = [s for s in p.path.split("/") if s]
    if len(parts) < 2:
        return None
    owner, repo = parts[0], parts[1].removesuffix(".git")
    ref = subdir = None
    if len(parts) >= 4 and parts[2] in ("tree", "blob"):
        ref = parts[3]
        subdir = "/".join(parts[4:]) or None
    return owner, repo, ref, subdir


_changelog_cache = {}
_changelog_lock = threading.Lock()


def _changelog_in_dir(owner: str, repo: str, ref: str, directory: str, names):
    """(text, raw_url) for a changelog in one directory of a GitHub repository, cached by directory."""
    key = (owner, repo, ref, directory)
    with _changelog_lock:
        if key in _changelog_cache:
            return _changelog_cache[key]
    found = None
    for name in names:
        path = f"{directory}/{name}" if directory else name
        url = f"https://raw.githubusercontent.com/{owner}/{repo}/{ref}/{path}"
        try:
            raw = get(url, timeout=10.0, retries=0)
        except urllib.error.HTTPError:
            continue
        except Exception:  # noqa: BLE001 - network trouble: try the next location
            continue
        found = (raw.decode("utf-8", "replace"), url)
        break
    with _changelog_lock:
        _changelog_cache[key] = found
    return found


def find_changelog(repository: str, crate: str):
    """(text, raw_url) of a repository's changelog, or (None, repository) when none was found."""
    gh = github_repo(repository)
    if not gh:
        return None, repository
    owner, repo, ref, subdir = gh
    refs = [ref] if ref else []
    refs.append("HEAD")  # raw.githubusercontent.com resolves HEAD to the default branch
    dirs = [("", CHANGELOG_FILES)]
    if subdir:
        dirs.append((subdir, CHANGELOG_FILES))
    for d in (f"crates/{crate}", crate):  # common layouts of workspace repositories
        if all(d != x for x, _ in dirs):
            dirs.append((d, CHANGELOG_FILES[:3]))
    for r in refs:
        for d, names in dirs:
            found = _changelog_in_dir(owner, repo, r, d, names)
            if found:
                return found
    return None, repository


_HEADING_RE = re.compile(r"^(#{1,4})\s+(.*\S)\s*$")
_VERSION_IN_HEADING = re.compile(r"(?<![\w.])v?(\d+\.\d+(?:\.\d+)?(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?)(?![\w.])")


def _heading_versions(text: str):
    out = []
    for m in _VERSION_IN_HEADING.finditer(text):
        parsed = parse_version(m.group(1))
        if parsed is not None:
            out.append(parsed)
    return out


def _headings(lines):
    """(index, level, heading text) for Markdown-style and RST underline headings."""
    out = []
    for i, line in enumerate(lines):
        text = line.strip()
        if not text:
            continue
        m = _HEADING_RE.match(text)
        if m:
            out.append((i, len(m.group(1)), m.group(2)))
            continue
        if len(text) < 140 and i + 1 < len(lines):
            under = lines[i + 1].strip()
            if under and len(under) >= min(3, len(text)) and len(set(under)) == 1 and under[0] in "=-~^":
                out.append((i, 1 if under[0] == "=" else 2, text))
    return out


def changelog_sections(text: str, current: str, target: str):
    """Lines of the changelog sections for versions in (current, target], oldest-first as in the file."""
    lines = text.splitlines()
    hs = _headings(lines)
    cur = parse_version(current)
    tgt = parse_version(target)
    if cur is None or tgt is None:
        return []
    versions = []
    for start, level, title in hs:
        parsed_versions = _heading_versions(title)
        if parsed_versions:
            versions.append((start, level, parsed_versions))
    out = []
    for start, level, parsed_versions in versions:
        # a heading may name several versions (e.g. a workspace release); match if any of them is in range
        if not any(cmp_version(p, cur) > 0 and cmp_version(p, tgt) <= 0 for p in parsed_versions):
            continue
        end = len(lines)
        for k in range(start + 1, len(lines)):
            # stop at the next heading of the same or higher level (e.g. the next release)
            nxt = next((h for h in hs if h[0] == k), None)
            if nxt and nxt[1] <= level:
                end = k
                break
        block = lines[start:end]
        while block and not block[-1].strip():
            block.pop()
        if out:
            out.append("")
        out.extend(l.rstrip() for l in block)
    return out


# ---- metadata ----------------------------------------------------------------------------------------

def load_metadata(manifest: str | None):
    cmd = ["cargo", "metadata", "--format-version", "1", "--locked"]
    if manifest:
        cmd += ["--manifest-path", manifest]
    res = subprocess.run(cmd, capture_output=True, text=True)
    if res.returncode != 0:
        raise RuntimeError(res.stderr.strip() or f"cargo metadata exited {res.returncode}")
    return json.loads(res.stdout)


def crates_from_metadata(meta):
    packages = {p["id"]: p for p in meta.get("packages", [])}
    nodes = {n["id"]: n for n in meta.get("resolve", {}).get("nodes", [])}
    root = meta.get("resolve", {}).get("root")
    workspace = set(meta.get("workspace_members", []))
    if root is None and workspace:
        roots = workspace
    else:
        roots = {root} if root else set()
    direct = set()
    for rid in roots:
        node = nodes.get(rid)
        if not node:
            continue
        for dep in node.get("deps", []):
            direct.add(dep["pkg"])

    by_name = {}
    for pid, p in packages.items():
        src = p.get("source") or ""
        if not src.startswith("registry+https://github.com/rust-lang/crates.io-index") and "crates.io" not in src:
            continue
        name = p["name"]
        e = by_name.setdefault(name, {"name": name, "versions": set(), "direct_versions": set(), "repository": ""})
        e["versions"].add(p["version"])
        if pid in direct:
            e["direct_versions"].add(p["version"])
        if not e["repository"] and p.get("repository"):
            e["repository"] = p["repository"]
    return by_name


# ---- output ------------------------------------------------------------------------------------------

def main() -> int:
    root = pathlib.Path(__file__).resolve().parent.parent
    ap = argparse.ArgumentParser(description="Crates in Cargo.lock with a newer version on crates.io, with changelogs.")
    ap.add_argument("--manifest-path", default=str(root / "Cargo.toml"), help="path to Cargo.toml (default: this repo)")
    ap.add_argument("--direct", action="store_true", help="only direct dependencies of the root package")
    ap.add_argument("--no-changelog", action="store_true", help="do not fetch changelogs")
    ap.add_argument("--changelog-lines", type=int, default=60, help="maximum changelog lines to print per crate (default 60)")
    ap.add_argument("--jobs", type=int, default=8, help="parallel network requests (default 8)")
    ap.add_argument("--fail-on-update", action="store_true", help="exit 1 when at least one update is available")
    args = ap.parse_args()

    try:
        meta = load_metadata(args.manifest_path)
    except Exception as e:  # noqa: BLE001
        print(f"error: couldn't read cargo metadata: {e}", file=sys.stderr)
        return 2

    crates = crates_from_metadata(meta)
    if args.direct:
        crates = {n: e for n, e in crates.items() if e["direct_versions"]}
    if not crates:
        print("No crates.io packages found.", file=sys.stderr)
        return 2
    locked_versions = sum(len(e["versions"]) for e in crates.values())

    print(f"Checking {len(crates)} crates ({locked_versions} locked versions) against crates.io (index.crates.io)…", file=sys.stderr)
    latest = {}
    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, args.jobs)) as pool:
        futs = {pool.submit(latest_versions, name): name for name in sorted(crates)}
        for fut in concurrent.futures.as_completed(futs):
            name = futs[fut]
            try:
                latest[name] = fut.result()
            except Exception as e:  # noqa: BLE001
                latest[name] = (None, None, f"{type(e).__name__}: {e}")

    outdated = []
    failed = []
    for name in sorted(crates):
        entry = crates[name]
        stable, any_, err = latest[name]
        if err:
            failed.append((name, err))
            continue
        cur_versions = sorted(entry["versions"], key=lambda v: parse_version(v) or (0, 0, 0))
        target = stable or any_
        if not target:
            continue
        behind = [v for v in cur_versions if newer(target, v)]
        if not behind:
            continue
        pre = any_ if stable and any_ and newer(any_, stable) else None
        is_direct = any(v in entry["direct_versions"] for v in behind)
        outdated.append({**entry, "behind": behind, "current": cur_versions, "target": target, "is_direct": is_direct, "target_is_pre": stable is None, "pre": pre})

    direct = [e for e in outdated if e["is_direct"]]
    indirect = [e for e in outdated if not e["is_direct"]]
    print(f"Scanned {len(crates)} crates ({locked_versions} locked versions): {len(outdated)} with a newer version ({len(direct)} direct, {len(indirect)} transitive).")
    if failed:
        print(f"Could not check {len(failed)} crate(s):")
        for name, err in failed:
            print(f"  {name}: {err}")
    if not outdated:
        return 0

    if not args.no_changelog:
        print("Fetching changelogs…", file=sys.stderr)
        with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, args.jobs)) as pool:
            futs = {pool.submit(find_changelog, e["repository"], e["name"]): e for e in outdated}
            for fut in concurrent.futures.as_completed(futs):
                e = futs[fut]
                try:
                    e["changelog"] = fut.result()
                except Exception:  # noqa: BLE001
                    e["changelog"] = (None, e["repository"])

    show = []
    if direct:
        show.append(("DIRECT", direct))
    if indirect:
        show.append(("TRANSITIVE", indirect))

    for group, items in show:
        print(f"\n{group} ({len(items)})")
        for e in items:
            behind = ", ".join(f"v{v}" for v in e["behind"])
            already = [v for v in e["current"] if v not in e["behind"]]
            also = f"  (already locked: {', '.join(f'v{v}' for v in already)})" if already else ""
            repo = e["repository"] or "no repository in crates.io metadata"
            flag = " (pre-release)" if e["target_is_pre"] else ""
            print(f"\n{e['name']}  {behind} -> v{e['target']}{flag}{also}")
            if e["pre"]:
                print(f"  pre-release also available: v{e['pre']}")
            print(f"  repository: {repo}")
            if args.no_changelog:
                continue
            text, url = e["changelog"]
            if not text:
                print("  changelog: not found (see repository above)")
                continue
            # the oldest locked version still behind is the one whose changes matter most
            oldest = e["behind"][0]
            print(f"  changelog: {url}")
            sections = changelog_sections(text, oldest, e["target"])
            if not sections:
                print(f"    (no changelog section headings for versions after v{oldest} found in that file)")
                continue
            limit = max(0, args.changelog_lines)
            truncated = len(sections) > limit
            for line in sections[:limit]:
                print(f"    {line}" if line else "")
            if truncated:
                print(f"    … ({len(sections) - limit} more lines; see {url})")

    return 1 if args.fail_on_update else 0


if __name__ == "__main__":
    sys.exit(main())
