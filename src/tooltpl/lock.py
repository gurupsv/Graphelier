import contextlib
import sys
import threading


@contextlib.contextmanager
def locked(folder):
    """An exclusive lock on a folder, for parallel tool calls (they run in threads). Edits lock the folder rather than the
    file, which is replaced on every write; queries lock the index folder. Without fcntl (Windows) the calls of this process still take turns; another process is not held off."""
    fd = mutex = None
    try:
        import fcntl
        fd = os.open(folder, os.O_RDONLY)
        fcntl.flock(fd, fcntl.LOCK_EX)
    except ImportError:
        mutex = sys.__dict__.setdefault("_relay_locks", {}).setdefault(folder, threading.Lock())
        mutex.acquire()
    except OSError:
        pass
    try:
        yield
    finally:
        if mutex:
            mutex.release()
        if fd is not None:
            os.close(fd)  # closing releases the lock
