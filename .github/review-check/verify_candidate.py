from pathlib import Path
import hashlib
files={"Vendor/tinyasr/src/model.rs":"80a8aeb9887244d250d07507cfa70585023b9038462218846ada71f335f4aa4b","Vendor/tinyasr/src/session.rs":"3106f0ef14024daddeb070d8037853b84dcfdf5a2794517b5061372256e62691"}
for name,digest in files.items():
    data=(Path("p2")/name).read_bytes().replace(b'\r\n',b'\n')
    if hashlib.sha256(data).hexdigest()!=digest:raise RuntimeError("Different source")
print("Both trial files verified")
