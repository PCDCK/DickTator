"""Public Google FLEURS test recordings, CC BY 4.0, original audio and text unchanged.
https://huggingface.co/datasets/google/fleurs
https://creativecommons.org/licenses/by/4.0/
Printed results are aggregate scores. No names, transcripts or audio are uploaded.
"""

import hashlib
import re
import statistics
import subprocess
import tarfile
from collections import Counter
from pathlib import PurePosixPath

REVISION = "70bb2e84b976b7e960aa89f1c648e09c59f894dd"
FILES = {
    "ru": (
        "ru_ru",
        775,
        "cd54f261220f49afbb4c128633a737eca4a22f6c0a8233d3cc891478d06676e6",
        "8a0d6a0d23c3421f50c575bcf65d875cd19dadae2f7cabb415024f81b65178b1",
    ),
    "en": (
        "en_us",
        647,
        "74c046239374deeb60fa63f258f907388093a32bcaa3140965f70ef05c79f7ca",
        "d9c2e37b41aacd41bc283554a0a82b5476b36887049774ecb2819dcaaa55a356",
    ),
}


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(2**20), b""):
            h.update(block)
    return h.hexdigest()


def fetch(dst, resource, sha):
    if not dst.exists():
        url = f"https://huggingface.co/datasets/google/fleurs/resolve/{REVISION}/data/{resource}"
        subprocess.run(
            [
                "curl.exe",
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--retry",
                "3",
                "--retry-all-errors",
                "--connect-timeout",
                "20",
                "--max-time",
                "480",
                "--output",
                str(dst),
                url,
            ],
            check=True,
        )
    if digest(dst) != sha:
        raise ValueError("Dataset content mismatch")


def load(root, lang):
    locale, count, table_sha, archive_sha = FILES[lang]
    root.mkdir(exist_ok=True, parents=True)
    table, archive = root / "rows.tsv", root / "clips.tar.gz"
    fetch(table, f"{locale}/test.tsv", table_sha)
    fetch(archive, f"{locale}/audio/test.tar.gz", archive_sha)
    rows = [
        line.split("\t")
        for line in table.read_text(encoding="utf8").splitlines()
        if line
    ]
    names = {row[1]: i for i, row in enumerate(rows)}
    if len(names) != count or len(rows) != count:
        raise ValueError("Unexpected clip count")
    seen = set()
    with tarfile.open(archive, "r:gz") as data:
        for item in data:
            name = PurePosixPath(item.name).name
            if not item.isfile() or name not in names:
                continue
            if name in seen or not 44 < item.size < 10_000_000:
                raise ValueError("Unexpected recording")
            buf = data.extractfile(item).read()
            if len(buf) != item.size or buf[:4] != b"RIFF" or buf[8:12] != b"WAVE":
                raise ValueError("Unexpected audio")
            (root / f"voice-{lang}-{names[name]:04}.wav").write_bytes(buf)
            seen.add(name)
    if len(seen) != count:
        raise ValueError("Incomplete archive")
    print("Verified", lang, count, "recordings")
    return rows


def tokens(text):
    return re.findall(r"[^\W_]+", text.lower().replace("ё", "е"))


def edits(a, b):
    row = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        current = [i]
        for j, y in enumerate(b, 1):
            current.append(min(row[j] + 1, current[-1] + 1, row[j - 1] + (x != y)))
        row = current
    return row[-1]


class Score:
    def __init__(self, other):
        self.refs = {}
        for row in other:
            if self.refs.setdefault(row[0], row[2]) != row[2]:
                raise ValueError("Conflicting prompts")
        self.n = self.missing = self.blank = self.paired = 0
        self.words = self.chars = self.we = self.ce = 0
        self.prompts = set()
        self.order = [[0, 0, 0] for _ in range(6)]

    def add(self, row, original, translated):
        self.n += 1
        a, b = tokens(row[3]), tokens(original)
        self.blank += int(not b)
        self.missing += int(not translated.strip())
        self.words += len(a)
        self.we += edits(a, b)
        a, b = "".join(a), "".join(b)
        self.chars += len(a)
        self.ce += edits(a, b)
        if row[0] not in self.refs:
            return
        self.prompts.add(row[0])
        self.paired += 1
        a = "".join(self.refs[row[0]].split())
        b = "".join(translated.split())
        for n, entry in enumerate(self.order, 1):
            ref = Counter(a[k : k + n] for k in range(len(a) - n + 1))
            hyp = Counter(b[k : k + n] for k in range(len(b) - n + 1))
            entry[0] += sum(ref.values())
            entry[1] += sum(hyp.values())
            entry[2] += sum((ref & hyp).values())

    def summary(self):
        p = statistics.mean(c / h if h else 0 for r, h, c in self.order)
        r = statistics.mean(c / r if r else 0 for r, h, c in self.order)
        return {
            "clips": self.n,
            "words": self.words,
            "characters": self.chars,
            "word_errors": self.we,
            "character_errors": self.ce,
            "wer": round(100 * self.we / self.words, 4),
            "cer": round(100 * self.ce / self.chars, 4),
            "paired": self.paired,
            "prompts": len(self.prompts),
            "chrf2": round((500 * p * r / (4 * p + r)) if p and r else 0, 4),
            "empty_transcripts": self.blank,
            "empty_translations": self.missing,
        }
