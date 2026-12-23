use super::*;
use std::time::{Duration, UNIX_EPOCH};

fn files(v: &[&str]) -> Vec<File> {
    v.iter().map(|p| File { path: Path::new("/x").join(p), name: p.rsplit('/').next().unwrap().into(), dir: false, size: 0, modified: Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)), photo: Some(None), on: true, hand: None }).collect()
}
fn valid(n: &str) -> Result<(), &'static str> {
    if n.is_empty() || n.contains('/') { Err("Ese nombre no vale") } else { Ok(()) }
}
fn go(f: &[File], s: &[Step]) -> Vec<Row> {
    plan(f, s, &HashMap::new(), |_| false, valid, SystemTime::now())
}
fn names(f: &[File], w: What, en: Part) -> Vec<String> {
    let s = Step { en, ..Step::new(w) };
    go(f, &[s]).into_iter().zip(f).map(|(r, f)| match r {
        Row::New(s) => s,
        Row::Same(_) => f.name.clone(),
        Row::Bad(s, e) => format!("{s}!{e}"),
    }).collect()
}
fn rep(a: &str, b: &str, regex: bool, distinguir: bool) -> What {
    What::Reemplazar { buscar: a.into(), poner: b.into(), regex, distinguir }
}

#[test]
fn reemplazar() {
    let f = files(&["Foto (1).jpg", "foto.2.JPG", ".oculto", "a.tar.gz"]);
    assert_eq!(names(&f, rep("FOTO", "img", false, false), Part::Nombre), ["img (1).jpg", "img.2.JPG", ".oculto", "a.tar.gz"]);
    assert_eq!(names(&f, rep("foto", "img", false, true), Part::Nombre)[0], "Foto (1).jpg");
    // Sin expresiones, los signos son signos.
    assert_eq!(names(&f, rep("(1).", "$1", false, false), Part::Todo)[0], "Foto $1jpg");
    assert_eq!(names(&f, rep(r"(\w+) \((\d)\)", "$2-$1", true, false), Part::Nombre)[0], "1-Foto.jpg");
    assert_eq!(names(&f, rep("jpg", "jpeg", false, false), Part::Extension)[..2], ["Foto (1).jpeg", "foto.2.jpeg"]);
    assert_eq!(names(&f, rep("gz", "xz", false, false), Part::Extension)[3], "a.tar.xz");
    let s = [Step::new(rep("(", "", true, false))];
    assert!(check(&s)[0].is_some() && check(&[Step::new(rep("(", "", false, false))])[0].is_none());
    assert_eq!(go(&f, &s)[0], Row::Same(None));
    // La ñ y las tildes son letras.
    assert_eq!(names(&files(&["AÑO.txt"]), rep(r"^\w+$", "x", true, false), Part::Nombre), ["x.txt"]);
    assert_eq!(names(&files(&["AÑO.txt"]), rep("año", "x", false, false), Part::Nombre), ["x.txt"]);
}

#[test]
fn insertar_y_quitar() {
    let f = files(&["ñandú.txt"]);
    let ins = |p, desde| names(&f, What::Insertar { texto: "_".into(), posicion: p, desde }, Part::Nombre).remove(0);
    assert_eq!([ins(0, Side::Principio), ins(1, Side::Principio), ins(0, Side::Final), ins(1, Side::Final), ins(99, Side::Final)], ["_ñandú.txt", "ñ_andú.txt", "ñandú_.txt", "ñand_ú.txt", "_ñandú.txt"]);
    let cut = |p, n, desde| names(&f, What::Quitar { posicion: p, cuantos: n, desde }, Part::Nombre).remove(0);
    assert_eq!([cut(0, 1, Side::Principio), cut(1, 2, Side::Principio), cut(0, 1, Side::Final), cut(1, 2, Side::Final), cut(9, 9, Side::Final)], ["andú.txt", "ñdú.txt", "ñand.txt", "ñaú.txt", "ñandú.txt"]);
    assert_eq!(cut(0, 99, Side::Principio), ".txt");
}

#[test]
fn numerar() {
    let mut f = files(&["a/uno.txt", "a/dos.txt", "b/tres.txt", "b/cuatro.txt"]);
    let num = |salto, por_carpeta, lugar| What::Numerar { cuenta: Count { inicio: 10, salto, cifras: 3, por_carpeta }, lugar, separador: "-".into() };
    assert_eq!(names(&f, num(5, false, Place::Delante), Part::Nombre), ["010-uno.txt", "015-dos.txt", "020-tres.txt", "025-cuatro.txt"]);
    assert_eq!(names(&f, num(1, true, Place::Detras), Part::Nombre), ["uno-010.txt", "dos-011.txt", "tres-010.txt", "cuatro-011.txt"]);
    // Los quitados no gastan numero.
    f[1].on = false;
    assert_eq!(names(&f, num(1, false, Place::Sustituye), Part::Nombre), ["010.txt", "dos.txt", "011.txt", "012.txt"]);
    assert_eq!(names(&f, num(-10, false, Place::Sustituye), Part::Nombre)[3], "-010.txt");
}

#[test]
fn fechas() {
    let t = NaiveDateTime::parse_from_str("2026-02-03 04:05:06", "%Y-%m-%d %H:%M:%S").unwrap();
    assert_eq!(date(&t, "AAAA-MM-DD hh.mm.ss"), "2026-02-03 04.05.06");
    assert_eq!(date(&t, "DDDD D de MMMM, AA MMM"), "martes 3 de febrero, 26 feb");
    let mut f = files(&["a.jpg", "b.jpg", "c.jpg"]);
    f[0].photo = Some(Some(t));
    f[2].photo = None;
    let s = [Step::new(What::Fecha { cual: When::Foto, formato: FORMAT.into(), lugar: Place::Delante, separador: " ".into() })];
    assert!(s[0].photo());
    assert_eq!(go(&f, &s), [Row::New("2026-02-03 a.jpg".into()), Row::Same(Some("no lleva fecha de la foto")), Row::Same(Some("mirando la fecha de la foto…"))]);
    assert!(names(&f, What::Fecha { cual: When::Modificado, formato: "AAAA".into(), lugar: Place::Detras, separador: String::new() }, Part::Nombre)[0].starts_with("a2023"));
}

#[test]
fn letras() {
    let f = files(&["EL ÁRBOL d'or_dos.TXT"]);
    let c = |como, en| names(&f, What::Letras { como }, en).remove(0);
    assert_eq!(c(Case::Minusculas, Part::Todo), "el árbol d'or_dos.txt");
    assert_eq!(c(Case::Titulo, Part::Nombre), "El Árbol D'or_Dos.TXT");
    assert_eq!(c(Case::Frase, Part::Nombre), "El árbol d'or_dos.TXT");
    assert_eq!(c(Case::Minusculas, Part::Extension), "EL ÁRBOL d'or_dos.txt");
}

#[test]
fn plantilla_y_varios_pasos() {
    let f = files(&["viaje/IMG 1.JPG", "viaje/IMG 2.JPG"]);
    let t = |s: &str| What::Plantilla { texto: s.into(), cuenta: Count { inicio: 5, ..Count::default() } };
    assert_eq!(names(&f, t("{carpeta} {n:03} ({nombre}) {ext}"), Part::Nombre)[1], "viaje 006 (IMG 2) JPG.JPG");
    assert!(names(&f, t("{modificado:AAAA}_{n}"), Part::Nombre)[0].ends_with("_05.JPG"));
    for bad in ["{nada}", "{n", "{n:x}", "{nombre:3}"] {
        assert!(check(&[Step::new(t(bad))])[0].is_some(), "{bad}");
    }
    assert!(Step::new(t("{foto}")).photo() && !Step::new(t("{fecha}")).photo());
    let s = [Step::new(rep("img ", "foto_", false, false)), Step { en: Part::Extension, ..Step::new(What::Letras { como: Case::Minusculas }) }, Step::new(What::Numerar { cuenta: Count::default(), lugar: Place::Delante, separador: "_".into() })];
    assert_eq!(go(&f, &s)[0], Row::New("01_foto_1.jpg".into()));
}

#[test]
fn choques() {
    let mut f = files(&["a", "b", "c"]);
    let bad = |r: &Row| matches!(r, Row::Bad(..));
    // Dos iguales, y uno que choca con otro que no se toca.
    f[0].hand = Some("x".into());
    f[1].hand = Some("x".into());
    assert!(go(&f, &[]).iter().map(bad).eq([true, true, false]));
    f[1].hand = Some("c".into());
    assert!(go(&f, &[]).iter().map(bad).eq([false, true, false]));
    // Cambiarse los nombres entre si vale.
    f[0].hand = Some("b".into());
    f[1].hand = Some("c".into());
    f[2].hand = Some("a".into());
    assert!(!go(&f, &[]).iter().any(bad));
    // Lo que hay en la carpeta y no esta en la lista.
    let there = HashMap::from([(PathBuf::from("/x"), HashSet::from(["a".to_string(), "b".into(), "c".into(), "Otro".into()]))]);
    let f = {
        let mut f = files(&["a"]);
        f[0].hand = Some("otro".into());
        f
    };
    let p = |low: bool| plan(&f, &[], &there, |_| low, valid, SystemTime::now());
    assert!(!bad(&p(false)[0]) && bad(&p(true)[0]));
    // Solo mayusculas.
    let mut g = files(&["a"]);
    g[0].hand = Some("A".into());
    assert_eq!(plan(&g, &[], &there, |_| true, valid, SystemTime::now()), [Row::New("A".into())]);
    g[0].hand = Some("a/b".into());
    assert!(bad(&go(&g, &[])[0]));
    g[0].hand = Some("ñ".repeat(200));
    assert!(bad(&go(&g, &[])[0]));
}

#[test]
fn lo_que_cambia_y_guardar() {
    assert_eq!(changed("foto 1.jpg", "foto 01.jpg"), (5, 6));
    assert_eq!(changed("aa", "aaa"), (2, 3));
    assert_eq!(changed("añb", "aéb"), (1, 3));
    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct F {
        pasos: Vec<Step>,
    }
    let f = F { pasos: What::all().map(Step::new).to_vec() };
    let s = toml::to_string(&f).unwrap();
    assert_eq!(toml::from_str::<F>(&s).unwrap(), f, "{s}");
}
