//! Los programas que saben abrir un archivo, segun Windows, y la terminal.

use std::path::{Path, PathBuf};

use windows::core::{HSTRING, PWSTR};
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
use windows::Win32::UI::Shell::{IAssocHandler, IShellItem, SHAssocEnumHandlers, SHCreateItemFromParsingName, ShellExecuteW, ASSOC_FILTER_RECOMMENDED, BHID_DataObject};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(Clone, PartialEq, Debug)]
pub struct Program {
    pub id: String,
    pub name: String,
    pub icon: String,
}

fn text(p: windows::core::Result<PWSTR>) -> Option<String> {
    let p = p.ok()?;
    // SAFETY: lo da el sistema acabado en cero, y hay que soltarlo.
    unsafe {
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

fn handlers(p: &Path) -> Vec<(Program, IAssocHandler)> {
    let Some(ext) = p.extension().map(|e| format!(".{}", e.to_string_lossy())) else { return Vec::new() };
    let mut out: Vec<(Program, IAssocHandler)> = Vec::new();
    // SAFETY: el hilo de la ventana ya tiene COM en marcha.
    unsafe {
        let Ok(list) = SHAssocEnumHandlers(&HSTRING::from(ext), ASSOC_FILTER_RECOMMENDED) else { return out };
        loop {
            let (mut one, mut n) = ([None], 0);
            if list.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                return out;
            }
            let Some(h) = one[0].take() else { return out };
            if let (Some(id), Some(name)) = (text(h.GetName()), text(h.GetUIName())) {
                if !id.to_lowercase().ends_with("docfiles.exe") && !out.iter().any(|o| o.0.name == name) {
                    out.push((Program { id, name, icon: String::new() }, h));
                }
            }
        }
    }
}

/// Los que Windows recomienda para ese archivo.
pub fn programs(p: &Path) -> Vec<Program> {
    handlers(p).into_iter().map(|h| h.0).collect()
}

pub fn launch(a: &Program, files: &[PathBuf]) -> Result<(), String> {
    for f in files {
        let h = handlers(f).into_iter().find(|h| h.0.id == a.id).ok_or("ese programa no abre este tipo de archivo")?.1;
        // SAFETY: llamadas de COM con objetos validos.
        unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(f.as_path()), None).map_err(|e| e.message())?;
            let data: IDataObject = item.BindToHandler(None, &BHID_DataObject).map_err(|e| e.message())?;
            h.Invoke(&data).map_err(|e| e.message())?;
        }
    }
    Ok(())
}

fn shell(verb: &HSTRING, file: &HSTRING, args: &HSTRING, dir: &HSTRING) -> Result<(), String> {
    // SAFETY: cadenas validas durante la llamada.
    let r = unsafe { ShellExecuteW(None, verb, file, args, dir, SW_SHOWNORMAL) };
    if r.0 as usize > 32 { Ok(()) } else { Err("Windows no ha podido abrirlo".into()) }
}

/// El cuadro de Windows para elegir cualquier programa.
pub fn choose(p: &Path) -> Result<(), String> {
    let none = HSTRING::new();
    shell(&HSTRING::from("openas"), &HSTRING::from(p), &none, &none)
}

/// Abre en esa carpeta Windows Terminal o, si no esta, PowerShell.
pub fn terminal(dir: &Path) -> Result<(), String> {
    let (open, d) = (HSTRING::from("open"), HSTRING::from(dir));
    shell(&open, &HSTRING::from("wt.exe"), &HSTRING::from("-d ."), &d).or_else(|_| shell(&open, &HSTRING::from("powershell.exe"), &HSTRING::from("-NoLogo"), &d))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn programas_de_un_txt() {
        // SAFETY: cada prueba tiene su hilo.
        unsafe {
            let _ = windows::Win32::System::Ole::OleInitialize(None);
        }
        let v = programs(Path::new("C:\\x.txt"));
        println!("{v:?}");
        assert!(!v.is_empty() && v.iter().all(|a| !a.name.is_empty()));
        assert!(programs(Path::new("C:\\sin_extension")).is_empty());
    }
}
