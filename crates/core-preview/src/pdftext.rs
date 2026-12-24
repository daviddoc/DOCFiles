//! El texto de un PDF y donde esta, para poder elegirlo con el raton. Con Poppler si esta; en Windows, sin el, con lectura propia.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};

use crate::tools;

/// Lo que hay despues de una palabra.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum After {
    Space,
    Line,
    /// Acaba un parrafo.
    Block,
}

/// Una palabra. `at`: izquierda, arriba, derecha y abajo, en partes de la pagina.
#[derive(Clone, PartialEq, Debug)]
pub struct Word {
    pub text: String,
    pub at: [f32; 4],
    pub after: After,
}

/// Las palabras de unas paginas seguidas. Vacias si no se pueden leer, o si la pagina es una foto.
pub fn words(path: &Path, first: usize, last: usize, dirs: &[PathBuf]) -> Vec<Vec<Word>> {
    let n = last + 1 - first;
    let mut v = Vec::new();
    if let Some(exe) = tools::find("pdftotext", dirs) {
        let (a, b) = ((first + 1).to_string(), (last + 1).to_string());
        let args = ["-f", &a, "-l", &b, "-enc", "UTF-8", "-bbox-layout"].map(OsStr::new);
        if let Ok((out, _)) = tools::run(&exe, &[&args[..], &[path.as_os_str(), OsStr::new("-")]].concat(), &|| false) {
            v = parse(&String::from_utf8_lossy(&out));
        }
    }
    // El `pdftotext` que trae Git para Windows es otro, y no sabe decir donde esta cada palabra.
    #[cfg(windows)]
    if v.is_empty() {
        v = own::words(path, first, last);
    }
    v.resize(n, Vec::new());
    v
}

fn number(l: &str, key: &str) -> Option<f32> {
    l.split_once(key)?.1.split('"').next()?.parse().ok()
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

/// Lo que escribe `pdftotext -bbox-layout`: cada cosa en su linea.
fn parse(t: &str) -> Vec<Vec<Word>> {
    let mut pages: Vec<Vec<Word>> = Vec::new();
    let (mut w, mut h) = (1.0, 1.0);
    for l in t.lines().map(str::trim) {
        let Some(page) = pages.last_mut() else {
            if l.starts_with("<page ") {
                (w, h) = (number(l, "width=\"").unwrap_or(1.0), number(l, "height=\"").unwrap_or(1.0));
                pages.push(Vec::new());
            }
            continue;
        };
        if l.starts_with("<word ") {
            let n = |k| number(l, k);
            let (Some(a), Some(b), Some(c), Some(d)) = (n("xMin=\""), n("yMin=\""), n("xMax=\""), n("yMax=\"")) else { continue };
            let Some(text) = l.split_once('>').and_then(|x| x.1.strip_suffix("</word>")) else { continue };
            page.push(Word { text: unescape(text), at: [a / w, b / h, c / w, d / h], after: After::Space });
        } else if let (true, Some(x)) = (l == "</line>", page.last_mut()) {
            x.after = After::Line;
        } else if let (true, Some(x)) = (l == "</block>", page.last_mut()) {
            x.after = After::Block;
        } else if l.starts_with("<page ") {
            (w, h) = (number(l, "width=\"").unwrap_or(1.0), number(l, "height=\"").unwrap_or(1.0));
            pages.push(Vec::new());
        }
    }
    pages
}

/// Las lee aparte, segun se van viendo.
pub struct Words {
    ask: Sender<usize>,
    got: Receiver<(usize, Vec<Word>)>,
}

impl Words {
    pub fn new(path: PathBuf, dirs: Vec<PathBuf>, wake: impl Fn() + Send + 'static) -> Self {
        let (ask, todo) = std::sync::mpsc::channel::<usize>();
        let (tx, got) = std::sync::mpsc::channel();
        let _ = std::thread::Builder::new().name(crate::THREAD.into()).stack_size(16 << 20).spawn(move || {
            while let Ok(i) = todo.recv() {
                let v = std::panic::catch_unwind(|| words(&path, i, i, &dirs)).ok().and_then(|mut v| v.pop()).unwrap_or_default();
                if tx.send((i, v)).is_err() {
                    return;
                }
                wake();
            }
        });
        Self { ask, got }
    }
    pub fn ask(&self, page: usize) {
        let _ = self.ask.send(page);
    }
    pub fn take(&self) -> impl Iterator<Item = (usize, Vec<Word>)> + '_ {
        self.got.try_iter()
    }
}

/// El texto entre dos sitios: pagina, palabra y letra.
pub fn between(path: &Path, dirs: &[PathBuf], a: (usize, usize, usize), b: (usize, usize, usize)) -> String {
    let pages = std::panic::catch_unwind(|| words(path, a.0, b.0, dirs)).unwrap_or_default();
    join(&pages, (0, a.1, a.2), (b.0 - a.0, b.1, b.2))
}

fn join(pages: &[Vec<Word>], a: (usize, usize, usize), b: (usize, usize, usize)) -> String {
    let mut out = String::new();
    for (p, words) in pages.iter().enumerate() {
        for (i, w) in words.iter().enumerate() {
            let k = (p, i);
            if k < (a.0, a.1) || k > (b.0, b.1) {
                continue;
            }
            let from = if k == (a.0, a.1) { a.2 } else { 0 };
            let to = if k == (b.0, b.1) { b.2 } else { usize::MAX };
            out.extend(w.text.chars().take(to).skip(from));
            if k != (b.0, b.1) {
                out.push_str(match w.after {
                    After::Space => " ",
                    After::Line => "\n",
                    After::Block => "\n\n",
                });
            }
        }
    }
    out.trim_end().into()
}

#[cfg(any(windows, test))]
mod own {
    use super::*;
    use pdf_extract::{output_doc_page, Dictionary, Document, MediaBox, Object, OutputDev, OutputError, Transform};

    struct Char {
        x: f64,
        y: f64,
        w: f64,
        /// El tamaño de la letra.
        h: f64,
        text: String,
    }

    #[derive(Default)]
    struct Take {
        v: Vec<Char>,
    }

    impl OutputDev for Take {
        fn begin_page(&mut self, _: u32, _: &MediaBox, _: Option<(f64, f64, f64, f64)>) -> Result<(), OutputError> {
            Ok(())
        }
        fn end_page(&mut self) -> Result<(), OutputError> {
            Ok(())
        }
        fn output_character(&mut self, t: &Transform, width: f64, _: f64, size: f64, text: &str) -> Result<(), OutputError> {
            // El texto torcido no se puede elegir como el demas.
            if t.m12.abs() > 0.01 * t.m11.abs() || t.m11 <= 0.0 {
                return Ok(());
            }
            self.v.push(Char { x: t.m31, y: t.m32, w: width * size * t.m11, h: (size * t.m22).abs(), text: text.into() });
            Ok(())
        }
        fn begin_word(&mut self) -> Result<(), OutputError> {
            Ok(())
        }
        fn end_word(&mut self) -> Result<(), OutputError> {
            Ok(())
        }
        fn end_line(&mut self) -> Result<(), OutputError> {
            Ok(())
        }
    }

    /// Algo de la pagina, que puede estar puesto en el grupo al que pertenece.
    fn find<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
        let mut d = d;
        for _ in 0..32 {
            if let Ok(o) = d.get(key) {
                return doc.dereference(o).ok().map(|x| x.1);
            }
            d = doc.get_dictionary(d.get(b"Parent").ok()?.as_reference().ok()?).ok()?;
        }
        None
    }

    fn shape(doc: &Document, d: &Dictionary) -> Option<[f64; 4]> {
        let o = find(doc, d, b"CropBox").or_else(|| find(doc, d, b"MediaBox"))?;
        let v: Vec<f64> = o.as_array().ok()?.iter().filter_map(|x| doc.dereference(x).ok()?.1.as_float().ok().map(f64::from)).collect();
        let [a, b, c, d] = v[..] else { return None };
        Some([a.min(c), b.min(d), a.max(c), b.max(d)])
    }

    /// Los anchos de las letras pueden venir como «de la 3 a la 9, tanto», y la libreria (0.12) lo lee mal: se ponen una a una.
    pub fn widths(o: &mut Object) {
        let d = match o {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &mut s.dict,
            _ => return,
        };
        let Ok(Object::Array(w)) = d.get_mut(b"W") else { return };
        let (mut out, mut i) = (Vec::new(), 0);
        while i + 1 < w.len() {
            if matches!(w[i + 1], Object::Array(_)) || i + 2 >= w.len() {
                out.extend([w[i].clone(), w[i + 1].clone()]);
                i += 2;
                continue;
            }
            let (Ok(a), Ok(b)) = (w[i].as_i64(), w[i + 1].as_i64()) else { return };
            let n = (b - a + 1).clamp(0, 65_536) as usize;
            out.extend([Object::Integer(a), Object::Array(vec![w[i + 2].clone(); n])]);
            i += 3;
        }
        *w = out;
    }

    pub fn words(path: &Path, first: usize, last: usize) -> Vec<Vec<Word>> {
        let Ok(mut doc) = Document::load(path) else { return Vec::new() };
        if doc.is_encrypted() && doc.decrypt("").is_err() {
            return Vec::new();
        }
        doc.objects.values_mut().for_each(widths);
        let pages = doc.get_pages();
        (first..=last)
            .map(|i| {
                let one = || {
                    let d = doc.get_dictionary(*pages.get(&(i as u32 + 1))?).ok()?;
                    if find(&doc, d, b"Rotate").and_then(|r| r.as_i64().ok()).is_some_and(|r| r % 360 != 0) {
                        return None;
                    }
                    let area = shape(&doc, d)?;
                    let mut t = Take::default();
                    // Si se atasca a mitad, vale lo leido hasta ahi.
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| output_doc_page(&doc, &mut t, i as u32 + 1)));
                    Some(group(&t.v, area))
                };
                one().unwrap_or_default()
            })
            .collect()
    }

    /// Junta las letras en palabras y lineas por lo que se separan.
    fn group(v: &[Char], [l, b, r, t]: [f64; 4]) -> Vec<Word> {
        let (w, h) = (r - l, t - b);
        let mut out: Vec<Word> = Vec::new();
        let mut last: Option<&Char> = None;
        let mut open = false;
        for c in v {
            let mut after = After::Space;
            if let Some(o) = last {
                let (dy, dx) = ((o.y - c.y).abs(), c.x - (o.x + o.w));
                let big = o.h.max(c.h).max(1.0);
                if dy > big * 0.5 || dx < -big {
                    (open, after) = (false, if dy > big * 1.8 || c.y > o.y + big { After::Block } else { After::Line });
                } else if dx > big * 0.18 {
                    open = false;
                }
            }
            last = Some(c);
            if c.text.trim().is_empty() {
                open = false;
                if after != After::Space {
                    if let Some(p) = out.last_mut() {
                        p.after = after;
                    }
                }
                continue;
            }
            let at = [((c.x - l) / w) as f32, ((t - c.y - c.h * 0.8) / h) as f32, ((c.x + c.w - l) / w) as f32, ((t - c.y + c.h * 0.22) / h) as f32];
            match out.last_mut().filter(|_| open) {
                Some(p) => {
                    p.text += &c.text;
                    p.at = [p.at[0], p.at[1].min(at[1]), p.at[2].max(at[2]), p.at[3].max(at[3])];
                }
                None => {
                    if let (true, Some(p)) = (after != After::Space, out.last_mut()) {
                        p.after = after;
                    }
                    out.push(Word { text: c.text.clone(), at, after: After::Space });
                }
            }
            open = true;
        }
        if let Some(p) = out.last_mut() {
            p.after = After::Block;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pruebas/muestras/hoja.pdf")
    }

    #[test]
    fn lo_que_dice_poppler() {
        let t = "<page width=\"100.0\" height=\"200.0\">\n<block>\n<line xMin=\"1\">\n<word xMin=\"10.0\" yMin=\"20.0\" xMax=\"30.0\" yMax=\"40.0\">A&amp;B</word>\n<word xMin=\"35\" yMin=\"20\" xMax=\"50\" yMax=\"40\">dos</word>\n</line>\n<line>\n<word xMin=\"10\" yMin=\"50\" xMax=\"30\" yMax=\"60\">tres</word>\n</line>\n</block>\n</page>\n<page width=\"1\" height=\"1\">\n</page>\n<page width=\"10\" height=\"10\">\n<word xMin=\"1\" yMin=\"1\" xMax=\"2\" yMax=\"2\">fin</word>\n</page>";
        let v = parse(t);
        assert_eq!((v.len(), v[1].len(), v[0][0].text.as_str(), v[0][0].at), (3, 0, "A&B", [0.1, 0.1, 0.3, 0.2]));
        assert_eq!(v[0].iter().map(|w| w.after).collect::<Vec<_>>(), [After::Space, After::Line, After::Block]);
        assert_eq!(join(&v, (0, 0, 1), (2, 0, 2)), "&B dos\ntres\n\nfi");
        assert_eq!(join(&v, (0, 1, 1), (0, 1, 2)), "o");
    }

    /// Lo propio y lo de Poppler tienen que ver lo mismo en el mismo sitio.
    #[test]
    fn el_texto_de_un_pdf() {
        let own = own::words(&sheet(), 0, 1);
        assert_eq!(own.len(), 2);
        assert!(own[0].iter().any(|w| w.text.starts_with("Reuni")), "{own:?}");
        let Some(_) = tools::find("pdftotext", &[]) else { return };
        let pop = words(&sheet(), 0, 1, &[]);
        assert_eq!(own.iter().flatten().count(), pop.iter().flatten().count());
        for (a, b) in own.iter().flatten().zip(pop.iter().flatten()) {
            assert_eq!(a.text, b.text);
            assert!(a.at.iter().zip(b.at).all(|(x, y)| (x - y).abs() < 0.02), "{a:?} {b:?}");
        }
    }

    #[test]
    fn anchos_por_tramos() {
        use pdf_extract::Object;
        let n = |i: i64| Object::Integer(i);
        let mut d = pdf_extract::Dictionary::new();
        d.set("W", Object::Array(vec![n(1), Object::Array(vec![n(500)]), n(3), n(5), n(250)]));
        let mut o = Object::Dictionary(d);
        own::widths(&mut o);
        assert_eq!(o.as_dict().unwrap().get(b"W").unwrap(), &Object::Array(vec![n(1), Object::Array(vec![n(500)]), n(3), Object::Array(vec![n(250); 3])]));
    }

    #[test]
    #[ignore]
    fn comparar_con_poppler() {
        let f = PathBuf::from(std::env::var("DOCFILES_PDF").unwrap());
        let (a, b) = (own::words(&f, 0, 0), words(&f, 0, 0, &[]));
        println!("PROPIO\n{}\n\nPOPPLER\n{}", join(&a, (0, 0, 0), (0, 60, 99)), join(&b, (0, 0, 0), (0, 60, 99)));
        let far = a[0].iter().filter(|w| !b[0].iter().any(|x| x.text == w.text && x.at.iter().zip(w.at).all(|(x, y)| (x - y).abs() < 0.02))).count();
        for (w, x) in a[0].iter().filter_map(|w| Some((w, b[0].iter().find(|x| x.text == w.text)?))).filter(|(w, x)| x.at.iter().zip(w.at).any(|(x, y)| (x - y).abs() > 0.02)).take(8) {
            println!("{w:?}\n  {:?}", x.at);
        }
        println!("{} palabras, {} en Poppler, {far} que no casan", a[0].len(), b[0].len());
    }
}
