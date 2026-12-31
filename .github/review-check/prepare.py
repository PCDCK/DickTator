"""Build inputs for a disposable Windows UI benchmark. Never edit the shipping app."""
from pathlib import Path
import hashlib
import json
import shutil
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = Path("p2").resolve()
HASHES = json.loads((HERE / "sources.json").read_text(encoding="utf-8"))


def read(path):
    return path.read_text(encoding="utf-8")


def write(path, data):
    path.write_text(data, encoding="utf-8", newline="\n")


def replace(code, before, after):
    if code.count(before) != 1:
        raise ValueError(f"Changed source anchor: {before}")
    return code.replace(before, after)


def verify(variant):
    for name, digest in HASHES[variant].items():
        path = ROOT / name
        if digest is None and not path.exists():
            continue
        data = read(path)
        if hashlib.sha256(data.encode("utf-8")).hexdigest() != digest:
            raise RuntimeError(f"Source mismatch: {name}")
        # Normalize CRLF in this temporary checkout before applying patches.
        if path.read_bytes() != data.encode("utf-8"):
            write(path, data)


def patch(name):
    data = read(HERE / name).encode("utf-8")
    for flags in (["--check"], []):
        subprocess.run(["git", "-C", str(ROOT), "apply", *flags, "-"],
                       input=data, timeout=30, check=True)


def silence(desktop):
    path = desktop / "audio.rs"
    code = read(path)
    opening = code[code.index("    pub fn open(mic:"):code.index("    fn prepare_checked(")]
    reader = code[code.index("    pub fn read_until("):code.index("\n}\n\nimpl Drop for Capture")]
    prefix = replace(code[:code.index("pub struct Capture {")],
                     "unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }",
                     "Err(E_FAIL.into())")
    silent = replace(read(HERE / "silent.rs"), "    // KEEP_OPEN", opening)
    write(path, prefix + replace(silent, "    // KEEP_READ", reader))
    path = desktop / "discovery.rs"
    code = replace(read(path), "audio::devices().ok()", "Some(vec![])")
    write(path, replace(code, "loopback::applications().ok()", "Some(vec![])"))
    path = desktop / "settings.rs"
    code = read(path)
    write(path, code[:code.index("fn get(path:")] + """
fn get(_: &str, name: &str) -> Option<String> {
    (name == "Insertion").then(|| "manual".into())
}
fn set(_: &str, _: &str, _: &str) -> bool { true }
""" + code[code.index("#[derive(Clone, PartialEq, Eq)]"):])


def simulate(desktop, variant):
    bench = replace(read(HERE / "bench.rs"), "/*VARIANT*/ false",
                    "true" if variant == "candidate" else "false")
    write(desktop / "bench.rs", bench)
    path = desktop / "mod.rs"
    code = replace(read(path), "mod engine;", "mod engine;\nmod bench;")
    code = replace(code, "fn down(key: u16) -> bool {", """fn down(key: u16) -> bool {
        if key == VK_F8 {return bench::HELD.load(Ordering::Acquire);}""")
    # Start only in this copy's own Ready phase. No synthetic keyboard
    # messages, focused destination, audio hardware or clipboard are used.
    code = replace(code, "let mut msg = MSG::default();\n        loop {",
                   """let mut msg = MSG::default();
        let mut trials = 0;
        loop {
            if matches!(app.phase, Phase::Ready) {
                if trials == 6 { return Ok(()); }
                trials += 1;
                app.start_recording(None);
            }""")
    write(path, code)
    path = desktop / "dictation.rs"
    code = replace(read(path), "fn start_recording(&mut self,", "pub(super) fn start_recording(&mut self,")
    code = replace(code, "let seconds = if copy.is_some() { 30 } else { 4 };", "assert!(copy.is_some());")
    code = replace(code, "Duration::from_secs(seconds)", "Duration::from_millis(180)")
    code = replace(code, "let key = KEYS[self.prefs.key].1;",
                   "super::bench::begin(); let key = KEYS[self.prefs.key].1;")
    code = replace(code, "while let Some(event) = gesture.recording.poll() {",
                   "super::bench::check(); while let Some(event) = gesture.recording.poll() {")
    code = replace(code, "self.finish(target, text, language);",
                   "self.finish(target, text, language); super::bench::finish(self.ui.overlay);")
    write(path, code)


def measure(desktop, variant):
    path = desktop / "engine.rs"
    code = read(path)
    start = code.index("let mut decoder = match recognition::dictation(")
    marker = "let mut active = None;" if variant == "baseline" else "let mut preview = Preview {"
    code = code[:start] + "let mut decoder = super::bench::Text(0);\n" + code[code.index(marker, start):]
    for index, token in [(1, "let _ = ui.send(Event::Listening);"),
                         (4, "let _ = ui.send(Event::Released(elapsed));"),
                         (5, "let _ = job.events.send(result);")]:
        code = replace(code, token, f"super::bench::post({index}); " + token)
    if variant == "baseline":
        for index, token in [(2, "let _ = job.events.send(Event::Language(language));"),
                             (3, "let _ = job.events.send(Event::Draft(text));")]:
            code = replace(code, token, f"super::bench::post({index}); " + token)
        extra = "Event::Draft(_) => super::bench::receive(3), Event::Language(_) => super::bench::receive(2),"
    else:
        code = replace(code, "let _ = job.events.send(event);", """if let Event::Preview(code, text) = &event {
            if code.is_some(){super::bench::post(2);}
            if text.is_some(){super::bench::post(3);}
        }
        let _ = job.events.send(event);""")
        extra = """Event::Preview(code,text) => {
            if code.is_some(){super::bench::receive(2);}
            if text.is_some(){super::bench::receive(3);}
        },"""
    write(path, replace(code, "Ok(event) => Some(event),", """Ok(event) => {
        match &event {
            Event::Listening => super::bench::receive(1),
            Event::Released(_) => super::bench::receive(4),
            Event::Finished(_,_) => super::bench::receive(5),
            """ + extra + """
            _ => {}
        }
        Some(event)
    },"""))


def assemble(variant):
    verify(variant)
    dest = ROOT / ("hud-" + variant)
    src = ROOT / "Windows"
    shutil.copytree(src / "src", dest / "src")
    for name in ("Cargo.toml", "Cargo.lock", "build.rs", "app.rc", "app.manifest"):
        shutil.copyfile(src / name, dest / name)
    desktop = dest / "src/desktop"
    silence(desktop)
    simulate(desktop, variant)
    measure(desktop, variant)
    print(f"Verified and instrumented {variant}")


if __name__ == "__main__":
    verify("g4")
    patch("desktop.patch")
    assemble("baseline")
    patch("hud.patch")
    assemble("candidate")
