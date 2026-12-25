"""Parent side of the workers: time and memory limits, crashes and restarts."""

import contextlib
import json
import os
import queue
import signal
import subprocess
import sys
import tempfile
import threading
import time
from collections.abc import Callable, Iterable
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
STARTUP_SECONDS = 180
TASKS_PER_WORKER = 400


def _windows_rss() -> Callable[[int], int]:
    import ctypes
    from ctypes import wintypes

    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [
            (name, ctypes.c_size_t)
            for name in ("peak", "rss", "a", "b", "c", "d", "pagefile", "peak_pagefile")
        ]

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.restype = wintypes.HANDLE
    kernel.K32GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD]
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]

    def private_bytes(pid: int) -> int:
        handle = kernel.OpenProcess(0x1000 | 0x0010, False, pid)
        if not handle:
            return 0
        try:
            counters = Counters(cb=ctypes.sizeof(Counters))
            kernel.K32GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb)
            return counters.pagefile
        finally:
            kernel.CloseHandle(handle)

    return private_bytes


def _linux_rss(pid: int) -> int:
    try:
        fields = Path(f"/proc/{pid}/statm").read_text().split()
    except OSError:
        return 0
    return int(fields[1]) * os.sysconf("SC_PAGE_SIZE")


memory_used = _windows_rss() if sys.platform == "win32" else _linux_rss


class Worker:
    """One child process, started on first use and after every kill or crash."""

    def __init__(self, implementation: str, extra_path: list[str], memory: int) -> None:
        self._command = [sys.executable, "-P", "-s", str(HERE / "worker.py"), implementation]
        self._command += extra_path
        self._memory = memory
        self._process: subprocess.Popen[bytes] | None = None
        self._tasks = 0

    def _start(self) -> None:
        """A busy machine can fail to start a process that would run fine a little later."""
        for pause in (10, 30, 90, None):
            problem = self._try_start()
            if problem is None:
                return
            self.stop()
            if pause is None:
                raise RuntimeError(f"worker did not start: {problem}")
            time.sleep(pause)

    def _try_start(self) -> str | None:
        self._stderr = tempfile.TemporaryFile()  # noqa: SIM115 - lives as long as the child
        environment = {**os.environ, "PYTHONDONTWRITEBYTECODE": "1", "OMP_NUM_THREADS": "1"}
        self._process = subprocess.Popen(
            self._command,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=self._stderr,
            cwd=HERE,
            env=environment,
        )
        self._answers: queue.SimpleQueue[bytes] = queue.SimpleQueue()
        self._tasks = 0
        # The venv launcher on Windows is a parent of the real interpreter: ask for its pid.
        self._pid = self._process.pid
        threading.Thread(
            target=self._read, args=(self._process.stdout, self._answers), daemon=True
        ).start()
        hello = self._wait(STARTUP_SECONDS)
        if "pid" not in hello:
            return f"{hello} {self._tail(3000)}"
        self._pid = hello["pid"]
        return None

    @staticmethod
    def _read(stream: Any, answers: "queue.SimpleQueue[bytes]") -> None:
        for line in stream:
            answers.put(line)
        answers.put(b"")

    def _tail(self, size: int) -> str:
        with contextlib.suppress(OSError, ValueError):
            end = self._stderr.seek(0, os.SEEK_END)
            self._stderr.seek(max(0, end - size))
            return self._stderr.read().decode("utf-8", "replace").strip()
        return ""

    def _wait(self, seconds: float) -> dict[str, Any]:
        step = 0.25
        for _ in range(int(seconds / step) + 1):
            try:
                line = self._answers.get(timeout=step)
            except queue.Empty:
                if memory_used(self._pid) > self._memory:
                    return {"failure": "memory"}
                continue
            if line:
                return json.loads(line)
            assert self._process is not None
            return {"failure": "crash", "code": self._process.wait(10)}
        return {"failure": "timeout"}

    def ask(self, seconds: float, **request: Any) -> dict[str, Any]:
        """The worker's answer, or {"failure": "timeout" | "memory" | "crash" | ...}."""
        if self._tasks >= TASKS_PER_WORKER:
            self.stop()
        if self._process is None:
            self._start()
        assert self._process is not None and self._process.stdin is not None
        self._tasks += 1
        try:
            self._process.stdin.write(json.dumps(request).encode() + b"\n")
            self._process.stdin.flush()
        except OSError:
            answer: dict[str, Any] = {"failure": "crash", "code": self._process.poll()}
        else:
            answer = self._wait(seconds)
        if answer.get("failure") in ("timeout", "memory", "crash"):
            if answer["failure"] == "crash":
                answer["stderr"] = self._tail(1500)
            self.stop()
        return answer

    def stop(self) -> None:
        if self._process is None:
            return
        with contextlib.suppress(OSError):
            os.kill(self._pid, signal.SIGTERM)
        with contextlib.suppress(OSError):
            self._process.kill()
        self._process.wait()
        for stream in (self._process.stdin, self._process.stdout, self._stderr):
            with contextlib.suppress(OSError):
                stream.close()  # type: ignore[union-attr]
        self._process = None


def run_parallel(jobs: int, items: Iterable[Any], make_job: Callable[[], Any]) -> None:
    """Each thread gets its own job object from make_job; it is called per item, then closed."""
    pending: queue.SimpleQueue[Any] = queue.SimpleQueue()
    for item in items:
        pending.put(item)
    errors: list[BaseException] = []

    def loop() -> None:
        job = make_job()
        try:
            while not errors:
                try:
                    item = pending.get_nowait()
                except queue.Empty:
                    return
                job(item)
        except BaseException as e:  # noqa: BLE001 - reraised in the caller's thread
            errors.append(e)
        finally:
            job.close()

    threads = [threading.Thread(target=loop, daemon=True) for _ in range(jobs)]
    for thread in threads:
        thread.start()
    for thread in threads:
        while thread.is_alive():
            thread.join(0.5)
    if errors:
        raise errors[0]
