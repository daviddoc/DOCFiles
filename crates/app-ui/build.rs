//! Guarda comprimidas las letras de egui y la ayuda: en el ejecutable ocupan la mitad.

use std::io::Write;

fn main() {
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    for (name, data) in [("dejavu", include_bytes!("letras/DejaVuSansMono.ttf") as &[u8]), ("ubuntu", epaint_default_fonts::UBUNTU_LIGHT), ("iconos", epaint_default_fonts::EGUI_ICONS), ("ayuda", include_bytes!("../../docs/ayuda/ayuda.md"))] {
        let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(data).unwrap();
        std::fs::write(out.join(name), z.finish().unwrap()).unwrap();
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=iconos");
    println!("cargo:rerun-if-changed=letras");
    println!("cargo:rerun-if-changed=../../docs/ayuda/ayuda.md");
    // El icono que ve el Explorador y la barra de tareas.
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("iconos/docfiles.ico").set("FileDescription", "DOCFiles").set("ProductName", "DOCFiles").compile().unwrap();
}
