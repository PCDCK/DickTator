"""Evaluate a verified portable build with public Google FLEURS data on an empty GitHub runner."""

import ctypes as C
import json
import os
import re
import subprocess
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
    return visible(control(i)) and enabled(control(i))


def click(i):
    wait(lambda: ready(i), f"button {i}")
    message(i, 245)


from tempfile import TemporaryDirectory

from fleurs_metrics import REVISION, Score, load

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


def same_display(text, original, translation):
    # Rich Edit represents line breaks with a mix of paragraph and soft
    # separators. Compare all non-whitespace text, excluding the time labels.
    def norm(s):
        return "".join(s.split())

    visible_text = re.sub(r"(?m)(?:^|[\n\r])\d\d:\d\d:\d\d[ \t]", "", text)
    left = original.strip().splitlines()
    right = translation.strip().splitlines()
    return len(left) == len(right) and norm(visible_text) == norm(
        "".join(a + b for a, b in zip(left, right))
    )


def process(exe, wav, lang):
    global app, main
    if app is None:
        app = subprocess.Popen([str(exe), str(wav)])
        main = wait(find, "initial file window")
    else:
        subprocess.run([str(exe), str(wav)], check=True, timeout=25)
    wait(
        lambda: wav.name in read(460) and ready(464) and read(464) == "Распознать",
        "file",
    )
    if message(439, 240) != 1:
        click(439)
    selector = 462 if lang == "ru" else 463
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
    original = copy_result(451) if ready(451) else ""
    translated = copy_result(452) if ready(452) else ""
    if not same_display(view, original, translated):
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
    return original, translated, elapsed


def evaluate(base):
    exe = Path("dist", "preview", "DickTator.exe").resolve(strict=True)
    print(
        "Google FLEURS CC BY 4.0, https://huggingface.co/datasets/google/fleurs/tree/"
        + REVISION
    )
    table = {lang: load(base / lang, lang) for lang in ("ru", "en")}
    empty = 0
    for lang, other in (("ru", "en"), ("en", "ru")):
        result = Score(table[other])
        elapsed = 0
        for i, row in enumerate(table[lang]):
            wav = base / lang / f"voice-{lang}-{i:04}.wav"
            original, translated, delay = process(exe, wav, lang)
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
        score.update(language=lang, seconds_in_processing=round(elapsed, 3))
        print("Studio metrics", json.dumps(score, sort_keys=True))
        empty += score["empty_transcripts"] + score["empty_translations"]
    print("Clipboard and window checks", json.dumps(stats, sort_keys=True))
    click(117)
    if app.wait(timeout=25) != 0 or empty:
        raise RuntimeError("Nonzero exit or missing speech")
    print("Both languages finished, no empty transcripts or translations")


with TemporaryDirectory(dir=os.environ["RUNNER_TEMP"]) as directory:
    try:
        evaluate(Path(directory))
    finally:
        if app is not None and app.poll() is None:
            app.terminate()
            app.wait(timeout=10)
