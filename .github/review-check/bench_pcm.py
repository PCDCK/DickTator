"""Prepare two short CC BY 4.0 test excerpts in the disposable benchmark.
Google FLEURS, https://huggingface.co/datasets/google/fleurs
https://creativecommons.org/licenses/by/4.0/
Trim the outer silence, normalize peak, convert floating point samples to s16le.
Do not upload audio or text.
"""
import os
import sys
import math
import hashlib
import struct
from pathlib import Path
from fleurs_metrics import REVISION, load

def render(audio):
    offset = 12
    chunks = {}
    while offset + 8 <= len(audio):
        name,n = struct.unpack_from("<4sI",audio,offset)
        assert n <= len(audio) - (offset + 8)
        chunks[name] = audio[offset + 8:offset + 8 + n]
        offset += 8 + n + n % 2
    assert struct.unpack_from("<HHIIHH",chunks[b"fmt "]) == (3,1,16000,64000,4,32)
    x = [v[0] for v in struct.iter_unpack("<f",chunks[b"data"])]
    assert all(map(math.isfinite,x))
    peak = max(map(abs,x))
    assert 0 < peak <= 1
    near = [i for i,y in enumerate(x) if abs(y) >= 0.04 * peak]
    x = x[max(0,near[0]-1280):near[-1]+1601]
    assert 24000 <= len(x) <= 120000
    return struct.pack(f"<{len(x)}h",*(round(y*10650/peak) for y in x))

if __name__=="__main__":
    if not (os.getenv("RUNNER_ENVIRONMENT") == "github-hosted"
        and os.getenv("GITHUB_REPOSITORY") == "PCDCK/DickTator"
        and os.getenv("GITHUB_ACTOR") == "PCDCK"
        and os.getenv("GITHUB_REF") == "refs/heads/qa/studio-ui-0.5"):
        raise SystemExit("Only for the isolated benchmark")
    print("Google FLEURS CC BY 4.0", REVISION)
    out=Path("pcm")
    out.mkdir()
    for lang,index,expected in [
        ("ru", 13, "e6db7b4e5bdda4bb860efa729c5949cc44b65fda005cba10a6e98dc2e35f2543"),
        ("en", 292, "b5c56ce69102c113f1eb4b8276145699bd5d3a923bff800f78dc9abf71e033aa"),
    ]:
        root=Path("clips")/lang
        load(root,lang)
        buf=render((root/f"voice-{lang}-{index:04}.wav").read_bytes())
        assert hashlib.sha256(buf).hexdigest()==expected
        print(lang,index,"samples",len(buf)//2)
        (out/(lang+".pcm")).write_bytes(buf)
