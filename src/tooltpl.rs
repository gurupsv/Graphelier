//! Ready-made tools that work on the project's files: the "Project files" and "Code graph" parts of the "+ Add tool…"
//! dropdown: `list_dir`, `read_file`, `grep`, `git_diff`, `edit_file`, `write_file` (`LABELS`) and the CodeGraph tools `code_explore`,
//! `code_search`, `code_node`, `code_calls`, `code_tests` (`CODE_LABELS`).
//!
//! They are distilled from the tool set of a coding-agent framework by Graphelier's own author (a repository-sandboxed
//! `build_tools`), so the MIT License covers them too. Each one is a plain `ToolDef`: a single Python function body with no imports of
//! its own framework, so the exported workflow stays standalone and the user can edit the code in
//! State & tools. What was kept: the sandbox (everything resolves inside `GRAPHLR_PROJECT_DIR`, `.git` and
//! secrets files are refused), output caps with a hint on how to continue, "did you mean" hints for
//! wrong paths, a diff that includes new files without touching the real index, and an editor with
//! text, line and insert modes that catches stale line numbers, tolerates a wrong indentation, keeps
//! CRLF files and writes atomically. What was left out: the run-wide state of the framework (edit
//! history and undo, "stuck on this file" refusals, write guards, repeat detection).
//!
//! The Python lives in `src/tooltpl/*.py` (embedded here) so it can be read, linted and tested as
//! Python: `prelude.py`, `finder.py`, `lock.py`, `writer.py` and `cg.py` are shared pieces, every other file ends in `def run():` and
//! `TAIL` calls it, so a failure is returned as an `error: ...` text and never aborts the run.
//! `src/tooltpl/check.py` is the end-to-end test (`tests::the_project_tools_work_on_real_files`).

use std::sync::OnceLock;

use crate::model::{ToolDef, ToolOrigin};

/// Labels in the dropdown, in display order. `template` turns one into a tool.
pub const LABELS: [&str; 7] = ["List directory", "Read file", "Search files (grep)", "Git diff", "Edit file", "Write file", "Run shell"];

/// Labels of the code graph tools (second group of the dropdown): they ask the project's CodeGraph index.
pub const CODE_LABELS: [&str; 5] = ["Code explore", "Code search", "Code node", "Code calls", "Code tests"];

const PRELUDE: &str = include_str!("tooltpl/prelude.py");
const READ_ROOTS: &str = include_str!("tooltpl/readroots.py");
const FINDER: &str = include_str!("tooltpl/finder.py");
const WORKTREE: &str = include_str!("tooltpl/worktree.py");
const LOCK: &str = include_str!("tooltpl/lock.py");
const WRITER: &str = include_str!("tooltpl/writer.py");
const CODE_GRAPH: &str = include_str!("tooltpl/cg.py");

/// Every tool is `run()` plus this: errors come back as text for the model.
const TAIL: &str = r#"try:
    return run()
except ValueError as e:
    return f"error: {e}"
except OSError as e:
    return f"error: {e.strerror or e}" + (f" ({os.path.basename(e.filename)})" if isinstance(e.filename, str) else "")
except Exception as e:  # a tool must never abort the run: the model gets the error and can react
    return f"error: {type(e).__name__}: {e}"
"#;

/// The shared pieces and the tool's own file, joined into one function body.
fn compose(parts: &[&str]) -> String {
    let mut out = parts.iter().map(|p| p.trim_end()).collect::<Vec<_>>().join("\n\n\n");
    out.push_str("\n\n\n");
    out.push_str(TAIL.trim_end());
    out
}

/// Start of `ToolOrigin::library` for a tool that is a copy of one of these templates (`graphelier:run_shell`, `relay:run_shell` in files from before the rename). The origin then
/// is Graphelier itself instead of a folder of the user's tool library, and the same states and buttons apply (`toollib::source`).
pub const SOURCE_PREFIX: &str = "graphelier:";

/// Every version of every template Graphelier has shipped: (tool name, revision, `toollib::hash` of that version). A name's highest
/// revision is the template as it is now. **Change a template and `the_shipped_table_matches_the_templates` fails** until a
/// line with the next revision and the new hash is added here: that is what lets a workflow's copy be told apart from
/// an edited one, and updated. Never remove or rewrite a line: an old copy is recognised by it.
const SHIPPED: &[(&str, u32, &str)] = &[
    ("list_dir", 1, "286d2c47072f448b"),
    ("read_file", 1, "19322e816882184b"),
    ("grep", 1, "6400c4ec3e2ee0d0"),
    ("git_diff", 1, "f1f0180fc0ca56e2"),
    ("edit_file", 1, "f2f4d3703c27e7d8"),
    ("write_file", 1, "b1ce35338a6b4e84"),
    ("run_shell", 1, "f95dfcdf11f8ba54"),
    ("run_shell", 2, "2a7d3766cb75da53"),
    ("run_shell", 3, "88c4882a28055007"),
    ("code_explore", 1, "96909c0c3592573e"),
    ("code_explore", 2, "9dda79f86fd87625"),
    ("code_search", 1, "d59369ef540efd79"),
    ("code_search", 2, "12aa611a9702e9b6"),
    ("code_node", 1, "752727454acf7641"),
    ("code_calls", 1, "fbf6c0dc7f8936b9"),
    ("code_calls", 2, "3fcf26ed5e762040"),
    ("code_tests", 1, "3cff839a98f844f7"),
    ("code_tests", 2, "b631de55d6921eba"),
    ("list_dir", 2, "f08a849d49ae71e8"),
    ("read_file", 2, "c739b52c7daf9cc3"),
    ("grep", 2, "c6f7fb479550bf37"),
    ("git_diff", 2, "bd8c9a75a41d4695"),
    ("edit_file", 2, "3cbffe81d967750d"),
    ("write_file", 2, "28d54a04f16275fd"),
    ("run_shell", 4, "41cd690675559a75"),
    ("run_shell", 5, "97f2056235045ff1"),
    ("code_explore", 3, "44b27ccf25f925dc"),
    ("code_explore", 4, "1f0d9e0eb40b6ff4"),
    ("code_search", 3, "b8c51d57d153701b"),
    ("code_search", 4, "dc78cefd06cfe4a3"),
    ("code_node", 2, "b68eebd5371cb80a"),
    ("code_node", 3, "78dcc7090938e3f6"),
    ("code_calls", 3, "499d6ff3f4c9f25f"),
    ("code_calls", 4, "6a37cc2716c4903f"),
    ("code_tests", 3, "efc59ca369207055"),
    ("code_tests", 4, "6ef7c42853270efd"),
    ("code_explore", 5, "c56977fb6d9925f7"),
    ("code_search", 5, "11734c09cff20f9c"),
    ("code_node", 4, "785a3d921e884ed3"),
    ("code_calls", 5, "83ff3e9079c10a4a"),
    ("code_tests", 5, "7e844c3a88a3ee64"),
    ("grep", 3, "d99684baca8297d5"),
    ("run_shell", 6, "0f2af7a0e64aac98"),
    ("read_file", 3, "fb31dec4ff5e6d6b"),
    ("git_diff", 3, "5f677e43652311eb"),
    ("run_shell", 7, "43018adb8967551c"),
    ("git_diff", 4, "7c18e9229a94ced6"),
    ("run_shell", 8, "0ff9f01b7692a369"),
    ("list_dir", 3, "b74bb767bb0d5698"),
    ("list_dir", 4, "027e206340ed5cc5"),
    ("read_file", 4, "fd8f8fe819076c57"),
    ("grep", 4, "10a3c938d71261de"),
    ("grep", 5, "60e9b789b9c5fa0a"),
    ("git_diff", 5, "17cfde2e1964e9c7"),
    ("edit_file", 3, "447e1c48d1319ed1"),
    ("write_file", 3, "ab3fdbd965cff358"),
    ("write_file", 4, "30b636c8a06b50a9"),
    ("run_shell", 9, "f0658674307fe725"),
    ("run_shell", 10, "20fd7bc41f5607d5"),
    ("code_explore", 6, "9881133371dbe215"),
    ("code_search", 6, "b7a341955dedd6cc"),
    ("code_node", 5, "850dee50477d7233"),
    ("code_calls", 6, "5057c8a65b26150c"),
    ("code_tests", 6, "94aad315c98da774"),
    ("edit_file", 4, "0b7dd490fe2ee523"),
    ("edit_file", 5, "ff042a73354f71c0"),
    ("read_file", 5, "823159389f0d4f56"),
    ("read_file", 6, "5235f54f99838b23"),
    ("git_diff", 6, "35945551cb66c3e8"),
    ("git_diff", 7, "9c912ffc90bae961"),
    ("git_diff", 8, "5970baa89b5567d4"),
    ("run_shell", 11, "2337eaf7dee54def"),
    ("run_shell", 12, "6ab3e2c937ca372d"),
    ("run_shell", 13, "0b5c823081f480e3"),
    ("code_explore", 7, "7448caaedc666d50"),
    ("code_explore", 8, "069ab3831c938b33"),
    ("code_search", 7, "d7381f9c9abfedb5"),
    ("code_search", 8, "342ec8dd5c907c8c"),
    ("code_node", 6, "c8b0cb4144b0e5e6"),
    ("code_node", 7, "89921ac3a9a30ec5"),
    ("code_calls", 7, "a6a0af9328e65e07"),
    ("code_calls", 8, "2d290c2d837d130e"),
    ("code_tests", 7, "b5140adf2dfd6733"),
    ("code_tests", 8, "5127d24e7e64c394"),
    ("read_file", 7, "e5d0f527c5422bfa"),
    ("read_file", 8, "dd54129be8f24fb1"),
    ("edit_file", 6, "e90c9395b30b3141"),
    ("edit_file", 7, "18ab3474b311ee82"),
    ("run_shell", 14, "a2555d9673d83eb7"),
    ("edit_file", 8, "4083eebdc589b72f"),
    ("run_shell", 15, "3ce415f46deffe16"),
    ("edit_file", 9, "e37ddeaf5e02480d"),
    ("run_shell", 16, "d070c84733b713be"),
    ("list_dir", 5, "51d06d0ca7edf7a4"),
    ("grep", 6, "0f8b011510fa8bb9"),
    ("run_shell", 17, "7bff491eeab56f47"),
    ("git_diff", 9, "b46371864a3bb670"),
    ("list_dir", 6, "4a13a947a284265b"),
    ("read_file", 9, "f5511b2d4b157446"),
    ("grep", 7, "1e8c63308165ad34"),
    ("git_diff", 10, "3e60d4b20e867013"),
    ("edit_file", 10, "6f1e5c6eddb3c108"),
    ("write_file", 5, "fbf1bda6fa928242"),
    ("run_shell", 18, "1b43fcc3a91095ce"),
    ("code_explore", 9, "064e0e4a20a89961"),
    ("code_search", 9, "be542ae9c9cf60ea"),
    ("code_node", 8, "10089bf3a1d92713"),
    ("code_calls", 9, "1363a89083e5b8f6"),
    ("code_tests", 9, "330a6135e77d5b4e"),
    ("list_dir", 7, "e1b60a32746453f9"),
    ("read_file", 10, "d683a5aae88d9b10"),
    ("grep", 8, "370b5655ec64c27a"),
    ("git_diff", 11, "8ab685be9833967e"),
    ("edit_file", 11, "0167769d95bedf6b"),
    ("write_file", 6, "95c0658241b6cdfe"),
    ("run_shell", 19, "597fde57405c2a78"),
    ("code_explore", 10, "f0cca91788539e2c"),
    ("code_search", 10, "db4329c7ca7a7c52"),
    ("code_node", 9, "ee5606a7d86565bb"),
    ("code_calls", 10, "f4a9a1389801cec2"),
    ("code_tests", 10, "e7af58e50803cb76"),
    ("run_shell", 20, "9a9aac15de4b628a"),
    ("git_diff", 12, "ec991fcf50da9e1a"),
    ("list_dir", 8, "214725a29d381349"),
    ("read_file", 11, "6f28737c46979d00"),
    ("grep", 9, "0723718f4a282f40"),
    ("git_diff", 13, "de5a457ee7ff9a08"),
    ("edit_file", 12, "9dbce6668bf40843"),
    ("write_file", 7, "2bd53004e4f7c92e"),
    ("run_shell", 21, "c969bc578e01fccd"),
    ("code_explore", 11, "78906e6c48aae41e"),
    ("code_search", 11, "7f9aeb196bd9248a"),
    ("code_node", 10, "0e08b727ade15a13"),
    ("code_calls", 11, "3408a24b2fb273ba"),
    ("code_tests", 11, "7728086bd05a442e"),
];

/// A template as it is in this version of Graphelier.
pub struct Starter {
    pub rev: u32,
    pub def: ToolDef,
    pub hash: String,
}

fn starters() -> &'static [Starter] {
    static ALL: OnceLock<Vec<Starter>> = OnceLock::new();
    ALL.get_or_init(|| {
        LABELS
            .iter()
            .chain(&CODE_LABELS)
            .filter_map(|l| template(l))
            .map(|def| Starter { rev: SHIPPED.iter().filter(|(n, _, _)| *n == def.name).map(|(_, r, _)| *r).max().unwrap_or(1), hash: crate::toollib::hash(&def), def })
            .collect()
    })
}

/// The tools switched on in `g` whose code (an edited or old copy, never updated by itself) keeps models away from
/// `~/.relay` but does not know the settings folder of the new name, when `config_dir` is that folder.
pub fn unprotected(g: &crate::model::Graph, config_dir: Option<&std::path::Path>) -> Vec<String> {
    if config_dir.and_then(|d| d.file_name()).is_none_or(|n| n != ".graphelier") {
        return vec![];
    }
    let old = |code: &str| (code.contains("def is_settings") || code.contains("cred_paths")) && !code.contains("graphelier");
    let used = |name: &str| g.nodes.iter().any(|n| n.kind.takes_tools() && n.cfg.tools.iter().any(|t| t == name));
    g.tools.iter().filter(|t| old(&t.code) && used(&t.name)).map(|t| t.name.clone()).collect()
}

/// The template an origin id (`graphelier:run_shell`) names.
pub fn starter(id: &str) -> Option<&'static Starter> {
    let name = crate::brand::starter_name(id)?;
    starters().iter().find(|s| s.def.name == name)
}

/// The template with this tool name (a copy may be renamed `run_shell_2`: that one is not found).
pub fn starter_named(name: &str) -> Option<&'static Starter> {
    starters().iter().find(|s| s.def.name == name)
}

/// Tests only: makes `t`, a copy of a template, look like an untouched copy taken at version 1 (its text differs from
/// today's template, and its origin records that text). The state machine then reports `NewerInLibrary(rev)` and an
/// update brings it to the current revision, whatever revision the templates have reached. Tests of updates use this
/// instead of relying on an example workflow being out of date: the examples are kept current.
#[cfg(test)]
fn age(t: &mut ToolDef) {
    t.code.push_str("\n# taken at version 1");
    let library = format!("{SOURCE_PREFIX}{}", t.name);
    t.origin = Some(ToolOrigin { library, version: 1, hash: crate::toollib::hash(t) });
}

/// Tests only: every copy of a template in `tools` becomes today's template, then the ones named in `old` are aged
/// (`age`). Gives a workflow with exactly those tools out of date, however the example it came from was saved.
#[cfg(test)]
pub fn with_old(tools: &mut [ToolDef], old: &[&str]) {
    for t in tools.iter_mut() {
        let Some(s) = starter_named(&t.name) else { continue };
        *t = s.def.clone();
        t.origin = origin_of(&t.name);
        if old.contains(&t.name.as_str()) {
            age(t);
        }
    }
}

/// Tests only: the current revision of the template `name`.
#[cfg(test)]
pub fn rev(name: &str) -> u32 {
    starter_named(name).map(|s| s.rev).unwrap_or(0)
}

/// The origin a fresh copy of the template `name` gets.
pub fn origin_of(name: &str) -> Option<ToolOrigin> {
    let s = starter_named(name)?;
    Some(ToolOrigin { library: format!("{SOURCE_PREFIX}{name}"), version: s.rev, hash: s.hash.clone() })
}

/// Links the tools of a workflow that have no origin and are, byte for byte, a version Graphelier shipped (a workflow saved
/// before tools had an origin): they get `graphelier:<name>` with that revision, so they can be told apart from edited copies
/// and updated. An edited copy is left alone. Returns how many were linked.
pub fn adopt(tools: &mut [ToolDef]) -> usize {
    let mut n = 0;
    for t in tools.iter_mut().filter(|t| t.origin.is_none()) {
        let hash = crate::toollib::hash(t);
        if let Some((name, rev, _)) = SHIPPED.iter().find(|(name, _, h)| *name == t.name && *h == hash) {
            t.origin = Some(ToolOrigin { library: format!("{SOURCE_PREFIX}{name}"), version: *rev, hash });
            n += 1;
        }
    }
    n
}

/// A copy that was brought up to date: its name in the workflow, and the revisions before and after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refreshed {
    pub name: String,
    pub from: u32,
    pub to: u32,
}

/// Replaces the copies of Graphelier's templates that nobody edited and whose template has a newer revision by that revision
/// (keeping the name the workflow gave the copy). Nothing else is touched: an edited copy (its hash differs from the
/// one it was taken at), a copy with no origin, a library tool, a template this Graphelier does not know and a copy taken at a
/// *newer* revision than this Graphelier has (a file from a newer Graphelier) all stay as they are. Pure: the app calls it
/// when it opens a workflow; the loaders and the command-line modes never change what they read.
pub fn refresh(tools: &mut [ToolDef]) -> Vec<Refreshed> {
    let mut done = vec![];
    for t in tools.iter_mut() {
        let Some(o) = t.origin.as_ref() else { continue };
        let Some(s) = starter(&o.library) else { continue };
        if crate::toollib::hash(t) != o.hash || s.hash == o.hash || s.rev <= o.version {
            continue;
        }
        let mut copy = s.def.clone();
        copy.name = t.name.clone();
        copy.origin = Some(ToolOrigin { library: o.library.clone(), version: s.rev, hash: s.hash.clone() });
        done.push(Refreshed { name: t.name.clone(), from: o.version, to: s.rev });
        *t = copy;
    }
    done
}

/// "run_shell v1 → v2, code_calls v1 → v2", for a toast.
pub fn describe(done: &[Refreshed]) -> String {
    done.iter().map(|r| format!("{} v{} → v{}", r.name, r.from, r.to)).collect::<Vec<_>>().join(", ")
}

/// The tool behind a dropdown label.
pub fn template(label: &str) -> Option<ToolDef> {
    let t = |name: &str, description: &str, params: &str, code: String| ToolDef { name: name.into(), description: description.into(), params: params.into(), returns: "str".into(), code, origin: None,
    ..Default::default()
};
    Some(match label {
        "List directory" => t(
            "list_dir",
            "List the files and folders in ONE project folder (folders first, marked with a trailing /). The path is relative to the project directory. `.git` is hidden and the output is capped, so list a narrow folder rather than the root of a big project. Use it instead of ls or find in a shell.",
            "path: str = \".\"",
            compose(&[PRELUDE, WORKTREE, FINDER, include_str!("tooltpl/list_dir.py")]),
        ),
        "Read file" => t(
            "read_file",
            "Read a project file with line numbers (1-indexed, inclusive). Each row is `<number>→<file text>`: everything after the first → is the exact line, indentation included; never copy the number or the arrow into an edit. Without end_line you get 300 lines from start_line, at most 400 per call (end_line=-1 means to the end of the file, still capped at one window). Read small files whole in one call. If the output hits the size limit it stops at a line boundary and tells you where to continue. Binary files and secrets files (.env, *.pem, ...) are not shown. Use it instead of cat, head, tail or sed -n in a shell: the lines are numbered, which editing needs. It also reads the folders the GRAPHLR_READ_ROOTS variable names, such as dependency sources (give an absolute or ~ path). To read several places in ONE call, pass `ranges` instead of start_line / end_line: up to 8 entries, each `path`, `path:start` or `path:start-end`, of one file or several (with `path` given, `start-end` alone means that file). Each comes under a `=== entry ===` heading and they share one size limit; what did not fit is listed so you can ask for it.",
            "path: str = \"\", start_line: int = 1, end_line: int = 0, ranges: list[str] | None = None",
            compose(&[PRELUDE, READ_ROOTS, FINDER, include_str!("tooltpl/read_file.py")]),
        ),
        "Search files (grep)" => t(
            "grep",
            "Regex search of file contents under ONE project path (Python regex syntax). Returns file:line:text for at most 60 hits: narrow the pattern, path or glob when it was cut off. `path` is a folder or a single file. `glob` filters files by name (*.py, *.{ts,tsx}) or, when it contains /, by path (src/**/*.py). Build and dependency folders (node_modules, build, target, ...), lock files, binary files, secrets files and other git worktrees of the project (other branches) are skipped. `context` adds that many surrounding lines (at most 5) around each hit, which saves a read. Use it instead of grep or rg in a shell. It also reads the folders the GRAPHLR_READ_ROOTS variable names, such as dependency sources (give an absolute or ~ path).",
            "pattern: str, path: str = \".\", glob: str = \"*\", context: int = 0",
            compose(&[PRELUDE, READ_ROOTS, WORKTREE, FINDER, include_str!("tooltpl/grep.py")]),
        ),
        "Git diff" => t(
            "git_diff",
            "Show the uncommitted changes of the project's git repository (what has been changed so far): everything against HEAD, new files included, or only the staged changes with staged=True. The output is capped: for more than a small change call with stat=True first for the list of files, then with paths=[...] for the ones you need. An answer that was cut off says which start_line to call again with (same staged and paths) for the rest, so a large change can be read whole. Secrets files are left out of the diff and git never runs hooks. Use it instead of `git diff` in a shell.",
            "staged: bool = False, paths: list[str] | None = None, stat: bool = False, start_line: int = 1",
            compose(&[PRELUDE, include_str!("tooltpl/git_diff.py")]),
        ),
        "Edit file" => t(
            "edit_file",
            "Edit existing project files, in one of four modes. SEVERAL replacements, in one file or in several, in ONE call: edits=[{\"path\": ..., \"old\": ..., \"new\": ...}, ...] and nothing else; prefer it whenever you know more than one edit, for example the code, its callers and its test together, since every extra call re-sends the whole conversation. Each entry is a TEXT edit (it may also set replace_all / expected_count; without `path` it takes the `path` beside `edits`). The entries of a file are applied in order and written together; if one fails, that file is left as it was, the other files are still edited, and the answer names what to send again. TEXT mode: replace one exact, unique occurrence of `old` with `new`; `old` must match character for character, indentation included (CRLF files keep their CRLF); when it matches zero or several places the error says where; replace_all=True replaces every occurrence (with expected_count=N it is refused unless there are exactly N). LINE mode, for a block you have read: lines start_line..end_line (1-indexed, inclusive) are replaced by `new`; first_line (and last_line, when end_line > start_line) must repeat the current text of those lines, so a stale line number is refused; an empty `new` deletes the lines. INSERT mode, to add lines: insert_after_line=N puts `new` after line N (0 = before line 1) and after_text must repeat the current text of line N; append=True adds `new` at the end of the file. Never put row numbers or arrows from a file listing into old, new, first_line or after_text. Returns the changed lines as they read now, with a warning when a Python or JSON file stopped parsing. An edit that once more changes only the numbers of the same lines (a renumbered debug print, one value after another) is refused, and so is a debug marker written with yet another number.",
            "path: str = \"\", new: str | None = None, old: str = \"\", replace_all: bool = False, expected_count: int = 0, start_line: int = 0, end_line: int = 0, first_line: str = \"\", last_line: str = \"\", insert_after_line: int = -1, after_text: str = \"\", append: bool = False, edits: list[dict] | None = None",
            compose(&[PRELUDE, FINDER, LOCK, WRITER, include_str!("tooltpl/edit_file.py")]),
        ),
        "Write file" => t(
            "write_file",
            "Create a project file or replace it completely with `content` (missing folders are created). Use it for new files or full rewrites; to change part of an existing file use an edit tool instead. To protect against sending only a fragment, replacing a file of 30 or more lines with less than half as many lines is refused unless allow_shrink=True. Returns what was written, with a warning when a Python or JSON file does not parse.",
            "path: str, content: str, allow_shrink: bool = False",
            compose(&[PRELUDE, LOCK, WRITER, include_str!("tooltpl/write_file.py")]),
        ),
        "Run shell" => t(
            "run_shell",
            "Run a shell command in the project directory, for what the file tools cannot do: tests, linters, builds, `git status` / `git log`. Commands already start in the project root: never `cd` out of it (refused). Not for reading, searching or listing files or for `git diff`: use read_file, grep, list_dir and git_diff, which number the lines, skip build folders and secrets files and say where to continue. Returns the output (stdout and stderr merged, in order) and ends with `[exit code N]`. `timeout` is in seconds, 0 means the default. A long output keeps its beginning and its end, with progress lines dropped, and so does a very long line, so end a build or test command with `2>&1 | tail -n 80` and give a slow one a larger `timeout`. A run of selected tests may have a shorter limit of its own that `timeout` does not raise: when it is hit the tests hang, so find what they wait for instead of running them again. The command has no stdin (it cannot prompt) and API keys and tokens are not in its environment. Git is read-only (status, diff, log, show, blame, ...; `git show` only for an old version of a file, filtered: `git show HEAD:<path> | grep -n <pattern>`); commits, pushes, checkout, reset, `git -c`, gh, curl, wget, ssh and sudo are refused. Commands that change files (sed -i, redirects into files, cp, mv, scripts that write files) are refused: change files with edit_file or write_file. Write quotes plainly (`grep -E \"a|b\"`), never with a backslash in front (`\\\"` reaches the shell as a literal character and splits the arguments). In a git repository, a command that has run three times in a row with no file changed is not run again: change a file or the command. A failure that keeps coming back across your edits is pointed out.",
            "command: str, timeout: int = 0",
            compose(&[PRELUDE, READ_ROOTS, WORKTREE, include_str!("tooltpl/run_shell.py")]),
        ),
        "Code explore" => t(
            "code_explore",
            "FIRST CALL for 'where is X' and 'how does X work': describe the feature, bug or symbols in a few words (for example 'refresh app icon when application updates' or 'IconCache loadIcon'). Returns the verbatim, line-numbered source of the most relevant symbols plus the call paths between them, from a prebuilt CodeGraph index of the whole project, tests included. Usually replaces several grep and read rounds, so do not read a region it already shows. The index is brought up to date before each query. It is static: dynamic calls, macros and generated code are missing. If it answers with an error (no index, not installed), do not retry: say so once and search and read the files instead.",
            "query: str",
            compose(&[PRELUDE, LOCK, CODE_GRAPH, include_str!("tooltpl/code_explore.py")]),
        ),
        "Code search" => t(
            "code_search",
            "Find symbols (functions, classes, methods, ...) by name: fuzzy match over the whole project, tests included. Returns kind, name and file:line for each. `kind` narrows it (function, class, method, struct, ...). Use it to locate a definition instead of grepping for `def name` or `func name`. If it answers with an error (no index, not installed), do not retry: say so once and search and read the files instead.",
            "query: str, kind: str = \"\", limit: int = 10",
            compose(&[PRELUDE, LOCK, CODE_GRAPH, include_str!("tooltpl/code_search.py")]),
        ),
        "Code node" => t(
            "code_node",
            "One symbol's source with its callers and callees (`symbol`, optionally `file` to pick between same-named ones), or a file's outline (`file` only): its symbols with line numbers and the files that depend on it. Use the line numbers to read exactly the part you need. If it answers with an error (no index, not installed), do not retry: say so once and search and read the files instead.",
            "symbol: str = \"\", file: str = \"\"",
            compose(&[PRELUDE, LOCK, CODE_GRAPH, include_str!("tooltpl/code_node.py")]),
        ),
        "Code calls" => t(
            "code_calls",
            "Who uses a symbol, or what it uses, from the call graph. direction: `callers` (who calls it), `callees` (what it calls), `impact` (everything affected if you change it, to `depth` levels) or `implementations` (types implementing or extending it). `file` picks between same-named symbols. Check `impact` before changing a function's signature or behaviour; grep matches text and misses renamed receivers, this does not. If it answers with an error (no index, not installed), do not retry: say so once and search and read the files instead.",
            "symbol: str, direction: str = \"callers\", file: str = \"\", depth: int = 2, limit: int = 20",
            compose(&[PRELUDE, LOCK, CODE_GRAPH, include_str!("tooltpl/code_calls.py")]),
        ),
        "Code tests" => t(
            "code_tests",
            "Test files that depend on the given source files (directly or through what they import), that is: which tests to run after changing them. `paths`: project-relative source files (the ones you changed). Give all the paths in one call. Returns test file paths, one per line. If it answers with an error (no index, not installed), do not retry: say so once and search and read the files instead.",
            "paths: list[str]",
            compose(&[PRELUDE, LOCK, CODE_GRAPH, include_str!("tooltpl/code_tests.py")]),
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{is_py_ident, Kind};
    use std::process::{Command, Stdio};

    fn all() -> Vec<ToolDef> {
        LABELS.iter().chain(&CODE_LABELS).map(|l| template(l).unwrap_or_else(|| panic!("no template for {l}"))).collect()
    }

    #[test]
    fn the_shipped_table_matches_the_templates() {
        for s in starters() {
            let n = &s.def.name;
            let revs: Vec<u32> = SHIPPED.iter().filter(|(x, _, _)| x == n).map(|(_, r, _)| *r).collect();
            assert_eq!(revs, (1..=revs.len() as u32).collect::<Vec<_>>(), "{n}: revisions 1, 2, 3 ... in order (one line each)");
            let last = SHIPPED.iter().rfind(|(x, _, _)| x == n).expect("listed");
            assert_eq!(last.2, s.hash, "the template {n} changed: add the line `(\"{n}\", {}, \"{}\"),` to SHIPPED (and never edit an old line)", revs.len() + 1, s.hash);
        }
        let names: Vec<&str> = starters().iter().map(|s| s.def.name.as_str()).collect();
        assert!(SHIPPED.iter().all(|(n, _, _)| names.contains(n)), "SHIPPED names a tool that is not a template");
    }

    #[test]
    fn a_workflow_copy_of_a_shipped_version_is_linked_and_an_edited_one_is_not() {
        let now = template("Run shell").unwrap();
        let mut tools = vec![now.clone(), ToolDef { code: format!("{}\n# mine", now.code), name: "run_shell_2".into(), ..now.clone() }, ToolDef { code: format!("{}\n# mine", now.code), ..template("Read file").unwrap() }];
        assert_eq!(adopt(&mut tools), 1);
        let o = tools[0].origin.clone().expect("linked");
        assert_eq!((o.library.as_str(), o.version, o.hash.as_str()), ("graphelier:run_shell", starter("graphelier:run_shell").unwrap().rev, starter("graphelier:run_shell").unwrap().hash.as_str()));
        assert!(tools[1].origin.is_none() && tools[2].origin.is_none(), "renamed or edited copies are not guessed at");
        assert_eq!(origin_of("run_shell"), Some(o));
        assert!(origin_of("current_time").is_none() && starter("graphelier:nope").is_none() && starter("run_shell").is_none());
    }

    #[test]
    fn only_untouched_copies_of_an_older_template_are_refreshed() {
        let now = template("Code explore").unwrap();
        let old = |code: &str, name: &str, hash_of: &ToolDef| {
            let mut t = ToolDef { code: code.into(), name: name.into(), ..now.clone() };
            let base = ToolDef { code: code.into(), ..hash_of.clone() };
            t.origin = Some(ToolOrigin { library: "relay:code_explore".into(), version: 1, hash: crate::toollib::hash(&base) });
            t
        };
        let untouched = old("return 'old'", "code_explore_2", &now); // renamed, never edited
        let mut edited = old("return 'old'", "code_explore", &now);
        edited.code.push_str("\n# mine");
        let mut newer = old("return 'old'", "newer", &now); // taken at a revision this Graphelier does not have
        newer.origin.as_mut().unwrap().version = 99;
        let mut current = now.clone();
        current.origin = origin_of("code_explore");
        let mut unknown = old("return 'old'", "other", &now);
        unknown.origin.as_mut().unwrap().library = "relay:from_the_future".into();
        let mut library = old("return 'old'", "lib", &now);
        library.origin.as_mut().unwrap().library = "my_lib".into();
        let mut tools = vec![untouched, edited.clone(), newer.clone(), current.clone(), unknown.clone(), library.clone(), ToolDef { origin: None, ..now.clone() }];
        let before = tools.clone();
        let done = refresh(&mut tools);
        let rev = starter("graphelier:code_explore").unwrap().rev;
        assert_eq!(done, vec![Refreshed { name: "code_explore_2".into(), from: 1, to: rev }]);
        assert_eq!(describe(&done), format!("code_explore_2 v1 → v{rev}"));
        assert_eq!((tools[0].name.as_str(), tools[0].code.as_str(), tools[0].origin.clone()), ("code_explore_2", now.code.as_str(), origin_of("code_explore").map(|o| ToolOrigin { library: "relay:code_explore".into(), ..o })), "the origin keeps the name the project has");
        assert_eq!(tools[0].description, now.description);
        assert_eq!(&tools[1..], &before[1..], "an edited, newer, current, unknown, library or unlinked copy is left alone");
        assert!(refresh(&mut tools).is_empty(), "a second pass finds nothing to do");
    }

    #[test]
    fn every_label_has_a_tool_with_a_valid_name_and_a_one_line_description() {
        let tools = all();
        assert_eq!(tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["list_dir", "read_file", "grep", "git_diff", "edit_file", "write_file", "run_shell", "code_explore", "code_search", "code_node", "code_calls", "code_tests"]);
        for t in &tools {
            assert!(is_py_ident(&t.name), "{}", t.name);
            assert!(!t.description.contains('\n') && !t.description.contains("\"\"\"") && !t.description.ends_with('"'), "{}: the description goes into a docstring", t.name);
            assert!(!t.params.trim().is_empty() && t.returns == "str", "{}", t.name);
            assert!(t.code.contains("GRAPHLR_PROJECT_DIR"), "{}: works in the project directory like the built-in tools", t.name);
            assert!(t.code.contains("def run():") && t.code.trim_end().ends_with("return f\"error: {type(e).__name__}: {e}\""), "{}: failures are returned, never raised", t.name);
            assert!(t.code.lines().all(|l| !l.starts_with('\t')), "{}: spaces only", t.name);
        }
        assert!(template("Current time").is_none(), "only project templates live here");
        // models reach for the shell by habit: each file tool says which shell command it replaces, and run_shell says what it is not for
        let by_name = |n: &str| tools.iter().find(|t| t.name == n).map(|t| t.description.clone()).unwrap_or_default();
        for (tool, shell) in [("list_dir", "ls or find"), ("read_file", "cat, head, tail or sed -n"), ("grep", "grep or rg"), ("git_diff", "`git diff`")] {
            assert!(by_name(tool).contains(&format!("instead of {shell} in a shell")), "{tool} should say it replaces {shell}");
        }
        let shell = by_name("run_shell");
        assert!(shell.contains("Not for reading, searching or listing files") && shell.contains("never `cd` out of it"));
    }

    #[test]
    fn the_tools_can_be_added_from_the_dropdown_and_reach_the_run_environment() {
        let mut g = crate::model::Graph::default();
        let agent = g.add_node(Kind::Agent, egui::pos2(0.0, 0.0));
        assert!(!g.agents_use_project_dir());
        for label in LABELS.iter().chain(&CODE_LABELS) {
            g.add_tool_preset(label);
        }
        g.add_tool_preset("Read file"); // a second one gets its own name
        assert_eq!(g.tools.len(), 13);
        assert_eq!(g.tools[12].name, "read_file_2");
        g.node_mut(agent).unwrap().cfg.tools = vec!["list_dir".into()];
        assert!(g.agents_use_project_dir(), "a project tool needs GRAPHLR_PROJECT_DIR");
        assert_eq!(g.project_dir_tools(), vec!["list_dir".to_string()]);
        g.node_mut(agent).unwrap().cfg.tools = vec!["list_dir".into(), "edit_file".into()];
        assert_eq!(g.project_dir_tools(), vec!["list_dir".to_string(), "edit_file".into()]);
        // a tool of the user's own, whichever name it reads
        for (name, asks) in [("GRAPHLR_PROJECT_DIR", true), ("RELAY_PROJECT_DIR", true), ("MY_DIR", false)] {
            g.tools[0].code = format!("return os.environ.get(\"{name}\")");
            assert_eq!(g.project_dir_tools().contains(&"list_dir".to_string()), asks, "{name}");
        }
        // a tool that does not look at the project directory does not ask for one
        let mut h = crate::model::Graph::default();
        let a = h.add_node(Kind::Agent, egui::pos2(0.0, 0.0));
        h.add_tool_preset("Current time");
        h.node_mut(a).unwrap().cfg.tools = vec!["current_time".into()];
        assert!(!h.agents_use_project_dir());
    }

    /// The generated module with real LangChain, on a real folder and a real git repository (skipped without
    /// langgraph, langchain or git). The assertions are in `tooltpl/check.py`.
    #[test]
    fn the_project_tools_work_on_real_files() {
        let ready = Command::new("python3").args(["-c", "import langgraph, langchain"]).output().is_ok_and(|o| o.status.success());
        let git = Command::new("git").arg("--version").output().is_ok_and(|o| o.status.success());
        if !ready || !git {
            return;
        }
        let mut g = crate::project::from_json(include_str!("../fixtures/bash_tool.relay.json")).unwrap().graph;
        g.tools = all();
        let agent = g.nodes.iter_mut().find(|n| n.kind == Kind::Agent).expect("the fixture has an agent");
        agent.cfg.tools = g.tools.iter().map(|t| t.name.clone()).collect();
        let dir = crate::safefs::test_dir().join("project-tools");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("project_tools.py"), crate::export::langgraph_python(&g, "Project tools")).unwrap();
        let out = Command::new("python3").arg("-c").arg(include_str!("tooltpl/check.py")).arg(&dir).stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
