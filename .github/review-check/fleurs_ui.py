"""Evaluate a verified portable build with public Google FLEURS data on an empty GitHub runner."""

import ctypes as C
import json
import os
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
    buf = C.create_unicode_buffer(4096)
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


def copy_result(button):
    before = sequence()
    click(button)

    def ours():
        return (
            sequence() != before
            and clipboard_owner() == main
            and owned(main)
            and open_clipboard(main)
        )

    wait(ours, "copy", 5)
    try:
        if clipboard_owner() != main:
            raise RuntimeError("Copy ownership changed")
        handle = get_data(13)
        data = lock(handle) if handle else None
        if not data:
            raise RuntimeError("No Unicode copy")
        try:
            return C.wstring_at(data)
        finally:
            unlock(handle)
    finally:
        close_clipboard()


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
    original = copy_result(451) if ready(451) else ""
    translated = copy_result(452) if ready(452) else ""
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
                print("Processed", lang, i + 1, "of", len(table[lang]))
        score = result.summary()
        score.update(language=lang, seconds_in_processing=round(elapsed, 3))
        print("Studio metrics", json.dumps(score, sort_keys=True))
        empty += score["empty_transcripts"] + score["empty_translations"]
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
