//! Hojas de calculo y CSV, en filas y columnas.

use std::io::{self, Read, Seek};
use std::path::Path;

use calamine::{Data, Reader};

pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    /// El ancho de cada columna, en letras.
    pub widths: Vec<u16>,
    /// Columnas en las que mandan los numeros: van a la derecha.
    pub right: Vec<bool>,
    /// Hay mas filas o columnas de las que se leen.
    pub cut: bool,
}

const ROWS: usize = 50_000;
const COLS: usize = 200;
/// Entre todas las hojas.
const CELLS: usize = 1_500_000;

impl Sheet {
    fn new(name: String, rows: Vec<Vec<String>>, cut: bool) -> Self {
        let n = rows.iter().map(Vec::len).max().unwrap_or(0);
        let (mut widths, mut num, mut all) = (vec![3u16; n], vec![0; n], vec![0; n]);
        for (r, row) in rows.iter().enumerate() {
            for (c, s) in row.iter().enumerate().filter(|x| !x.1.is_empty()) {
                widths[c] = widths[c].max(s.chars().take(40).count() as u16);
                // La primera fila suele ser la de los titulos.
                if r > 0 {
                    all[c] += 1;
                    num[c] += usize::from(s.trim_end_matches('%').trim_end_matches('€').trim().chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-')));
                }
            }
        }
        let right = num.iter().zip(&all).map(|(n, a)| *a > 0 && n * 2 > *a).collect();
        Self { name, rows, widths, right, cut }
    }
}

pub fn book(p: &Path) -> io::Result<Vec<Sheet>> {
    let no = |e: String| io::Error::other(if e.to_lowercase().contains("password") { "tiene contraseña".into() } else { e });
    let mut b = calamine::open_workbook_auto(p).map_err(|e| no(e.to_string()))?;
    let (mut out, mut left) = (Vec::new(), CELLS);
    for name in b.sheet_names() {
        let Ok(r) = b.worksheet_range(&name) else { continue };
        let (h, w) = r.get_size();
        let start = r.start().unwrap_or((0, 0));
        // Las filas y columnas vacias del principio se conservan: asi cada celda esta donde en la hoja.
        let (top, side) = ((start.0 as usize).min(200), (start.1 as usize).min(50));
        let fit = ROWS.min(left / w.clamp(1, COLS));
        let mut rows = vec![Vec::new(); top];
        rows.extend(r.rows().take(fit).map(|row| std::iter::repeat_n(String::new(), side).chain(row.iter().take(COLS).map(cell)).collect()));
        left -= h.min(fit) * w.min(COLS);
        out.push(Sheet::new(name, rows, h > fit || w > COLS));
    }
    Ok(out)
}

fn cell(d: &Data) -> String {
    match d {
        Data::Empty => String::new(),
        Data::String(s) => s.replace(['\n', '\r'], " "),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => number(*f),
        Data::Bool(b) => if *b { "VERDADERO" } else { "FALSO" }.into(),
        Data::DateTime(t) if t.is_duration() => {
            let s = (t.as_f64() * 86_400.0).round() as i64;
            format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
        }
        Data::DateTime(t) => {
            let (y, m, d, h, mi, s, _) = t.to_ymd_hms_milli();
            // Solo una hora: Excel la guarda como el dia cero.
            if t.as_f64() < 1.0 {
                format!("{h:02}:{mi:02}")
            } else if (h, mi, s) == (0, 0, 0) {
                format!("{d:02}/{m:02}/{y}")
            } else {
                format!("{d:02}/{m:02}/{y} {h:02}:{mi:02}")
            }
        }
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        d => d.to_string(),
    }
}

/// Con coma y sin la cola de decimales que dejan las cuentas en binario.
fn number(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        return format!("{f:.0}");
    }
    let s = format!("{f:.10}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "0" || s == "-0" { format!("{f:e}") } else { s.replace('.', ",") }
}

pub fn csv(mut f: impl Read + Seek, ext: &str) -> io::Result<Vec<Sheet>> {
    let mut b = Vec::new();
    f.rewind()?;
    f.take(30 << 20).read_to_end(&mut b)?;
    let cut = b.len() == 30 << 20;
    let t = core_docs::decode_text(&b);
    // El separador es el que mas sale en la primera linea.
    let first = t.lines().next().unwrap_or("");
    let sep = if ext == "tsv" { '\t' } else { [';', ',', '\t', '|'].into_iter().max_by_key(|c| (first.matches(*c).count(), *c == ';')).unwrap() };
    let (mut rows, mut row, mut cell, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut it = t.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                it.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            '\r' if !quoted => {}
            '\n' if quoted => cell.push(' '),
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
                if rows.len() == ROWS {
                    return Ok(vec![Sheet::new(String::new(), rows, true)]);
                }
            }
            c if c == sep && !quoted => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    Ok(vec![Sheet::new(String::new(), rows, cut)])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeros_y_csv() {
        assert_eq!([number(3.0), number(0.1 + 0.2), number(-2.5), number(1e-12)], ["3", "0,3", "-2,5", "1e-12"]);
        let v = csv(io::Cursor::new("Nombre;Nota\n\"Año \"\"1\"\"; sí\";7,5\r\nx;8"), "csv").unwrap();
        assert_eq!(v[0].rows, [vec!["Nombre", "Nota"], vec!["Año \"1\"; sí", "7,5"], vec!["x", "8"]]);
        assert_eq!((v[0].widths.clone(), v[0].right.clone()), (vec![11, 4], vec![false, true]));
    }
}
