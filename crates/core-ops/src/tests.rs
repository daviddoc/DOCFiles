use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, UNIX_EPOCH};

use crate::*;

static N: AtomicU64 = AtomicU64::new(0);

/// Una carpeta de pruebas con su cola. `other` esta en otro disco si el sistema tiene uno a mano.
struct T {
    dir: PathBuf,
    other: PathBuf,
    q: Queue,
    rx: Receiver<Done>,
}

impl T {
    fn new() -> Self {
        let n = format!("ops-{}-{}", std::process::id(), N.fetch_add(1, Relaxed));
        // En la carpeta personal, para que la papelera sea la de siempre.
        let home = PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap());
        let dir = home.join(format!(".prueba-{n}"));
        let shm = Path::new("/dev/shm");
        let other = if shm.is_dir() { shm.join(&n) } else { dir.join("otro") };
        fs::create_dir_all(dir.join("dst")).unwrap();
        fs::create_dir_all(&other).unwrap();
        let (tx, rx): (Sender<Done>, _) = std::sync::mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        let q = Queue::new(Some(dir.join("diario")), move |d| drop(tx.lock().unwrap().send(d)));
        Self { dir, other, q, rx }
    }
    fn at(&self, p: &str) -> PathBuf {
        match p.strip_prefix("otro/") {
            Some(r) => self.other.join(r),
            None if p == "otro" => self.other.clone(),
            None => self.dir.join(p),
        }
    }
    fn put(&self, p: &str, s: &str) -> PathBuf {
        let f = self.at(p);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, s).unwrap();
        f
    }
    fn read(&self, p: &str) -> String {
        fs::read_to_string(self.at(p)).unwrap_or_else(|e| format!("<{:?}>", e.kind()))
    }
    fn has(&self, p: &str) -> bool {
        fs::symlink_metadata(self.at(p)).is_ok()
    }
    fn ls(&self, p: &str) -> Vec<String> {
        let mut v: Vec<_> = fs::read_dir(self.at(p)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }
    fn run(&self, t: Task) -> Done {
        self.q.add(t);
        let d = self.rx.recv_timeout(Duration::from_secs(30)).unwrap();
        crate::track::squares(&d);
        d
    }
    fn go(&self, kind: Kind, items: &[&str], dest: &str) -> Done {
        self.run(Task::Transfer { kind, items: items.iter().map(|i| self.at(i)).collect(), dest: self.at(dest) })
    }
    fn undo(&self, d: &Done) -> Done {
        let u = self.run(Task::Undo { title: d.title.clone(), steps: d.steps.clone() });
        assert_eq!(u.errors, Vec::<String>::new());
        u
    }
    fn age(&self, p: &str, secs: u64) {
        File::options().write(true).open(self.at(p)).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
    }
}

impl Drop for T {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
        let _ = fs::remove_dir_all(&self.other);
    }
}

fn clean(d: &Done) {
    assert!(d.errors.is_empty() && d.conflicts.is_empty() && !d.cancelled, "{d:?}");
}

#[test]
fn copia_un_arbol_con_fecha_y_sin_temporales() {
    let t = T::new();
    t.put("src/a/ñ 1.txt", "uno");
    t.put("src/b.txt", "dos");
    t.age("src/a/ñ 1.txt", 1_000_000_000);
    let d = t.go(Kind::Copy, &["src"], "dst");
    clean(&d);
    assert_eq!((d.ok, t.read("dst/src/a/ñ 1.txt").as_str(), t.read("src/b.txt").as_str()), (1, "uno", "dos"));
    assert_eq!(fs::metadata(t.at("dst/src/a/ñ 1.txt")).unwrap().modified().unwrap(), UNIX_EPOCH + Duration::from_secs(1_000_000_000));
    assert_eq!((t.ls("dst"), t.ls("dst/src")), (vec!["src".into()], vec!["a".into(), "b.txt".into()]));
    // El diario no deja nada al acabar bien.
    assert!(t.ls("diario/trabajos").is_empty());
}

#[test]
fn muchos_archivos_en_paralelo() {
    let t = T::new();
    for i in 0..500 {
        t.put(&format!("src/{}/{i}", i % 7), &i.to_string());
    }
    for (kind, to) in [(Kind::Copy, "dst"), (Kind::Move, "otro")] {
        clean(&t.go(kind, &["src"], to));
        for i in 0..500 {
            assert_eq!(t.read(&format!("{to}/src/{}/{i}", i % 7)), i.to_string());
        }
    }
    assert!(!t.has("src"));
}

#[test]
fn mover_y_deshacer_en_el_mismo_disco_y_en_otro() {
    for to in ["dst", "otro"] {
        let t = T::new();
        t.put("src/a/x.txt", "uno");
        t.put("suelto", "dos");
        let d = t.go(Kind::Move, &["src", "suelto"], to);
        clean(&d);
        assert_eq!((t.read(&format!("{to}/src/a/x.txt")).as_str(), t.has("src"), t.has("suelto")), ("uno", false, false));
        assert_eq!(d.steps.len(), 2, "{:?}", d.steps);
        t.undo(&d);
        assert_eq!((t.read("src/a/x.txt").as_str(), t.read("suelto").as_str()), ("uno", "dos"));
        assert!(!t.has(&format!("{to}/src")) && !t.has(&format!("{to}/suelto")));
    }
}

#[test]
fn los_choques_se_apartan_y_el_resto_sigue() {
    for kind in [Kind::Copy, Kind::Move] {
        let t = T::new();
        for f in ["a", "b", "c"] {
            t.put(&format!("src/{f}"), "nuevo");
        }
        t.put("dst/b", "viejo");
        let d = t.go(kind, &["src/a", "src/b", "src/c"], "dst");
        assert_eq!((d.ok, d.conflicts.len(), d.errors.len()), (2, 1, 0));
        assert_eq!((t.read("dst/a").as_str(), t.read("dst/b").as_str(), t.read("dst/c").as_str(), t.read("src/b").as_str()), ("nuevo", "viejo", "nuevo", "nuevo"));
    }
}

#[test]
fn las_cuatro_respuestas_a_un_choque() {
    for (kind, to) in [(Kind::Copy, "dst"), (Kind::Move, "dst"), (Kind::Move, "otro")] {
        for (choice, newer) in [(Choice::KeepBoth, true), (Choice::Replace, false), (Choice::Newer, true), (Choice::Newer, false), (Choice::Skip, true)] {
            let t = T::new();
            t.put("src/x.txt", "nuevo");
            t.put(&format!("{to}/x.txt"), "viejo");
            t.age("src/x.txt", if newer { 2_000 } else { 1_000 });
            t.age(&format!("{to}/x.txt"), 1_500);
            let c = t.go(kind, &["src/x.txt"], to).conflicts;
            let d = t.run(Task::Resolve(c.into_iter().map(|c| (c, choice)).collect()));
            clean(&d);
            let (one, two) = (t.read(&format!("{to}/x.txt")), t.has(&format!("{to}/x (2).txt")));
            let replaced = choice == Choice::Replace || (choice == Choice::Newer && newer);
            let what = format!("{kind:?} {to} {choice:?} {newer}");
            assert_eq!((one.as_str(), two), (if replaced { "nuevo" } else { "viejo" }, choice == Choice::KeepBoth), "{what}");
            let gone = kind == Kind::Move && (replaced || choice == Choice::KeepBoth);
            assert_eq!(t.has("src/x.txt"), !gone, "{what}");
            assert_eq!(t.ls(to).iter().filter(|n| n.contains("part")).count(), 0);
            // Lo sobrescrito vuelve al deshacer.
            let trashed = d.steps.iter().any(|s| matches!(s, Step::Trashed { .. }));
            if trashed || !replaced {
                t.undo(&d);
                assert_eq!((t.read(&format!("{to}/x.txt")).as_str(), t.read("src/x.txt").as_str()), ("viejo", "nuevo"), "{what}");
                assert!(!t.has(&format!("{to}/x (2).txt")));
            } else {
                assert_eq!(to, "otro", "{what}: deberia haber papelera");
            }
        }
    }
}

#[test]
fn dos_carpetas_iguales_se_juntan_y_se_puede_deshacer() {
    let t = T::new();
    t.put("src/c/nuevo", "1");
    t.put("src/c/sub/n", "2");
    t.put("dst/c/viejo", "3");
    t.put("dst/c/sub/v", "4");
    let d = t.go(Kind::Move, &["src/c"], "dst");
    clean(&d);
    assert_eq!((t.ls("dst/c"), t.ls("dst/c/sub")), (vec!["nuevo".into(), "sub".into(), "viejo".into()], vec!["n".into(), "v".into()]));
    assert!(!t.has("src/c"));
    t.undo(&d);
    assert_eq!((t.read("src/c/nuevo").as_str(), t.read("src/c/sub/n").as_str()), ("1", "2"));
    assert_eq!((t.ls("dst/c"), t.ls("dst/c/sub")), (vec!["sub".into(), "viejo".into()], vec!["v".into()]));
}

#[test]
fn con_un_choque_dentro_la_carpeta_de_origen_se_queda() {
    let t = T::new();
    t.put("src/c/igual", "nuevo");
    t.put("src/c/otro", "x");
    t.put("dst/c/igual", "viejo");
    let d = t.go(Kind::Move, &["src/c"], "dst");
    assert_eq!((d.conflicts.len(), t.ls("src/c")), (1, vec!["igual".to_string()]));
    assert_eq!(t.read("dst/c/igual"), "viejo");
}

#[test]
fn duplicar_en_la_misma_carpeta() {
    let t = T::new();
    t.put("dst/a.tar.gz", "1");
    t.put("dst/v1.2/x", "2");
    clean(&t.go(Kind::Copy, &["dst/a.tar.gz", "dst/v1.2"], "dst"));
    assert_eq!(t.ls("dst"), ["a.tar (2).gz", "a.tar.gz", "v1.2", "v1.2 (2)"]);
    // Mover algo a donde ya esta no hace nada.
    clean(&t.go(Kind::Move, &["dst/a.tar.gz"], "dst"));
    assert_eq!(t.ls("dst").len(), 4);
}

#[test]
fn una_carpeta_no_entra_en_si_misma() {
    for kind in [Kind::Copy, Kind::Move] {
        let t = T::new();
        t.put("dst/sub/n", "1");
        let d = t.go(kind, &["dst"], "dst/sub");
        assert_eq!((d.ok, d.errors.len()), (0, 1));
        assert_eq!(t.read("dst/sub/n"), "1");
    }
}

#[test]
fn sobrescribir_no_destruye_el_origen_que_esta_dentro() {
    let t = T::new();
    t.put("dst/x/x", "dato");
    let d = t.go(Kind::Move, &["dst/x/x"], "dst");
    let r = t.run(Task::Resolve(d.conflicts.into_iter().map(|c| (c, Choice::Replace)).collect()));
    assert_eq!((r.ok, r.errors.len(), t.read("dst/x/x").as_str()), (0, 1, "dato"));
}

#[test]
fn si_falta_uno_se_hace_el_resto() {
    let t = T::new();
    t.put("si", "1");
    let d = t.go(Kind::Move, &["no", "si"], "dst");
    assert_eq!((d.ok, d.errors.len(), t.read("dst/si").as_str()), (1, 1, "1"));
    assert!(d.errors[0].ends_with("ya no existe"));
}

#[test]
fn cancelar_a_mitad_no_pierde_nada() {
    for (kind, to) in [(Kind::Copy, "dst"), (Kind::Move, "otro")] {
        let t = T::new();
        for i in 0..2000 {
            t.put(&format!("src/{i}"), "contenido");
        }
        t.q.add(Task::Transfer { kind, items: vec![t.at("src")], dest: t.at(to) });
        let j = t.q.jobs();
        while j[0].progress.done.load(Relaxed) < 200 && !t.q.jobs().is_empty() {}
        t.q.cancel(j[0].id);
        let d = t.rx.recv().unwrap();
        if d.cancelled && d.ok == 0 {
            assert_eq!(t.ls("src").len(), 2000);
            assert!(t.ls(&format!("{to}/src")).iter().all(|n| !n.contains("part")));
            t.undo(&d);
            assert!(!t.has(&format!("{to}/src")));
        }
    }
}

#[test]
fn papelera_y_deshacer() {
    let t = T::new();
    t.put("a.txt", "uno");
    t.put("carpeta/dentro", "dos");
    let d = t.run(Task::Trash(vec![t.at("a.txt"), t.at("carpeta")]));
    clean(&d);
    assert!(d.ok == 2 && !t.has("a.txt") && !t.has("carpeta"));
    // Queda apuntado en la actividad: lo de arriba, no lo que lleve dentro.
    let lines = d.progress.track.look().lines.iter().map(|l| (l.path.clone(), l.size, l.deed, l.fate)).collect::<Vec<_>>();
    assert_eq!(lines, [(t.at("a.txt"), 3, Deed::Bin, Fate::Done), (t.at("carpeta"), 0, Deed::Bin, Fate::Done)]);
    assert_eq!(d.what, crate::What::Delete);
    t.undo(&d);
    assert_eq!((t.read("a.txt").as_str(), t.read("carpeta/dentro").as_str()), ("uno", "dos"));
}

#[test]
fn borrar_del_todo_y_carpetas_protegidas() {
    let t = T::new();
    t.put("c/x", "1");
    let mut p = fs::metadata(t.at("c/x")).unwrap().permissions();
    p.set_readonly(true);
    fs::set_permissions(t.at("c/x"), p).unwrap();
    clean(&t.run(Task::Delete(vec![t.at("c")])));
    assert!(!t.has("c"));
    let home = PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap());
    let root = home.ancestors().last().unwrap().to_path_buf();
    for p in [home.clone(), home.parent().unwrap().into(), root] {
        // Solo la papelera: si la proteccion fallara, que no sea aqui donde se borre todo.
        let d = t.run(Task::Trash(vec![p]));
        assert_eq!((d.ok, d.errors.len()), (0, 1));
    }
}

#[test]
fn crear_y_renombrar() {
    let t = T::new();
    let new = |s: &str| t.run(Task::Create { dir: t.at("dst"), text: s.into() });
    let d = new("docs/2026/notas.md");
    clean(&d);
    assert_eq!((t.read("dst/docs/2026/notas.md").as_str(), d.select.clone()), ("", Some(t.at("dst/docs"))));
    t.undo(&d);
    assert!(t.ls("dst").is_empty());
    clean(&new("solo/carpetas/"));
    assert!(t.at("dst/solo/carpetas").is_dir());
    clean(&new("solo/otro.txt"));
    for bad in ["", "../fuera", "/etc/x", "a//b", "solo/", "solo/otro.txt"] {
        assert_eq!(new(bad).errors.len(), 1, "{bad}");
    }
    t.put("dst/uno", "1");
    t.put("dst/dos", "2");
    let ren = |a: &str, b: &str| t.run(Task::Rename { from: t.at(a), name: b.into() });
    assert_eq!(ren("dst/uno", "dos").errors, ["dos: ya existe"]);
    assert_eq!(ren("dst/uno", "a/b").errors.len(), 1);
    let d = ren("dst/uno", "UNO");
    clean(&d);
    assert!(t.ls("dst").contains(&"UNO".to_string()));
    t.undo(&d);
    assert_eq!(t.read("dst/uno"), "1");
}

#[test]
fn deshacer_no_pisa_lo_que_ha_llegado_despues() {
    let t = T::new();
    t.put("x", "mio");
    let d = t.go(Kind::Move, &["x"], "dst");
    t.put("x", "otro");
    let u = t.run(Task::Undo { title: String::new(), steps: d.steps });
    assert_eq!((u.errors.len(), t.read("x").as_str(), t.read("dst/x").as_str()), (1, "otro", "mio"));
}

#[test]
fn un_trabajo_cortado_se_cuenta_y_se_limpia() {
    let t = T::new();
    let part = t.put("dst/.docfiles-1-1.part", "medio");
    let real = t.put("dst/importante.txt", "no tocar");
    t.put("diario/trabajos/1-1.txt", &format!("Copiar «x» a y\n{}\n{}\n", part.display(), real.display()));
    // Uno vivo, de otra ventana.
    let live = crate::journal::Journal::start(Some(&t.at("diario")), 7, "vivo");
    assert_eq!(orphans(&t.at("diario")), ["Copiar «x» a y"]);
    assert_eq!(t.ls("dst"), ["importante.txt"]);
    assert_eq!(t.ls("diario/trabajos").len(), 1);
    drop(live);
    assert!(t.ls("diario/trabajos").is_empty());
}

#[test]
fn nombres() {
    assert_eq!(clean_name("../../etc/x.sh"), "x.sh");
    assert_eq!(clean_name("a:b?.png"), "a_b_.png");
    assert_eq!(clean_name(".."), "sin nombre");
    assert!(valid_name("notas.md").is_ok() && valid_name("..").is_err() && valid_name(" ").is_err());
    assert_eq!(valid_name("con.txt").is_err(), cfg!(windows));
    let t = T::new();
    for _ in 0..2 {
        clean(&t.run(Task::Save { dir: t.at("dst"), name: "web.png".into(), data: b"1".to_vec() }));
    }
    assert_eq!(t.ls("dst"), ["web (2).png", "web.png"]);
}

#[cfg(unix)]
#[test]
fn enlaces_permisos_y_carpetas_ilegibles() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    for (kind, to) in [(Kind::Copy, "dst"), (Kind::Move, "otro")] {
        let t = T::new();
        t.put("src/f", "1");
        fs::set_permissions(t.at("src/f"), fs::Permissions::from_mode(0o750)).unwrap();
        symlink(".", t.at("src/bucle")).unwrap();
        symlink("/no/existe", t.at("src/roto")).unwrap();
        clean(&t.go(kind, &["src"], to));
        assert_eq!(fs::read_link(t.at(&format!("{to}/src/bucle"))).unwrap(), Path::new("."));
        assert_eq!(fs::read_link(t.at(&format!("{to}/src/roto"))).unwrap(), Path::new("/no/existe"));
        assert_eq!(fs::metadata(t.at(&format!("{to}/src/f"))).unwrap().permissions().mode() & 0o777, 0o750);
        assert_eq!(t.has("src"), kind == Kind::Copy);
    }
    // Borrar un enlace a una carpeta quita el enlace, no la carpeta.
    let t = T::new();
    t.put("real/x", "1");
    symlink(t.at("real"), t.at("enlace")).unwrap();
    clean(&t.run(Task::Delete(vec![t.at("enlace")])));
    clean(&t.run(Task::Create { dir: t.at("dst"), text: "z".into() }));
    assert_eq!((t.has("enlace"), t.read("real/x").as_str()), (false, "1"));
}

#[cfg(target_os = "linux")]
#[test]
fn disco_lleno_al_mover_conserva_el_original() {
    let e = std::io::Write::write_all(&mut File::options().write(true).open("/dev/full").unwrap(), b"x").unwrap_err();
    assert_eq!(explain(&e), "no queda espacio en el disco");
    // /proc no admite archivos: falla la copia a otro disco.
    let t = T::new();
    t.put("src/x", "1");
    let d = t.go(Kind::Move, &["src"], "../../proc");
    assert!(d.ok == 0 && !d.errors.is_empty() && t.read("src/x") == "1", "{d:?}");
}

#[test]
fn cada_disco_su_cola() {
    let t = T::new();
    t.put("a", "1");
    t.put("otro/b", "1");
    // Tres trabajos en el mismo disco acaban en el orden en que se pidieron.
    for i in 0..3 {
        t.put(&format!("n{i}"), "1");
        t.q.add(Task::Transfer { kind: Kind::Copy, items: vec![t.at(&format!("n{i}"))], dest: t.at("dst") });
    }
    for i in 0..3 {
        assert!(t.rx.recv().unwrap().title.contains(&format!("n{i}")));
    }
    assert!(t.q.jobs().is_empty());
}

#[test]
fn renombrar_en_bloque() {
    let t = T::new();
    let all = |v: &[(&str, &str)]| t.run(Task::RenameAll(v.iter().map(|(a, b)| (t.at(a), b.to_string())).collect()));
    for n in ["1", "2", "3", "4"] {
        t.put(&format!("dst/{n}"), n);
    }
    // Una cadena, un corro y un nombre nuevo.
    let d = all(&[("dst/1", "2"), ("dst/2", "3"), ("dst/3", "1"), ("dst/4", "cinco")]);
    clean(&d);
    assert_eq!((d.ok, d.select.clone()), (4, Some(t.at("dst/2"))));
    assert_eq!(["dst/1", "dst/2", "dst/3", "dst/cinco"].map(|p| t.read(p)), ["3", "1", "2", "4"]);
    assert_eq!(t.ls("dst").len(), 4);
    t.undo(&d);
    assert_eq!(["dst/1", "dst/2", "dst/3", "dst/4"].map(|p| t.read(p)), ["1", "2", "3", "4"]);
    // Uno choca con algo de fuera de la lista: los demas siguen, y no se pisa nada.
    let d = all(&[("dst/1", "4"), ("dst/2", "a/b"), ("dst/3", "tres")]);
    assert_eq!((d.ok, d.errors.len(), t.read("dst/4").as_str(), t.read("dst/1").as_str(), t.read("dst/tres").as_str()), (1, 2, "4", "1", "3"));
    // Una carpeta y lo que lleva dentro.
    t.put("dst/c/d/x", "x");
    let d = all(&[("dst/c", "C2"), ("dst/c/d", "D2"), ("dst/c/d/x", "X2")]);
    clean(&d);
    assert_eq!(t.read("dst/C2/D2/X2"), "x");
    t.undo(&d);
    assert_eq!(t.read("dst/c/d/x"), "x");
    // Solo mayusculas, tambien intercambiadas.
    t.put("dst/m", "m");
    clean(&all(&[("dst/m", "M")]));
    assert!(t.ls("dst").contains(&"M".to_string()));
}

/// Pone la fecha de un archivo, en segundos.
fn date(p: &Path, secs: u64) {
    File::options().write(true).open(p).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
}
fn see(t: &T, content: bool) -> Report {
    compare(&t.at("a"), &t.at("b"), content, &Progress::default(), &AtomicU64::new(0)).unwrap()
}
fn list(t: &T, r: &Report) -> Vec<(String, State)> {
    r.diffs.iter().map(|d| (d.a.strip_prefix(t.at("a")).unwrap().to_string_lossy().replace('\\', "/"), d.state.clone())).collect()
}
fn ops(r: &Report, to_b: bool, mirror: bool) -> Vec<Op> {
    r.diffs
        .iter()
        .map(|d| {
            let (src, dst, from, there) = if to_b { (&d.a, &d.b, &d.left, &d.right) } else { (&d.b, &d.a, &d.right, &d.left) };
            Op { act: d.act(to_b, mirror), src: src.clone(), dst: dst.clone(), from: from.clone(), there: there.clone() }
        })
        .filter(|o| o.act != Act::Nothing)
        .collect()
}
fn sync(t: &T, r: &Report, to_b: bool, mirror: bool) -> Done {
    let (from, to) = if to_b { (t.at("a"), t.at("b")) } else { (t.at("b"), t.at("a")) };
    t.run(Task::Sync { from, to, ops: ops(r, to_b, mirror) })
}
/// Dos carpetas con un poco de todo.
fn two() -> T {
    let t = T::new();
    for (p, s, d) in [("a/igual", "x", 100), ("b/igual", "x", 101), ("a/nuevo/sub/n.txt", "n", 100), ("a/mas nuevo", "a", 500), ("b/mas nuevo", "b!", 100), ("a/viejo", "a", 100), ("b/viejo", "b!", 500), ("a/raro", "uno", 100), ("b/raro", "dos!", 100), ("b/sobra/x/s.txt", "s", 100), ("b/sobra.txt", "s", 100), ("a/com/un", "1", 100), ("b/com/un", "2", 100)] {
        date(&t.put(p, s), d);
    }
    t
}

#[test]
fn comparar() {
    let t = two();
    let r = see(&t, false);
    use State::*;
    let s = |v: &[(&str, State)]| v.iter().map(|(n, s)| (n.to_string(), s.clone())).collect::<Vec<_>>();
    assert_eq!(list(&t, &r), s(&[("mas nuevo", NewerA), ("nuevo", OnlyA), ("nuevo/sub", OnlyA), ("nuevo/sub/n.txt", OnlyA), ("raro", Other), ("sobra", OnlyB), ("sobra/x", OnlyB), ("sobra/x/s.txt", OnlyB), ("sobra.txt", OnlyB), ("viejo", NewerB)]));
    assert_eq!((r.same, r.empty), (2, [false, false]));
    // Mismo tamaño y misma fecha: solo leyendolos se ve que no son iguales.
    let r = see(&t, true);
    assert!(list(&t, &r).contains(&("com/un".into(), Other)) && r.same == 1);
    // Una dentro de otra, o la misma.
    let c = |a: &str, b: &str| compare(&t.at(a), &t.at(b), false, &Progress::default(), &AtomicU64::new(0)).is_err();
    assert!(c("a", "a") && c("a", "a/com") && c("b/com", "b") && c("a", "no existe"));
}
#[test]
fn espejo_y_vuelta_atras() {
    let t = two();
    let d = sync(&t, &see(&t, false), true, true);
    assert!(d.errors.is_empty() && !d.lasting, "{d:?}");
    assert_eq!(t.ls("b"), ["com", "igual", "mas nuevo", "nuevo", "raro", "viejo"]);
    assert_eq!((t.read("b/mas nuevo"), t.read("b/viejo"), t.read("b/raro"), t.read("b/nuevo/sub/n.txt")), ("a".into(), "a".into(), "uno".into(), "n".into()));
    let r = see(&t, false);
    assert!(r.diffs.is_empty(), "{:?}", r.diffs);
    // Deshacerlo lo deja como estaba.
    let u = t.run(Task::Undo { title: String::new(), steps: d.steps });
    assert!(u.errors.is_empty(), "{u:?}");
    assert_eq!(t.ls("b"), ["com", "igual", "mas nuevo", "raro", "sobra", "sobra.txt", "viejo"]);
    assert_eq!((t.read("b/mas nuevo"), t.read("b/viejo"), t.read("b/sobra/x/s.txt")), ("b!".into(), "b!".into(), "s".into()));
}
#[test]
fn actualizar_no_borra_ni_pisa_lo_mas_nuevo() {
    let t = two();
    let d = sync(&t, &see(&t, false), true, false);
    assert!(d.errors.is_empty(), "{d:?}");
    assert_eq!(t.ls("b"), ["com", "igual", "mas nuevo", "nuevo", "raro", "sobra", "sobra.txt", "viejo"]);
    assert_eq!((t.read("b/mas nuevo"), t.read("b/viejo"), t.read("b/raro")), ("a".into(), "b!".into(), "dos!".into()));
    // Y en la otra direccion.
    let d = sync(&t, &see(&t, false), false, false);
    assert!(d.errors.is_empty(), "{d:?}");
    assert_eq!((t.read("a/viejo"), t.read("a/sobra/x/s.txt"), t.read("a/raro")), ("b!".into(), "s".into(), "uno".into()));
}
#[test]
fn lo_que_cambia_despues_de_comparar_no_se_toca() {
    let t = two();
    let r = see(&t, false);
    t.put("b/mas nuevo", "recien escrito");
    t.put("b/sobra.txt", "tambien");
    t.put("b/sobra/x/otro.txt", "nadie lo ha visto");
    t.put("b/nuevo/sub/n.txt", "aparecido");
    let d = sync(&t, &r, true, true);
    // Con errores al copiar no se borra nada.
    assert_eq!(d.errors.len(), 3, "{d:?}");
    assert_eq!((t.read("b/mas nuevo"), t.read("b/sobra.txt"), t.read("b/nuevo/sub/n.txt"), t.read("b/raro")), ("recien escrito".into(), "tambien".into(), "aparecido".into(), "uno".into()));
    assert!(t.has("b/sobra/x/s.txt"));
    // Solo los borrados: de una carpeta con algo nuevo se quita lo que se vio.
    let v: Vec<Op> = ops(&r, true, true).into_iter().filter(|o| o.act == Act::Remove).collect();
    let d = t.run(Task::Sync { from: t.at("a"), to: t.at("b"), ops: v });
    assert_eq!((d.errors.len(), d.ok), (1, 1), "{d:?}");
    assert_eq!((t.ls("b/sobra/x"), t.has("b/sobra.txt")), (vec!["otro.txt".to_string()], true));
}
#[test]
fn quitar_cosas_de_la_lista() {
    let t = two();
    // Sin la carpeta, pero con su archivo; y la que sobra, salvo un archivo.
    let v: Vec<Op> = ops(&see(&t, false), true, true).into_iter().filter(|o| !o.dst.ends_with("nuevo") && !o.dst.ends_with("sub") && !o.dst.ends_with("s.txt")).collect();
    let d = t.run(Task::Sync { from: t.at("a"), to: t.at("b"), ops: v });
    assert!(d.errors.is_empty(), "{d:?}");
    assert_eq!((t.read("b/nuevo/sub/n.txt"), t.read("b/sobra/x/s.txt"), t.has("b/sobra.txt")), ("n".into(), "s".into(), false));
}
#[cfg(unix)]
#[test]
fn una_carpeta_ilegible_no_cuenta_como_vacia() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let t = two();
    t.put("a/cerrada/x", "1");
    t.put("b/cerrada/x", "1");
    t.put("b/cerrada/y", "1");
    symlink("igual", t.at("a/enlace")).unwrap();
    symlink("viejo", t.at("b/enlace")).unwrap();
    symlink("com", t.at("a/a carpeta")).unwrap();
    fs::set_permissions(t.at("a/cerrada"), fs::Permissions::from_mode(0)).unwrap();
    let root = fs::read_dir(t.at("a/cerrada")).is_ok();
    let r = see(&t, false);
    if !root {
        assert!(r.diffs.iter().any(|d| d.a.ends_with("cerrada") && matches!(d.state, State::Skip(_))));
        assert!(!r.diffs.iter().any(|d| d.a.ends_with("cerrada/y")));
    }
    fs::set_permissions(t.at("a/cerrada"), fs::Permissions::from_mode(0o755)).unwrap();
    let d = sync(&t, &see(&t, false), true, true);
    assert!(d.errors.is_empty(), "{d:?}");
    assert_eq!((fs::read_link(t.at("b/enlace")).unwrap(), fs::read_link(t.at("b/a carpeta")).unwrap()), ("igual".into(), "com".into()));
}

#[test]
fn las_huellas_y_la_que_se_pega() {
    let t = T::new();
    let f = t.put("a", "abc");
    let s = sums(&f, &Progress::default()).unwrap();
    assert_eq!((s.md5.as_str(), s.sha1.as_str()), ("900150983cd24fb0d6963f7d28e17f72", "a9993e364706816aba3e25717850c26c9cd0d89d"));
    assert_eq!((s.sha256.as_str(), s.blake3.as_str()), ("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"));
    for x in ["900150983CD24FB0 D6963F7D28E17F72", "sha256: ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad ", "a9993e364706816aba3e25717850c26c9cd0d89d  *archivo.iso"] {
        assert!(s.matches(x).is_some(), "{x}");
    }
    assert!(s.matches("").is_none() && s.matches("900150983cd24fb0").is_none());
}

#[cfg(unix)]
#[test]
fn permisos_por_dentro_y_deshacer() {
    use std::os::unix::fs::PermissionsExt;
    let t = T::new();
    let mode = |p: &str| fs::metadata(t.at(p)).unwrap().permissions().mode() & 0o777;
    let set = |p: &str, m| fs::set_permissions(t.at(p), fs::Permissions::from_mode(m)).unwrap();
    t.put("d/s/uno.txt", "1");
    t.put("d/guion.sh", "2");
    t.put("fuera.txt", "3");
    std::os::unix::fs::symlink(t.at("fuera.txt"), t.at("d/enlace")).unwrap();
    for (p, m) in [("d", 0o755), ("d/s", 0o755), ("d/s/uno.txt", 0o644), ("d/guion.sh", 0o755), ("fuera.txt", 0o644)] {
        set(p, m);
    }
    // Los demas, nada. El dueño, solo ver: el guion sigue siendo un programa.
    let d = t.run(Task::Props { items: vec![t.at("d")], set: Set { bits: Bits { on: 0, off: 0o227 }, deep: true, ..Default::default() } });
    clean(&d);
    assert_eq!(["d", "d/s", "d/s/uno.txt", "d/guion.sh", "fuera.txt"].map(mode), [0o550, 0o550, 0o440, 0o551, 0o644]);
    clean(&t.undo(&d));
    assert_eq!(["d", "d/s", "d/s/uno.txt", "d/guion.sh"].map(mode), [0o755, 0o755, 0o644, 0o755]);
    // Lo mismo sin poder entrar al acabar.
    let d = t.run(Task::Props { items: vec![t.at("d")], set: Set { bits: Bits { on: 0, off: 0o700 }, deep: true, ..Default::default() } });
    clean(&d);
    assert_eq!(mode("d"), 0o055);
    clean(&t.undo(&d));
    assert_eq!((mode("d"), mode("d/s/uno.txt")), (0o755, 0o644));
    // La carpeta personal entera, no.
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let d = t.run(Task::Props { items: vec![home], set: Set { bits: Bits { on: 0, off: 0o007 }, deep: true, ..Default::default() } });
    assert_eq!((d.ok, d.errors.len(), d.steps.len()), (0, 1, 0));
}

#[test]
fn cambiar_los_datos_y_el_nombre_y_deshacer() {
    use core_meta::{Change, Field};
    let t = T::new();
    // Un JPEG sin nada dentro: basta con que tenga principio y fin.
    let b: Vec<u8> = [&b"\xFF\xD8\xFF\xDB\0\x04\0\x01"[..], b"\xFF\xDA\0\x02\x01\x02\xFF\xD9"].concat();
    let f = t.at("foto.jpg");
    fs::write(&f, &b).unwrap();
    #[cfg(unix)]
    fs::set_permissions(&f, std::os::unix::fs::PermissionsExt::from_mode(0o640)).unwrap();
    let set = Set { meta: vec![(f.clone(), Change { fields: vec![(Field::Taken, "01/02/2025 09:00".into())], clean: None })], name: Some("otra.jpg".into()), ..Default::default() };
    let d = t.run(Task::Props { items: vec![f.clone()], set });
    clean(&d);
    assert_eq!(d.select, Some(t.at("otra.jpg")));
    assert_eq!(core_meta::read(&t.at("otra.jpg")).unwrap().unwrap().fields[0].1, "01/02/2025 09:00:00");
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(t.at("otra.jpg")).unwrap().permissions()) & 0o777, 0o640);
    clean(&t.undo(&d));
    assert_eq!(fs::read(&f).unwrap(), b);
    assert!(!t.has("otra.jpg"));
    // Lo que no se puede, se dice y se deja igual.
    let g = t.put("nota.txt", "hola");
    let d = t.run(Task::Props { items: vec![g.clone()], set: Set { meta: vec![(g, Change { fields: vec![(Field::Title, "x".into())], clean: None })], ..Default::default() } });
    assert_eq!((d.ok, d.errors.len(), d.steps.len(), t.read("nota.txt").as_str()), (0, 1, 0, "hola"));
}

#[test]
fn un_fallo_por_dentro_no_bloquea_la_cola() {
    let t = T::new();
    let a = t.put("a", "x");
    t.put("src/b", "y");
    let d = t.run(Task::RenameAll(vec![(a, "REVIENTA".into())]));
    assert!(d.errors.len() == 1 && d.errors[0].contains("por dentro"), "{d:?}");
    clean(&t.go(Kind::Copy, &["src"], "dst"));
    assert!(t.q.jobs().is_empty());
}

#[test]
fn lo_tirado_vuelve_a_su_sitio() {
    let t = T::new();
    let f = t.put("viejo.txt", "lo de antes");
    let s = crate::undo::to_trash(&f).unwrap();
    assert!(!t.has("viejo.txt"));
    crate::undo::put_back(&s).unwrap();
    assert_eq!(t.read("viejo.txt"), "lo de antes");
}

#[test]
fn borrar_del_todo_se_puede_cancelar() {
    let t = T::new();
    for i in 0..3000 {
        t.put(&format!("gorda/{}/{i}", i % 50), "x");
    }
    #[cfg(unix)]
    {
        t.put("fuera/no tocar", "x");
        std::os::unix::fs::symlink(t.at("fuera"), t.at("gorda/enlace")).unwrap();
    }
    t.q.add(Task::Delete(vec![t.at("gorda")]));
    while t.has("gorda/0") && t.has("gorda/1") && t.has("gorda/2") && !t.q.jobs().is_empty() {}
    t.q.cancel_all();
    let d = t.rx.recv().unwrap();
    assert!(d.cancelled != (d.ok == 1) && d.errors.is_empty(), "{d:?}");
    if t.has("gorda") {
        assert_eq!(t.run(Task::Delete(vec![t.at("gorda")])).ok, 1);
    }
    assert!(!t.has("gorda"));
    #[cfg(unix)]
    assert!(t.has("fuera/no tocar"));
}

#[test]
fn los_temporales_pequeños_tambien_se_retiran() {
    let t = T::new();
    let part = t.put("dst/.docfiles-1-2.part", "medio");
    t.put("diario/trabajos/1-2.txt", &format!("Copiar\n~{}\n", part.display()));
    orphans(&t.at("diario"));
    assert!(t.ls("dst").is_empty());
}

/// Lo que sale de un comprimido bajado de internet lleva el mismo aviso.
#[test]
#[cfg(windows)]
fn el_aviso_de_internet_pasa_a_lo_extraido() {
    let t = T::new();
    let z = t.at("bajado.zip");
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pruebas/muestras/varias.zip"), &z).unwrap();
    let mark = "[ZoneTransfer]\r\nZoneId=3\r\n";
    fs::write(format!("{}:Zone.Identifier", z.display()), mark).unwrap();
    let a = core_remote::arch::enter(&z).unwrap();
    let items = core_remote::list(&a).unwrap().iter().map(|i| a.join(&i.name)).collect();
    let d = t.run(Task::Transfer { kind: Kind::Copy, items, dest: t.at("dst") });
    assert!(d.errors.is_empty(), "{d:?}");
    assert_eq!(fs::read_to_string(format!("{}:Zone.Identifier", t.at("dst/f12.txt").display())).unwrap(), mark);
    assert_eq!(fs::metadata(t.at("dst/f12.txt")).unwrap().modified().unwrap(), core_remote::stat(&a.join("f12.txt")).unwrap().modified.unwrap());
}

fn hunt(dirs: &[PathBuf], inside: bool) -> Twins {
    twins(&Hunt { dirs: dirs.to_vec(), deep: true, inside, hidden: false }, &Watch::default()).unwrap()
}
fn names(t: &T, r: &Twins) -> Vec<Vec<String>> {
    r.groups.iter().map(|g| g.iter().map(|x| x.path.strip_prefix(&t.dir).unwrap().to_string_lossy().replace('\\', "/")).collect()).collect()
}

#[test]
fn repetidos() {
    let t = T::new();
    let big = |last: u8| { let mut v = vec![7u8; 300_000]; v[150_000] = last; v };
    for d in ["a/sub/hondo", "b", "a/.oculta"] {
        fs::create_dir_all(t.at(d)).unwrap();
    }
    for (p, v) in [("a/uno.bin", big(1)), ("a/sub/hondo/otro nombre.dat", big(1)), ("b/copia.bin", big(1)), ("a/casi.bin", big(2)), ("a/x.txt", b"hola".into()), ("a/sub/y.txt", b"hola".into()), ("a/z.txt", b"aloh".into()), ("a/vacio1", vec![]), ("a/vacio2", vec![]), ("a/.oculta/uno.bin", big(1))] {
        fs::write(t.at(p), v).unwrap();
    }
    // En Windows no basta con el punto.
    #[cfg(windows)]
    assert!(std::process::Command::new("attrib").arg("+h").arg(t.at("a/.oculta")).status().unwrap().success());
    // Otro nombre del mismo archivo no es una copia.
    fs::hard_link(t.at("a/casi.bin"), t.at("a/casi enlace.bin")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(t.at("a/x.txt"), t.at("a/enlace.txt")).unwrap();

    let r = hunt(&[t.at("a")], false);
    assert_eq!(names(&t, &r), [vec!["a/sub/hondo/otro nombre.dat", "a/uno.bin"], vec!["a/sub/y.txt", "a/x.txt"]]);
    assert!(r.failed.is_empty(), "{:?}", r.failed);
    // En dos, solo lo que esta en las dos; o todo.
    assert_eq!(names(&t, &hunt(&[t.at("a"), t.at("b")], false)), [vec!["a/sub/hondo/otro nombre.dat", "a/uno.bin", "b/copia.bin"]]);
    assert_eq!(hunt(&[t.at("a"), t.at("b")], true).groups.len(), 2);
    // Sin entrar en las subcarpetas.
    assert!(twins(&Hunt { dirs: vec![t.at("a")], deep: false, inside: false, hidden: false }, &Watch::default()).unwrap().groups.is_empty());
    // Una dentro de la otra: lo de dentro es solo de la de dentro.
    let r = hunt(&[t.at("a"), t.at("a/sub")], false);
    assert_eq!(r.groups.iter().map(|g| g.iter().map(|x| x.second).collect::<Vec<_>>()).collect::<Vec<_>>(), [[false, true], [false, true]]);
    assert!(twins(&Hunt { dirs: vec![t.at("a"), t.at("a")], deep: true, inside: false, hidden: false }, &Watch::default()).is_err());
    // Cancelado, no dice nada a medias.
    let w = Watch::default();
    w.p.cancel.store(true, Relaxed);
    assert_eq!(twins(&Hunt { dirs: vec![t.at("a")], deep: true, inside: false, hidden: false }, &w).unwrap_err().kind(), std::io::ErrorKind::Interrupted);
}

#[test]
fn quitar_repetidos() {
    let t = T::new();
    for (p, v) in [("1", "igual"), ("2", "igual"), ("3", "igual")] {
        fs::write(t.at(p), v).unwrap();
    }
    let pick = |p: &str| (t.at(p), compare::side(&t.at(p)).unwrap().unwrap());
    let (one, two, three) = (pick("1"), pick("2"), pick("3"));
    // El que se quedaba ha cambiado: no se toca ninguno.
    fs::write(t.at("1"), "otra cosa").unwrap();
    let d = t.run(Task::Spare(vec![(vec![one], vec![two.clone()])]));
    assert_eq!((d.ok, d.errors.len()), (0, 1));
    assert!(t.at("2").exists());
    // El que sobraba ha cambiado: tampoco.
    fs::write(t.at("3"), "nuevo contenido").unwrap();
    assert_eq!(t.run(Task::Spare(vec![(vec![two.clone()], vec![three])])).ok, 0);
    assert!(t.at("3").exists());
    // Quitarse a si mismo no vale, aunque se pida.
    assert_eq!(t.run(Task::Spare(vec![(vec![two.clone()], vec![two.clone()])])).ok, 0);
    fs::write(t.at("4"), "igual").unwrap();
    let four = (t.at("4"), compare::side(&t.at("4")).unwrap().unwrap());
    let d = t.run(Task::Spare(vec![(vec![two], vec![four])]));
    assert_eq!(d.ok, 1);
    assert!(t.at("2").exists() && !t.at("4").exists());
    let d = t.run(Task::Undo { title: d.title, steps: d.steps });
    assert!(d.ok == 1 && t.at("4").exists());
}

#[test]
fn se_sabe_como_ha_ido_cada_cosa_y_se_reintenta() {
    let t = T::new();
    let fate = |d: &Done| {
        let mut v: Vec<_> = d.progress.track.look().lines.iter().map(|l| (core_remote::base(&l.path).unwrap().into_string().unwrap(), l.deed, l.fate, l.note.to_string())).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    };
    let l = |n: &str, d, f, s: &str| (n.to_string(), d, f, s.to_string());
    // Una copia con un nombre repetido dentro.
    t.put("a/uno", "1");
    t.put("a/dos", "2");
    t.put("dst/a/uno", "otro");
    let d = t.go(Kind::Copy, &["a"], "dst");
    assert_eq!(fate(&d), [l("dos", Deed::Copy, Fate::Done, ""), l("uno", Deed::Copy, Fate::Skipped, "Ya hay otro con ese nombre")]);
    assert_eq!((&d.what, d.again.is_none()), (&What::Copy, true));
    let d = t.run(Task::Resolve(vec![(d.conflicts[0].clone(), Choice::Replace)]));
    assert_eq!(fate(&d), [l("uno", Deed::Replace, Fate::Done, "")]);
    // Al sincronizar, uno que falla deja sin borrar lo que sobra; al reintentar, se hace lo que faltaba y nada mas.
    t.put("x/bien", "1");
    t.put("x/mal", "2");
    t.put("y/sobra", "3");
    let r = compare(&t.at("x"), &t.at("y"), false, &Progress::default(), &AtomicU64::new(0)).unwrap();
    let ops = ops(&r, true, true);
    fs::rename(t.at("x/mal"), t.at("x-mal")).unwrap();
    let d = t.run(Task::Sync { from: t.at("x"), to: t.at("y"), ops });
    let v = fate(&d);
    assert_eq!((&v[0], v[1].2, &v[2]), (&l("bien", Deed::Copy, Fate::Done, ""), Fate::Failed, &l("sobra", Deed::Remove, Fate::Skipped, "No se borra: algo no se ha podido copiar")));
    fs::rename(t.at("x-mal"), t.at("x/mal")).unwrap();
    let again = d.again.unwrap();
    assert_eq!(again.len(), 2);
    let d = t.run(again.tasks().remove(0));
    assert_eq!(fate(&d).iter().map(|x| x.2).collect::<Vec<_>>(), [Fate::Done; 2]);
    assert!(d.again.is_none());
    assert_eq!(t.ls("y"), ["bien", "mal"]);
}

#[test]
fn extraer_y_comprobar_comprimidos() {
    let t = T::new();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core-remote/pruebas-volumenes");
    for n in 1..=4 {
        for name in [format!("siete.7z.00{n}"), format!("clave.part{n}.rar"), format!("nuevo.part{n}.rar")] {
            // A «nuevo» le falta el tercer volumen.
            if name != "nuevo.part3.rar" {
                fs::copy(from.join(&name), t.at(&name)).unwrap();
            }
        }
    }
    let extract = |v: &[&str]| t.run(Task::Extract { archives: v.iter().map(|n| t.at(n)).collect(), dest: t.at("dst") });

    // Dos volumenes del mismo juego son un solo comprimido, y sale en su carpeta.
    let d = extract(&["siete.7z.002", "siete.7z.004"]);
    assert_eq!((d.ok, d.errors.clone()), (1, Vec::new()));
    assert_eq!(t.ls("dst/siete"), ["a.bin", "c.txt", "sub"]);
    assert_eq!(fs::read(t.at("dst/siete/sub/b.bin")).unwrap(), fs::read(from.join("original/sub/b.bin")).unwrap());
    // La segunda vez no pisa nada, y deshacerlo quita solo lo suyo.
    let again = extract(&["siete.7z.001"]);
    assert_eq!(t.ls("dst"), ["siete", "siete (2)"]);
    t.undo(&again);
    assert_eq!(t.ls("dst"), ["siete"]);

    // Con contraseña: se dice cual la pide y que quedaba.
    let d = extract(&["clave.part2.rar", "siete.7z.001"]);
    assert_eq!(d.locked.map(|l| (l.0, l.1.len())), Some((t.at("clave.part2.rar"), 2)));
    assert!(!t.has("dst/clave"));

    let d = extract(&["nuevo.part1.rar"]);
    assert_eq!(d.ok, 0);
    assert!(d.errors[0].contains("nuevo.part3.rar"), "{:?}", d.errors);
    assert!(!t.has("dst/nuevo"));

    let d = t.run(Task::Test(vec![t.at("siete.7z.003"), t.at("nuevo.part1.rar")]));
    assert_eq!((d.ok, d.errors.len()), (1, 1), "{:?}", d.errors);
}

/// Todas las combinaciones salen iguales a lo que se metio. Con DOCFILES_7Z, las mira tambien el 7-Zip de verdad.
#[test]
fn comprimir_y_volver_a_extraer() {
    use core_remote::pack::{Format::*, How, Level::*};
    let t = T::new();
    let noise = |n: u32| (0..n).scan(7u32 + n, |s, _| { *s = s.wrapping_mul(1664525).wrapping_add(1013904223); Some((*s >> 24) as u8) }).collect::<Vec<u8>>();
    t.put("cosas/uno.txt", &"hola que tal ".repeat(20_000));
    t.put("cosas/vacio.txt", "");
    t.put("cosas/ñandú y €/señal.md", "# título");
    fs::create_dir_all(t.at("cosas/carpeta vacía")).unwrap();
    fs::write(t.at("cosas/ruido.bin"), noise(300_000)).unwrap();
    t.put(&format!("cosas/{}/{}.txt", "larga".repeat(20), "nombre".repeat(20)), "muy largo");
    fs::write(t.at("suelto.bin"), noise(5_000)).unwrap();
    t.age("cosas/uno.txt", 1_600_000_000);
    fn tree(d: &Path, up: &str, v: &mut Vec<(String, Option<Vec<u8>>)>) {
        for e in fs::read_dir(d).unwrap().flatten() {
            let n = format!("{up}{}", e.file_name().to_string_lossy());
            if e.path().is_dir() {
                v.push((n.clone(), None));
                tree(&e.path(), &format!("{n}/"), v);
            } else {
                v.push((n, Some(fs::read(e.path()).unwrap())));
            }
        }
        v.sort();
    }
    let mut want = Vec::new();
    tree(&t.at("cosas"), "cosas/", &mut want);
    want.push(("cosas".into(), None));
    want.push(("suelto.bin".into(), Some(fs::read(t.at("suelto.bin")).unwrap())));
    want.sort();
    let mut n = 0;
    for format in [Zip, Seven, TarGz] {
        for level in [Store, Fast, Normal, Max] {
            for password in ["", "clave ñ 1"] {
                for volume in [None, Some(70_000)] {
                    if format == TarGz && (volume.is_some() || !password.is_empty()) {
                        continue;
                    }
                    n += 1;
                    let how = How { format, level, password: password.into(), volume };
                    let what = format!("{format:?} {level:?} «{password}» {volume:?}");
                    let d = t.run(Task::Pack { items: vec![t.at("cosas"), t.at("suelto.bin"), t.at("cosas/uno.txt")], dir: t.at("dst"), name: format!("j{n}"), how: how.clone(), check: true });
                    assert_eq!((d.ok, d.errors), (1, Vec::new()), "{what}");
                    let first = d.select.unwrap();
                    assert_eq!(volume.is_some(), d.volumes > 1, "{what}");
                    assert!(volume.is_none() || first.to_string_lossy().ends_with(&format!("{}.001", how.ext())));
                    if let Some(v) = volume {
                        assert!(t.ls("dst").iter().filter(|x| x.starts_with(&format!("j{n}."))).all(|x| t.at("dst").join(x).metadata().unwrap().len() <= v));
                    }
                    let out = format!("fuera/{n}");
                    let d = t.run(Task::Extract { archives: vec![first.clone()], dest: t.at(&out) });
                    assert_eq!((d.ok, d.errors), (1, Vec::new()), "{what}");
                    let mut got = Vec::new();
                    tree(&t.at(&format!("{out}/j{n}")), "", &mut got);
                    assert!(got == want, "{what}: {:?}", got.iter().map(|g| (&g.0, g.1.as_ref().map(|x| x.len()))).collect::<Vec<_>>());
                    let when = fs::metadata(t.at(&format!("{out}/j{n}/cosas/uno.txt"))).unwrap().modified().unwrap();
                    assert_eq!(when, UNIX_EPOCH + Duration::from_secs(1_600_000_000), "{what}");
                    if let (Ok(z), true) = (std::env::var("DOCFILES_7Z"), format != TarGz) {
                        let r = std::process::Command::new(&z).args(["t", &format!("-p{password}")]).arg(&first).output().unwrap();
                        assert!(r.status.success(), "7-Zip, {what}: {}", String::from_utf8_lossy(&r.stdout));
                    }
                }
            }
        }
    }
    // No quedan temporales, y deshacer se lleva el juego entero.
    assert!(!t.ls("dst").iter().any(|n| n.starts_with(".docfiles")));
}

#[test]
fn comprimir_sin_sustos() {
    use core_remote::pack::{Format, How, Level};
    let t = T::new();
    t.put("a/x.txt", "uno");
    t.put("b/x.txt", "dos");
    t.put("dst/c.zip", "ya estaba");
    let how = |volume| How { format: Format::Zip, level: Level::Store, password: String::new(), volume };
    let go = |items: &[&str], volume| t.run(Task::Pack { items: items.iter().map(|i| t.at(i)).collect(), dir: t.at("dst"), name: "c".into(), how: how(volume), check: true });
    // No pisa, y dos con el mismo nombre caben los dos.
    let d = go(&["a/x.txt", "b/x.txt"], None);
    assert_eq!((d.ok, d.select.clone()), (1, Some(t.at("dst/c (2).zip"))));
    assert_eq!(t.read("dst/c.zip"), "ya estaba");
    let e = t.run(Task::Extract { archives: vec![t.at("dst/c (2).zip")], dest: t.at("sale") });
    assert_eq!(e.ok, 1);
    assert_eq!(t.ls("sale/c (2)"), ["x (2).txt", "x.txt"]);
    t.undo(&d);
    assert_eq!(t.ls("dst"), ["c.zip"]);
    // Con volumenes de sobra, uno solo y sin numero.
    let d = go(&["a"], Some(1 << 20));
    assert_eq!((d.volumes, d.select), (1, Some(t.at("dst/c (2).zip"))));
    // Demasiados: se dice antes de empezar, y no queda nada.
    t.put("gordo", &"x".repeat(5000));
    let d = go(&["gordo"], Some(1));
    assert_eq!((d.ok, d.errors.len()), (0, 1));
    // Uno que no esta: el resto se comprime, y se dice.
    let d = go(&["a", "no-esta"], None);
    assert_eq!((d.ok, d.errors.len()), (1, 1));
    assert_eq!(t.ls("dst"), ["c (2).zip", "c (3).zip", "c.zip"]);
}

#[test]
fn cancelar_al_comprimir_no_deja_nada() {
    use core_remote::pack::{Format, How, Level};
    let t = T::new();
    let f = File::create(t.at("grande")).unwrap();
    f.set_len(3 << 30).unwrap();
    for format in [Format::Zip, Format::Seven, Format::TarGz] {
        t.q.add(Task::Pack { items: vec![t.at("grande")], dir: t.at("dst"), name: "g".into(), how: How { format, level: Level::Normal, password: String::new(), volume: Some(100_000_000) }, check: true });
        std::thread::sleep(Duration::from_millis(400));
        t.q.jobs().iter().for_each(|j| j.progress.cancel.store(true, Relaxed));
        let d = t.rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(d.cancelled && d.ok == 0 && d.errors.is_empty(), "{format:?} {:?}", d.errors);
        assert_eq!(t.ls("dst"), Vec::<String>::new(), "{format:?}");
    }
}

/// Cuanto tarda con una carpeta de verdad: DOCFILES_MEDIR=/ruta cargo test --release -p core-ops medir_compresion -- --ignored --nocapture
#[test]
#[ignore]
fn medir_compresion() {
    use core_remote::pack::{Format::*, How, Level::*};
    let (Some(from), t) = (std::env::var_os("DOCFILES_MEDIR").map(PathBuf::from), T::new()) else { return };
    for (format, level) in [(Zip, Fast), (Zip, Normal), (Zip, Max), (Seven, Fast), (Seven, Normal), (Seven, Max), (TarGz, Normal)] {
        t.q.add(Task::Pack { items: vec![from.clone()], dir: t.at("dst"), name: format!("{format:?}{level:?}"), how: How { format, level, password: String::new(), volume: None }, check: false });
        let d = t.rx.recv_timeout(Duration::from_secs(900)).unwrap();
        let size = fs::metadata(d.select.unwrap()).unwrap().len();
        println!("{format:?} {level:?}: {:.1} s, {} MB de {} MB, {:.0} MB/s", d.secs, size >> 20, d.bytes >> 20, d.bytes as f64 / 1e6 / d.secs);
    }
}

/// Windows no pasa de 260 letras si no se le pide de otra manera.
#[test]
fn rutas_muy_largas() {
    let t = T::new();
    let deep = format!("{}/{}/{}", "a".repeat(90), "b".repeat(90), "c".repeat(90));
    t.put(&format!("{deep}/hola.txt"), "hola");
    let d = t.go(Kind::Copy, &["a".repeat(90).as_str()], "dst");
    assert_eq!((d.ok, d.errors), (1, Vec::new()));
    assert_eq!(t.read(&format!("dst/{deep}/hola.txt")), "hola");
    let d = t.run(Task::Rename { from: t.at(&format!("dst/{deep}/hola.txt")), name: "adiós.txt".into() });
    assert_eq!((d.ok, d.errors), (1, Vec::new()));
    let d = t.go(Kind::Move, &[&format!("dst/{deep}/adiós.txt")], "dst");
    assert_eq!((d.ok, d.errors), (1, Vec::new()));
    assert_eq!(t.read("dst/adiós.txt"), "hola");
}

/// Un `tar` con lo que se diga: nombre, clase, permisos, destino y contenido. El nombre va tal cual, aunque se salga de la carpeta.
fn tarball(f: &Path, v: &[(&str, tar::EntryType, u32, &str, &str)]) {
    let mut t = tar::Builder::new(File::create(f).unwrap());
    for (name, kind, mode, to, data) in v {
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(*kind);
        h.set_mode(*mode);
        h.set_size(data.len() as u64);
        h.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        h.as_old_mut().linkname[..to.len()].copy_from_slice(to.as_bytes());
        h.set_cksum();
        t.append(&h, data.as_bytes()).unwrap();
    }
    t.finish().unwrap();
}

#[test]
fn extraer_enlaces_permisos_y_repetidos() {
    use tar::EntryType as E;
    let t = T::new();
    let extract = |n: &str| t.run(Task::Extract { archives: vec![t.at(n)], dest: t.at("dst") });
    let f = E::Regular;
    tarball(&t.at("p.tar"), &[
        ("p/", E::Directory, 0o755, "", ""),
        ("p/run.sh", f, 0o755, "", "#!/bin/sh"),
        ("p/otro/nota.txt", f, 0o644, "", "vieja"),
        ("p/igual.txt", f, 0o644, "", "uno"),
        ("p/gemelo.sh", E::Link, 0o755, "p/run.sh", ""),
        ("p/huerfano", E::Link, 0o644, "p/nada", ""),
        ("p/ultimo", E::Symlink, 0o777, "otro/nota.txt", ""),
        ("p/otro/arriba", E::Symlink, 0o777, "../run.sh", ""),
        ("p/clave", E::Symlink, 0o777, "/etc/passwd", ""),
        ("p/fuera", E::Symlink, 0o777, "../../../x", ""),
        ("p/rodeo", E::Symlink, 0o777, "otro/../../../x", ""),
        ("../mala.txt", f, 0o644, "", "no"),
        ("p/otro/nota.txt", f, 0o644, "", "nueva y mas larga"),
        ("p/igual.txt", f, 0o644, "", "dos"),
    ]);
    let d = extract("p.tar");
    // En un `tar`, lo repetido es normal: vale lo ultimo, y no es un aviso.
    assert_eq!(t.read("dst/p/otro/nota.txt"), "nueva y mas larga");
    assert_eq!(t.read("dst/p/igual.txt"), "dos");
    assert_eq!(t.read("dst/p/gemelo.sh"), "#!/bin/sh");
    assert!(!t.has("mala.txt") && !t.has("dst/mala.txt"));
    let said = |d: &Done, w: &str| d.errors.iter().filter(|e| e.contains(w)).count();
    assert_eq!((said(&d, "por seguridad"), said(&d, "no está")), (if cfg!(unix) { 4 } else { 1 }, 1), "{:?}", d.errors);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        assert_eq!(d.errors.len(), 5, "{:?}", d.errors);
        let mode = |p: &str| fs::metadata(t.at(p)).unwrap().permissions().mode() & 0o111;
        assert_ne!(mode("dst/p/run.sh"), 0);
        assert_eq!(mode("dst/p/igual.txt"), 0);
        let ino = |p: &str| fs::metadata(t.at(p)).unwrap().ino();
        assert_eq!(ino("dst/p/run.sh"), ino("dst/p/gemelo.sh"));
        assert_eq!(fs::read_link(t.at("dst/p/ultimo")).unwrap(), Path::new("otro/nota.txt"));
        assert_eq!(t.read("dst/p/otro/arriba"), "#!/bin/sh");
        assert!(!t.has("dst/p/clave") && !t.has("dst/p/fuera") && !t.has("dst/p/rodeo"));
    }
    t.undo(&d);
    assert!(t.ls("dst").is_empty());

    // Un enlace que hace de carpeta, y luego algo que pasaria por el: no se escribe a traves de ninguno.
    t.put("ajena/quieto", "si");
    tarball(&t.at("q.tar"), &[("q/a", E::Symlink, 0o777, "../../../ajena", ""), ("q/a/nuevo", f, 0o644, "", "x"), ("q/b", f, 0o644, "", "b")]);
    extract("q.tar");
    assert_eq!(t.ls("ajena"), ["quieto"]);
    assert_eq!(t.read("dst/q/b"), "b");

    // Sin carpeta que los junte, y uno que solo trae un enlace.
    tarball(&t.at("v.tar"), &[("uno", f, 0o644, "", "1"), ("dos", E::Symlink, 0o777, "uno", ""), ("tres", E::Link, 0o644, "uno", "")]);
    let d = extract("v.tar");
    assert_eq!(t.ls("dst/v"), if cfg!(unix) { vec!["dos", "tres", "uno"] } else { vec!["tres", "uno"] }, "{:?}", d.errors);
    tarball(&t.at("w.tar"), &[("solo", E::Symlink, 0o777, "/etc/passwd", "")]);
    let d = extract("w.tar");
    assert_eq!(d.errors.len(), 1, "{:?}", d.errors);
    assert!(!t.has("dst/solo") && !t.has("dst/w/solo"));

    // Un ZIP con un nombre dos veces, y otro que se sale: salen los demas, y se dice.
    let mut b = Vec::new();
    {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut b));
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for n in ["doble1.txt", "doble2.txt", "xx/mal.txt", "bien.txt"] {
            z.start_file(n, o).unwrap();
            z.write_all(n.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }
    for (a, c) in [("doble2.txt", "doble1.txt"), ("xx/mal.txt", "../mal.txt")] {
        for i in 0..b.len() - a.len() {
            if &b[i..i + a.len()] == a.as_bytes() && b[..i].ends_with(&[0, 0]) {
                b[i..i + a.len()].copy_from_slice(c.as_bytes());
            }
        }
    }
    fs::write(t.at("z.zip"), &b).unwrap();
    let d = extract("z.zip");
    assert_eq!(t.ls("dst/z"), ["bien.txt", "doble1.txt"]);
    assert_eq!((d.errors.len(), said(&d, "más de una vez"), said(&d, "por seguridad")), (2, 1, 1), "{:?}", d.errors);
}

/// Lo que se comprime aqui vuelve con sus enlaces y sus permisos.
#[cfg(unix)]
#[test]
fn ida_y_vuelta_de_enlaces_y_permisos() {
    use core_remote::pack::{Format::*, How, Level};
    use std::os::unix::fs::PermissionsExt;
    let t = T::new();
    let run = t.put("c/run.sh", "hola");
    fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).unwrap();
    t.put("c/normal", "n");
    std::os::unix::fs::symlink("run.sh", t.at("c/enlace")).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", t.at("c/lejos")).unwrap();
    for (n, format) in [Zip, Seven, TarGz].into_iter().enumerate() {
        for password in ["", "k"] {
            if format == TarGz && !password.is_empty() {
                continue;
            }
            let name = format!("j{n}{password}");
            let d = t.run(Task::Pack { items: vec![t.at("c")], dir: t.at("dst"), name: name.clone(), how: How { format, level: Level::Fast, password: password.into(), volume: None }, check: true });
            clean(&d);
            let d = t.run(Task::Extract { archives: vec![d.select.unwrap()], dest: t.at(&format!("sale{name}")) });
            assert_eq!(d.errors.len(), 1, "{format:?} {:?}", d.errors);
            let at = |p: &str| t.at(&format!("sale{name}/c/{p}"));
            assert_eq!(fs::read_link(at("enlace")).unwrap(), Path::new("run.sh"), "{format:?}");
            assert!(fs::symlink_metadata(at("lejos")).is_err());
            let mode = |p: &str| fs::metadata(at(p)).unwrap().permissions().mode() & 0o111;
            assert!(mode("run.sh") != 0 && mode("normal") == 0, "{format:?}");
        }
    }
}

/// Con uno que falla o al cancelar, ninguno se queda con el nombre de paso.
#[test]
fn renombrar_en_corro_no_esconde_nada() {
    let t = T::new();
    for n in ["a", "b", "c", "d"] {
        t.put(&format!("r/{n}"), n);
    }
    let items = |v: &[(&str, &str)]| Task::RenameAll(v.iter().map(|(a, b)| (t.at(&format!("r/{a}")), b.to_string())).collect());
    clean(&t.run(items(&[("a", "b"), ("b", "c"), ("c", "a")])));
    assert_eq!(["a", "b", "c", "d"].map(|n| t.read(&format!("r/{n}"))), ["c", "a", "b", "d"]);
    // Uno de los nombres nuevos ya es de otro que no se mueve.
    let d = t.run(items(&[("a", "b"), ("b", "a"), ("c", "d")]));
    assert_eq!(d.errors.len(), 1, "{:?}", d.errors);
    assert_eq!(t.ls("r"), ["a", "b", "c", "d"]);
    // «b» y «B» son dos en Linux.
    if !cfg!(windows) {
        t.put("m/b", "chica");
        t.put("m/B", "grande");
        let d = t.run(Task::RenameAll(vec![(t.at("m/b"), "B".into()), (t.at("m/B"), "b".into())]));
        clean(&d);
        assert_eq!((t.read("m/b"), t.read("m/B")), ("grande".into(), "chica".into()));
        clean(&t.undo(&d));
        assert_eq!((t.read("m/b"), t.read("m/B")), ("chica".into(), "grande".into()));
    }
    // Cancelado en cualquier momento, estan todos y ninguno escondido.
    for i in 0..300 {
        let n = 40;
        let dir = format!("k{i}");
        (0..n).for_each(|k| drop(t.put(&format!("{dir}/{k}"), &k.to_string())));
        let v = (0..n).map(|k| (t.at(&format!("{dir}/{k}")), ((k + 1) % n).to_string())).collect();
        t.q.add(Task::RenameAll(v));
        std::thread::sleep(Duration::from_micros(i * 10));
        t.q.cancel_all();
        let d = t.rx.recv_timeout(Duration::from_secs(30)).unwrap();
        let v = t.ls(&dir);
        assert_eq!(v.len(), n, "{d:?}");
        assert!(!v.iter().any(|x| x.starts_with(".docfiles")), "{v:?}");
        let mut all: Vec<usize> = v.iter().map(|x| t.read(&format!("{dir}/{x}")).parse().unwrap()).collect();
        all.sort();
        assert_eq!(all, (0..n).collect::<Vec<_>>());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn los_huecos_y_las_etiquetas_de_carpeta_se_copian() {
    use std::io::{Seek, SeekFrom, Write};
    use std::os::unix::fs::MetadataExt;
    let t = T::new();
    let mut f = File::create(t.at("disco.img")).unwrap();
    f.write_all(b"principio").unwrap();
    f.seek(SeekFrom::Start(300 << 20)).unwrap();
    f.write_all(b"medio").unwrap();
    f.set_len(700 << 20).unwrap();
    drop(f);
    let same = |a: &Path, b: &Path| std::process::Command::new("cmp").args([a, b]).status().unwrap().success();
    for to in ["dst", "otro"] {
        let d = t.go(Kind::Copy, &["disco.img"], to);
        clean(&d);
        let c = t.at(to).join("disco.img");
        let m = fs::metadata(&c).unwrap();
        assert_eq!(m.len(), 700 << 20);
        assert!(m.blocks() * 512 < 4 << 20, "{}", m.blocks() * 512);
        assert!(same(&t.at("disco.img"), &c));
    }
    // Las etiquetas de una carpeta, a otro disco: si los dos discos las admiten.
    t.put("fotos/a", "a");
    let (dir, name) = (std::ffi::CString::new(t.at("fotos").to_str().unwrap()).unwrap(), c"user.xdg.tags");
    // SAFETY: cadenas acabadas en cero y un valor con su largo.
    let set = unsafe { libc::setxattr(dir.as_ptr(), name.as_ptr(), b"verano".as_ptr().cast(), 6, 0) };
    clean(&t.go(Kind::Copy, &["fotos"], "dst"));
    if set == 0 {
        let to = std::ffi::CString::new(t.at("dst/fotos").to_str().unwrap()).unwrap();
        let mut b = [0u8; 16];
        // SAFETY: lo mismo, y el hueco con el suyo.
        let n = unsafe { libc::getxattr(to.as_ptr(), name.as_ptr(), b.as_mut_ptr().cast(), 16) };
        assert_eq!(&b[..n.max(0) as usize], b"verano");
    }
}

/// Un archivo suelto que ya ha llegado se puede deshacer aunque se cancele en ese momento.
#[test]
fn cancelar_al_acabar_no_deja_nada_suelto() {
    let t = T::new();
    t.put("uno", &"x".repeat(200_000));
    for i in 0..300 {
        t.q.add(Task::Transfer { kind: Kind::Copy, items: vec![t.at("uno")], dest: t.at("dst") });
        std::thread::sleep(Duration::from_micros(i * 5));
        t.q.cancel_all();
        let d = t.rx.recv_timeout(Duration::from_secs(30)).unwrap();
        if t.has("dst/uno") {
            assert!(!d.steps.is_empty(), "{i}: {d:?}");
            t.undo(&d);
        }
        assert!(t.ls("dst").is_empty(), "{i}: {:?}", t.ls("dst"));
    }
}

/// Si no se puede comprimir, ningun archivo aparece como hecho.
#[test]
fn comprimir_mal_no_da_nada_por_hecho() {
    use core_remote::pack::{Format, How, Level};
    let t = T::new();
    for n in 0..20 {
        t.put(&format!("v/{n}"), &"x".repeat(5000));
    }
    let d = t.run(Task::Pack { items: vec![t.at("v")], dir: t.at("v/0/x"), name: "c".into(), how: How { format: Format::Zip, level: Level::Fast, password: String::new(), volume: None }, check: false });
    assert_eq!(d.ok, 0);
    let left: Vec<_> = d.progress.track.look().lines.iter().filter(|l| l.fate != Fate::Failed).map(|l| l.path.clone()).collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Añadir a cada formato: lo de antes sigue igual, lo nuevo entra, se pregunta por lo repetido, y deshacer devuelve el de antes.
#[test]
fn anadir_a_un_comprimido() {
    use core_remote::arch;
    use core_remote::pack::{Format::*, How, Level};
    let t = T::new();
    // Muchos parecidos, para que en el 7Z vayan en el mismo bloque.
    for n in 0..30 {
        t.put(&format!("c/sub/{n}.txt"), &format!("viejo {n} ").repeat(500));
    }
    t.put("c/vacio", "");
    t.put("c/uno.txt", "uno de antes");
    let long = format!("c/{}/largo.txt", "carpeta con un nombre muy largo ".repeat(6).trim());
    t.put(&long, "largo");
    t.put("n/nuevo.txt", "nuevo");
    t.put("n/sub/0.txt", "cero nuevo");
    t.put("n/sub/otro.txt", "otro");
    t.put("n/uno.txt", "uno de ahora");
    let cases = [(Zip, Level::Normal, ""), (Zip, Level::Normal, "clave"), (Seven, Level::Normal, ""), (Seven, Level::Fast, "clave"), (TarGz, Level::Normal, ""), (TarGz, Level::Store, "")];
    for (n, (format, level, password)) in cases.into_iter().enumerate() {
        let what = format!("{format:?} {level:?} {password}");
        let d = t.run(Task::Pack { items: vec![t.at("c")], dir: t.at("dst"), name: format!("a{n}"), how: How { format, level, password: password.into(), volume: None }, check: false });
        clean(&d);
        let file = d.select.unwrap();
        let root = arch::enter(&file).unwrap();
        let before = fs::read(&file).unwrap();
        let add = || Task::Transfer { kind: Kind::Move, items: vec![t.at("n/nuevo.txt"), t.at("n/sub"), t.at("n/uno.txt")], dest: root.join("c") };
        if !password.is_empty() {
            let d = t.run(add());
            assert_eq!(d.locked.as_ref().map(|l| (&l.0, l.1.len())), Some((&file, 3)), "{what}: {d:?}");
            assert!(d.errors.is_empty() && d.conflicts.is_empty());
            assert!(arch::unlock(&root, "otra").is_err());
            arch::unlock(&root, password).unwrap();
        }
        let d = t.run(add());
        assert!(d.errors.is_empty(), "{what}: {:?}", d.errors);
        assert_eq!((d.ok, d.conflicts.len()), (1, 2), "{what}: {:?}", d.conflicts);
        assert!(d.conflicts.iter().all(|c| c.kind == Kind::Copy));
        // Siempre se copia, aunque se haya pedido mover.
        assert!(t.has("n/nuevo.txt") && t.has("n/sub/otro.txt"));
        let look = |to: &str| {
            let d = t.run(Task::Extract { archives: vec![file.clone()], dest: t.at(to) });
            clean(&d);
        };
        let a = format!("x{n}");
        look(&a);
        let see = |p: &str| t.read(&format!("{a}/c/{p}"));
        assert_eq!((see("nuevo.txt"), see("sub/otro.txt"), see("uno.txt"), see("vacio")), ("nuevo".into(), "otro".into(), "uno de antes".into(), String::new()), "{what}");
        assert_eq!(t.read(&format!("{a}/{long}")), "largo");
        for k in 0..30 {
            assert_eq!(see(&format!("sub/{k}.txt")), format!("viejo {k} ").repeat(500), "{what}");
        }
        // La papelera apunta la hora en segundos.
        std::thread::sleep(Duration::from_millis(if cfg!(target_os = "linux") { 1100 } else { 0 }));
        // Uno se sustituye, que en el 7Z obliga a rehacer su bloque, y del otro se quedan los dos.
        let list = d.conflicts.iter().map(|c| (c.clone(), if c.src.ends_with("0.txt") { Choice::Replace } else { Choice::KeepBoth })).collect();
        let second = t.run(Task::Resolve(list));
        clean(&second);
        assert_eq!(second.ok, 2, "{what}");
        let a = format!("y{n}");
        look(&a);
        let see = |p: &str| t.read(&format!("{a}/c/{p}"));
        assert_eq!((see("sub/0.txt"), see("uno.txt"), see("uno (2).txt"), see("nuevo.txt")), ("cero nuevo".into(), "uno de antes".into(), "uno de ahora".into(), "nuevo".into()), "{what}");
        for k in 1..30 {
            assert_eq!(see(&format!("sub/{k}.txt")), format!("viejo {k} ").repeat(500), "{what}");
        }
        if let Some(seven) = std::env::var_os("DOCFILES_7Z") {
            let o = std::process::Command::new(&seven).arg("t").arg(format!("-p{password}")).arg(&file).output().unwrap();
            assert!(o.status.success(), "{what}: {}", String::from_utf8_lossy(&o.stdout));
            if format == Seven && !password.is_empty() {
                // Los nombres siguen tapados.
                let o = std::process::Command::new(seven).args(["l", "-pmal"]).arg(&file).output().unwrap();
                assert!(!o.status.success());
            }
        }
        if cfg!(target_os = "linux") {
            t.undo(&second);
            t.undo(&d);
            assert!(fs::read(&file).unwrap() == before, "{what}: no vuelve el de antes");
        }
        assert!(!t.ls("dst").iter().any(|n| n.contains("docfiles")), "{:?}", t.ls("dst"));
    }
}

/// Si algo va mal, el comprimido no cambia ni queda nada suelto.
#[test]
fn anadir_mal_no_toca_el_comprimido() {
    use core_remote::arch;
    use core_remote::pack::{Format::*, How, Level};
    let t = T::new();
    t.put("c/a.txt", &"a".repeat(100_000));
    let make = |n: &str, format, volume| t.run(Task::Pack { items: vec![t.at("c")], dir: t.at("dst"), name: n.into(), how: How { format, level: Level::Store, password: String::new(), volume }, check: false }).select.unwrap();
    let add = |f: &Path, items: Vec<PathBuf>| t.run(Task::Transfer { kind: Kind::Copy, items, dest: arch::enter(f).unwrap() });
    t.put("b.txt", "b");
    // Partido, el mismo dentro de si, y otro que no se deja.
    let parts = make("p", Zip, Some(20_000));
    let d = add(&parts, vec![t.at("b.txt")]);
    assert!(d.ok == 0 && d.errors[0].contains("volúmenes"), "{:?}", d.errors);
    let z = make("z", Zip, None);
    let d = add(&z, vec![z.clone()]);
    assert!(add(&z, vec![t.at("dst")]).errors.len() == 1 && d.ok == 0 && d.errors.len() == 1 && d.errors.iter().all(|e| e.contains("sí mismo")), "{:?}", d.errors);
    fs::write(t.at("falso.zip"), "esto no es un zip").unwrap();
    assert_eq!(add(&t.at("falso.zip"), vec![t.at("b.txt")]).ok, 0);
    assert_eq!(t.read("falso.zip"), "esto no es un zip");
    // Uno dañado por dentro: al leer el nuevo entero se nota.
    let mut b = fs::read(&z).unwrap();
    let at = b.windows(9).position(|w| w == b"aaaaaaaaa").unwrap();
    b[at + 50] = b'x';
    fs::write(&z, &b).unwrap();
    let d = add(&z, vec![t.at("b.txt")]);
    assert!(d.ok == 0 && d.steps.is_empty() && d.errors[0].contains("sigue como estaba"), "{:?}", d.errors);
    assert_eq!(fs::read(&z).unwrap(), b);
    // Cancelado en cualquier momento: o esta entero el de antes, o entero el nuevo.
    t.put("g.bin", &"0123456789".repeat(300_000));
    for (k, format) in [Zip, Seven, TarGz].into_iter().enumerate() {
        let f = make(&format!("k{k}"), format, None);
        let was = fs::read(&f).unwrap();
        for i in 0..40 {
            t.q.add(Task::Transfer { kind: Kind::Copy, items: vec![t.at("g.bin")], dest: arch::enter(&f).unwrap() });
            std::thread::sleep(Duration::from_micros(i * 700));
            t.q.cancel_all();
            let d = t.rx.recv_timeout(Duration::from_secs(60)).unwrap();
            if d.steps.is_empty() {
                assert_eq!(fs::read(&f).unwrap(), was);
                assert!(d.conflicts.is_empty());
            } else {
                clean(&t.run(Task::Test(vec![f.clone()])));
                fs::write(&f, &was).unwrap();
            }
        }
    }
    assert!(!t.ls("dst").iter().any(|n| n.contains("docfiles")), "{:?}", t.ls("dst"));
}

/// Un `tar` hecho por otros, con notas de cada archivo y huecos, no pierde nada.
#[cfg(target_os = "linux")]
#[test]
fn anadir_a_un_tar_de_otro_programa() {
    use std::process::Command;
    let t = T::new();
    let long = format!("{}/{}.txt", "d".repeat(150), "ñ".repeat(100));
    t.put(&format!("c/{long}"), "largo");
    t.put("c/quita.txt", "viejo");
    fs::File::create(t.at("c/hueco")).unwrap().set_len(40 << 20).unwrap();
    std::os::unix::fs::symlink("quita.txt", t.at("c/enlace")).unwrap();
    t.put("quita.txt", "nuevo");
    for (n, (how, zip)) in [("gnu", false), ("pax", false), ("pax", true), ("gnu", true), ("ustar", false)].into_iter().enumerate() {
        let name = format!("t{n}.tar{}", if zip { ".gz" } else { "" });
        let mut c = Command::new("tar");
        c.current_dir(&t.dir).args([if zip { "-czf" } else { "-cf" }, &name, &format!("--format={how}")]);
        if how == "ustar" {
            c.args(["c/quita.txt", "c/enlace"]);
        } else {
            c.args(["-S", "c"]);
        }
        assert!(c.status().unwrap().success());
        let d = t.run(Task::Transfer { kind: Kind::Copy, items: vec![t.at("quita.txt")], dest: core_remote::arch::enter(&t.at(&name)).unwrap().join("c") });
        assert_eq!((d.conflicts.len(), d.errors.len()), (1, 0), "{d:?}");
        clean(&t.run(Task::Resolve(vec![(d.conflicts[0].clone(), Choice::Replace)])));
        let o = Command::new("tar").current_dir(&t.dir).args(["-tf", &name]).output().unwrap();
        assert!(o.status.success() && o.stderr.is_empty(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(String::from_utf8_lossy(&o.stdout).matches("quita").count(), 1);
        let to = format!("o{n}");
        fs::create_dir(t.at(&to)).unwrap();
        assert!(Command::new("tar").current_dir(t.at(&to)).args(["-xf", &format!("../{name}")]).status().unwrap().success());
        assert_eq!(t.read(&format!("{to}/c/quita.txt")), "nuevo");
        assert_eq!(fs::read_link(t.at(&format!("{to}/c/enlace"))).unwrap(), Path::new("quita.txt"));
        if how != "ustar" {
            assert_eq!(t.read(&format!("{to}/c/{long}")), "largo");
            assert_eq!(fs::metadata(t.at(&format!("{to}/c/hueco"))).unwrap().len(), 40 << 20);
        }
    }
}

#[test]
fn extraer_y_borrar_el_comprimido() {
    use core_remote::pack::{Format, How, Level};
    let t = T::new();
    t.put("a/uno.txt", "uno");
    t.put("a/dos.txt", "dos");
    let pack = t.run(Task::Pack { items: vec![t.at("a/uno.txt"), t.at("a/dos.txt")], dir: t.at("dst"), name: "c".into(), how: How { format: Format::Zip, level: Level::Fast, password: String::new(), volume: None }, check: false });
    let zip = pack.select.unwrap();
    let d = t.run(Task::ExtractDrop { archives: vec![zip.clone()], dest: t.at("dst") });
    clean(&d);
    assert!(!zip.exists());
    assert_eq!(t.read("dst/c/uno.txt"), "uno");
    t.undo(&d);
    assert!(zip.exists() && !t.has("dst/c"));
    // Uno dañado se queda donde esta.
    let bad = t.put("dst/roto.tar.gz", "esto no es un comprimido");
    let d = t.run(Task::ExtractDrop { archives: vec![bad.clone()], dest: t.at("dst") });
    assert!(!d.errors.is_empty() && bad.exists());
}

#[test]
fn extraer_y_borrar_un_juego_de_volumenes() {
    use core_remote::pack::{Format, How, Level};
    let t = T::new();
    t.put("c/uno.bin", &"x".repeat(5000));
    let first = t.run(Task::Pack { items: vec![t.at("c")], dir: t.at("dst"), name: "v".into(), how: How { format: Format::Zip, level: Level::Store, password: String::new(), volume: Some(2000) }, check: false }).select.unwrap();
    assert!(t.ls("dst").len() > 1);
    let d = t.run(Task::ExtractDrop { archives: vec![first], dest: t.at("dst") });
    clean(&d);
    // Se han ido todos, y queda solo lo sacado.
    assert_eq!(t.ls("dst"), ["c"]);
}

#[test]
fn accesos_directos() {
    let t = T::new();
    t.put("a/acta.txt", "hola");
    std::fs::create_dir_all(t.at("a/carpeta")).unwrap();
    std::fs::create_dir_all(t.at("mesa")).unwrap();
    let items = vec![t.at("a/acta.txt"), t.at("a/carpeta")];
    let d = t.run(Task::Link { items: items.clone(), dir: t.at("mesa") });
    assert_eq!((d.ok, d.errors.len()), (2, 0), "{d:?}");
    let e = t.run(Task::Link { items: items.clone(), dir: t.at("mesa") });
    let f = t.run(Task::Link { items: vec![items[0].clone()], dir: t.at("a") });
    #[cfg(unix)]
    {
        assert_eq!(t.ls("mesa"), ["acta - acceso directo.txt", "acta.txt", "carpeta", "carpeta - acceso directo"]);
        assert_eq!(f.select, Some(t.at("a/acta - acceso directo.txt")));
        assert_eq!((t.read("mesa/acta.txt"), std::fs::read_link(t.at("mesa/carpeta")).unwrap()), ("hola".into(), t.at("a/carpeta")));
        // Uno a un programa lleva su orden, y sabe donde esta.
        std::fs::copy("/bin/true", t.at("a/mi programa")).unwrap();
        let g = t.run(Task::Link { items: vec![t.at("a/mi programa")], dir: t.at("mesa") });
        assert_eq!(g.select, Some(t.at("mesa/mi programa.desktop")));
        assert!(t.read("mesa/mi programa.desktop").contains(&format!("Exec=\"{}\"", t.at("a/mi programa").display())));
        t.undo(&g);
    }
    #[cfg(windows)]
    {
        assert_eq!(t.ls("mesa"), ["acta.txt - acceso directo.lnk", "acta.txt.lnk", "carpeta - acceso directo.lnk", "carpeta.lnk"]);
        assert_eq!(f.select, Some(t.at("a/acta.txt - acceso directo.lnk")));
        assert_eq!(crate::linked_folder(&t.at("mesa/carpeta.lnk")), Some(t.at("a/carpeta")));
        assert_eq!(crate::linked_folder(&t.at("mesa/acta.txt.lnk")), None);
    }
    // Deshacer quita el acceso, no lo que hay detras.
    for d in [f, e, d] {
        t.undo(&d);
    }
    assert!(t.ls("mesa").is_empty() && t.has("a/carpeta") && t.read("a/acta.txt") == "hola");
}

#[cfg(unix)]
#[test]
fn reintentar_lo_que_fallo() {
    let t = T::new();
    t.put("de/c/bien.txt", "1");
    t.put("de/c/s/mal.txt", "2");
    std::fs::create_dir_all(t.at("a")).unwrap();
    let bad = t.at("de/c/s/mal.txt");
    let d = t.run(Task::Transfer { kind: Kind::Copy, items: vec![t.at("de/c")], dest: t.at("a") });
    assert!(d.again.is_none(), "{:?}", d.again);
    // Se simula el fallo: el resto ya esta copiado.
    std::fs::remove_file(t.at("a/c/s/mal.txt")).unwrap();
    let track = crate::track::Track::default();
    track.plan_to(Deed::Copy, &bad, 1);
    track.end(&bad, Fate::Failed, "sin permiso");
    let again = crate::queue::unsent(Kind::Copy, &[t.at("de/c")], &t.at("a"), &track).unwrap();
    assert_eq!(again, Again::Send(Kind::Copy, vec![(vec![bad], t.at("a/c/s"))]));
    assert!(crate::queue::unsent(Kind::Move, &[t.at("de/c")], &t.at("a"), &track).is_none());
    for task in again.tasks() {
        let d = t.run(task);
        assert_eq!((d.ok, d.conflicts.len(), d.errors.len()), (1, 0, 0));
    }
    assert_eq!(t.read("a/c/s/mal.txt"), "2");
}
