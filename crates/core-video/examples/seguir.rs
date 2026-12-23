//! Reproduce un video sin ventana y dice cuanto se separa la imagen de la hora, tambien tras saltar y parar.
use std::{thread::sleep, time::{Duration, Instant}};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let v = core_video::Video::new(a[1].as_ref(), Some("ffmpeg".into()), 0.5, (800, 600), || {});
    let watch = |what: &str| {
        let t = Instant::now();
        let (mut n, mut last, mut worst, mut gap) = (0, -1.0, 0.0f64, 0.0f64);
        while t.elapsed().as_secs_f64() < 5.0 {
            if let Some(f) = v.frame().filter(|f| f.at != last) {
                worst = worst.max((v.pos() - f.at).abs());
                if n > 0 { gap = gap.max(f.at - last) }
                (last, n) = (f.at, n + 1);
            }
            sleep(Duration::from_millis(1));
        }
        println!("{what}: {n} fotogramas en 5 s, peor retraso {:.0} ms, mayor salto {:.0} ms, hora {:.2}", worst * 1000.0, gap * 1000.0, v.pos());
    };
    watch("inicio");
    v.seek(v.pos() + 5.0); v.seek(v.pos() + 5.0);
    watch("tras saltar");
    v.toggle(); sleep(Duration::from_secs(1)); v.toggle();
    watch("tras parar");
    v.seek(3.0);
    watch("hacia atras");
}
