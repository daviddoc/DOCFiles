use super::*;

fn sample(n: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pruebas/muestras").join(n)
}
fn ffmpeg() -> Option<PathBuf> {
    let n = format!("ffmpeg{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(&n)).find(|p| p.is_file())
}

#[test]
fn medidas() {
    assert_eq!(fit(3840, 2160, MAX), (1920, 1080));
    assert_eq!(fit(1080, 1920, (700, 600)), (338, 600));
    assert_eq!(fit(641, 361, MAX), (642, 362));
    assert_eq!(fit(1, 0, MAX), (2, 2));
}

/// El color del centro dice en que segundo se esta: rojo, verde y azul, uno cada uno.
fn second(f: &Frame) -> usize {
    let at = (f.size[1] / 2 * f.size[0] + f.size[0] / 2) * 4;
    let p = &f.rgba[at..at + 3];
    (0..3).max_by_key(|i| p[*i]).unwrap()
}

fn decode(mut p: Box<dyn Pictures>, mut s: Box<dyn Sounds>) {
    let mut n = 0;
    let mut last = -1.0;
    while let Some(f) = p.next().unwrap() {
        assert!(f.at > last, "{} tras {last}", f.at);
        assert_eq!((f.size, f.rgba.len()), ([320, 180], 320 * 180 * 4));
        assert_eq!(second(&f), (f.at + 0.001) as usize, "en {}", f.at);
        // Arriba a la izquierda hay una marca blanca: ni girado ni del reves.
        assert!(f.rgba[8 * 320 * 4 + 8 * 4 + 1] > 200 && f.rgba[3] == 255);
        (last, n) = (f.at, n + 1);
    }
    assert!((60..=92).contains(&n), "{n}");
    p.seek(2.5, MAX).unwrap();
    let f = p.next().unwrap().unwrap();
    assert!((f.at - 2.5).abs() < 0.08 && second(&f) == 2, "{}", f.at);
    p.seek(0.5, (160, 160)).unwrap();
    let f = p.next().unwrap().unwrap();
    assert!(second(&f) == 0 && f.size == [160, 90], "{:?}", f.size);
    let count = |s: &mut dyn Sounds| {
        let (mut b, mut n) = (Vec::new(), 0);
        loop {
            s.next(&mut b).unwrap();
            if b.is_empty() {
                return n as f64 / 2.0 / f64::from(RATE);
            }
            n += b.len();
        }
    };
    let all = count(&mut *s);
    assert!((all - 3.0).abs() < 0.12, "{all}");
    s.seek(2.0).unwrap();
    let rest = count(&mut *s);
    assert!((rest - 1.0).abs() < 0.12, "{rest}");
}

#[test]
fn con_ffmpeg() {
    let Some(x) = ffmpeg() else { return };
    let v = sample("colores.mp4");
    let i = ff::info(&x, &v).unwrap();
    assert!(i.video && i.audio && (i.secs.unwrap() - 3.0).abs() < 0.1, "{i:?}");
    decode(Box::new(ff::Movie::new(&x, &v, MAX)), Box::new(ff::Track::new(&x, &v)));
    let i = ff::info(&x, &sample("nota.opus")).unwrap();
    assert!(!i.video && i.audio);
    assert!(ff::info(&x, &sample("foto.png")).is_ok_and(|i| !i.audio) && ff::info(&x, &sample("cosas.zip")).is_err());
    // Grabado de lado: sale de pie.
    let mut p = ff::Movie::new(&x, &sample("de-lado.mp4"), MAX);
    assert_eq!(p.next().unwrap().unwrap().size, [180, 320]);
}

#[cfg(windows)]
#[test]
fn con_windows() {
    let v = sample("colores.mp4");
    let i = match mf::info(&v) {
        Ok(i) => i,
        Err(e) => return assert!(std::env::var_os("DOCFILES_MF").is_none(), "{e}"),
    };
    assert!(i.video && i.audio && (i.secs.unwrap() - 3.0).abs() < 0.1, "{i:?}");
    decode(Box::new(mf::Movie::open(&v, true, MAX).unwrap()), Box::new(mf::Movie::open(&v, false, MAX).unwrap()));
    let mut p = mf::Movie::open(&sample("de-lado.mp4"), true, MAX).unwrap();
    let f = Pictures::next(&mut p).unwrap().unwrap();
    // La marca blanca de arriba a la izquierda tiene que seguir ahi una vez girado.
    assert_eq!(f.size, [180, 320]);
    assert!(f.rgba[8 * 180 * 4 + 8 * 4 + 1] > 200, "no esta girado");
}

/// El reproductor entero. En un equipo sin sonido lleva la hora el reloj, y hay que llegar al final igual.
#[test]
fn de_principio_a_fin() {
    let x = ffmpeg();
    if info(&sample("colores.mp4"), x.as_deref()).is_err() {
        return;
    }
    let v = Video::new(&sample("colores.mp4"), x, 0.0, MAX, || {});
    let until = |what: &str, f: &dyn Fn() -> bool| {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(15), "{what}: en {} {:?}", v.pos(), v.error());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    until("primer fotograma", &|| v.frame().is_some());
    until("avanzar", &|| v.pos() > 0.5);
    let f = v.frame().unwrap();
    assert!((f.at - v.pos()).abs() < 0.3, "{} y {}", f.at, v.pos());
    v.toggle();
    std::thread::sleep(Duration::from_millis(150));
    let (p, f) = (v.pos(), v.frame().unwrap().at);
    std::thread::sleep(Duration::from_millis(400));
    assert!(!v.playing() && v.pos() == p && (v.frame().unwrap().at - f).abs() < 0.05);
    // Saltar en pausa enseña el sitio nuevo sin echar a andar.
    v.seek(2.4);
    until("saltar en pausa", &|| v.frame().is_some_and(|f| second(&f) == 2));
    assert!(!v.playing() && (v.pos() - 2.4).abs() < 0.01);
    v.toggle();
    until("final", &|| !v.playing());
    assert!(v.error().is_none() && v.pos() > 2.8, "{} {:?}", v.pos(), v.error());
    // Otra vez desde el principio.
    v.toggle();
    until("otra vez", &|| v.playing() && v.pos() < 1.0 && v.frame().is_some_and(|f| second(&f) == 0));
}
