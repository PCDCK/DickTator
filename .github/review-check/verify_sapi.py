from pathlib import Path
import hashlib
files={"Shared/src/language.rs":"d261b38c0ce5772c6d8ff9f1231498ba1eb4ce1c8041ef0b2cac146168aae204","Shared/src/studio/speech.rs":"cb07c4831461750e1907ed1bbfa045632238d944239c0bf4a4e099208d96a37f"}
for name,digest in files.items():
    data=(Path("p2")/name).read_bytes().replace(b'\r\n',b'\n')
    if hashlib.sha256(data).hexdigest()!=digest:raise RuntimeError("Different source")
print("Trial sources verified")
