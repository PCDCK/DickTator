"""Offline evaluation of StudioSession with the Mac build's actual static library.
Run from the DickTator checkout after Scripts/prepare.sh. See README.md.
Uses preinstalled models and local WAVs. Prints aggregate counts and scores.
"""

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path
from time import monotonic

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "review-check"))
from fleurs_metrics import Score


def corpus(folder, limit):
    path = folder / "rows.tsv"
    if path.is_symlink() or not path.is_file():
        raise ValueError("Expected a regular rows.tsv")
    rows = []
    names = set()
    for line in path.read_text(encoding="utf8").splitlines():
        row = line.split("\t")
        if len(row) < 4 or not row[0].isdigit() or not row[3]:
            raise ValueError("Unexpected FLEURS row")
        name = row[1]
        if Path(name).name != name or not name.endswith(".wav") or name in names:
            raise ValueError("Expected unique WAV basenames")
        names.add(name)
        if len(rows) < limit:
            wav = folder / name
            if wav.is_symlink() or not wav.is_file():
                raise ValueError("Expected a regular WAV for each selected row")
        rows.append(row)
    if not rows:
        raise ValueError("No input")
    return rows


def evaluate(worker, resources, data, split, limit):
    languages = ("ru", "en")
    source = {lang: data / lang / split for lang in languages}
    rows = {lang: corpus(directory, limit) for lang, directory in source.items()}
    missing = 0
    with subprocess.Popen(
        [worker, resources],
        text=True,
        encoding="utf8",
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    ) as app:
        try:
            for lang, other in (languages, languages[::-1]):
                score = Score(rows[other])
                audio = cues = invalid = 0
                elapsed = 0.0
                for row in rows[lang][:limit]:
                    request = {"language": lang, "path": str(source[lang] / row[1])}
                    started = monotonic()
                    app.stdin.write(json.dumps(request) + "\n")
                    app.stdin.flush()
                    result = app.stdout.readline()
                    elapsed += monotonic() - started
                    if not result:
                        raise RuntimeError("No response from the Swift helper")
                    answer = json.loads(result)
                    audio += answer["durationMs"]
                    cues += answer["count"]
                    invalid += answer["invalid"]
                    score.add(row, answer["original"], answer["translation"])
                summary = score.summary()
                summary.update(
                    language=lang,
                    duration_ms=audio,
                    cues=cues,
                    invalid_cues=invalid,
                    processing_s=round(elapsed, 3),
                )
                print(json.dumps(summary, sort_keys=True), flush=True)
                missing += (
                    summary["empty_transcripts"]
                    + summary["empty_translations"]
                    + invalid
                )
            app.stdin.close()
            if app.wait(timeout=10) != 0:
                raise RuntimeError("The Swift helper did not exit cleanly")
        finally:
            if app.poll() is None:
                app.terminate()
    if missing:
        raise RuntimeError("Inspect the counts for empty results or invalid cues")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("data", type=Path, help="Root containing ru and en")
    parser.add_argument(
        "resources", type=Path, help="Contents/Resources from the matching app bundle"
    )
    parser.add_argument("split", choices=("dev", "test"))
    parser.add_argument(
        "--limit", type=int, default=sys.maxsize, help="Clips per language"
    )
    args = parser.parse_args()
    if sys.platform != "darwin" or args.limit < 1:
        parser.error("This test requires macOS and a positive limit")
    sources = Path("Sources/DickTator/Studio/StudioSession.swift")
    library = Path("Vendor/lib/libdicktator_core.a")
    if not sources.is_file() or not library.is_file():
        parser.error(
            "Start from the repository root after preparing the matching sources"
        )
    with tempfile.TemporaryDirectory() as folder:
        binary = Path(folder) / "MeasureClient"
        subprocess.run(
            [
                "swiftc",
                "-O",
                "-parse-as-library",
                "-I",
                "Sources/CTinyASR",
                library,
                Path(__file__).with_name("MeasureClient.swift"),
                sources,
                "-o",
                binary,
            ],
            check=True,
        )
        evaluate(
            binary,
            args.resources.resolve(),
            args.data.resolve(),
            args.split,
            args.limit,
        )


if __name__ == "__main__":
    main()
