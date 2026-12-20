import contextlib


@contextlib.contextmanager
def locked(folder):
    """An exclusive lock on a folder, for parallel tool calls (they run in threads). Edits lock the folder rather than the
    file, which is replaced on every write; queries lock the index folder. Without fcntl (Windows) there is no lock."""
    fd = None
    try:
        import fcntl
        fd = os.open(folder, os.O_RDONLY)
        fcntl.flock(fd, fcntl.LOCK_EX)
    except (ImportError, OSError):
        pass
    try:
        yield
    finally:
        if fd is not None:
            os.close(fd)  # closing releases the lock
