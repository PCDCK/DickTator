from pathlib import Path
import hashlib
files={"Shared/src/language.rs":"d261b38c0ce5772c6d8ff9f1231498ba1eb4ce1c8041ef0b2cac146168aae204","Shared/src/language/dictation.rs":"ad9fa573ccef116e3a26689f81eacbba81cf6def6399faa3149505cbb0b04d4e","Shared/src/language/stream.rs":"0f64eea801f5038bd88590307c16f4ce646864ce741e61af8a2e3cb95b304aff","Shared/src/lib.rs":"da4a89ce1593592077e98e24f9ed4e9dcb9e8ce52492d35da3189d67b8e5988a","Shared/src/studio/archive.rs":"650e1b617db05867a0b4f37c213d5a27f3804ebeef77b51b82e9063b75f0b3a0","Shared/src/studio/mod.rs":"5073176428a398138b07fcfef59f3eebf892dc0b9a48bf601b1787d51f606210","Shared/src/studio/speech.rs":"8211e2d75a827fba4b4eff218ae99dc215294836c61ef5662acb96f661d08cac","Vendor/tinyasr/src/fbank.rs":"5710ea0a5773fb2d3ea07fdd055d3c66969c732f6c308c84e017e93ab55ce81e","Vendor/tinyasr/src/file.rs":"a1813494e3b36d6ece55fdc012134697d0d644fb1cc8d30b96775d81fe9a2976","Vendor/tinyasr/src/model.rs":"c325d59632de7e14e8334393eb9cf5945307d761ba2239266bc5067cb7567dda","Vendor/tinyasr/src/session.rs":"6792bfd8d2f83de9934124e9951ffd343381c394ba08652a6aad57132f86c590"}
for name,digest in files.items():
    data=(Path("p2")/name).read_bytes().replace(b'\r\n',b'\n')
    if hashlib.sha256(data).hexdigest()!=digest:raise RuntimeError("Different source")
print("Trial sources verified")
