"""Two separate bilingual players for the hosted Windows capture check.
English is synthesized on the VM. Russian is public Google FLEURS test data.
https://huggingface.co/datasets/google/fleurs (CC BY 4.0)
https://creativecommons.org/licenses/by/4.0/
Resampled, peak-normalized and joined on this runner. No audio is uploaded.
"""
import array
import math
import struct
import wave
from fleurs_metrics import REVISION, edits, load, tokens


def english(path):
    with wave.open(str(path), "rb") as f:
        assert f.getnchannels() == 1 and f.getsampwidth() == 2
        samples = array.array("h", f.readframes(f.getnframes()))
        rate = f.getframerate()
    # A uniform time base for the speech fixture only. The real
    # Win32 players subsequently render through the OS audio stack.
    data = []
    for i in range((len(samples) - 1) * 16000 // rate):
        j, frac = divmod(i * rate, 16000)
        data.append(samples[j] + (samples[j + 1] - samples[j]) * frac / 16000)
    return data


def russian(path):
    raw = path.read_bytes()
    assert raw[:4] == b"RIFF" and raw[8:12] == b"WAVE"
    offset = 12
    chunks = {}
    while offset + 8 <= len(raw):
        label, size = struct.unpack_from("<4sI", raw, offset)
        offset += 8
        chunks[label] = raw[offset:offset + size]
        offset += size + (size % 2)
    assert struct.unpack_from("<HHIIHH", chunks[b"fmt "]) == (3, 1, 16000, 64000, 4, 32)
    return array.array("f", chunks[b"data"])


def pcm(values):
    peak = max(map(abs, values))
    assert math.isfinite(peak) and peak > 0
    # Keep the consonants, remove artificial lead/tail silence.
    left = next(j for j, v in enumerate(values) if abs(v) >= peak * .005)
    right = next(j for j, v in enumerate(reversed(values)) if abs(v) >= peak * .005)
    values = values[max(0, left - 512):len(values) - max(0, right - 512)]
    return array.array("h", (round(v * 18000 / peak) for v in values)).tobytes()


def prepare(folder):
    print("FLEURS CC BY 4.0 https://huggingface.co/datasets/google/fleurs/tree/" + REVISION)
    table = load(folder / "ru", "ru")
    refs = []
    for i, number in enumerate([18, 32]):
        refs.append(tokens(table[number][3]))
        path = folder / f"speech-{i}.wav"
        a = pcm(english(path))
        b = pcm(russian(folder / "ru" / f"voice-ru-{number:04}.wav"))
        if i:
            a, b = b, a
        with wave.open(str(path), "wb") as f:
            f.setparams((1, 2, 16000, 0, "NONE", "NONE"))
            f.writeframes(a + bytes(1600 * 2) + b)
        print("Player", i + 1, "first and second speech duration", len(a)//32, len(b)//32, "ms")
    return refs


def verify(cues, lane, refs):
    order = ["ru", "en"] if lane else ["en", "ru"]
    labels = [c["language"] for c in cues]
    labels = [s for i, s in enumerate(labels) if not i or s != labels[i - 1]]
    assert labels == order, (lane, labels, order)
    for lang in order:
        words = tokens(" ".join(c["original"] for c in cues if c["language"] == lang))
        translation = " ".join(c["translated"] for c in cues if c["language"] == lang).lower()
        assert words and translation.strip()
        if lang == "ru":
            assert any("a" <= x <= "z" for x in translation)
            errors = edits(refs[lane], words)
            print("Player", lane + 1, "Russian word errors", errors, "of", len(refs[lane]))
            assert errors <= 0.35 * len(refs[lane])
            assert errors < edits(refs[1 - lane], words)
        else:
            assert any("а" <= x <= "я" for x in translation)
            keywords = [{"hello", "weather", "recognition"}, {"london", "train", "message"}]
            assert keywords[lane].intersection(words) and not keywords[1 - lane].intersection(words)
    print("Player", lane + 1, "source and translation languages OK", labels)
