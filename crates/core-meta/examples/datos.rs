//! Prueba a mano: `datos ARCHIVO [sitio|todo] [titulo=…] [fecha=…]`. Con cambios, escribe ARCHIVO.nuevo.
use core_meta::*;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let p = std::path::Path::new(&a[0]);
    println!("{:#?}", read(p));
    let mut c = Change::default();
    for x in &a[1..] {
        match x.split_once('=') {
            Some(("titulo", t)) => c.fields.push((Field::Title, t.into())),
            Some(("autor", t)) => c.fields.push((Field::Author, t.into())),
            Some(("claves", t)) => c.fields.push((Field::Keywords, t.into())),
            Some(("fecha", t)) => c.fields.push((Field::Taken, t.into())),
            _ => c.clean = Some(if x == "sitio" { Clean::Place } else { Clean::All }),
        }
    }
    if !c.is_empty() {
        match change(p, &c) {
            Ok(Some(b)) => {
                let to = p.with_file_name(format!("nuevo-{}", p.file_name().unwrap().to_string_lossy()));
                std::fs::write(&to, b).unwrap();
                println!("--- {:#?}", read(&to));
            }
            r => println!("--- {:?}", r.map(|b| b.is_some())),
        }
    }
}
