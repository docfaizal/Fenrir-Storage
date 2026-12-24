"""Progress and cooperative cancellation for one foreground transfer."""

import sys
import threading
from contextlib import contextmanager, suppress
from contextvars import ContextVar

_current = ContextVar("fenrir_job", default=None)


class Job:
    def __init__(self, notify):
        self.notify = notify
        self.cancelled = threading.Event()
        self.mutex = threading.Lock()
        self.interrupt = None

    def run(self, action):
        token = _current.set(self)
        try:
            check_cancelled()
            return action()
        finally:
            _current.reset(token)

    def cancel(self):
        with self.mutex:
            self.cancelled.set()
            if self.interrupt:
                with suppress(OSError):
                    self.interrupt()


def active_job():
    return _current.get()


def check_cancelled():
    job = active_job()
    if job and job.cancelled.is_set():
        raise KeyboardInterrupt


@contextmanager
def interruptible(action):
    job = active_job()
    if job is None:
        yield
        return
    with job.mutex:
        check_cancelled()
        job.interrupt = action
    try:
        yield
    finally:
        with job.mutex:
            job.interrupt = None
        check_cancelled()


@contextmanager
def finish_cleanup():
    token = _current.set(None)
    try:
        yield
    finally:
        _current.reset(token)


def report(message, *, error=False):
    job = active_job()
    if job:
        job.notify("message", message)
    else:
        print(message, file=sys.stderr if error else sys.stdout, flush=True)
