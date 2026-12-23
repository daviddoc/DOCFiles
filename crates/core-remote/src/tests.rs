use std::path::PathBuf;

use super::*;

#[test]
fn direcciones() {
    let c = |s: &str| clean(s).map(|(p, l)| (p.to_str().unwrap().to_string(), l));
    assert_eq!(c("ftp://Ana@NAS:2121//fotos/../actas/").unwrap(), ("ftp://Ana@nas:2121/actas".into(), None));
    assert_eq!(c("FTPS://ana:se:creto@nas").unwrap(), ("ftps://ana@nas".into(), Some(("ana".into(), "se:creto".into()))));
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
        }, Some(when)).unwrap();
        eprintln!("subir {:?}", t.elapsed());
        let i = stat(&f).unwrap();
        assert_eq!((i.size, i.dir, modified(&f, &i)), (data.len() as u64, false, Some(when)));
        for from in [0, 1_048_577, data.len() as u64] {
            let mut got = Vec::new();
            let t = std::time::Instant::now();
            get(&f, from, &mut |b| Ok(got.extend_from_slice(b))).unwrap();
            eprintln!("bajar {:?}", t.elapsed());
            assert!(got == data[from as usize..]);
        }
        // Cortar a medias no estropea lo siguiente.
        assert!(get(&f, 0, &mut |_| Err(io::ErrorKind::Interrupted.into())).is_err());
        put(&d.join("a.bin"), &mut |_| Ok(0), None).unwrap();
        assert_eq!(rename(&d.join("a.bin"), &f, false).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(stat(&f).unwrap().size, data.len() as u64);
        // El servidor puede tener aun abierto lo que se corto a medias, y Windows no deja tocar un archivo abierto.
        let mut r = rename(&d.join("a.bin"), &f, true);
        for _ in 0..20 {
            if r.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
            r = rename(&d.join("a.bin"), &f, true);
        }
        assert!(r.is_ok(), "{r:?}");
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
