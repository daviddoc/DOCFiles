//! Prueba a mano del buscador en los cuadros de Windows: `salto CARPETA`.
#[cfg(windows)]
fn main() {
    use platform::dialog::{hot_key, Jumper};
    if let Some(p) = std::env::args().nth(2) {
        println!("{p}: {:?}", platform::dialog::jump_front(std::path::Path::new(&std::env::args().nth(1).unwrap())));
        return;
    }
    let to = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or("C:\\".into()));
    let j = Jumper::new(hot_key(true, false, false, "G"), move |t| [("Primera".to_string(), to.clone()), ("Windows".into(), "C:\\windows".into())].into_iter().filter(|s| s.0.to_lowercase().contains(t)).collect(), |s| println!("{s:?}"));
    // Wine no avisa de que ventana pasa delante: se pregunta cada segundo.
    for _ in 0..120 {
        std::thread::sleep(std::time::Duration::from_secs(1));
        if let Some(j) = &j {
            j.key(hot_key(true, false, false, "G"));
        }
    }
}
#[cfg(not(windows))]
fn main() {}
