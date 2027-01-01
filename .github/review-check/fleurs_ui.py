"""Evaluate a verified portable build with public Google FLEURS data on an empty GitHub runner."""

import ctypes as C
import json
import os
import re
import subprocess
import struct
import sys
import time
from ctypes import wintypes as W
from pathlib import Path

if not (
    os.name == "nt"
    and os.getenv("RUNNER_ENVIRONMENT") == "github-hosted"
    and os.getenv("GITHUB_REPOSITORY") == "PCDCK/DickTator"
    and os.getenv("GITHUB_ACTOR") == "PCDCK"
    and os.getenv("GITHUB_REF") == "refs/heads/qa/studio-ui-0.5"
):
    raise RuntimeError("Only for the disposable hosted runner")
sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)
user = C.WinDLL("user32", use_last_error=True)
Enum = C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)


def func(name, result, *args):
    f = getattr(user, name)
    f.argtypes = args
    f.restype = result
    return f


enum = func("EnumWindows", W.BOOL, Enum, W.LPARAM)
child = func("GetDlgItem", W.HWND, W.HWND, C.c_int)
visible = func("IsWindowVisible", W.BOOL, W.HWND)
enabled = func("IsWindowEnabled", W.BOOL, W.HWND)
owner = func("GetWindowThreadProcessId", W.DWORD, W.HWND, C.POINTER(W.DWORD))
send = func(
    "SendMessageTimeoutW",
    C.c_ssize_t,
    W.HWND,
    W.UINT,
    W.WPARAM,
    W.LPARAM,
    W.UINT,
    W.UINT,
    C.POINTER(C.c_ssize_t),
)
app = None
main = None


def owned(h):
    ident = W.DWORD()
    return bool(h and owner(h, C.byref(ident)) and ident.value == app.pid)


def find():
    known = []

    @Enum
    def visit(h, l):
        if owned(h) and visible(h) and child(h, 410):
            known.append(h)
        return True

    enum(visit, 0)
    return next(iter(known), None)


def wait(fn, label, limit=25):
    deadline = time.monotonic() + limit
    while time.monotonic() < deadline:
        assert app is None or app.poll() is None, "app closed"
        result = fn()
        if result:
            return result
        time.sleep(0.012)
    if main:
        print("UI timeout", label, ready(464), ready(451), ready(452))
    raise TimeoutError(label)


def control(i):
    h = child(main, i) if i else main
    assert owned(h), i
    return h


def message(i, m, w=0, l=0):
    r = C.c_ssize_t()
    if not send(control(i), m, w, l, 2, 6000, C.byref(r)):
        raise RuntimeError((i, m, C.get_last_error()))
    return r.value


def read(i):
    buf = C.create_unicode_buffer(16384)
    message(i, 13, len(buf), C.addressof(buf))
    return buf.value


def ready(i):
    h = child(main,i)
    return bool(owned(h) and visible(h) and enabled(h))


def click(i):
    wait(lambda: ready(i), f"button {i}")
    message(i, 245)


from tempfile import TemporaryDirectory

from fleurs_metrics import REVISION, Score, load, edits, tokens

# Only copy the output we requested from our own verified, isolated test EXE.
clipboard_owner = func("GetClipboardOwner", W.HWND)
sequence = func("GetClipboardSequenceNumber", W.DWORD)
open_clipboard = func("OpenClipboard", W.BOOL, W.HWND)
close_clipboard = func("CloseClipboard", W.BOOL)
get_data = func("GetClipboardData", W.HANDLE, W.UINT)
kernel = C.WinDLL("kernel32", use_last_error=True)
lock = kernel.GlobalLock
lock.argtypes = [W.HANDLE]
lock.restype = C.c_void_p
unlock = kernel.GlobalUnlock
unlock.argtypes = [W.HANDLE]
unlock.restype = W.BOOL


unicode_available = func("IsClipboardFormatAvailable", W.BOOL, W.UINT)
gui_resources = func("GetGuiResources", W.DWORD, W.HANDLE, W.DWORD)
stats = {"retry_reads": 0, "retry_clicks": 0, "display_differences": 0, "copies": 0}


def copy_result(button):
    # Only look for text produced by this process and this click. Receive the
    # copy from the separate test process, never on the app's own HWND.
    issues = set()
    for attempt in range(3):
        before = sequence()
        click(button)
        deadline = time.monotonic() + 1.5
        while time.monotonic() < deadline:
            if not owned(main):
                raise RuntimeError("Application closed")
            if sequence() == before or clipboard_owner() != main:
                time.sleep(0.012)
                continue
            if not open_clipboard(None):
                time.sleep(0.012)
                continue
            try:
                if clipboard_owner() != main or sequence() == before:
                    continue
                if not unicode_available(13):
                    issues.add(("format", 0))
                else:
                    C.set_last_error(0)
                    handle = get_data(13)
                    data = lock(handle) if handle else None
                    if data:
                        try:
                            text = C.wstring_at(data)
                        finally:
                            unlock(handle)
                        if text.strip():
                            if issues:
                                print(
                                    "Copy recovered",
                                    button,
                                    sorted(issues),
                                    "repeat clicks",
                                    attempt,
                                )
                            stats["copies"] += 1
                            return text
                        issues.add(("empty", 0))
                    else:
                        issues.add(("lock" if handle else "data", C.get_last_error()))
            finally:
                close_clipboard()
            stats["retry_reads"] += 1
            time.sleep(0.025)
        print(
            "Copy delayed",
            button,
            sorted(issues),
            "confirmed",
            read(button) == "Готово",
            "busy",
            "Буфер обмена занят" in read(456),
            "owned",
            clipboard_owner() == main,
            "Unicode",
            bool(unicode_available(13)),
            "has visible text",
            bool(read(455)),
        )
        if attempt < 2:
            stats["retry_clicks"] += 1
            time.sleep(0.12)
    raise RuntimeError("No new Unicode result after three copy requests")


def same_display(text, original, translation, automatic):
    # Rich Edit represents line breaks with a mix of paragraph and soft
    # separators. Compare all non-whitespace text, excluding the time labels.
    def norm(s):
        return "".join(s.split())

    pattern = r"(?m)(?:^|[\n\r])\d\d:\d\d:\d\d[ \t]"
    if automatic:
        pattern += r" *(RU|EN) +"
    visible_text = re.sub(pattern, "", text)
    left = original.strip().splitlines()
    right = translation.strip().splitlines()
    return len(left) == len(right) and norm(visible_text) == norm(
        "".join(a + b for a, b in zip(left, right))
    )


def process(exe, wav, lang, automatic, comparison=None):
    global app, main
    if app is None:
        app = subprocess.Popen([str(exe), str(wav)])
        main = wait(find, "initial file window")
    else:
        subprocess.run([str(exe), str(wav)], check=True, timeout=25)
    wait(
        lambda: ready(460) and wav.name in read(460) and ready(464) and read(464) == "Распознать",
        "file",
    )
    if message(439, 240) != 1:
        click(439)
    selector = 486 if automatic else 462 if lang == "ru" else 463
    click(selector)
    if message(439, 240) != 1 or message(selector, 240) != 1:
        raise RuntimeError("File settings")
    start = time.perf_counter()
    click(464)
    wait(
        lambda: ready(464) and read(464) == "Распознать" and ready(454),
        "recognition",
        90,
    )
    elapsed = time.perf_counter() - start
    view = read(455)
    if comparison is not None:
        assert ready(456) and read(456)=="Часть фраз без перевода. Проверь модели."
    original = copy_result(451) if ready(451) else ""
    translated = copy_result(452) if ready(452) else ""
    labels = re.findall(r"(?m)(?:^|[\n\r])\d\d:\d\d:\d\d[ \t]+(RU|EN) +", view) if automatic else []
    if comparison is not None:
        source, tags, translations = comparison
        assert original == source and labels == tags
        assert translated.strip().splitlines() == [s for s in translations if s]
        visible = re.sub(r"(?m)(?:^|[\n\r])\d\d:\d\d:\d\d[ \t]+(RU|EN) +", "", view)
        expected = "".join(a+b for a,b in zip(source.strip().splitlines(),translations))
        assert "".join(visible.split())=="".join(expected.split())
        click(454)
        wait(lambda: not ready(456) and not read(455), "clear translation warning")
        return
    if not same_display(view, original, translated, automatic):
        stats["display_differences"] += 1
        if stats["display_differences"] < 4:
            print(
                "View differs from copied strings",
                len(view),
                len(original),
                len(translated),
                "has time label",
                "00:00:" in view,
            )
    click(454)
    return original, translated, elapsed, labels

def paired_file(root, table, i, pause_ms, order):
    # Build a disposable test conversation without resampling either input.
    # FLEURS test recordings are mono float32 WAV at 16 kHz.
    clips = []
    fields = []
    for pos,lang in enumerate(order):
        index = (37 * i + 53 * (pos//2) + (19 if lang == "ru" else 11)) % len(table[lang])
        path = root / lang / f"voice-{lang}-{index:04}.wav"
        raw = path.read_bytes()
        assert raw[:4] == b"RIFF" and raw[8:12] == b"WAVE"
        offset = 12
        chunks = {}
        while offset + 8 <= len(raw):
            label, size = struct.unpack_from("<4sI", raw, offset)
            offset += 8
            chunks[label] = raw[offset : offset + size]
            offset += size + (size % 2)
        assert struct.unpack_from("<HHIIHH", chunks[b"fmt "]) == (3, 1, 16000, 64000, 4, 32)
        assert len(chunks[b"data"]) % 4 == 0
        clips.append(chunks[b"data"])
        fields.append(table[lang][index][3])
    data = bytes(64 * pause_ms).join(clips)
    fmt = struct.pack("<HHIIHHH", 3, 1, 16000, 64000, 4, 32, 0)
    def chunk(name, buf):
        return name + struct.pack("<I", len(buf)) + buf
    wave = b"WAVE" + chunk(b"fmt ", fmt) + chunk(b"fact", struct.pack("<I", len(data)//4)) + chunk(b"data",data)
    name = root / f"turns-{i:04}-{pause_ms}.wav"
    name.write_bytes(chunk(b"RIFF",wave))
    return name, " ".join(fields)


def dialogs(exe, base, table):
    for pause in (0, 200):
        summary = dict(pairs=0, pause_ms=pause, exact_directions=0, mistakes=0, words=0, empty=0)
        for i in range(64):
            order = ("ru","en") if i % 2 == 0 else ("en","ru")
            wav, reference = paired_file(base, table, i, pause, order)
            original, translated, _, labels = process(exe, wav, order[0], True)
            direction = [a.lower() for j,a in enumerate(labels) if j==0 or a!=labels[j-1]]
            summary["pairs"] += 1
            summary["exact_directions"] += int(tuple(direction)==order)
            summary["empty"] += int(not original.strip() or not translated.strip())
            summary["mistakes"] += edits(tokens(reference),tokens(original))
            summary["words"] += len(tokens(reference))
        summary["wer"]=round(100*summary["mistakes"]/summary["words"],4)
        print("Alternating turns",json.dumps(summary,sort_keys=True))
        if summary["empty"] or summary["exact_directions"] < 56:
            raise RuntimeError("Missing bilingual turns")



def longer_turns(exe,base,table):
    # Twelve distinct source files per dialog, alternating languages on
    # a single channel without creating a session or resetting at each cut.
    total=dict(clips=0,turns=0,switches=0,exact=0,word_errors=0,words=0,cues=0,missing=0,unexpected_translation_script=0)
    for i in range(12):
        expected=("ru","en")*6 if i%2==0 else ("en","ru")*6
        pause=(0,100,400)[i//4]
        wav,source=paired_file(base, table, 400+i, pause,expected)
        left,right,elapsed,labels=process(exe,wav,expected[0],True)
        direction=[a.lower() for j,a in enumerate(labels) if not j or a!=labels[j-1]]
        ok=tuple(direction)==expected
        total["clips"]+=1
        total["turns"]+=len(expected)
        total["switches"]+=len(expected)-1
        total["exact"]+=int(ok)
        total["cues"]+=len(labels)
        total["word_errors"]+=edits(tokens(source),tokens(left))
        total["words"]+=len(tokens(source))
        if len(labels)!=len(left.splitlines()) or len(labels)!=len(right.splitlines()) or not left.strip() or not right.strip():
            total["missing"]+=1
        for lang,translation in zip(labels,right.splitlines()):
            if not re.search("[A-Za-z]" if lang=="RU" else "[А-ЯЁа-яё]",translation):
                total["unexpected_translation_script"]+=1
        print("Long dialog",i+1,"turns",len(direction),"ordered",ok,"pause",pause,"cues",len(labels),"seconds",round(elapsed,2))
    total["wer"]=round(total["word_errors"]*100/total["words"],3)
    print("Long conversation metrics",json.dumps(total,sort_keys=True))
    if total["missing"] or total["exact"]<10:
        raise RuntimeError("Multi-turn failure")


def check_incomplete_installations(exe,base,table):
    """Change only isolated disposable copies. Never log the content of a phrase."""
    global app, main
    import shutil

    def close_app():
        global app, main
        message(0,0x111,117,0)
        if app.wait(timeout=25)!=0:
            raise RuntimeError("App failed to exit after gap test")
        app,main=None,None

    app,main=None,None
    cases=[]
    for i in (408,409):
        order = ("ru","en")*3 if i==408 else ("en","ru")*3
        wav,_ = paired_file(base,table,i,400,order)
        original, translated, _, labels = process(exe,wav,order[0],True)
        parts=translated.strip().splitlines()
        assert len(labels)==len(original.strip().splitlines())==len(parts)
        assert tuple(l.lower() for j,l in enumerate(labels) if not j or labels[j-1]!=l)==order
        cases.append((wav,original,parts,labels))
    close_app()
    for missing in ("RU","EN","both"):
        qa_dir=base/("incomplete-"+missing)
        models=qa_dir/"Translations"
        models.mkdir(parents=True)
        copy=qa_dir/"DickTator.exe"
        shutil.copyfile(exe,copy)
        for f in (exe.parent/"Translations").glob("*.zst"):
            dst=models/f.name
            if missing=="both" or missing=="RU" and f.name.startswith("model.ruen."):
                continue
            if missing=="EN" and f.name.startswith("model.enru."):
                dst.write_bytes(b"incomplete QA model")
                continue
            shutil.copyfile(f,dst)
        for wav,original,parts,labels in cases:
            expected=[part if missing!="both" and lang!=missing else "" for lang,part in zip(labels,parts)]
            comparison=(original,labels,expected)
            process(copy,wav,"ru",True,comparison)
            print("Gap recovery check",missing,wav.name,"matching original cues",len(labels),
                "translated",sum(bool(s) for s in expected),"missing",expected.count(""),"warning OK")
        close_app()
    print("Partial model checks complete: 6 conversations, all originals and working translations retained")


def evaluate(base):
    exe = Path("dist", "preview", "DickTator.exe").resolve(strict=True)
    print(
        "Google FLEURS CC BY 4.0, https://huggingface.co/datasets/google/fleurs/tree/"
        + REVISION
    )
    table = {lang: load(base / lang, lang) for lang in ("ru", "en")}
    empty = 0
    automatic = os.environ['SPEECH_MODE'] == 'auto'
    if os.environ["SPEECH_MODE"]=="conversation":
        longer_turns(exe,base,table)
        print("Visible and copied text", json.dumps(stats,sort_keys=True))
        message(0,0x111,117,0)
        if stats["display_differences"] or app.wait(timeout=25) != 0:
            raise RuntimeError("Visible text or exit")
        return
    if automatic:
        dialogs(exe, base, table)
        longer_turns(exe,base,table)
    for lang, other in (("ru", "en"), ("en", "ru")):
        result = Score(table[other])
        elapsed = 0
        detected = 0
        for i, row in enumerate(table[lang]):
            wav = base / lang / f"voice-{lang}-{i:04}.wav"
            original, translated, delay, labels = process(exe, wav, lang, automatic)
            detected += int(set(labels)=={lang.upper()})
            result.add(row, original, translated)
            elapsed += delay
            if (i + 1) % 100 == 0 or i == 0:
                print(
                    "Processed",
                    lang,
                    i + 1,
                    "of",
                    len(table[lang]),
                    "GDI",
                    gui_resources(int(app._handle), 0),
                    "USER",
                    gui_resources(int(app._handle), 1),
                    stats,
                )
        score = result.summary()
        score.update(language=lang, automatic=automatic, seconds_in_processing=round(elapsed, 3))
        if automatic:
            score["all_cues_in_reference_language"]=detected
        print("Studio metrics", json.dumps(score, sort_keys=True))
        empty += score["empty_transcripts"] + score["empty_translations"]
    print("Clipboard and window checks", json.dumps(stats, sort_keys=True))
    message(0,0x111,117,0)
    if stats["display_differences"] or app.wait(timeout=25) != 0 or empty:
        raise RuntimeError("Nonzero exit or missing speech")
    print("Both languages finished, no empty transcripts or translations")
    if automatic:
        check_incomplete_installations(exe,base,table)


with TemporaryDirectory(dir=os.environ["RUNNER_TEMP"]) as directory:
    try:
        evaluate(Path(directory))
    finally:
        if app is not None and app.poll() is None:
            app.terminate()
            app.wait(timeout=10)
