//! Filtrar por lo que se sabe de un archivo: «>10mb», «:hoy», «:foto». Se escriben entre las palabras del nombre.

use std::time::SystemTime;

use chrono::{Datelike, Days, Local, NaiveDate};

/// Lo que se puede poner, para enseñarlo al escribir el primer signo: lo que se escribe, otras formas de decirlo, y que es.
pub const FACTS: [(&str, &str, &str); 20] = [
    (":hoy", "", "Cambiado hoy"),
    (":ayer", "", "Cambiado ayer"),
    (":semana", "", "Desde el lunes"),
    (":mes", "", "Este mes"),
    (":año", "ano", "Este año"),
    (":7d", "", "En los últimos 7 días, o los que pongas"),
    (":2026", "", "De un año; con el mes, :2026-11"),
    (":foto", "fotos imagen imagenes", "Imágenes"),
    (":vídeo", "video videos", "Vídeos"),
    (":audio", "audios musica", "Audio"),
    (":doc", "docs documento documentos", "Documentos"),
    (":código", "codigo", "Código"),
    (":zip", "comprimido comprimidos", "Comprimidos"),
    (":programa", "programas", "Programas"),
    (":carpeta", "carpetas", "Carpetas"),
    (">10mb", "", "Más de 10 MB"),
    (">1gb", "", "Más de 1 GB"),
    ("<500kb", "", "Menos de 500 KB"),
    ("<1mb", "", "Menos de 1 MB"),
    ("<0,1mb", "", "Vale con decimales"),
];
/// Las clases, en el orden de `core_vfs::kind`; detras, las carpetas.
const KINDS: [&str; 7] = ["foto", "video", "audio", "doc", "codigo", "zip", "programa"];
const DIR: u16 = 1 << 15;

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Facts {
    more: Option<u64>,
    less: Option<u64>,
    /// Dias, con el ultimo incluido. Basta con uno de los tramos.
    days: Vec<(NaiveDate, NaiveDate)>,
    kinds: u16,
}

/// Si esa palabra es de estas y no del nombre.
fn marked(w: &str) -> bool {
    w.starts_with([':', '<', '>'])
}

fn bytes(s: &str) -> Option<u64> {
    let n = s.find(|c: char| !c.is_ascii_digit() && c != ',' && c != '.').unwrap_or(s.len());
    let v: f64 = s[..n].replace(',', ".").parse().ok()?;
    let by = match &s[n..] {
        "b" => 1u64,
        "k" | "kb" => 1 << 10,
        // Sin unidad, megas: es en lo que se piensa.
        "" | "m" | "mb" => 1 << 20,
        "g" | "gb" => 1 << 30,
        "t" | "tb" => 1 << 40,
        _ => return None,
    };
    Some((v * by as f64) as u64)
}

fn days(w: &str, today: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let back = |n: u64| today.checked_sub_days(Days::new(n));
    Some(match w {
        "hoy" => (today, today),
        "ayer" => (back(1)?, back(1)?),
        "semana" => (back(today.weekday().num_days_from_monday().into())?, today),
        "mes" => (today.with_day(1)?, today),
        "ano" => (NaiveDate::from_ymd_opt(today.year(), 1, 1)?, today),
        _ => {
            if let Some(n) = w.strip_suffix('d').and_then(|n| n.parse::<u64>().ok()).filter(|n| *n > 0) {
                return Some((back(n - 1)?, today));
            }
            let p: Vec<&str> = w.split('-').collect();
            if p[0].len() != 4 || p[1..].iter().any(|x| !(1..=2).contains(&x.len())) {
                return None;
            }
            let n: Vec<u32> = p.iter().map(|x| x.parse().ok()).collect::<Option<_>>()?;
            let day = |y, m, d| NaiveDate::from_ymd_opt(y, m, d);
            let y = n[0] as i32;
            match n[..] {
                [_] => (day(y, 1, 1)?, day(y, 12, 31)?),
                [_, m] => (day(y, m, 1)?, (if m == 12 { day(y + 1, 1, 1) } else { day(y, m + 1, 1) })?.pred_opt()?),
                [_, m, d] => (day(y, m, d)?, day(y, m, d)?),
                _ => return None,
            }
        }
    })
}

impl Facts {
    /// Apunta lo que dice la palabra, que viene de `plain`. `false`: es un dato, pero a medias o mal escrito.
    fn read(&mut self, w: &str, today: NaiveDate) -> bool {
        let rest = &w[1..];
        match w.as_bytes()[0] {
            b'>' | b'<' => {
                let Some(n) = bytes(rest) else { return false };
                let to = if w.starts_with('>') { &mut self.more } else { &mut self.less };
                *to = Some(n);
            }
            _ => {
                if let Some(d) = days(rest, today) {
                    self.days.push(d);
                    return true;
                }
                let Some(f) = FACTS.iter().map(|f| (core_vfs::plain(&f.0[1..]), f.1)).find(|f| f.0 == rest || f.1.split(' ').any(|x| x == rest && !x.is_empty())) else { return false };
                match KINDS.iter().position(|k| *k == f.0) {
                    Some(i) => self.kinds |= 1 << i,
                    None if f.0 == "carpeta" => self.kinds |= DIR,
                    None => return false,
                }
            }
        }
        true
    }

    /// Separa los datos de las palabras del nombre.
    pub fn split(text: &str) -> (Self, Vec<String>) {
        let mut f = Self::default();
        let plain = core_vfs::plain(text);
        let mut words = Vec::new();
        let mut today = None;
        for w in plain.split_whitespace() {
            if marked(w) {
                // Lo que esta a medias no quita nada todavia.
                f.read(w, *today.get_or_insert_with(|| Local::now().date_naive()));
            } else {
                words.push(w.to_string());
            }
        }
        (f, words)
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
    pub fn sized(&self) -> bool {
        self.more.is_some() || self.less.is_some()
    }
    pub fn dated(&self) -> bool {
        !self.days.is_empty()
    }
    /// Lo que se sabe sin preguntar al disco. `None`: que sea o no carpeta aun no se sabe.
    pub fn kind(&self, name: &str, dir: bool) -> bool {
        (!dir || !self.sized()) && (self.kinds == 0 || if dir { self.kinds & DIR != 0 } else { self.kinds & 1 << core_vfs::kind(name) != 0 })
    }
    pub fn fits(&self, size: u64, modified: Option<SystemTime>) -> bool {
        if self.more.is_some_and(|n| size <= n) || self.less.is_some_and(|n| size >= n) {
            return false;
        }
        self.days.is_empty() || modified.is_some_and(|t| {
            let d = chrono::DateTime::<Local>::from(t).date_naive();
            self.days.iter().any(|(a, b)| (*a..=*b).contains(&d))
        })
    }
}

/// Lo que se puede poner donde se esta escribiendo, si la ultima palabra empieza por uno de los signos y aun no dice nada.
pub fn hints(text: &str) -> Vec<(&'static str, &'static str)> {
    let last = if text.ends_with(char::is_whitespace) { "" } else { text.split_whitespace().last().unwrap_or("") };
    let w = core_vfs::plain(last);
    if !marked(&w) || Facts::default().read(&w, Local::now().date_naive()) {
        return Vec::new();
    }
    FACTS.iter().filter(|f| core_vfs::plain(f.0).starts_with(&w) || w.len() > 1 && w.starts_with(':') && f.1.split(' ').any(|x| x.starts_with(&w[1..]))).map(|f| (f.0, f.2)).collect()
}

/// El texto con la ultima palabra cambiada por esa.
pub fn complete(text: &str, fact: &str) -> String {
    let keep = text.trim_end().rfind(char::is_whitespace).map_or(0, |i| i + text[i..].chars().next().unwrap().len_utf8());
    format!("{}{fact} ", &text[..keep])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }
    fn one(w: &str, today: NaiveDate) -> Option<Facts> {
        let mut f = Facts::default();
        f.read(w, today).then_some(f)
    }

    #[test]
    fn dias() {
        // Un jueves.
        let t = at(2026, 12, 24);
        let d = |w: &str| one(w, t).map(|f| f.days[0]);
        assert_eq!(d(":hoy"), Some((t, t)));
        assert_eq!(d(":semana"), Some((at(2026, 12, 21), t)));
        assert_eq!(d(":7d"), Some((at(2026, 12, 18), t)));
        assert_eq!(d(":ayer"), Some((at(2026, 12, 23), at(2026, 12, 23))));
        assert_eq!(d(":mes"), Some((at(2026, 12, 1), t)));
        assert_eq!((d(":2025"), d(":2024-2"), d(":2026-12"), d(":2026-3-5")), (Some((at(2025, 1, 1), at(2025, 12, 31))), Some((at(2024, 2, 1), at(2024, 2, 29))), Some((at(2026, 12, 1), at(2026, 12, 31))), Some((at(2026, 3, 5), at(2026, 3, 5)))));
        assert!([":0d", ":2026-13", ":202", ":", ":ho", ":2026-", ":d", ":99999999999999999999d", ":2026-1-2-3"].iter().all(|w| one(w, t).is_none()));
    }

    #[test]
    fn tamanos_y_tipos() {
        let t = at(2026, 1, 1);
        assert_eq!((one(">10mb", t).unwrap().more, one("<1,5g", t).unwrap().less, one(">3", t).unwrap().more, one(">2k", t).unwrap().more), (Some(10 << 20), Some(3 << 29), Some(3 << 20), Some(2048)));
        assert!([">", ">mb", ">1x", "<1.2.3"].iter().all(|w| one(w, t).is_none()));
        let (f, w) = Facts::split("Acta :foto >1kb :vídeo mayo");
        assert_eq!(w, ["acta", "mayo"]);
        assert!(f.kind("a.JPG", false) && f.kind("b.mp4", false) && !f.kind("c.pdf", false) && !f.kind("x.jpg", true));
        assert!(f.fits(1025, None) && !f.fits(1024, None));
        let (f, _) = Facts::split(":hoy");
        assert!(f.fits(0, Some(SystemTime::now())) && !f.fits(0, Some(SystemTime::UNIX_EPOCH)) && !f.fits(0, None) && f.kind("x", true));
        assert!(Facts::split(":carpeta").0.kind("x", true) && !Facts::split(":carpeta").0.kind("x", false) && Facts::split("a:b 1>2").1.len() == 2);
        // Todo lo que se ofrece se entiende.
        assert!(FACTS.iter().all(|f| one(&core_vfs::plain(f.0), t).is_some()));
    }

    #[test]
    fn ayudas() {
        let h = |t: &str| hints(t).iter().map(|h| h.0).collect::<Vec<_>>();
        assert_eq!((h("acta :v"), h(":cod"), h("acta"), h("acta :hoy"), h("acta: ")), (vec![":vídeo"], vec![":código"], vec![], vec![], vec![]));
        assert!(h(":").len() == 15 && h("x >").len() == 2 && h(":musi") == [":audio"] && h(":xyz").is_empty());
        assert_eq!((complete("acta :v", ":vídeo"), complete(":", ":hoy")), ("acta :vídeo ".into(), ":hoy ".into()));
    }
}
