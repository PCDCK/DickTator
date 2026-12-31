from pathlib import Path
import hashlib
files={"Vendor/tinyasr/src/fbank.rs":"8653036b4a5bcf0f38be448c2452b1bae9382169969e23b9428f065a11b60d1c","Vendor/tinyasr/src/model.rs":"3e5f7579041924c826c8c78b7a52748559c7afc2dd65fb0a825e1b9fd6840068"}
for name,digest in files.items():
    data=(Path("p2")/name).read_bytes().replace(b'\r\n',b'\n')
    if hashlib.sha256(data).hexdigest()!=digest:raise RuntimeError("Different source")
print("Both trial files verified")
