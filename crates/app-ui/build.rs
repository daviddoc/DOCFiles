//! Guarda comprimidas las letras de egui: en el ejecutable ocupan la mitad.

use std::io::Write;

fn main() {
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    for (name, data) in [("hack", epaint_default_fonts::HACK_REGULAR), ("ubuntu", epaint_default_fonts::UBUNTU_LIGHT), ("iconos", epaint_default_fonts::EGUI_ICONS)] {
        let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(data).unwrap();
        std::fs::write(out.join(name), z.finish().unwrap()).unwrap();
    }
    println!("cargo:rerun-if-changed=build.rs");
}
