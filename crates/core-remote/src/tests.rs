use std::path::PathBuf;

use super::*;

#[test]
fn direcciones() {
    let c = |s: &str| clean(s).map(|(p, l)| (p.to_str().unwrap().to_string(), l));
    assert_eq!(c("ftp://Ana@NAS:2121//fotos/../actas/").unwrap(), ("ftp://Ana@nas:2121/actas".into(), None));
    assert_eq!(c("FTPS://ana:se:creto@nas").unwrap(), ("ftps://ana@nas".into(), Some(("ana".into(), "se:creto".into()))));
    // Un telefono, como lo escribe KDE: el nombre va tal cual, con sus mayusculas y sus signos.
    assert_eq!(c("mtp:/Ana's Pixel: 7@x/Memoria/../SD/a b").unwrap().0, "mtp://Ana's Pixel: 7@x/SD/a b");
    assert_eq!(c("mtp:/").or_else(|| c("mtp:udi=/org/nada/9-9")), None);
    let p = Path::new("mtp://Pixel 7/SD/ñ");
    assert_eq!((uri(p).as_str(), up(p).unwrap(), base(p).unwrap()), ("mtp:/Pixel%207/SD/%C3%B1", "mtp://Pixel 7/SD".into(), "ñ".into()));
    assert!(phone::is(p) && is_remote(p) && on_net(p) && up(Path::new("mtp://Pixel 7")).is_none());
    assert_eq!(c("/home/x"), None);
    assert_eq!(c("ftp://"), None);
    assert_eq!(c("ftp://nas:999999"), None);
    if cfg!(windows) {
        assert_eq!(c("smb://nas/Mis cosas/a").unwrap().0, r"\\nas\Mis cosas\a");
        assert_eq!(c("smb://nas").unwrap().0, r"\\nas");
    } else {
        assert_eq!(c(r"\\NAS\Mis cosas").unwrap().0, "smb://nas/Mis cosas");
        assert_eq!(c("//nas").unwrap().0, "smb://nas");
    }
    let a = Addr::parse(Path::new("ftp://ana@[fe80::1]:21/a b/c")).unwrap();
    assert_eq!((a.host.as_str(), a.port, a.path.as_str(), a.key.as_str()), ("fe80::1", Some(21), "/a b/c", "ftp://ana@[fe80::1]:21"));
}

#[test]
fn subir_se_para_en_el_servidor() {
    let p = PathBuf::from("ftp://nas/a").join("b");
    assert!(is_remote(&p) && on_net(&p) && !is_remote(Path::new("/ftp:/x")));
    assert_eq!(base(&p).unwrap(), "b");
    assert_eq!(up(&p).unwrap(), Path::new("ftp://nas/a"));
    assert_eq!(up(&up(&p).unwrap()).unwrap(), Path::new("ftp://nas"));
    assert_eq!((up(Path::new("ftp://nas")), base(Path::new("ftp://nas"))), (None, None));
    assert_eq!(uri(&p.join("año 1#.txt")), "ftp://nas/a/b/a%C3%B1o%201%23.txt");
}

#[cfg(windows)]
#[test]
fn unc() {
    let p = Path::new(r"\\nas\fotos\2026");
    assert!(is_unc(p) && !is_unc(Path::new(r"\\?\C:\x")) && !is_unc(Path::new(r"C:\x")));
    assert_eq!(up(p).unwrap(), Path::new(r"\\nas\fotos"));
    assert_eq!(up(&up(p).unwrap()).unwrap().to_str().unwrap(), r"\\nas");
    assert_eq!(up(Path::new(r"\\nas")), None);
    assert_eq!((base(Path::new(r"\\nas\fotos")).unwrap(), base(Path::new(r"\\nas"))), ("fotos".into(), None));
    assert_eq!(Path::new(r"\\nas").join("fotos").join("x").to_str().unwrap(), r"\\nas\fotos\x");
    assert_eq!(unc::bare(Path::new(r"\\nas\")), Some("nas"));
}

/// El servidor cifrado de las pruebas, en Windows, no suelta el archivo de una transferencia cortada.
fn stuck(k: &str) -> bool {
    cfg!(windows) && k == "DOCFILES_FTPS"
}

/// Con servidores de verdad: `DOCFILES_SMB`, `DOCFILES_FTP`... llevan una direccion con usuario y contraseña donde se pueda escribir.
#[test]
fn servidores() {
    for k in ["DOCFILES_SMB", "DOCFILES_FTP", "DOCFILES_FTPS"] {
        let Ok(url) = std::env::var(k) else { continue };
        let (root, login) = clean(&url).unwrap();
        let (u, w) = login.unwrap();
        eprintln!("== {k}");
        assert!(needs_login(&list(&root).unwrap_err()).is_some() || k != "DOCFILES_FTP", "sin cuenta");
        let mut e = super::login(&root, &u, "mala").unwrap_err();
        if let Some(c) = needs_trust(&e) {
            assert!(!c.changed && c.print.len() == 95, "{c:?}");
            trust(&root, &c.print);
            e = super::login(&root, &u, "mala").unwrap_err();
        }
        assert_eq!(needs_login(&e), Some(Login { wrong: true }), "{e:?}");
        super::login(&root, &u, &w).unwrap();
        eprintln!("raiz: {:?}", list(&Addr::parse(&root).unwrap().root()).map(|v| v.into_iter().map(|i| i.name).collect::<Vec<_>>()));
        let d = root.join("prueba ñ [1]");
        let _ = remove(&d.join("b 'x'.bin"), false);
        let _ = remove(&d.join("a.bin"), false);
        let _ = rmdir(&d.join("sub"));
        let _ = rmdir(&d);
        mkdir(&d).unwrap();
        assert_eq!(mkdir(&d).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert!(stat(&d).unwrap().dir);
        assert!(stat(&root).unwrap().dir);
        assert_eq!(stat(&d.join("nada")).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(list(&d.join("nada")).unwrap_err().kind(), io::ErrorKind::NotFound);
        // Un tamaño que no cae en ningun limite de los trozos.
        let data: Vec<u8> = (0..9_437_187u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        let when = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let f = d.join("b 'x'.bin");
        let mut pos = 0;
        let t = std::time::Instant::now();
        put(&f, &mut |b| {
            let n = b.len().min(data.len() - pos);
            b[..n].copy_from_slice(&data[pos..pos + n]);
            pos += n;
            Ok(n)
        }, Some(when), true).unwrap();
        eprintln!("subir {:?}", t.elapsed());
        let i = stat(&f).unwrap();
        #[cfg(target_os = "linux")]
        {
            use std::io::{Read, Write};
            let url = web::share(&f, i.size, true).unwrap();
            let (host, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
            let ask = |path: &str, extra: &str| {
                let mut s = std::net::TcpStream::connect(host).unwrap();
                write!(s, "GET /{path} HTTP/1.1\r\nHost: x\r\n{extra}\r\n").unwrap();
                let mut b = Vec::new();
                s.read_to_end(&mut b).unwrap();
                let n = b.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                (String::from_utf8(b[..n].to_vec()).unwrap(), b[n..].to_vec())
            };
            let t = std::time::Instant::now();
            let (h, b) = ask(path, "");
            assert!(h.starts_with("HTTP/1.1 200") && b == data, "{h}");
            eprintln!("servir {:?}", t.elapsed());
            for (a, z) in [(0, 1), (1_048_570, 1_048_590), (3_000_000, 9_437_186), (9_437_186, 9_437_186)] {
                let (h, b) = ask(path, &format!("Range: bytes={a}-{z}\r\n"));
                assert!(h.starts_with("HTTP/1.1 206") && b == data[a..=z], "{a} {z} {h}");
            }
            // Cortar a la mitad, muchas veces, no estropea lo siguiente.
            for _ in 0..10 {
                let mut s = std::net::TcpStream::connect(host).unwrap();
                write!(s, "GET /{path} HTTP/1.1\r\nRange: bytes=2000000-\r\n\r\n").unwrap();
                s.read_exact(&mut [0; 5000]).unwrap();
            }
            assert!(web::watched());
            assert_eq!(ask(path, "Range: bytes=-3\r\n").1, data[data.len() - 3..]);
            assert!(ask(path, "Range: bytes=99999999-\r\n").0.starts_with("HTTP/1.1 416"));
            assert!(ask("0123456789abcdef0123456789abcdef/x", "").0.starts_with("HTTP/1.1 404"));
            assert!(list(&d).is_ok());
        }
        assert_eq!((i.size, i.dir, modified(&f, &i)), (data.len() as u64, false, Some(when)));
        for from in [0, 1_048_577, data.len() as u64] {
            let mut got = Vec::new();
            let t = std::time::Instant::now();
            get(&f, from, &mut |b| Ok(got.extend_from_slice(b))).unwrap();
            eprintln!("bajar {:?}", t.elapsed());
            assert!(got == data[from as usize..]);
        }
        // Cortar a medias no estropea lo siguiente.
        if !stuck(k) {
            assert!(get(&f, 0, &mut |_| Err(io::ErrorKind::Interrupted.into())).is_err());
        }
        put(&d.join("a.bin"), &mut |_| Ok(0), None, false).unwrap();
        assert_eq!(rename(&d.join("a.bin"), &f, false).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(stat(&f).unwrap().size, data.len() as u64);
        rename(&d.join("a.bin"), &f, true).unwrap();
        assert_eq!(stat(&f).unwrap().size, 0);
        mkdir(&d.join("sub")).unwrap();
        assert!(rmdir(&d).is_err());
        rmdir(&d.join("sub")).unwrap();
        // Varios a la vez.
        std::thread::scope(|s| (0..8).for_each(|_| drop(s.spawn(|| assert_eq!(list(&d).unwrap().len(), 1)))));
        remove(&f, false).unwrap();
        rmdir(&d).unwrap();
        assert_eq!(stat(&d).unwrap_err().kind(), io::ErrorKind::NotFound);
    }
    let gone = list(Path::new("ftp://127.0.0.1:1/x")).unwrap_err();
    assert_eq!(gone.kind(), io::ErrorKind::ConnectionRefused);
}

#[cfg(target_os = "linux")]
#[test]
fn almacen() {
    // Solo donde haya uno en marcha: abrirlo pregunta.
    if std::env::var_os("DOCFILES_ALMACEN").is_none() {
        return;
    }
    let k = "ftp://prueba";
    assert!(secret::save(k, "ana", "cla\"ve ñ"));
    assert_eq!(secret::load(k), Some(("ana".into(), "cla\"ve ñ".into())));
    secret::remove(k);
    assert_eq!(secret::load(k), None);
}

/// `\\equipo\carpeta|usuario|contraseña`, con un archivo `hola.txt` dentro.
#[cfg(windows)]
#[test]
fn unc_de_verdad() {
    let Ok(v) = std::env::var("DOCFILES_UNC") else { return };
    let v: Vec<&str> = v.split('|').collect();
    let p = Path::new(v[0]);
    let h = up(p).unwrap();
    let names = unc::shares(unc::bare(&h).unwrap()).unwrap();
    assert!(names.iter().any(|i| Some(i.name.as_str()) == base(p).unwrap().to_str() && !i.hidden), "{names:?}");
    assert!(names.iter().any(|i| i.name == "C$" && i.hidden), "{names:?}");
    assert_eq!(needs_login(&login(p, v[1], "mala").unwrap_err()), Some(Login { wrong: true }));
    login(p, v[1], v[2]).unwrap();
    assert!(p.join("hola.txt").exists());
    assert!(keep(p, v[1], v[2]));
    forget(p);
    let e = unc::shares("no-existe-este-equipo").unwrap_err();
    eprintln!("equipo que no existe: {e:?}");
    let k = "ftp://prueba";
    assert!(secret::save(k, "ana", "cla\"ve ñ"));
    assert_eq!(secret::load(k), Some(("ana".into(), "cla\"ve ñ".into())));
    secret::remove(k);
    assert_eq!(secret::load(k), None);
}

fn samples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pruebas/muestras").canonicalize().map(|p| PathBuf::from(p.to_str().unwrap().trim_start_matches(r"\\?\"))).unwrap()
}

#[test]
fn rutas_de_comprimidos() {
    let z = arch::enter(&samples().join("cosas.zip")).unwrap();
    assert!(arch::is_arch(&z) && is_remote(&z) && !on_net(&z) && arch::enter(&z).is_none());
    assert_eq!((up(&z).unwrap(), base(&z).unwrap()), (samples(), "cosas.zip".into()));
    let a = z.join("x").join("50% ñ.txt");
    assert_eq!((up(&a).unwrap(), base(&a).unwrap()), (z.join("x"), "50% ñ.txt".into()));
    assert_eq!(up(&z.join("x")).unwrap(), z);
    assert_eq!(arch::split(&a).unwrap(), (samples().join("cosas.zip"), "x/50% ñ.txt".into()));
    assert_eq!(clean(a.to_str().unwrap()).unwrap().0, a);
    assert!(on_net(Path::new("comprimido:smb://nas/a.zip/b")));
    assert_eq!(arch::split(Path::new("comprimido:smb://nas/a.zip/b.zip/c")).unwrap().1, "b.zip/c");
    for (n, ok) in [("a.zip", true), ("A.Tar.GZ", true), ("a.docx", false), (".zip", false), ("a.gz", false), ("a.rar", true)] {
        assert_eq!(arch::known(n), ok, "{n}");
    }
    // Una carpeta que se llama como un comprimido.
    let d = std::env::temp_dir().join(format!("arch-{}.zip", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::copy(samples().join("cosas.zip"), d.join("b.zip")).unwrap();
    assert_eq!(arch::split(&arch::enter(&d.join("b.zip")).unwrap().join("x")).unwrap(), (d.join("b.zip"), "x".into()));
    std::fs::remove_dir_all(&d).unwrap();
}

fn tree(p: &Path, at: &str, out: &mut Vec<(String, Vec<u8>)>) {
    for i in list(p).unwrap() {
        let (p, n) = (p.join(&i.name), format!("{at}/{}", i.name));
        assert_eq!(stat(&p).unwrap(), i);
        if i.dir {
            tree(&p, &n, out);
        } else {
            let mut v = Vec::new();
            get(&p, 0, &mut |b| Ok(v.extend_from_slice(b))).unwrap();
            assert_eq!(v.len() as u64, i.size);
            assert!(i.modified.is_some());
            out.push((n, v));
        }
    }
}

#[test]
fn todos_los_comprimidos_llevan_lo_mismo() {
    let mut first = None;
    for e in ["zip", "7z", "tar", "tar.gz", "tar.bz2", "tar.xz", "tar.zst"] {
        let z = arch::enter(&samples().join(format!("cosas.{e}"))).unwrap();
        let mut v = Vec::new();
        tree(&z, "", &mut v);
        v.sort();
        assert!(!v.is_empty(), "{e}");
        assert_eq!(first.get_or_insert_with(|| v.clone()), &v, "{e}");
        assert_eq!(list(&z.join("nada")).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert!(mkdir(&z.join("nueva")).is_err() && remove(&z.join(&v[0].0[1..]), false).is_err());
        // Cortar a medias.
        assert!(get(&z.join(&v[0].0[1..]), 0, &mut |_| Err(io::ErrorKind::Interrupted.into())).is_err());
    }
}

#[test]
fn comprimido_con_clave() {
    let z = arch::enter(&samples().join("con-clave.7z")).unwrap();
    assert_eq!(arch::needs_key(&list(&z).unwrap_err()), Some(arch::Key { wrong: false }));
    assert_eq!(arch::needs_key(&arch::unlock(&z, "otra").unwrap_err()), Some(arch::Key { wrong: true }));
    assert!(list(&z).is_err());
    arch::unlock(&z.join("dentro"), "clave").unwrap();
    let mut v = Vec::new();
    tree(&z, "", &mut v);
    assert_eq!(v.len(), 2);
    let z = arch::enter(&samples().join("cosas.rar")).unwrap();
    assert_eq!(arch::needs_key(&list(&z).unwrap_err()), Some(arch::Key { wrong: false }));
    assert_eq!(arch::needs_key(&arch::unlock(&z, "otra").unwrap_err()), Some(arch::Key { wrong: true }));
    arch::unlock(&z, "şifre 123").unwrap();
    v.clear();
    tree(&z, "", &mut v);
    assert!(v.len() > 1);
}

#[test]
fn nada_se_sale_de_la_carpeta() {
    let f = std::env::temp_dir().join(format!("malo-{}.tar", std::process::id()));
    let mut t = tar::Builder::new(std::fs::File::create(&f).unwrap());
    for (n, d) in [("../fuera.txt", "1"), ("a/../../b", "2"), ("/abs/c.txt", "3"), ("bien.txt", "vieja"), ("bien.txt", "nueva!")] {
        let mut h = tar::Header::new_ustar();
        h.as_mut_bytes()[..n.len()].copy_from_slice(n.as_bytes());
        h.set_size(d.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        t.append(&h, d.as_bytes()).unwrap();
    }
    t.finish().unwrap();
    drop(t);
    let mut v = Vec::new();
    tree(&arch::enter(&f).unwrap(), "", &mut v);
    v.sort();
    assert_eq!(v, [("/abs/c.txt".into(), b"3".to_vec()), ("/bien.txt".into(), b"nueva!".to_vec())]);
    std::fs::remove_file(&f).unwrap();
}

/// Con ciento y pico KB de carpetas, una dentro de otra, se podian pedir gigas.
#[test]
fn carpetas_sin_fin() {
    let f = std::env::temp_dir().join(format!("hondo-{}.tar", std::process::id()));
    for (n, ok) in [(200, true), (300, false), (32_000, false)] {
        let mut t = tar::Builder::new(std::fs::File::create(&f).unwrap());
        let mut h = tar::Header::new_gnu();
        h.set_size(1);
        h.set_mode(0o644);
        t.append_data(&mut h, format!("{}z", "a/".repeat(n)), &b"z"[..]).unwrap();
        t.finish().unwrap();
        drop(t);
        assert_eq!(list(&arch::enter(&f).unwrap()).is_ok(), ok, "{n}");
    }
    std::fs::remove_file(&f).unwrap();
}

#[test]
fn nombres_con_trampa() {
    for n in ["", ".", "..", "a/b", "../x", "a\0b"] {
        assert!(!crate::sane(n), "{n:?}");
    }
    for n in ["a", "..a", "a..", " ", "ñ [1].txt", "nota: importante"] {
        assert!(crate::sane(n), "{n:?}");
    }
    for n in ["..\\..\\x.exe", "C:\\x", "C:x.exe", "z:"] {
        assert_eq!(crate::sane(n), !cfg!(windows), "{n:?}");
    }
}

/// Lo mismo que `tree`, sin parar en el primer fallo: dice que juego de volumenes no va.
fn volumen(dir: &Path, name: &str) -> Result<Vec<(String, u64)>, String> {
    let z = arch::enter(&dir.join(name)).ok_or("no se puede entrar")?;
    if name.contains("clave") || name.contains("oculto") {
        arch::unlock(&z, "secreto").map_err(|e| format!("clave: {e}"))?;
    }
    let mut out = Vec::new();
    let mut dirs = vec![(z, String::new())];
    while let Some((p, at)) = dirs.pop() {
        for i in list(&p).map_err(|e| format!("listar: {e}"))? {
            let (p, n) = (p.join(&i.name), format!("{at}{}", i.name));
            if i.dir {
                dirs.push((p, format!("{n}/")));
                continue;
            }
            let mut v = Vec::new();
            get(&p, 0, &mut |b| Ok(v.extend_from_slice(b))).map_err(|e| format!("sacar {n}: {e}"))?;
            if v.len() as u64 != i.size {
                return Err(format!("{n}: cortado"));
            }
            if !n.starts_with("vols/") && std::fs::read(dir.join("original").join(&n)).map_err(|e| format!("{n}: {e}"))? != v {
                return Err(format!("{n}: distinto"));
            }
            out.push((n, i.size));
        }
    }
    out.sort();
    Ok(out)
}

#[test]
fn todos_los_volumenes() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("pruebas-volumenes");
    let ours = [("a.bin".to_string(), 150000), ("c.txt".into(), 2000), ("sub/b.bin".into(), 9000)];
    let old = [("vols/bigfile.txt".to_string(), 205000), ("vols/smallfile.txt".into(), 2050)];
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with("LICENSE") && !n.starts_with('.')).collect();
    names.sort();
    let mut bad = Vec::new();
    for n in &names {
        let want: &[(String, u64)] = if n.starts_with("rar3-") { &old } else { &ours };
        match volumen(&dir, n) {
            Ok(v) if v == want => {}
            Ok(v) => bad.push(format!("{n}: salen {v:?}")),
            Err(e) => bad.push(format!("{n}: {e}")),
        }
    }
    assert!(bad.is_empty(), "{} de {}:\n{}", bad.len(), names.len(), bad.join("\n"));
}

#[test]
fn volumen_que_falta() {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("pruebas-volumenes");
    // (los que hay, el que se abre, lo que tiene que decir)
    let cases: [(&[&str], &str, &str); 7] = [
        (&["siete.7z.001", "siete.7z.003", "siete.7z.004"], "siete.7z.003", "siete.7z.002"),
        (&["siete.7z.001", "siete.7z.002"], "siete.7z.001", "algún volumen"),
        (&["nuevo.part2.rar", "nuevo.part3.rar"], "nuevo.part3.rar", "nuevo.part1.rar"),
        (&["nuevo.part1.rar", "nuevo.part3.rar", "nuevo.part4.rar"], "nuevo.part4.rar", "nuevo.part2.rar"),
        (&["rar3-old.r00", "rar3-old.r01"], "rar3-old.r01", "rar3-old.rar"),
        (&["partido.z01", "partido.zip"], "partido.zip", "algún volumen"),
        (&["partido.z02", "partido.zip"], "partido.z02", "partido.z01"),
    ];
    for (n, (have, open, say)) in cases.iter().enumerate() {
        let d = std::env::temp_dir().join(format!("vol-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for f in *have {
            std::fs::copy(from.join(f), d.join(f)).unwrap();
        }
        // Listar o sacar: en algun momento tiene que decirlo.
        let z = arch::enter(&d.join(open)).unwrap();
        let said = match list(&z) {
            Err(e) => e.to_string(),
            Ok(v) => v.iter().filter(|i| !i.dir).find_map(|i| get(&z.join(&i.name), 0, &mut |_| Ok(())).err()).map(|e| e.to_string()).unwrap_or_default(),
        };
        assert!(said.contains(say), "{open}: «{said}»");
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[test]
fn la_carpeta_en_la_que_se_extrae() {
    for (file, name) in [("a.zip", "a"), ("a.tar.gz", "a"), ("Fotos 2.part03.rar", "Fotos 2"), ("v.r07", "v"), ("v.z02", "v"), ("x.7z.002", "x"), ("x.zip.010", "x"), ("sin.extension", "sin.extension (extraído)")] {
        assert_eq!(arch::stem(Path::new(file)), name, "{file}");
    }
}
