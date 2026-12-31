"""Validate paired raw benchmark TSVs and summarize without exposing content or paths."""
import csv
import math
import re
import sys
from collections import Counter, defaultdict
from itertools import product


def require(value, reason):
    if not value:
        raise ValueError(reason)


def percentile(values, p):
    return sorted(values)[math.ceil(p * len(values) / 100) - 1]


def report(files):
    require(len(files) >= 2, "provide raw P1 and P2 TSV files")
    shapes = {}
    counts = Counter()
    results = defaultdict(list)
    fallback = set()
    for file in files:
        seen = set()
        with open(file, encoding="utf-8-sig", newline="") as stream:
            for row in csv.DictReader(stream, delimiter="\t"):
                build, mode = row["preview"], row["mode"]
                first, last = row["first"], row["last"]
                clip, tail = row["last_clip_ms"], row["tail_ms"]
                key = (first, last, clip, tail)
                require(build in {"p1", "p2"} and mode in {"manual", "auto"}, "unexpected build or mode")
                require(first in {"ru", "en"} and last in {"ru", "en"}, "unexpected language")
                require(clip in {"800", "1500", "full"} and tail in {"0", "400", "1500"}, "unexpected case")
                require(mode == "manual" or build == "p2", "Auto requires P2")
                require(first == last or mode == "auto", "manual switch is not a paired case")
                if mode == "auto":
                    fallback.add(row["fallback"])
                require((build, mode, key, row["run"]) not in seen, "duplicate case in one file")
                seen.add((build, mode, key, row["run"]))
                n, end = int(row["frames"]), int(row["last_frames"])
                checksum = row["pcm_sha256"]
                require(n > 0 and end == (n - 1) % 800 + 1, "wrong final packet size")
                require(re.fullmatch("[0-9a-f]{64}", checksum), "invalid fingerprint")
                require(shapes.setdefault(key, (n, checksum)) == (n, checksum), "different PCM in paired tests")
                times = {k: float(v) for k, v in row.items() if k.endswith("_ms") and k != "last_clip_ms"}
                require(all(math.isfinite(t) and t >= 0 for t in times.values()), "invalid timing")
                total = times["wait_ms"] + times["last_push_ms"] + times["finish_ms"]
                require(abs(total - times["release_ms"]) <= 0.000003, "invalid queue total")
                counts[build, mode, key] += 1
                kind = mode if first == last else "switch"
                for length, pause in [("all", "all"), ("all", tail), (clip, tail)]:
                    results[build, kind, length, pause].append(row)
    require(len(fallback) <= 1 and fallback <= {"ru", "en"}, "inconsistent fallback languages")
    for build, mode in [("p1", "manual"), ("p2", "manual"), ("p2", "auto")]:
        if mode == "auto" and not fallback:
            continue
        expected = [
            counts[build, mode, (a, b, clip, tail)]
            for a, b, clip, tail in product(("ru", "en"), ("ru", "en"), ("800", "1500", "full"), ("0", "400", "1500"))
            if mode == "auto" or a == b
        ]
        require(len(set(expected)) == 1 and min(expected) > 0, "missing or unbalanced cases")
    # The switch case starts with a full utterance in the other language.
    for (a, b, clip, tail), (frames, _) in shapes.items():
        lead = 0 if a == b else shapes[a, a, "full", "0"][0]
        ending = shapes[b, b, "full", "0"][0] if clip == "full" else int(clip) * 16
        require(frames == lead + ending + int(tail) * 16, "input duration mismatch")
    print("preview\tmode\tclip_ms\ttail_ms\tn\tfinish_p50_ms\tfinish_p95_ms\trelease_p50_ms\trelease_p95_ms\trelease_max_ms\twait_max_ms\tgt_750\tempty\tlang_match")
    for (build, mode, length, tail), rows in results.items():
        finish = [float(r["finish_ms"]) for r in rows]
        release = [float(r["release_ms"]) for r in rows]
        wait = [float(r["wait_ms"]) for r in rows]
        timings = [percentile(finish, 50), percentile(finish, 95), percentile(release, 50),
                   percentile(release, 95), max(release), max(wait)]
        print(build, mode, length, tail, len(rows), *(f"{t:.3f}" for t in timings),
              sum(t > 750 for t in release), sum(int(r["chars"]) == 0 for r in rows),
              sum(r["final_lang"] == r["last"] for r in rows), sep="\t")


if __name__ == "__main__":
    try:
        report(sys.argv[1:])
    except (OSError, ValueError, KeyError, TypeError, csv.Error):
        sys.exit("Invalid paired benchmark input. Check TSV format, PCM fingerprints and case coverage.")
