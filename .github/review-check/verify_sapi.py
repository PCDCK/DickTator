from pathlib import Path
import hashlib
files={"Shared/src/language.rs":"d261b38c0ce5772c6d8ff9f1231498ba1eb4ce1c8041ef0b2cac146168aae204","Shared/src/studio/archive.rs":"650e1b617db05867a0b4f37c213d5a27f3804ebeef77b51b82e9063b75f0b3a0","Shared/src/studio/mod.rs":"5073176428a398138b07fcfef59f3eebf892dc0b9a48bf601b1787d51f606210","Shared/src/studio/speech.rs":"8211e2d75a827fba4b4eff218ae99dc215294836c61ef5662acb96f661d08cac","Vendor/tinyasr/src/fbank.rs":"5710ea0a5773fb2d3ea07fdd055d3c66969c732f6c308c84e017e93ab55ce81e","Vendor/tinyasr/src/model.rs":"3e5f7579041924c826c8c78b7a52748559c7afc2dd65fb0a825e1b9fd6840068","Vendor/tinyasr/src/session.rs":"c4ce4fab28213031b0ad9b84d741e381f532a60f9b9e5550aedf53d323138b61"}
for name,digest in files.items():
    data=(Path("p2")/name).read_bytes().replace(b'\r\n',b'\n')
    if hashlib.sha256(data).hexdigest()!=digest:raise RuntimeError("Different source")
print("Trial sources verified")
