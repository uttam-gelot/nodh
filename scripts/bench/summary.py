"""Turn a scripts/bench/run.sh results.csv into Markdown tables, one per workload.

Usage: python3 -I summary.py RESULTS_CSV

Each cell is the median wall-clock seconds over the repetitions, the same figure as the
README Speed table. A phase where any repetition exited non-zero shows "failed".

Each workload gets two tables. Tools that wait for the drive after each file (nodh in
safe mode, rsync --fsync) pay a cost the others do not, so they are compared only with
each other.
"""
import csv
import statistics
import sys
from collections import defaultdict

WAITS_PER_FILE = {"nodhs", "rsyncf"}
GROUPS = [
    ("no wait per file", lambda tool: tool not in WAITS_PER_FILE),
    ("each file waits for the drive", lambda tool: tool in WAITS_PER_FILE),
]
PHASES = [("first", "First copy"), ("nochange", "No change"), ("change1pct", "1% changed")]


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    times = defaultdict(list)
    failed = set()
    order = {}
    with open(sys.argv[1], newline="") as f:
        for row in csv.DictReader(f):
            key = (row["workload"], row["tool"], row["phase"])
            order.setdefault(row["workload"], {}).setdefault(row["tool"], None)
            if row["exit"] != "0":
                failed.add(key)
            else:
                times[key].append(float(row["real_s"]))

    for workload, all_tools in order.items():
        for group, member in GROUPS:
            tools = [tool for tool in all_tools if member(tool)]
            if tools:
                print_table(f"{workload}, {group}", workload, tools, times, failed)


def print_table(title, workload, tools, times, failed):
    print(f"### {title}\n")
    print("| Tool | " + " | ".join(name for _, name in PHASES) + " |")
    print("|---|" + "---:|" * len(PHASES))
    for tool in tools:
        cells = []
        for phase, _ in PHASES:
            key = (workload, tool, phase)
            if key in failed:
                cells.append("failed")
            elif times[key]:
                cells.append(f"{statistics.median(times[key]):.2f}")
            else:
                cells.append("—")
        print(f"| `{tool}` | " + " | ".join(cells) + " |")
    print()

main()
