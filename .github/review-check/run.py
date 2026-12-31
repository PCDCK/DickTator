"""Compare UI dispatch only. Isolated windows-2025, no microphone or injected OS input."""
import csv
import json
import math
import os
from pathlib import Path
import statistics
import subprocess

STEPS = {1: "listening", 2: "language", 3: "draft", 4: "release", 5: "result"}
EXPECTED = (1, 2, 3, 3, 3, 2, 3, 3, 3, 2, 3, 3, 2, 3, 3, 4, 5)
ORDER = [("baseline", "en"), ("candidate", "en"), ("candidate", "ru"), ("baseline", "ru")]


def parse(folder, variant, locale):
    lines = (folder / "hud.txt").read_text(encoding="ascii").splitlines()
    if len(lines) != 6:
        raise RuntimeError(f"{variant}-{locale}: expected six complete gestures")
    for i, line in enumerate(lines):
        wall, ui, process, polls, *events = line.split()
        series = [tuple(map(int, item.split(":"))) for item in events]
        if tuple(stage for stage, _ in series) != EXPECTED:
            raise RuntimeError(f"{variant}-{locale}, gesture {i}: reordered or missing updates")
        yield dict(variant=variant, language=locale, gesture=i, wall_us=int(wall),
                   ui_us=int(ui), process_us=int(process), checks=int(polls), events=series)


def percentiles(us):
    values = sorted(v / 1000 for v in us)
    return dict(count=len(values), p50_ms=round(statistics.median(values), 3),
                p95_ms=round(values[math.ceil(len(values)*.95)-1], 3), max_ms=max(values))


def summarize(runs):
    events = [e for row in runs for e in row["events"]]
    out = {name: percentiles([us for s, us in events if s == step]) for step, name in STEPS.items()}
    out["preview"] = percentiles([us for stage, us in events if stage in (2, 3)])
    out["all"] = percentiles([us for _, us in events])
    wall = sum(row["wall_us"] for row in runs)
    out["active_s"] = round(wall / 1e6, 6)
    out["checks_per_s"] = round(sum(row["checks"] for row in runs) * 1e6 / wall, 3)
    for key in ("ui", "process"):
        cost = sum(r[key+"_us"] for r in runs)
        out[key+"_cpu_ms"] = cost / 1000
        out[key+"_cpu_pct_one_core"] = round(cost * 100 / wall, 4)
    return out


def report(root, output):
    rows = [r for variant, lang in ORDER for r in parse(root / (variant+"-"+lang), variant, lang)]
    out = {}
    for version in ("baseline", "candidate"):
        group = [row for row in rows if row["variant"] == version]
        out[version] = summarize(group)
        out[version+"_warm"] = summarize([r for r in group if r["gesture"]])
    output.mkdir()
    (output / "summary.json").write_text(json.dumps(out, indent=2)+"\n", encoding="ascii")
    with (output / "events.csv").open("w", encoding="ascii", newline="") as f:
        writer = csv.writer(f)
        fields = ["variant", "language", "gesture", "wall_us", "ui_us", "process_us", "checks"]
        writer.writerow([*fields, "event", "dispatch_us"])
        for row in rows:
            for stage, us in row["events"]:
                writer.writerow([*(row[field] for field in fields), STEPS[stage], us])
    print("Every RU/EN gesture matched the required 17 transitions and final language badge.")
    for version, metrics in out.items():
        print(version, "preview", metrics["preview"], "result", metrics["result"],
              "UI CPU %", metrics["ui_cpu_pct_one_core"], "process CPU %", metrics["process_cpu_pct_one_core"])


def main():
    if not (os.name == "nt" and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and os.environ.get("GITHUB_REPOSITORY") == "PCDCK/DickTator"
            and os.environ.get("GITHUB_ACTOR") == "PCDCK"
            and os.environ.get("GITHUB_REF") == "refs/heads/qa/studio-ui-0.5"):
        raise RuntimeError("Disposable hosted runner only")
    root = Path(os.environ["RUNNER_TEMP"]) / "dicktator-hud"
    for variant, lang in ORDER:
        folder = root / (variant + "-" + lang)
        folder.mkdir()
        print("Measuring", variant, lang)
        subprocess.run([root / (variant + ".exe")], cwd=folder,
                       env={**os.environ, "DICKTATOR_UI_LANGUAGE": lang}, check=True, timeout=70)
    report(root, Path("hud-results"))


if __name__ == "__main__":
    main()
