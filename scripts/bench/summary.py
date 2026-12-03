"""Turn a scripts/bench/run.sh results.csv into Markdown tables, one per workload.

Usage: python3 -I summary.py RESULTS_CSV

Each cell is the median wall-clock seconds over the repetitions, the same figure as the
README Speed table. A phase where any repetition exited non-zero shows "failed".
"""
import csv
import statistics
import sys
from collections import defaultdict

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

    for workload, tools in order.items():
        print(f"### {workload}\n")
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
