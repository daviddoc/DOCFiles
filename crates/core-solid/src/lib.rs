//! Piezas en 3D: lee un STL y lo dibuja con el procesador, para que se vea igual con tarjeta grafica y sin ella.

use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, BufReader, Read};
use std::sync::{Arc, Condvar, Mutex};

/// Un triangulo, con sus vertices en una rejilla de 65.536 pasos: ocupa la mitad y no se nota.
pub type Tri = [[u16; 3]; 3];

/// Los que caben. Con mas, solo leerlos ya ocupa demasiado.
pub const MOST: usize = 6_000_000;
/// A partir de aqui se gira una version con menos.
const HEAVY: usize = 120_000;

pub struct Mesh {
    pub tris: Vec<Tri>,
    /// La de girar. Vacia: la entera ya es ligera.
    light: Vec<Tri>,
    /// Lo que mide de ancho, de fondo y de alto.
    pub size: [f32; 3],
}

/// Desde donde se mira.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Eye {
    /// En radianes: alrededor de la pieza, y desde arriba.
    pub turn: f32,
    pub tilt: f32,
    pub zoom: f32,
    /// En puntos de la imagen.
    pub shift: [f32; 2],
    pub size: [usize; 2],
    /// Moviendose: importa mas la rapidez que el detalle.
    pub fast: bool,
}

impl Eye {
    /// De frente, un poco girada y un poco desde arriba.
    pub const TURN: f32 = -0.6;
    pub const TILT: f32 = 0.45;
    pub fn new(size: [usize; 2]) -> Self {
        Self { turn: Self::TURN, tilt: Self::TILT, zoom: 1.0, shift: [0.0; 2], size, fast: false }
    }
}

fn bad(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}

/// Lee un STL, de los de texto o de los binarios. `len`: lo que ocupa el archivo.
pub fn stl(r: impl Read, len: u64) -> io::Result<Mesh> {
    let mut r = BufReader::with_capacity(1 << 18, r);
    // Algunos binarios tambien empiezan por «solid»: lo que decide es si el tamaño cuadra.
    let mut head = [0; 84];
    let n = fill(&mut r, &mut head)?;
    let count = u32::from_le_bytes([head[80], head[81], head[82], head[83]]) as u64;
    let text = head[..n].trim_ascii_start().starts_with(b"solid");
    let fits = n == 84 && 84 + count * 50 <= len;
    let v = if fits && (!text || 84 + count * 50 + 512 > len) { binary(&mut r, count as usize)? } else if text { ascii(BufReader::new((&head[..n]).chain(r)))? } else { return Err(bad("no es un STL, o está cortado")) };
    build(v)
}

fn fill(r: &mut impl Read, b: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < b.len() {
        match r.read(&mut b[n..])? {
            0 => break,
            x => n += x,
        }
    }
    Ok(n)
}

fn many() -> io::Error {
    bad("tiene más de seis millones de triángulos")
}

fn binary(r: &mut impl Read, count: usize) -> io::Result<Vec<[f32; 9]>> {
    if count > MOST {
        return Err(many());
    }
    let mut v = Vec::with_capacity(count);
    let mut b = [0; 50];
    for _ in 0..count {
        if fill(r, &mut b)? < 50 {
            break;
        }
        // Los doce primeros bytes dicen hacia donde mira: se calcula, que muchos programas lo dejan a cero.
        v.push(std::array::from_fn(|i| f32::from_le_bytes(b[12 + i * 4..16 + i * 4].try_into().unwrap())));
    }
    Ok(v)
}

fn ascii(mut r: impl BufRead) -> io::Result<Vec<[f32; 9]>> {
    let (mut v, mut t, mut n) = (Vec::new(), [0f32; 9], 0);
    let mut l = Vec::new();
    loop {
        l.clear();
        // Una linea sin fin no es de un STL.
        if (&mut r).take(4096).read_until(b'\n', &mut l)? == 0 {
            break;
        }
        let mut w = l.split(u8::is_ascii_whitespace).filter(|w| !w.is_empty());
        match w.next() {
            Some(k) if k.eq_ignore_ascii_case(b"vertex") => {
                for _ in 0..3 {
                    let x = w.next().and_then(|x| std::str::from_utf8(x).ok()).and_then(|x| x.parse().ok()).ok_or_else(|| bad("hay un vértice que no se entiende"))?;
                    if n < 9 {
                        t[n] = x;
                    }
                    n += 1;
                }
            }
            Some(k) if k.eq_ignore_ascii_case(b"endfacet") => {
                if n == 9 {
                    v.push(t);
                }
                n = 0;
                if v.len() > MOST {
                    return Err(many());
                }
            }
            _ => {}
        }
    }
    Ok(v)
}

fn build(mut v: Vec<[f32; 9]>) -> io::Result<Mesh> {
    v.retain(|t| t.iter().all(|x| x.is_finite()));
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for t in &v {
        for (i, x) in t.iter().enumerate() {
            lo[i % 3] = lo[i % 3].min(*x);
            hi[i % 3] = hi[i % 3].max(*x);
        }
    }
    let size: [f32; 3] = std::array::from_fn(|i| hi[i] - lo[i]);
    let long = size.iter().copied().fold(0.0, f32::max);
    if v.is_empty() || long <= 0.0 || !long.is_finite() {
        return Err(bad("no tiene ninguna pieza dentro"));
    }
    let k = 65535.0 / long;
    let tris: Vec<Tri> = v.iter().map(|t| std::array::from_fn(|a| std::array::from_fn(|b| ((t[a * 3 + b] - lo[b]) * k) as u16))).collect();
    drop(v);
    let light = if tris.len() > HEAVY { lighter(&tris) } else { Vec::new() };
    Ok(Mesh { tris, light, size })
}

/// Junta los vertices cercanos: los triangulos que se quedan en nada desaparecen, y los que quedan iguales se dejan una vez.
fn lighter(v: &[Tri]) -> Vec<Tri> {
    const STEP: u16 = 620;
    // En cada hueco manda el primer vertice que cae en el: moverlos todos al centro dejaria la pieza a escalones.
    let mut first: HashMap<[u16; 3], [u16; 3]> = HashMap::new();
    let mut seen = HashSet::new();
    v.iter()
        .filter_map(|t| {
            let mut q: Tri = t.map(|p| *first.entry(p.map(|x| x / STEP)).or_insert(p));
            if q[0] == q[1] || q[1] == q[2] || q[0] == q[2] {
                return None;
            }
            // Siempre empezando por el mismo, para reconocerlo.
            let low = (0..3).min_by_key(|i| q[*i]).unwrap();
            q.rotate_left(low);
            seen.insert(q).then_some(q)
        })
        .collect()
}

/// La imagen, con el fondo transparente.
pub fn draw(m: &Mesh, e: &Eye) -> Vec<u8> {
    let [w, h] = e.size;
    // Quieta, al doble y reducida: los bordes quedan suaves.
    let ss = if e.fast { 1 } else { 2 };
    let (bw, bh) = (w * ss, h * ss);
    let mut shade = vec![0u8; bw * bh];
    let mut depth = vec![f32::MIN; bw * bh];
    let long = m.size.iter().copied().fold(0.0, f32::max);
    let half: [f32; 3] = m.size.map(|s| s / long / 2.0);
    let round = half.iter().map(|x| x * x).sum::<f32>().sqrt();
    let k = w.min(h) as f32 * 0.47 / round * e.zoom * ss as f32;
    let (cx, cy) = ((w as f32 / 2.0 + e.shift[0]) * ss as f32, (h as f32 / 2.0 + e.shift[1]) * ss as f32);
    let ((st, ct), (sp, cp)) = (e.turn.sin_cos(), e.tilt.sin_cos());
    // En un STL, arriba es Z. En la imagen, X va a la derecha, Y hacia abajo y la profundidad hacia quien mira.
    let view = |p: [u16; 3]| -> [f32; 3] {
        let q: [f32; 3] = std::array::from_fn(|i| f32::from(p[i]) / 65535.0 - half[i]);
        let (x, y) = (q[0] * ct - q[1] * st, q[0] * st + q[1] * ct);
        [cx + x * k, cy - (q[2] * cp + y * sp) * k, (q[2] * sp - y * cp) * k]
    };
    let light = [-0.40f32, -0.62, 0.68];
    let tris = if e.fast && !m.light.is_empty() { &m.light } else { &m.tris };
    for t in tris {
        let [a, b, c] = t.map(view);
        let (x0, x1) = (a[0].min(b[0]).min(c[0]), a[0].max(b[0]).max(c[0]));
        let (y0, y1) = (a[1].min(b[1]).min(c[1]), a[1].max(b[1]).max(c[1]));
        if x1 < 0.0 || y1 < 0.0 || x0 >= bw as f32 || y0 >= bh as f32 {
            continue;
        }
        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let nz = u[0] * v[1] - u[1] * v[0];
        if nz.abs() < 1e-6 {
            continue;
        }
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], nz];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        // Por los dos lados igual: hay piezas con alguna cara del reves.
        let s = if nz < 0.0 { -1.0 } else { 1.0 } / len;
        let lit = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]) * s;
        let tone = (70.0 + 185.0 * (0.5 + 0.5 * lit).powi(2)) as u8;
        // La profundidad es un plano: cuanto cambia por cada punto.
        let (dx, dy) = (-n[0] / nz, -n[1] / nz);
        let (px0, px1) = ((x0 - 0.5).ceil().max(0.0) as usize, ((x1 - 0.5).floor()).min(bw as f32 - 1.0));
        let (py0, py1) = ((y0 - 0.5).ceil().max(0.0) as usize, ((y1 - 0.5).floor()).min(bh as f32 - 1.0));
        if px1 < px0 as f32 || py1 < py0 as f32 {
            continue;
        }
        let (px1, py1) = (px1 as usize, py1 as usize);
        let sign = nz.signum();
        let edge = |p: [f32; 3], q: [f32; 3]| {
            let (ex, ey) = ((p[1] - q[1]) * sign, (q[0] - p[0]) * sign);
            (ex, ey, -(ex * p[0] + ey * p[1]))
        };
        let ed = [edge(a, b), edge(b, c), edge(c, a)];
        for y in py0..=py1 {
            let fy = y as f32 + 0.5;
            // Entre que puntos de esta linea esta dentro.
            let (mut l, mut r) = (px0 as f32 + 0.5, px1 as f32 + 0.5);
            for (ex, ey, k) in ed {
                let d = ey * fy + k;
                if ex > 0.0 {
                    l = l.max(-d / ex);
                } else if ex < 0.0 {
                    r = r.min(-d / ex);
                } else if d < 0.0 {
                    r = f32::MIN;
                }
            }
            let (from, to) = ((l - 0.5 - 1e-3).ceil().max(px0 as f32), (r - 0.5 + 1e-3).floor().min(px1 as f32));
            if to < from {
                continue;
            }
            let (from, to) = (from as usize, to as usize);
            let mut z = a[2] + (from as f32 + 0.5 - a[0]) * dx + (fy - a[1]) * dy;
            let at = y * bw;
            for (d, s) in depth[at + from..=at + to].iter_mut().zip(&mut shade[at + from..=at + to]) {
                if z > *d {
                    (*d, *s) = (z, tone);
                }
                z += dx;
            }
        }
    }
    drop(depth);
    let mut out = vec![0u8; w * h * 4];
    for (i, p) in out.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % w * ss, i / w * ss);
        let (mut sum, mut n) = (0u32, 0u32);
        for j in 0..ss {
            for s in &shade[(y + j) * bw + x..(y + j) * bw + x + ss] {
                sum += u32::from(*s);
                n += u32::from(*s > 0);
            }
        }
        if n > 0 {
            let t = sum / n;
            p.copy_from_slice(&[(t * 208 / 255) as u8, (t * 222 / 255) as u8, (t * 240 / 255) as u8, (n * 255 / (ss * ss) as u32) as u8]);
        }
    }
    out
}

#[derive(Default)]
struct Slot {
    want: Option<Eye>,
    out: Option<(Eye, Vec<u8>)>,
    stop: bool,
}

/// Dibuja en su hilo lo ultimo que se le pida.
pub struct Stage(Arc<(Mutex<Slot>, Condvar)>, Option<Eye>);

impl Drop for Stage {
    fn drop(&mut self) {
        if let Ok(mut s) = self.0 .0.lock() {
            s.stop = true;
        }
        self.0 .1.notify_all();
    }
}

impl Stage {
    pub fn new(mesh: Arc<Mesh>, wake: impl Fn() + Send + 'static) -> Self {
        let s: Arc<(Mutex<Slot>, Condvar)> = Arc::default();
        let t = s.clone();
        let _ = std::thread::Builder::new().name("vista previa".into()).spawn(move || loop {
            let eye = {
                let mut s = t.0.lock().unwrap();
                loop {
                    if s.stop {
                        return;
                    }
                    if let Some(e) = s.want.take() {
                        break e;
                    }
                    s = t.1.wait(s).unwrap();
                }
            };
            let b = draw(&mesh, &eye);
            t.0.lock().unwrap().out = Some((eye, b));
            wake();
        });
        Self(s, None)
    }
    pub fn want(&mut self, e: Eye) {
        if self.1 != Some(e) && e.size[0] > 0 && e.size[1] > 0 {
            self.1 = Some(e);
            self.0 .0.lock().unwrap().want = Some(e);
            self.0 .1.notify_all();
        }
    }
    pub fn take(&self) -> Option<(Eye, Vec<u8>)> {
        self.0 .0.lock().unwrap().out.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un cubo de 10 x 20 x 30.
    fn cube() -> Vec<[f32; 9]> {
        let p = |i: usize| [(i & 1) as f32 * 10.0, (i >> 1 & 1) as f32 * 20.0, (i >> 2 & 1) as f32 * 30.0];
        [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]].iter().flat_map(|f| [[f[0], f[1], f[2]], [f[0], f[2], f[3]]]).map(|t| std::array::from_fn(|i| p(t[i / 3])[i % 3])).collect()
    }
    fn bin(v: &[[f32; 9]], head: &str) -> Vec<u8> {
        let mut b = head.as_bytes().to_vec();
        b.resize(80, 0);
        b.extend((v.len() as u32).to_le_bytes());
        for t in v {
            b.extend([0; 12]);
            t.iter().for_each(|x| b.extend(x.to_le_bytes()));
            b.extend([0; 2]);
        }
        b
    }
    fn txt(v: &[[f32; 9]]) -> String {
        let f = |t: &[f32; 9]| format!("facet normal 0 0 0\n outer loop\n  vertex {} {} {}\n  vertex {} {} {}\r\n  vertex {:e} {} {}\n endloop\nendfacet\n", t[0], t[1], t[2], t[3], t[4], t[5], t[6], t[7], t[8]);
        format!("solid pieza\n{}endsolid\n", v.iter().map(f).collect::<String>())
    }

    #[test]
    fn de_texto_y_binarios() {
        let v = cube();
        for b in [bin(&v, "x"), bin(&v, "solid que no es de texto"), txt(&v).into_bytes()] {
            let m = stl(&b[..], b.len() as u64).unwrap();
            assert_eq!((m.tris.len(), m.size), (12, [10.0, 20.0, 30.0]));
            assert_eq!(m.tris[0][0], [0, 0, 0]);
        }
        let b = bin(&v, "x");
        assert!(stl(&b[..200], 200).is_err());
        assert!(stl(&b"solid nada\nendsolid\n"[..], 20).is_err());
        assert!(stl(&b"otra cosa"[..], 9).is_err());
        let mut nan = v.clone();
        nan[0][0] = f32::NAN;
        let b = bin(&nan, "x");
        assert_eq!(stl(&b[..], b.len() as u64).unwrap().tris.len(), 11);
    }

    #[test]
    fn se_dibuja_y_no_tiene_agujeros() {
        let b = bin(&cube(), "x");
        let m = stl(&b[..], b.len() as u64).unwrap();
        for fast in [false, true] {
            // De frente: 10 de ancho por 30 de alto, un rectangulo lleno.
            let e = Eye { turn: 0.0, tilt: 0.0, fast, ..Eye::new([200, 200]) };
            let i = draw(&m, &e);
            let on: Vec<usize> = (0..200 * 200).filter(|p| i[p * 4 + 3] > 200).collect();
            let (l, r) = (on.iter().map(|p| p % 200).min().unwrap(), on.iter().map(|p| p % 200).max().unwrap());
            let (t, d) = (on[0] / 200, on[on.len() - 1] / 200);
            assert_eq!(on.len(), (r - l + 1) * (d - t + 1));
            assert!(((d - t + 1) as f32 / (r - l + 1) as f32 - 3.0).abs() < 0.15, "{l} {r} {t} {d}");
        }
        // Fuera de la vista o enorme, no falla.
        draw(&m, &Eye { shift: [1e5, 0.0], ..Eye::new([50, 40]) });
        draw(&m, &Eye { zoom: 1e4, ..Eye::new([50, 40]) });
    }

    #[test]
    fn la_ligera_tiene_menos() {
        // Una esfera de 320.000 triangulos.
        let p = |a: usize, b: usize| {
            let (a, b) = (a as f32 / 400.0 * std::f32::consts::PI, b as f32 / 400.0 * std::f32::consts::TAU);
            [a.sin() * b.cos(), a.sin() * b.sin(), a.cos()]
        };
        let mut v = Vec::new();
        for a in 0..400 {
            for b in 0..400 {
                let q = [p(a, b), p(a + 1, b), p(a + 1, b + 1), p(a, b + 1)];
                for t in [[0, 1, 2], [0, 2, 3]] {
                    v.push(std::array::from_fn(|i| q[t[i / 3]][i % 3]));
                }
            }
        }
        let m = build(v).unwrap();
        assert!(m.light.len() > 5_000 && m.light.len() < 200_000, "{}", m.light.len());
        let t = std::time::Instant::now();
        let e = Eye::new([800, 700]);
        let i = draw(&m, &e);
        let whole = t.elapsed();
        let t = std::time::Instant::now();
        let j = draw(&m, &Eye { fast: true, ..e });
        println!("{} y {}: {whole:?} y {:?}", m.tris.len(), m.light.len(), t.elapsed());
        let n = |i: &[u8]| i.chunks(4).filter(|p| p[3] > 127).count() as f32;
        assert!((n(&i) / n(&j) - 1.0).abs() < 0.03);
        // Un circulo lleno.
        assert!(n(&i) > 10_000.0);
    }
}
