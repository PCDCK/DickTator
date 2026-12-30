use sha2::{Digest, Sha256};
use std::{env, fs, path::Path};

// Reuse the original PNGs in the macOS icon, without a second copy of the artwork.
fn create_icon(out: &Path) {
    let mut data =
        &include_bytes!("../Design/Icons/Hint-Series/52-Pulse-Straight/DickTator.icns")[8..];
    let mut images = std::collections::BTreeMap::new();
    while !data.is_empty() {
        let size = u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize;
        assert!(size >= 8);
        let image = &data[8..size];
        if image.starts_with(b"\x89PNG\r\n\x1a\n") {
            let width = u32::from_be_bytes(image[16..20].try_into().unwrap());
            if width <= 256 {
                images.insert(width, image);
            }
        }
        data = &data[size..];
    }
    assert!(!images.is_empty());
    let mut ico = vec![0, 0, 1, 0, images.len() as u8, 0];
    let mut offset = 6 + 16 * images.len() as u32;
    for (&size, image) in &images {
        ico.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((image.len() as u32).to_le_bytes());
        ico.extend(offset.to_le_bytes());
        offset += image.len() as u32;
    }
    for image in images.values() {
        ico.extend_from_slice(image);
    }
    fs::write(out.join("DickTator.ico"), ico).unwrap();
}

fn main() {
    // The first line pins the Hugging Face revision used by both platforms.
    for row in include_str!("../Resources/Models.lock").lines().skip(1) {
        let mut fields = row.split_whitespace();
        let file = fields.next().unwrap();
        let digest = fields.nth(1).unwrap();
        let path = format!("../.build/Models/{file}");
        println!("cargo:rerun-if-changed={path}");
        let bytes = fs::read(&path).expect("Run Windows/Build.ps1 to prepare the TinyASR models");
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            digest,
            "Wrong model: {file}"
        );
    }
    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=app.rc");
        println!("cargo:rerun-if-changed=app.manifest");
        let dir = env::var_os("OUT_DIR").unwrap();
        create_icon(Path::new(&dir));
        embed_resource::compile("app.rc", embed_resource::NONE)
            .manifest_required()
            .expect("Windows resources");
    }
}
