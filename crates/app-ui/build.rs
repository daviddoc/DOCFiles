//! Guarda comprimidas las letras de egui y la ayuda: en el ejecutable ocupan la mitad.

use std::io::Write;

fn main() {
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    for (name, data) in [("dejavu", include_bytes!("letras/DejaVuSansMono.ttf") as &[u8]), ("ubuntu", epaint_default_fonts::UBUNTU_LIGHT), ("iconos", epaint_default_fonts::EGUI_ICONS), ("ayuda", include_bytes!("../../docs/ayuda/ayuda.md"))] {
        let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(data).unwrap();
        std::fs::write(out.join(name), z.finish().unwrap()).unwrap();
    }
    // La ayuda para el navegador, sin sus capturas, que ya van dentro. La vuelve a juntar `beside.rs`.
    let mut page = String::from_utf8(include_bytes!("../../docs/ayuda.html").to_vec()).unwrap();
    for f in std::fs::read_dir("../../docs/ayuda").unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_some_and(|e| e == "webp")) {
        let b = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, std::fs::read(&f).unwrap());
        page = page.replace(&b, &format!("%captura:{}%", f.file_stem().unwrap().to_str().unwrap()));
    }
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(page.as_bytes()).unwrap();
    std::fs::write(out.join("pagina"), z.finish().unwrap()).unwrap();
    println!("cargo:rerun-if-changed=../../docs/ayuda.html");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=iconos");
    println!("cargo:rerun-if-changed=letras");
    println!("cargo:rerun-if-changed=../../docs/ayuda");
    // El icono que ve el Explorador y la barra de tareas.
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("iconos/docfiles.ico").set("FileDescription", "DOCFiles").set("ProductName", "DOCFiles").compile().unwrap();
}
