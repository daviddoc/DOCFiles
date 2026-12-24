//! Comparar textos sin fijarse en mayusculas ni tildes.

use core_vfs::{plain, Entry};

use crate::Facts;

enum Word {
    Part(String),
    /// Con `*` o `?`: tiene que coincidir el nombre entero.
    Glob(Vec<char>),
}

/// Con una barra al final se buscan solo carpetas: «informes/». Devuelve si la lleva y el texto sin ella.
pub fn folders(text: &str) -> (bool, &str) {
    let t = text.trim();
    let bare = t.trim_end_matches(|c| c == '/' || cfg!(windows) && c == '\\');
    (bare.len() < t.len(), bare.trim_end())
}

/// Palabras separadas por espacios: han de estar todas, en cualquier orden. Y los datos: tamaño, fecha y tipo.
pub struct Filter(Vec<Word>, pub Facts);

impl Filter {
    pub fn new(text: &str) -> Self {
        let (facts, words) = Facts::split(text);
        Self(words.into_iter().map(|w| if w.contains(['*', '?']) { Word::Glob(w.chars().collect()) } else { Word::Part(w) }).collect(), facts)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty() && self.1.is_empty()
    }
    /// Solo hay datos, y ninguna palabra del nombre.
    pub fn bare(&self) -> bool {
        self.0.is_empty()
    }
    /// Si un elemento de una carpeta ya leida se queda.
    pub fn takes(&self, e: &Entry) -> bool {
        let n = e.label();
        self.matches(&plain(&n)) && self.1.kind(&n, e.dir) && self.1.fits(e.size, e.modified)
    }
    /// `name` ya tiene que venir de `plain`.
    pub fn matches(&self, name: &str) -> bool {
        self.0.iter().all(|w| w.is_in(name))
    }
    /// Cuanto se parece un archivo de una carpeta a lo que se busca: menos es mejor. Las palabras que no estan en el nombre pueden
    /// estar en su carpeta, pero al menos una tiene que estar en el nombre.
    pub fn rank(&self, dir: &str, name: &str) -> Option<u8> {
        let mut here = 0;
        for w in &self.0 {
            if w.is_in(name) {
                here += 1;
            } else if !matches!(w, Word::Part(p) if dir.contains(p.as_str())) {
                return None;
            }
        }
        if here == 0 {
            return None;
        }
        Some(match &self.0[0] {
            _ if here < self.0.len() => 3,
            Word::Part(p) if self.0.len() == 1 && (name == p || name.rsplit_once('.').is_some_and(|(stem, _)| stem == p)) => 0,
            Word::Part(p) if name.starts_with(p.as_str()) => 1,
            _ => 2,
        })
    }
}

impl Word {
    fn is_in(&self, name: &str) -> bool {
        match self {
            Self::Part(p) => name.contains(p.as_str()),
            Self::Glob(g) => glob(g, name),
        }
    }
}

fn glob(pat: &[char], name: &str) -> bool {
    let name: Vec<char> = name.chars().collect();
    let (mut p, mut n) = (0, 0);
    // El ultimo asterisco y hasta donde se le ha dado de comer.
    let mut star = None;
    while n < name.len() {
        if p < pat.len() && pat[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if p < pat.len() && (pat[p] == '?' || pat[p] == name[n]) {
            p += 1;
            n += 1;
        } else if let Some((sp, sn)) = star {
            star = Some((sp, sn + 1));
            p = sp + 1;
            n = sn + 1;
        } else {
            return false;
        }
    }
    pat[p..].iter().all(|c| *c == '*')
}

/// Parecido aproximado: las letras de `query` en orden dentro de `text`, mejor si van seguidas o empiezan palabra. Los dos de `plain`.
pub fn fuzzy(query: &str, text: &str) -> Option<i32> {
    let mut total = 0;
    let t: Vec<char> = text.chars().collect();
    for w in query.split_whitespace() {
        total += fuzzy_word(w, &t)?;
    }
    Some(total)
}

fn fuzzy_word(word: &str, t: &[char]) -> Option<i32> {
    const NO: i32 = i32::MIN / 2;
    let start = |j: usize| j == 0 || !t[j - 1].is_alphanumeric();
    let mut prev: Vec<i32> = Vec::new();
    for (i, q) in word.chars().enumerate() {
        // La mejor puntuacion con la letra anterior en algun sitio antes de la vecina.
        let mut far = NO;
        let mut now = vec![NO; t.len()];
        for j in 0..t.len() {
            if j >= 2 && i > 0 {
                far = far.max(prev[j - 2]);
            }
            if t[j] != q {
                continue;
            }
            let point = 1 + if start(j) { 6 } else { 0 };
            now[j] = if i == 0 {
                point
            } else {
                let near = if j > 0 { prev[j - 1] + 7 } else { NO };
                point + near.max(far - 1)
            };
        }
        prev = now;
    }
    let best = prev.into_iter().max()?;
    // Letras sueltas por aqui y por alla no son un parecido.
    (best >= word.chars().count() as i32 * 3).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn barra_al_final() {
        assert_eq!(folders(" mis informes/ "), (true, "mis informes"));
        assert_eq!(folders("mis informes /"), (true, "mis informes"));
        assert_eq!((folders("a/b"), folders("/"), folders("")), ((false, "a/b"), (true, ""), (false, "")));
        assert_eq!(folders("a\\").0, cfg!(windows));
    }

    #[test]
    fn filtro_por_palabras_y_comodines() {
        let m = |f: &str, n: &str| Filter::new(f).matches(&plain(n));
        assert!(m("CAMION", "Mi camión.txt") && m("ano", "Año 2026") && m("año", "Año 2026"));
        assert!(m("2026 acta", "Acta de enero 2026.docx") && !m("2026 acta", "Acta 2025"));
        assert!(m("*.jpg", "Foto.JPG") && !m("*.jpg", "foto.jpg.txt") && m("foto_?.png", "foto_ñ.png") && !m("foto_?.png", "foto_12.png"));
        assert!(m("a*b*c", "aXbXbc") && !m("a*b*c", "acb") && m("**", "x") && m("", "x"));
        // Tildes sueltas, como las guarda macOS.
        assert!(m("camion", "camio\u{301}n"));
    }
    #[test]
    fn orden_de_lo_encontrado() {
        let r = |q: &str, d: &str, n: &str| Filter::new(q).rank(d, n);
        assert_eq!([r("acta", "", "acta.md"), r("acta", "", "acta 2.md"), r("acta", "", "mi acta.md"), r("acta cfie", "cfie/2026", "acta.md")], [Some(0), Some(1), Some(2), Some(3)]);
        // Solo por la carpeta no vale: saldria todo lo que hay dentro.
        assert_eq!((r("cfie", "cfie", "acta.md"), r("acta x", "cfie", "acta.md")), (None, None));
    }
    #[test]
    fn parecido_aproximado() {
        let best = |q: &str, v: &[&'static str]| v.iter().copied().filter_map(|t| fuzzy(q, &plain(t)).map(|s| (s, t))).max().map(|x| x.1);
        assert_eq!(best("np", &["Cerrar pestaña", "Nueva pestaña", "Copiar"]), Some("Nueva pestaña"));
        assert_eq!(best("dcf", &["/home/d/Descargas", "/home/d/dev/DOCFiles"]), Some("/home/d/dev/DOCFiles"));
        assert_eq!(best("desc", &["/home/d/Descargas", "/home/d/docs/es/casa"]), Some("/home/d/Descargas"));
        assert_eq!(fuzzy("xyz", "abc"), None);
        assert_eq!(fuzzy("aei", "xxaxxxexxxixx"), None);
    }
}
