import argparse
import os
import re
import statistics
import subprocess
import sys
import tempfile
from dataclasses import dataclass

POSITIONS = [
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "r2q1rk1/pp2bppp/2np1n2/2p1p3/2P1P3/2NP1N1P/PP2BPP1/R1BQ1RK1 w - - 0 10",
    "r1bq1rk1/pp1n1ppp/2pbpn2/3p4/3P4/2NBPN2/PPQ2PPP/R1B2RK1 w - - 0 9",
    "2r2rk1/pp1b1pp1/2n1pn1p/q1bp4/3P4/2NBPN2/PPQ2PPP/2RR2K1 w - - 0 12",
    "r3k2r/pppq1ppp/2npbn2/4p3/2B1P3/2NP1N2/PPP2PPP/R1BQ1RK1 w kq - 2 9",
    "8/2r2pk1/3p1np1/1p1Pp2p/1P2P2P/2R3P1/5PK1/8 w - - 0 35",
    "8/5pk1/1p4p1/1P1r3p/p2P1P1P/P3R1P1/5K2/8 w - - 0 45",
    "8/2k5/1p3pp1/pPp1p3/P1P1P3/2K3P1/5P2/8 w - - 0 45",
    "4rrk1/pp1b1pbp/q2p2p1/P2P4/1BRp4/3P2PP/1P3PBK/3Q1R2 w - - 5 21",
]
COUNTERS = ["instructions", "cycles"]


@dataclass(frozen=True)
class Run:
    lines: list
    nodes: int
    seconds: float
    counters: dict


def searched(output):
    lines = []
    nodes = 0
    for line in output.splitlines():
        if line.startswith("info depth"):
            lines.append(re.sub(r" nps \d+", "", line))
        elif line.startswith("bestmove"):
            nodes += int(re.search(r" nodes (\d+)", lines[-1]).group(1))
            lines.append(line)
    return lines, nodes


def run(command, positions, depth, options, core):
    script = "".join(f"setoption name {option}\n" for option in options)
    for fen in positions:
        script += f"ucinewgame\nposition fen {fen}\ngo depth {depth}\n"
    with tempfile.NamedTemporaryFile("r") as counts:
        events = ",".join(f"{name}:u" for name in COUNTERS)
        perf = ["perf", "stat", "-x", ",", "-e", events, "-o", counts.name, "--"]
        before = os.times()
        output = subprocess.run(
            [*perf, *command],
            input=script + "quit\n",
            text=True,
            check=True,
            capture_output=True,
            preexec_fn=lambda: core is None or os.sched_setaffinity(0, {core}),
        ).stdout
        after = os.times()
        counters = {}
        for line in counts.read().splitlines():
            fields = line.split(",")
            for name in COUNTERS:
                if len(fields) > 2 and name in fields[2]:
                    counters[name] = int(fields[0])
    lines, nodes = searched(output)
    seconds = (
        after.children_user
        + after.children_system
        - before.children_user
        - before.children_system
    )
    return Run(lines=lines, nodes=nodes, seconds=seconds, counters=counters)


def show(label, runs):
    nodes = runs[0].nodes
    speeds = [r.nodes / r.seconds / 1000 for r in runs]
    print(
        f"{label}: {statistics.median(speeds):.0f} knps "
        f"({min(speeds):.0f} to {max(speeds):.0f}), "
        f"{nodes} nodes in {statistics.median(r.seconds for r in runs):.3f} s CPU"
    )
    for name in COUNTERS:
        per_node = [r.counters[name] / nodes for r in runs]
        print(
            f"  {name}/node: {statistics.median(per_node):.0f} "
            f"({min(per_node):.0f} to {max(per_node):.0f})"
        )


def main():
    parser = argparse.ArgumentParser(
        description="Check that two UCI engines search identical trees and compare their speed."
    )
    parser.add_argument("before", help="command line of the first engine")
    parser.add_argument("after", help="command line of the second engine")
    parser.add_argument("--depth", type=int, default=12, help="depth of each search")
    parser.add_argument("--pairs", type=int, default=5, help="runs of each engine")
    parser.add_argument("--epd", help="read the positions from this file")
    parser.add_argument("--limit", type=int, help="use only this many positions")
    parser.add_argument(
        "--option",
        action="append",
        default=[],
        help="set a UCI option in both engines, such as 'Hash value 64'",
    )
    parser.add_argument("--core", type=int, help="run the engines on this CPU thread")
    args = parser.parse_args()

    positions = POSITIONS
    if args.epd:
        with open(args.epd) as epd:
            positions = [" ".join(line.split()[:4]) + " 0 1" for line in epd]
    positions = positions[: args.limit]

    sides = [("before", args.before.split()), ("after", args.after.split())]
    runs = {"before": [], "after": []}
    for _ in range(args.pairs):
        for label, command in sides:
            result = run(command, positions, args.depth, args.option, args.core)
            runs[label].append(result)
            reference = runs["before"][0].lines
            if result.lines != reference:
                for a, b in zip(reference, result.lines):
                    if a != b:
                        sys.exit(f"The searches differ:\n  {a}\n  {b}")
                sys.exit("The searches differ in length.")
        sides.reverse()
    print(f"{len(positions)} positions at depth {args.depth} matched in every run.")
    show("before", runs["before"])
    show("after", runs["after"])
    for name in COUNTERS:
        before, after = (
            statistics.median(r.counters[name] for r in runs[label])
            for label in ("before", "after")
        )
        print(f"{name}: {before / after:.2f}x fewer after")
    before, after = (
        statistics.median(r.seconds for r in runs[label])
        for label in ("before", "after")
    )
    print(f"speed: {before / after:.2f}x")


if __name__ == "__main__":
    main()
