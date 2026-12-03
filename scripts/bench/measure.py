"""Run one command and report its cost, for scripts/bench/run.sh.

Usage: python3 -I measure.py STDOUT_FILE STDERR_FILE -- CMD [ARGS...]

Prints one line: "real_s user_s sys_s rss_mb exit". The times and the peak memory are
for the command's own process, the same numbers BSD `/usr/bin/time -l` reports.
BSD time does not exist on Linux or Windows, so the benchmark uses this script on every
OS and the numbers stay comparable.
"""
import ctypes
import os
import subprocess
import sys
import time


def run_unix(cmd, out, err):
    start = time.perf_counter()
    proc = subprocess.Popen(cmd, stdout=out, stderr=err)
    _, status, usage = os.wait4(proc.pid, 0)
    real = time.perf_counter() - start
    proc.returncode = os.waitstatus_to_exitcode(status)
    # ru_maxrss is in bytes on macOS and in KiB on Linux.
    rss = usage.ru_maxrss / (1 << 20 if sys.platform == "darwin" else 1 << 10)
    return real, usage.ru_utime, usage.ru_stime, rss, proc.returncode


class FileTime(ctypes.Structure):
    _fields_ = [("low", ctypes.c_uint32), ("high", ctypes.c_uint32)]

    def seconds(self):
        return ((self.high << 32) | self.low) / 1e7  # 100 ns units


class MemoryCounters(ctypes.Structure):
    _fields_ = [
        ("cb", ctypes.c_uint32),
        ("page_fault_count", ctypes.c_uint32),
        ("peak_working_set_size", ctypes.c_size_t),
        ("working_set_size", ctypes.c_size_t),
        ("quota_peak_paged_pool_usage", ctypes.c_size_t),
        ("quota_paged_pool_usage", ctypes.c_size_t),
        ("quota_peak_non_paged_pool_usage", ctypes.c_size_t),
        ("quota_non_paged_pool_usage", ctypes.c_size_t),
        ("pagefile_usage", ctypes.c_size_t),
        ("peak_pagefile_usage", ctypes.c_size_t),
    ]


def run_windows(cmd, out, err):
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    start = time.perf_counter()
    proc = subprocess.Popen(cmd, stdout=out, stderr=err)
    proc.wait()
    real = time.perf_counter() - start
    # Popen keeps the process handle open until the object is collected, so the
    # exited process can still be queried.
    handle = ctypes.c_void_p(int(proc._handle))
    created, exited, kernel, user = FileTime(), FileTime(), FileTime(), FileTime()
    if not kernel32.GetProcessTimes(
        handle, ctypes.byref(created), ctypes.byref(exited), ctypes.byref(kernel), ctypes.byref(user)
    ):
        raise ctypes.WinError(ctypes.get_last_error())
    mem = MemoryCounters(cb=ctypes.sizeof(MemoryCounters))
    if not kernel32.K32GetProcessMemoryInfo(handle, ctypes.byref(mem), mem.cb):
        raise ctypes.WinError(ctypes.get_last_error())
    return real, user.seconds(), kernel.seconds(), mem.peak_working_set_size / (1 << 20), proc.returncode


def main():
    if len(sys.argv) < 5 or sys.argv[3] != "--":
        sys.exit(__doc__)
    cmd = sys.argv[4:]
    with open(sys.argv[1], "wb") as out, open(sys.argv[2], "wb") as err:
        run = run_windows if os.name == "nt" else run_unix
        real, user, sys_s, rss, code = run(cmd, out, err)
    print(f"{real:.2f} {user:.2f} {sys_s:.2f} {rss:.1f} {code}")


main()
