//! Mide un servidor: `velocidad smb://usuario:clave@equipo/carpeta MB pequeños`.
use std::time::Instant;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (root, l) = core_remote::clean(&a[1]).unwrap();
    let (u, w) = l.unwrap();
    core_remote::login(&root, &u, &w).unwrap();
    let mb: usize = a[2].parse().unwrap();
    let f = root.join("velocidad.bin");
    let rate = |t: Instant| mb as f64 / t.elapsed().as_secs_f64();
    // Con ceros, un servidor que comprima engañaria.
    let noise: Vec<u8> = (0..4u32 << 20).map(|i| (i.wrapping_mul(2_654_435_761) >> 11) as u8 ^ (i >> 7) as u8).collect();
    let (t, mut left) = (Instant::now(), mb << 20);
    core_remote::put(&f, &mut |b| { let n = b.len().min(left); b[..n].copy_from_slice(&noise[..n]); left -= n; Ok(n) }, Some(std::time::SystemTime::now()), false).unwrap();
    print!("subir {:.0} MB/s  ", rate(t));
    let (t, mut got) = (Instant::now(), 0);
    core_remote::get(&f, 0, &mut |b| { got += b.len(); Ok(()) }).unwrap();
    assert_eq!(got, mb << 20);
    print!("bajar {:.0} MB/s  ", rate(t));
    let n: usize = a[3].parse().unwrap();
    let t = Instant::now();
    for i in 0..n {
        let mut once = true;
        core_remote::put(&root.join(format!("v{i}")), &mut |b| { let k = if once { 20_000 } else { 0 }; once = false; b[..k].fill(7); Ok(k) }, Some(std::time::SystemTime::now()), false).unwrap();
    }
    print!("subir pequeños {:.1} ms  ", t.elapsed().as_secs_f64() * 1e3 / n as f64);
    let t = Instant::now();
    (0..n).for_each(|i| core_remote::get(&root.join(format!("v{i}")), 0, &mut |_| Ok(())).unwrap());
    println!("bajar pequeños {:.1} ms", t.elapsed().as_secs_f64() * 1e3 / n as f64);
    (0..n).for_each(|i| core_remote::remove(&root.join(format!("v{i}")), false).unwrap());
    core_remote::remove(&f, false).unwrap();
}
