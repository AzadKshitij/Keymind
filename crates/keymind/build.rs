//! Puts the app's icon into the program file, so Explorer, the taskbar and the Start-up list show it.
//!
//! The picture is drawn by the same code the window and the tray use (`kb-ui/src/model.rs`, which has no
//! dependencies, so it is included here as it is). It is written as a Windows resource file by hand, so no
//! resource compiler (`rc.exe`) is needed on the machine that builds.

#[allow(dead_code)]
#[path = "../kb-ui/src/model.rs"]
mod model;

use std::path::PathBuf;

const SIZES: [u32; 7] = [16, 20, 24, 32, 48, 64, 128];

/// one icon image the way Windows stores it: a bitmap header, the colours bottom-up as BGRA, and an empty mask
fn dib(size: u32) -> Vec<u8> {
    let rgba = model::app_icon_rgba(size, true);
    let mut out = Vec::new();
    out.extend_from_slice(&40u32.to_le_bytes()); // header size
    out.extend_from_slice(&(size as i32).to_le_bytes());
    out.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // height counts the mask too
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    out.extend_from_slice(&[0u8; 24]); // no compression, sizes and colour counts unused
    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            out.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    let row = (size.div_ceil(32) * 4) as usize; // the mask: one bit a pixel, rows padded to 4 bytes, all zero
    out.extend(std::iter::repeat_n(0u8, row * size as usize));
    out
}

fn pad4(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0);
    }
}

/// one entry of a `.res` file: type and name are numbers
fn entry(out: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes()); // size of this header
    out.extend_from_slice(&[0xFF, 0xFF]);
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&[0xFF, 0xFF]);
    out.extend_from_slice(&name.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // data version
    out.extend_from_slice(&0x1030u16.to_le_bytes()); // memory flags
    out.extend_from_slice(&0u16.to_le_bytes()); // language: neutral
    out.extend_from_slice(&0u32.to_le_bytes()); // version
    out.extend_from_slice(&0u32.to_le_bytes()); // characteristics
    out.extend_from_slice(data);
    pad4(out);
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../kb-ui/src/model.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let mut res = Vec::new();
    // every resource file starts with an empty entry
    res.extend_from_slice(&[0, 0, 0, 0, 0x20, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0]);
    res.extend_from_slice(&[0u8; 16]);

    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    group.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
    for (n, size) in SIZES.iter().enumerate() {
        let image = dib(*size);
        let id = n as u16 + 1;
        entry(&mut res, 3, id, &image); // RT_ICON
        group.push(*size as u8);
        group.push(*size as u8);
        group.push(0); // colours
        group.push(0);
        group.extend_from_slice(&1u16.to_le_bytes()); // planes
        group.extend_from_slice(&32u16.to_le_bytes()); // bits
        group.extend_from_slice(&(image.len() as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    entry(&mut res, 14, 1, &group); // RT_GROUP_ICON, the first one is the program's icon

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("icon.res");
    std::fs::write(&out, res).expect("write the icon resource");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
