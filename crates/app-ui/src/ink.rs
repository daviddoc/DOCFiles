//! Los colores, en oscuro y en claro. Se usan como si fueran constantes: `*TEXT` da el del tema puesto.

use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use egui::Color32;

static LIGHT: AtomicBool = AtomicBool::new(false);

pub fn light() -> bool {
    LIGHT.load(Relaxed)
}
/// Antes de `view::style`, y todos los iconos se vuelven a pedir.
pub fn set_light(on: bool) {
    LIGHT.store(on, Relaxed);
}

/// Primero el del oscuro.
pub struct Ink([Color32; 2]);

impl Deref for Ink {
    type Target = Color32;
    fn deref(&self) -> &Color32 {
        &self.0[usize::from(light())]
    }
}

const fn ink(dark: u32, light: u32) -> Ink {
    const fn c(n: u32) -> Color32 {
        Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
    }
    Ink([c(dark), c(light)])
}

pub static BG: Ink = ink(0x121214, 0xFCFCFD);
pub static BG2: Ink = ink(0x18181B, 0xF1F1F4);
pub static LINE: Ink = ink(0x27272A, 0xD6D6DB);
/// Las filas impares de la vista detallada.
pub static ODD: Ink = ink(0x1C1C1F, 0xF4F4F7);
pub static HOVER: Ink = ink(0x26262B, 0xE5E5EA);
pub static TRAIL: Ink = ink(0x2C2C31, 0xDADAE0);
pub static TEXT: Ink = ink(0xE4E4E7, 0x1C1C20);
pub static DIM: Ink = ink(0xA1A1AA, 0x5B5B64);
/// La negrita, que destaca sobre el texto.
pub static STRONG: Ink = ink(0xFFFFFF, 0x000000);
pub static RED: Ink = ink(0xF87171, 0xC81E1E);
/// Lo que esta dentro de un comprimido, y los avisos.
pub static AMBER: Ink = ink(0xFBBF24, 0x9A5B00);
pub static GREEN: Ink = ink(0x4ADE80, 0x14753A);
/// El fondo de un boton verde, con blanco encima.
pub static GO: Ink = ink(0x2A6B47, 0x2F7D52);
pub static GO_HOT: Ink = ink(0x338257, 0x26694A);
/// Los enlaces, y los colores del codigo.
pub static LINK: Ink = ink(0x8AB4F8, 0x1A56C4);
pub static COMMENT: Ink = ink(0x8B8B95, 0x6A6A74);
pub static QUOTED: Ink = ink(0x9CCF9C, 0x2C6E2C);
pub static NUMBER: Ink = ink(0xE5B567, 0x8A5200);

/// El de realce, para escribir: aclarado en el oscuro y oscurecido en el claro.
pub fn bright(accent: Color32) -> Color32 {
    accent.lerp_to_gamma(*STRONG, 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cuanto se distinguen dos colores, como lo mide la WCAG. Para leer, 4,5.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let lum = |c: Color32| {
            let f = |n: u8| {
                let n = f32::from(n) / 255.0;
                if n <= 0.03928 { n / 12.92 } else { ((n + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
        };
        let (a, b) = (lum(a) + 0.05, lum(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn todo_se_lee_en_los_dos() {
        for t in 0..2 {
            for (n, i) in [("texto", &TEXT), ("tenue", &DIM), ("rojo", &RED), ("ambar", &AMBER), ("verde", &GREEN), ("enlace", &LINK), ("comentario", &COMMENT), ("cita", &QUOTED), ("numero", &NUMBER)] {
                for (m, b) in [("fondo", &BG), ("panel", &BG2), ("impar", &ODD)] {
                    assert!(contrast(i.0[t], b.0[t]) >= 4.5, "{n} sobre {m} en {t}: {}", contrast(i.0[t], b.0[t]));
                }
            }
            // Lo elegido: el azul de fabrica a medias sobre el fondo.
            let on = BG.0[t].lerp_to_gamma(Color32::from_rgb(0x3B, 0x82, 0xF6), 0.45);
            assert!(contrast(TEXT.0[t], on) >= 4.5, "elegido en {t}: {}", contrast(TEXT.0[t], on));
        }
    }
}

/// Marcado, que es estar en la bandeja: una franja a la izquierda y un fondo suave, que se ven tambien bajo el cursor.
pub fn ticked(p: &egui::Painter, r: egui::Rect) {
    p.rect_filled(r, 0.0, AMBER.gamma_multiply(0.14));
    p.rect_filled(r.with_max_x(r.left() + 4.0), 0.0, *AMBER);
}
