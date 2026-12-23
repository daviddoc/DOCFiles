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
        self.rx.recv_timeout(Duration::from_secs(30)).unwrap()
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
