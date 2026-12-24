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

/// Los scripts del usuario.
pub mod menus {
    use std::ffi::OsString;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    /// Un script del usuario: lo que hay que ejecutar y con que.
    pub struct Script<'a> {
        pub line: &'a str,
        pub files: &'a [PathBuf],
        pub dir: &'a Path,
        /// La carpeta del otro panel.
        pub other: &'a Path,
        pub console: bool,
    }

    /// Las palabras de la orden, con las señas cambiadas. Cada nombre es una palabra, lleve lo que lleve.
    pub(super) fn words(s: &Script) -> Vec<OsString> {
        let line = s.line.trim();
        let mut w: Vec<String> = Vec::new();
        if Path::new(line).is_file() {
            w.push(line.into());
        } else {
            let (mut now, mut open, mut some) = (String::new(), None, false);
            for c in line.chars() {
                match c {
                    '"' | '\'' if open.is_none() => (open, some) = (Some(c), true),
                    c if open == Some(c) => open = None,
                    ' ' | '\t' if open.is_none() => {
                        if some || !now.is_empty() {
                            w.push(std::mem::take(&mut now));
                        }
                        some = false;
                    }
                    c => now.push(c),
                }
            }
            if some || !now.is_empty() {
                w.push(now);
            }
        }
        let (mut out, mut any) = (Vec::new(), false);
        for x in w {
            if x == "%F" {
                out.extend(s.files.iter().map(|f| f.clone().into_os_string()));
                any = true;
                continue;
            }
            let mut o = OsString::new();
            let mut rest = x.as_str();
            while let Some(i) = rest.find('%') {
                o.push(&rest[..i]);
                let (used, with): (usize, &std::ffi::OsStr) = match rest[i + 1..].chars().next() {
                    Some('f') => (2, s.files.first().map_or("".as_ref(), |f| f.as_os_str())),
                    Some('d') => (2, s.dir.as_os_str()),
                    Some('o') => (2, s.other.as_os_str()),
                    Some('%') => (2, "%".as_ref()),
                    _ => (1, "%".as_ref()),
                };
                any |= used == 2 && !rest[i + 1..].starts_with('%');
                o.push(with);
                rest = &rest[i + used..];
            }
            o.push(rest);
            out.push(o);
        }
        if !any {
            out.extend(s.files.iter().map(|f| f.clone().into_os_string()));
        }
        // Lo que no es un programa se le da al suyo.
        let ext = out.first().and_then(|p| Path::new(p).extension()).map(|e| e.to_string_lossy().to_lowercase());
        let with: &[&str] = match ext.as_deref() {
            Some("ps1") if s.console => &["powershell.exe", "-NoLogo", "-NoExit", "-ExecutionPolicy", "Bypass", "-File"],
            Some("ps1") => &["powershell.exe", "-NoLogo", "-ExecutionPolicy", "Bypass", "-File"],
            Some("py") => &["py.exe"],
            _ => &[],
        };
        with.iter().map(Into::into).chain(out).collect()
    }

    /// Lo ejecuta en la carpeta. `done`: al terminar, con lo que haya dicho si ha ido mal.
    pub fn run(s: &Script, done: impl FnOnce(Result<(), String>) + Send + 'static) -> Result<(), String> {
        let w = words(s);
        let (cmd, args) = w.split_first().ok_or("no dice qué hay que ejecutar")?;
        let mut c = Command::new(cmd);
        c.args(args).current_dir(s.dir).env("DOCFILES_CARPETA", s.dir).env("DOCFILES_OTRO", s.other);
        if s.console {
            // En una consola nueva.
            c.creation_flags(0x10);
        } else {
            c.creation_flags(0x0800_0000).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        }
        let c = c.spawn().map_err(|e| format!("{}: {}", cmd.to_string_lossy(), if e.kind() == std::io::ErrorKind::NotFound { "no se encuentra".into() } else { e.to_string() }))?;
        let console = s.console;
        std::thread::spawn(move || {
            let r = c.wait_with_output();
            done(match r {
                Ok(o) if o.status.success() || console => Ok(()),
                Ok(o) => {
                    let t = String::from_utf8_lossy(&o.stderr);
                    let last = t.lines().rev().map(str::trim).find(|l| !l.is_empty()).map(|l| l.chars().take(200).collect::<String>());
                    Err(last.unwrap_or_else(|| format!("ha terminado con el código {}", o.status.code().unwrap_or(-1))))
                }
                Err(e) => Err(e.to_string()),
            });
        });
        Ok(())
    }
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
    #[test]
    fn la_orden_de_un_script() {
        use menus::{run, words, Script};
        let files = [std::path::PathBuf::from("C:\\a b.txt"), "C:\\c.txt".into()];
        let w = |line: &str| words(&Script { line, files: &files, dir: Path::new("C:\\x"), other: Path::new("D:\\y"), console: false }).iter().map(|s| s.to_string_lossy().into_owned()).collect::<Vec<_>>().join("|");
        assert_eq!(w("\"C:\\mi prog.exe\" -o \"%d\\salida\" %F 100%%"), "C:\\mi prog.exe|-o|C:\\x\\salida|C:\\a b.txt|C:\\c.txt|100%");
        assert_eq!(w("prog %f %o"), "prog|C:\\a b.txt|D:\\y");
        assert_eq!(w("suelto"), "suelto|C:\\a b.txt|C:\\c.txt");
        assert!(w("a.ps1").starts_with("powershell.exe|"));
        // Uno de verdad, en una carpeta con espacios.
        let d = std::env::temp_dir().join("scripts de prueba");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("mi guion.ps1"), "param($a) Set-Content -LiteralPath salida.txt -Value $a; if ($a -like '*mal*') { exit 3 }").unwrap();
        for (name, want) in [("bien [1].txt", Ok(())), ("mal.txt", Err("ha terminado con el código 3".to_string()))] {
            let (tx, rx) = std::sync::mpsc::channel();
            let line = d.join("mi guion.ps1").display().to_string();
            run(&Script { line: &line, files: &[d.join(name)], dir: &d, other: &d, console: false }, move |r| drop(tx.send(r))).unwrap();
            assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(60)).unwrap(), want);
            assert!(std::fs::read_to_string(d.join("salida.txt")).unwrap().trim().ends_with(name));
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
