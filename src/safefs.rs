//! Safe file writes, shared by every place Graphelier saves something next to files it does not control.
//!
//! Three rules, each closing a way for a crafted folder (a cloned repository, a shared project) to make a Save write
//! somewhere else:
//! * the temporary file has a random name and is created with `create_new` (O_EXCL), which never follows a link,
//!   so a link planted under the old fixed `.name.graphelier-tmp` / `name.json.tmp` names leads nowhere;
//! * the final step is a rename, which replaces a link instead of writing through it;
//! * a folder inside a project (`tools/`, `prompts/`...) that is a link is only used when it still leads inside the
//!   project (`contained`), and nothing is created or removed through one that leads out.
//!
//! Files holding private data (settings, run history) get mode 0600 and their folders 0700 (`private_dir`).

use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    h.write_u32(std::process::id());
    format!("{:016x}", h.finish())
}

/// A new file that must not exist yet (O_CREAT | O_EXCL: a link at that path is an error, never followed).
fn create_new(path: &Path, mode: Option<u32>) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(mode.unwrap_or(0o666));
    }
    #[cfg(not(unix))]
    let _ = mode;
    o.open(path)
}

/// Write `content` to `path` through a random temporary file in the same folder and a rename. The content is on the disk
/// before the rename: otherwise a power cut can leave the new name with nothing in it, and the old file gone.
/// `mode`: permissions of a new file (unix); `None` keeps the mode of the file it replaces, else the default.
pub fn write_atomic(path: &Path, content: &[u8], mode: Option<u32>) -> std::io::Result<()> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = path.with_file_name(format!(".{name}.{}.graphelier-tmp", unique()));
    #[cfg(unix)]
    let keep = {
        use std::os::unix::fs::PermissionsExt;
        mode.or_else(|| std::fs::symlink_metadata(path).ok().filter(|m| m.is_file()).map(|m| m.permissions().mode() & 0o777))
    };
    #[cfg(not(unix))]
    let keep = mode;
    let result = (|| {
        let mut f = create_new(&tmp, keep)?;
        f.write_all(content)?;
        to_disk(&f)?;
        drop(f);
        #[cfg(unix)]
        if let Some(m) = keep {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(m))?; // the umask may have narrowed it
        }
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Waits until a file's content is on the disk. Some network and FUSE drives cannot do that, which is no reason not to save;
/// a disk that is full or broken is.
fn to_disk(f: &std::fs::File) -> std::io::Result<()> {
    use std::io::ErrorKind;
    match f.sync_all() {
        Err(e) if matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded) || cfg!(unix) && e.raw_os_error() == Some(5) => Err(e), // 5: EIO
        _ => Ok(()),
    }
}

/// Create `path` with `content` only when nothing is there (a link counts as something), mode as for `write_atomic`.
pub fn write_new(path: &Path, content: &[u8], mode: Option<u32>) -> std::io::Result<()> {
    let mut f = create_new(path, mode)?;
    f.write_all(content)
}

/// A new owner-only file for appending (a run log); it must not exist yet.
pub fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    create_new(path, Some(0o600))
}

/// Like `private_dir`, but a link in place of `dir` is refused: for folders that live inside a project, where a
/// cloned repository could ship the name as a link. (The user's own settings folder may be one, e.g. dotfiles.)
pub fn private_dir_no_link(dir: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(std::io::Error::other(format!("{} is a link", dir.display())));
    }
    private_dir(dir)
}

/// Create `dir` (and its parents) as a folder only its owner can use (unix: 0700; an existing one is left as it is).
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir)
}

/// The folder this process writes what Python runs into (the runner scripts, the workflow of a run, the tool package).
/// It lies under the temporary folder, which on Linux every user can write to, so it has a random name, is created by
/// us (never one that is already there) and is owner-only. It is checked at every use: when a temp cleaner removed it,
/// or something else now sits at its name, a new one is made under a new name.
static RUNTIME_DIR: std::sync::Mutex<Option<(PathBuf, Identity)>> = std::sync::Mutex::new(None);

#[cfg(unix)]
type Identity = (u64, u64, u32);
#[cfg(not(unix))]
type Identity = ();

/// What tells the folder we made from anything else; `None` when `dir` is not a real, owner-only folder.
fn identity(dir: &Path) -> Option<Identity> {
    let m = std::fs::symlink_metadata(dir).ok().filter(|m| m.is_dir())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (m.mode() & 0o077 == 0).then(|| (m.dev(), m.ino(), m.uid()))
    }
    #[cfg(not(unix))]
    {
        let _ = m;
        Some(())
    }
}

pub fn runtime_dir() -> std::io::Result<PathBuf> {
    let mut slot = RUNTIME_DIR.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((dir, id)) = slot.as_ref() {
        if identity(dir).as_ref() == Some(id) {
            return Ok(dir.clone());
        }
    }
    #[cfg(not(test))]
    let base = std::env::temp_dir();
    #[cfg(test)]
    let base = test_dir();
    let dir = base.join(format!("graphelier-{}", unique()));
    // not recursive: an existing path is an error, never adopted. `mode` exists only on unix, so the builder
    // is configured per platform; a `mut` shared by both would be unused (a warning) on Windows.
    #[cfg(unix)]
    let b = {
        use std::os::unix::fs::DirBuilderExt;
        let mut b = std::fs::DirBuilder::new();
        b.mode(0o700);
        b
    };
    #[cfg(not(unix))]
    let b = std::fs::DirBuilder::new();
    b.create(&dir)?;
    let id = identity(&dir).ok_or_else(|| std::io::Error::other(format!("{} is not a private folder", dir.display())))?;
    *slot = Some((dir.clone(), id));
    Ok(dir)
}

/// Remove this process's runtime folder (on exit); only the one we made and can still recognise.
pub fn remove_runtime_dir() {
    let mut slot = RUNTIME_DIR.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((dir, id)) = slot.take() {
        if identity(&dir) == Some(id) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// The folder every test writes into, one per test process. It is removed when that process ends, however it ends (a
/// failed test, Ctrl-C, a crash), so a test need not clean up after itself. The names below it are the tests' own.
#[cfg(test)]
pub fn test_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<(PathBuf, Option<std::process::Child>)> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("graphelier-test-{}", unique()));
        std::fs::create_dir(&dir).unwrap();
        let guard = remove_when_we_end(&dir);
        (dir, guard)
    })
    .0
    .clone()
}

/// The test harness has no hook for "all tests are done". So a small shell waits on a pipe that only this process holds
/// open: when we are gone the pipe closes, and the shell removes `dir`. It has its own process group, so Ctrl-C does not
/// stop it, and tries a few times, as a program a test started may still be writing. Not on Windows, which has no `sh`.
#[cfg(test)]
fn remove_when_we_end(dir: &Path) -> Option<std::process::Child> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let script = r#"read -r _; for _ in 1 2 3 4 5; do rm -rf -- "$1" && exit; sleep 1; done"#;
        let child = Command::new("sh").args(["-c", script, "sh"]).arg(dir).current_dir("/").process_group(0).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        Some(child.unwrap())
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        None
    }
}

/// The most one text file of a project, library or import may hold.
pub const MAX_TEXT: u64 = 16 << 20;

/// `read_to_string` for a file someone else may have written: only a regular file, and at most `limit` bytes, so a
/// huge file (or `/dev/zero` behind a link, or a pipe that never ends) is an error instead of all the memory.
pub fn read_text_within(path: &Path, limit: u64) -> std::io::Result<String> {
    use std::io::Read;
    if !std::fs::metadata(path)?.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(std::io::Error::other(format!("the file is larger than the {} MB Graphelier reads", limit >> 20)));
    }
    String::from_utf8(bytes).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "stream did not contain valid UTF-8"))
}

pub fn read_text(path: &Path) -> std::io::Result<String> {
    read_text_within(path, MAX_TEXT)
}

/// Check that `path` (which may not exist yet) lies inside `root` once every link on the way is resolved. The part of
/// `path` below `root` is walked one name at a time; the first part that does not exist ends the walk (nothing past
/// it can be a link). Returns an error naming the path otherwise.
pub fn contained(root: &Path, path: &Path) -> std::io::Result<()> {
    let real_root = match root.canonicalize() {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()), // nothing there yet: no link either
        Err(e) => return Err(e),
    };
    let rel = path.strip_prefix(root).map_err(|_| std::io::Error::other(format!("{} is not inside {}", path.display(), root.display())))?;
    let mut cur = real_root.clone();
    for c in rel.components() {
        match c {
            Component::Normal(n) => cur.push(n),
            _ => return Err(std::io::Error::other(format!("{} is not a plain path inside the folder", path.display()))),
        }
        if std::fs::symlink_metadata(&cur).is_err() {
            return Ok(());
        }
        let real = cur.canonicalize()?;
        if !real.starts_with(&real_root) {
            return Err(std::io::Error::other(format!("{} leads outside the folder", path.display())));
        }
        cur = real;
    }
    Ok(())
}

/// Create the folders of `path`'s parent inside `root`, refusing a link that leads outside.
pub fn create_parents_in(root: &Path, path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        contained(root, parent)?;
        std::fs::create_dir_all(parent)?;
    }
    Ok(())
}

/// Remove the file `path` inside `root` (never through a link that leads out) and then every folder above it that
/// became empty, up to but not including `root`. Returns whether the file was removed.
pub fn remove_in(root: &Path, path: &Path) -> bool {
    if path.parent().is_none_or(|p| contained(root, p).is_err()) {
        return false;
    }
    if std::fs::remove_file(path).is_err() {
        return false;
    }
    let mut parent: Option<PathBuf> = path.parent().map(Path::to_path_buf);
    while let Some(p) = parent.filter(|p| p != root && p.starts_with(root)) {
        if std::fs::remove_dir(&p).is_err() {
            break; // not empty
        }
        parent = p.parent().map(Path::to_path_buf);
    }
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_file_over_the_limit_or_not_a_file_is_refused() {
        let dir = super::test_dir().join("limit");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("f");
        std::fs::write(&p, "12345").unwrap();
        assert_eq!(super::read_text_within(&p, 5).unwrap(), "12345");
        assert!(super::read_text_within(&p, 4).unwrap_err().to_string().contains("larger"));
        assert!(super::read_text(&dir).is_err());
        #[cfg(unix)]
        assert!(super::read_text(std::path::Path::new("/dev/zero")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_runtime_folder_is_private_and_replaced_when_it_is_tampered_with() {
        use std::os::unix::fs::PermissionsExt;
        let first = super::runtime_dir().unwrap();
        assert_eq!(std::fs::metadata(&first).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(super::identity(&first).is_some());
        // a folder others can write to, or a link, is not accepted as ours
        let base = super::test_dir().join("identity");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(super::identity(&base).is_none());
        let link = base.join("link");
        std::os::unix::fs::symlink(&first, &link).unwrap();
        assert!(super::identity(&link).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_folder_of_the_tests_is_removed_when_the_test_process_ends() {
        let d = dir("ended");
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        std::fs::write(d.join("a/b/f"), "x").unwrap();
        let mut guard = remove_when_we_end(&d).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(d.join("a/b/f").is_file(), "not while we run");
        drop(guard.stdin.take()); // what the system does when a process ends
        assert!(guard.wait().unwrap().success());
        assert!(!d.exists());
    }

    fn dir(what: &str) -> PathBuf {
        let d = test_dir().join(format!("safefs-{what}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(unix)]
    #[test]
    fn a_link_planted_at_the_old_temp_name_or_at_the_target_is_not_written_through() {
        let d = dir("atomic");
        let victim = d.join("victim.txt");
        std::fs::write(&victim, "mine").unwrap();
        std::os::unix::fs::symlink(&victim, d.join(".a.txt.graphelier-tmp")).unwrap();
        std::os::unix::fs::symlink(&victim, d.join("a.txt")).unwrap();
        write_atomic(&d.join("a.txt"), b"new", None).unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "new");
        assert!(write_new(&d.join(".a.txt.graphelier-tmp"), b"x", None).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_link_that_leaves_the_root_is_refused_and_one_that_stays_is_fine() {
        let d = dir("contained");
        let (root, out) = (d.join("root"), d.join("out"));
        std::fs::create_dir_all(root.join("real")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::os::unix::fs::symlink(&out, root.join("tools")).unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("inside")).unwrap();
        assert!(create_parents_in(&root, &root.join("tools/x.py")).is_err());
        assert!(create_parents_in(&root, &root.join("inside/x.py")).is_ok());
        std::fs::write(out.join("keep.py"), "k").unwrap();
        assert!(!remove_in(&root, &root.join("tools/keep.py")));
        assert!(out.join("keep.py").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn private_files_and_folders_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("private");
        let p = d.join("a/b");
        private_dir(&p).unwrap();
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o700);
        write_atomic(&p.join("f"), b"x", Some(0o600)).unwrap();
        assert_eq!(std::fs::metadata(p.join("f")).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&d);
    }
}
