"""Make the source trees for scripts/bench/run.sh.

Usage: python3 -I gen.py ROOT WORKLOAD [FILES]

WORKLOAD is one of:
  small  FILES files of 1-16 KiB in 100-file directories (default 50000, about 435 MB)
  large  4 files of 1 GiB
The content is random, so no tool can compress or deduplicate it.
"""
import os
import random
import sys


def write(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)


def small(root, files):
    rnd = random.Random(42)
    for i in range(files):
        path = f"{root}/small/d{i // 1000:02d}/s{(i // 100) % 10}/f{i}.bin"
        write(path, os.urandom(rnd.randint(1024, 16384)))


def large(root):
    chunk = os.urandom(8 << 20)
    for i in range(4):
        path = f"{root}/large/big{i}.bin"
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as f:
            for _ in range(128):
                # The last byte differs per file, so two files never share a chunk.
                f.write(chunk[:-1] + bytes([i]))


def main():
    if len(sys.argv) < 3 or sys.argv[2] not in ("small", "large"):
        sys.exit(__doc__)
    root, workload = sys.argv[1], sys.argv[2]
    if workload == "small":
        small(root, int(sys.argv[3]) if len(sys.argv) > 3 else 50_000)
    else:
        large(root)


main()
