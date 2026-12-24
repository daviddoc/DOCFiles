//! Los programas que saben abrir un archivo, y la terminal. Se siguen las reglas de freedesktop, que son las que usa cada escritorio.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[path = "service_menus.rs"]
pub mod menus;

/// Un programa instalado.
#[derive(Clone, PartialEq, Debug)]
pub struct Program {
    pub id: String,
    pub name: String,
    pub icon: String,
    exec: String,
    terminal: bool,
    file: PathBuf,
    hidden: bool,
}

fn var(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|s| !s.is_empty())
}
fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from)
}
fn data_dirs() -> Vec<PathBuf> {
    let own = var("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(".local/share"));
    std::iter::once(own).chain(var("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into()).split(':').filter(|s| !s.is_empty()).map(PathBuf::from)).collect()
}
fn conf_dirs() -> Vec<PathBuf> {
    let own = var("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(".config"));
    std::iter::once(own).chain(var("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/xdg".into()).split(':').filter(|s| !s.is_empty()).map(PathBuf::from)).collect()
}

pub fn which(cmd: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let runs = |p: &PathBuf| fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    if cmd.contains('/') {
        return Some(PathBuf::from(cmd)).filter(runs);
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(cmd)).find(runs)
}

/// Lo que hay en un apartado de un archivo de configuracion.
fn section<'t>(text: &'t str, name: &str) -> impl Iterator<Item = (&'t str, &'t str)> + 't {
    let head = format!("[{name}]");
    text.lines().skip_while(move |l| l.trim() != head).skip(1).take_while(|l| !l.starts_with('[')).filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim()))
}

fn desktop(text: &str, id: &str, file: &Path) -> Option<Program> {
    let all: Vec<(&str, &str)> = section(text, "Desktop Entry").collect();
    let get = |k: &str| all.iter().find(|x| x.0 == k).map(|x| x.1);
    let yes = |k| get(k) == Some("true");
    if yes("Hidden") || get("Type").is_some_and(|t| t != "Application") || get("TryExec").is_some_and(|t| which(t).is_none()) {
        return None;
    }
    let lang = var("LC_ALL").or_else(|| var("LC_MESSAGES")).or_else(|| var("LANG")).unwrap_or_default();
    let short: String = lang.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let name = get(&format!("Name[{}]", lang.split('.').next().unwrap_or(""))).or_else(|| get(&format!("Name[{short}]"))).or_else(|| get("Name"))?;
    let here = var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let on = |k: &str| get(k).map(|v| v.split(';').any(|d| !d.is_empty() && here.split(':').any(|h| h == d)));
    let hidden = yes("NoDisplay") || on("OnlyShowIn") == Some(false) || on("NotShowIn") == Some(true);
    Some(Program { id: id.into(), name: name.into(), icon: get("Icon").unwrap_or_default().into(), exec: get("Exec")?.into(), terminal: yes("Terminal"), file: file.into(), hidden })
}

/// El nombre de uno que esta en una subcarpeta lleva un guion en lugar de la barra.
fn load(id: &str, dirs: &[PathBuf]) -> Option<Program> {
    if id.contains('/') {
        return None;
    }
    dirs.iter().map(|d| d.join("applications")).find_map(|d| {
        let (a, b) = (d.join(id), d.join(id.replacen('-', "/", 1)));
        fs::read_to_string(&a).map(|t| (t, a)).or_else(|_| fs::read_to_string(&b).map(|t| (t, b))).ok()
    })
    .and_then(|(t, f)| desktop(&t, id, &f))
}

/// De que tipo es por su nombre, segun la lista del sistema.
fn by_name(globs: &str, name: &str) -> Vec<String> {
    let low = name.to_lowercase();
    let mut best: Vec<(u32, usize, &str)> = Vec::new();
    for l in globs.lines().filter(|l| !l.starts_with('#')) {
        let mut p = l.splitn(4, ':');
        let (Some(w), Some(mime), Some(glob)) = (p.next(), p.next(), p.next()) else { continue };
        let fits = match glob.strip_prefix('*') {
            Some(end) if !end.contains(['*', '?', '[']) => if p.next() == Some("cs") { name.ends_with(end) } else { low.ends_with(&end.to_lowercase()) },
            _ => glob.to_lowercase() == low,
        };
        if fits {
            best.push((w.parse().unwrap_or(50), glob.len(), mime));
        }
    }
    // El patron mas largo: «.tar.gz» antes que «.gz».
    let Some(top) = best.iter().map(|b| (b.1, b.0)).max() else { return Vec::new() };
    best.iter().filter(|b| (b.1, b.0) == top).map(|b| b.2.to_string()).collect()
}

fn mimes(p: &Path) -> Vec<String> {
    if p.is_dir() {
        return vec!["inode/directory".into()];
    }
    let dirs = data_dirs();
    let read = |f: &str| dirs.iter().filter_map(|d| fs::read_to_string(d.join("mime").join(f)).ok()).collect::<Vec<_>>().join("\n");
    let mut v = by_name(&read("globs2"), &p.file_name().unwrap_or_default().to_string_lossy());
    if v.is_empty() {
        let mut b = [0; 1024];
        let n = fs::File::open(p).and_then(|mut f| f.read(&mut b)).unwrap_or(0);
        v.push(if n > 0 && !b[..n].contains(&0) { "text/plain" } else { "application/octet-stream" }.into());
    }
    related(v, &read("aliases"), &read("subclasses"))
}

/// Los nombres que tienen los archivos de ese tipo y de los que son un caso suyo: `image/*` son todas las imagenes.
pub fn globs(mime: &str) -> Vec<String> {
    let dirs = data_dirs();
    let read = |f: &str| dirs.iter().filter_map(|d| fs::read_to_string(d.join("mime").join(f)).ok()).collect::<Vec<_>>().join("\n");
    kinds_of(mime, &read("globs2"), &read("aliases"), &read("subclasses"))
}

fn kinds_of(mime: &str, globs: &str, aliases: &str, subs: &str) -> Vec<String> {
    if ["*/*", "*", "application/octet-stream"].contains(&mime) {
        return vec!["*".into()];
    }
    let start = mime.strip_suffix('*').filter(|m| m.ends_with('/'));
    let mut all: Vec<&str> = vec![mime];
    all.extend(aliases.lines().filter_map(|l| l.split_once(' ')).filter(|x| x.0 == mime).map(|x| x.1));
    // Los que son un caso de otro ya apuntado, hasta que no salgan mas.
    let subs: Vec<(&str, &str)> = subs.lines().filter_map(|l| l.split_once(' ')).collect();
    let mut i = 0;
    while let Some(m) = all.get(i).copied() {
        for s in subs.iter().filter(|s| s.1 == m) {
            if !all.contains(&s.0) {
                all.push(s.0);
            }
        }
        i += 1;
    }
    let mut v: Vec<(usize, u32, &str)> = globs.lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
        let mut p = l.splitn(4, ':');
        let (w, m, g) = (p.next()?, p.next()?, p.next()?);
        let at = all.iter().position(|a| *a == m).or_else(|| start.filter(|s| m.starts_with(s)).map(|_| 0)).or((mime == "text/plain" && m.starts_with("text/")).then_some(9))?;
        Some((at, 100u32.saturating_sub(w.parse().unwrap_or(50)), g))
    }).collect();
    v.sort_by_key(|x| (x.0, x.1));
    let mut out: Vec<String> = Vec::new();
    for (_, _, g) in v {
        if !out.iter().any(|o| o == g) {
            out.push(g.into());
        }
    }
    out
}

/// Con los otros nombres de cada tipo y los tipos mas generales, de lo concreto a lo general.
fn related(mut v: Vec<String>, aliases: &str, subs: &str) -> Vec<String> {
    let mut i = 0;
    while let Some(m) = v.get(i).cloned() {
        let mut more: Vec<String> = aliases.lines().filter_map(|l| l.split_once(' ')).filter(|(a, b)| *b == m || *a == m).map(|(a, b)| if b == m { a } else { b }.to_string()).collect();
        more.extend(subs.lines().filter_map(|l| l.split_once(' ')).filter(|x| x.0 == m).map(|x| x.1.to_string()));
        if m.starts_with("text/") {
            more.push("text/plain".into());
        }
        more.retain(|x| !v.contains(x) && x != "application/octet-stream");
        for x in more {
            if !v.contains(&x) {
                v.push(x);
            }
        }
        i += 1;
    }
    v
}

/// Los que saben abrir ese archivo. El primero es el predeterminado.
pub fn programs(p: &Path) -> Vec<Program> {
    let dirs = data_dirs();
    let desk: Vec<String> = var("XDG_CURRENT_DESKTOP").unwrap_or_default().split(':').filter(|d| !d.is_empty()).map(|d| format!("{}-mimeapps.list", d.to_lowercase())).collect();
    let lists: Vec<String> = conf_dirs().into_iter().chain(dirs.iter().map(|d| d.join("applications"))).flat_map(|d| desk.iter().map(|n| d.join(n)).chain([d.join("mimeapps.list")]).collect::<Vec<_>>()).filter_map(|f| fs::read_to_string(f).ok()).collect();
    let caches: Vec<String> = dirs.iter().filter_map(|d| fs::read_to_string(d.join("applications/mimeinfo.cache")).ok()).collect();
    let ids = pick(&mimes(p), &lists, &caches);
    let mut seen = HashSet::new();
    let first = ids.first().cloned();
    ids.iter().filter(|i| seen.insert(i.as_str())).filter_map(|i| load(i, &dirs)).filter(|a| !a.hidden || Some(&a.id) == first.as_ref()).filter(|a| a.id != "docfiles.desktop").collect()
}

/// De que tipo es, como lo llama el sistema.
pub fn mime(p: &Path) -> String {
    mimes(p).swap_remove(0)
}

/// Desde ahora, los archivos como ese se abren con ese programa.
pub fn set_default(p: &Path, a: &Program) -> Result<(), String> {
    crate::manager::set_default(&mime(p), &a.id).map_err(|e| e.to_string())?;
    if programs(p).first().map(|x| &x.id) == Some(&a.id) { Ok(()) } else { Err("el escritorio sigue usando otro".into()) }
}

fn pick(mimes: &[String], lists: &[String], caches: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in mimes {
        let of = |text: &str, sec: &str| section(text, sec).filter(|x| x.0 == m).flat_map(|x| x.1.split(';')).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect::<Vec<_>>();
        let all = |sec: &str| lists.iter().flat_map(|t| of(t, sec)).collect::<Vec<_>>();
        let gone = all("Removed Associations");
        let rest = all("Added Associations").into_iter().chain(caches.iter().flat_map(|t| of(t, "MIME Cache"))).filter(|i| !gone.contains(i));
        for i in all("Default Applications").into_iter().chain(rest) {
            if !out.contains(&i) {
                out.push(i);
            }
        }
    }
    out
}

/// Todos los del menu de aplicaciones, por su nombre.
pub fn every() -> Vec<Program> {
    fn walk(d: &Path, pre: &str, out: &mut Vec<Program>, seen: &mut HashSet<String>) {
        for e in fs::read_dir(d).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() {
                walk(&e.path(), &format!("{pre}{n}-"), out, seen);
            } else if n.ends_with(".desktop") && seen.insert(format!("{pre}{n}")) {
                out.extend(fs::read_to_string(e.path()).ok().and_then(|t| desktop(&t, &format!("{pre}{n}"), &e.path())).filter(|a| !a.hidden && a.id != "docfiles.desktop"));
            }
        }
    }
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    data_dirs().iter().for_each(|d| walk(&d.join("applications"), "", &mut out, &mut seen));
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Las palabras de una orden, con sus comillas.
pub fn words(exec: &str) -> Vec<String> {
    let (mut out, mut word, mut open, mut some) = (Vec::new(), String::new(), false, false);
    let mut c = exec.replace("\\\\", "\\").chars().collect::<Vec<_>>().into_iter();
    while let Some(x) = c.next() {
        match x {
            '"' => (open, some) = (!open, true),
            '\\' if open => word.extend(c.next()),
            ' ' if !open => {
                if some || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                some = false;
            }
            x => word.push(x),
        }
    }
    if some || !word.is_empty() {
        out.push(word);
    }
    out
}

/// Las ordenes que hay que dar para abrir esos archivos: una con todos, o una por cada uno si el programa no admite mas.
fn orders(a: &Program, files: &[PathBuf]) -> Vec<Vec<std::ffi::OsString>> {
    let w = words(&a.exec);
    let many = !w.iter().any(|x| x.replace("%%", "").contains("%f") || x.replace("%%", "").contains("%u"));
    let sets: Vec<&[PathBuf]> = if many { vec![files] } else { files.chunks(1).collect() };
    sets.iter()
        .map(|files| {
            let mut out: Vec<std::ffi::OsString> = Vec::new();
            let mut put = false;
            for x in &w {
                match x.as_str() {
                    "%f" | "%u" | "%F" | "%U" => {
                        put = true;
                        out.extend(files.iter().map(|f| f.clone().into_os_string()));
                    }
                    "%i" if !a.icon.is_empty() => out.extend(["--icon".into(), a.icon.clone().into()]),
                    "%c" => out.push(a.name.clone().into()),
                    "%k" => out.push(a.file.clone().into_os_string()),
                    "%i" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
                    // Algunos lo llevan dentro de otra cosa: `--file=%f`.
                    x if !x.contains("%%") && ["%f", "%u"].iter().any(|c| x.contains(c)) => {
                        put = true;
                        let (pre, post) = x.split_once("%f").or_else(|| x.split_once("%u")).unwrap();
                        let mut s = std::ffi::OsString::from(pre);
                        s.push(files.first().map_or(Path::new(""), PathBuf::as_path));
                        s.push(post);
                        out.push(s);
                    }
                    x => out.push(x.replace("%%", "%").into()),
                }
            }
            if !put {
                out.extend(files.iter().map(|f| f.clone().into_os_string()));
            }
            out
        })
        .collect()
}

fn spawn(v: &[std::ffi::OsString], dir: Option<&Path>) -> Result<(), String> {
    let (cmd, args) = v.split_first().ok_or("no se sabe qué programa es")?;
    let mut c = Command::new(cmd);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    if let Some(d) = dir.filter(|d| d.is_dir()) {
        c.current_dir(d);
    }
    let mut c = c.spawn().map_err(|e| format!("{}: {}", cmd.to_string_lossy(), if e.kind() == std::io::ErrorKind::NotFound { "no está instalado".into() } else if e.kind() == std::io::ErrorKind::PermissionDenied { "no tiene permiso para ejecutarse, o el disco en el que está no lo deja".into() } else if e.raw_os_error() == Some(8) { "no es un programa para este equipo".into() } else { e.to_string() }))?;
    std::thread::spawn(move || c.wait());
    Ok(())
}

pub fn launch(a: &Program, files: &[PathBuf]) -> Result<(), String> {
    for mut v in orders(a, files) {
        let dir = files.first().and_then(|f| f.parent());
        if a.terminal {
            let (t, how) = console().ok_or("no se encuentra ninguna terminal")?;
            v.splice(0..0, std::iter::once(t.into_os_string()).chain(how.run.iter().map(Into::into)));
        }
        spawn(&v, dir)?;
    }
    Ok(())
}

/// Lo que se puede ejecutar, y no solo abrir.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Runs {
    /// Un programa, y si tiene permiso para ejecutarse.
    Program(bool),
    /// Un guion con permiso.
    Script,
    /// Un acceso directo a un programa.
    Entry,
}

/// Si ese archivo es algo que se ejecuta. En una particion de Windows todos los archivos tienen permiso, asi que no basta con mirarlo.
pub fn runs(p: &Path) -> Option<Runs> {
    use std::os::unix::fs::PermissionsExt;
    let m = fs::metadata(p).ok().filter(|m| m.is_file())?;
    let on = m.permissions().mode() & 0o111 != 0;
    let name = p.file_name()?.to_string_lossy().to_lowercase();
    if name.ends_with(".desktop") {
        return fs::read_to_string(p).ok().and_then(|t| desktop(&t, &name, p)).map(|_| Runs::Entry);
    }
    let mut b = [0; 18];
    fs::File::open(p).and_then(|mut f| f.read(&mut b)).ok()?;
    // Programas y programas que se pueden cargar en cualquier sitio, que es lo que son tambien las bibliotecas.
    let library = name.ends_with(".so") || name.contains(".so.");
    if b.starts_with(b"\x7fELF") && matches!(u16::from_le_bytes([b[16], b[17]]), 2 | 3) && !library {
        return Some(Runs::Program(on));
    }
    (on && (b.starts_with(b"#!") || name.ends_with(".sh"))).then_some(Runs::Script)
}

fn shebang(p: &Path) -> bool {
    let mut b = [0; 2];
    fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b == b"#!"
}

/// Le da permiso de ejecucion a su dueño.
pub fn allow(p: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mut m = fs::metadata(p).map_err(|e| e.to_string())?.permissions();
    m.set_mode(m.mode() | 0o100);
    fs::set_permissions(p, m).map_err(|e| e.to_string())
}

/// Ejecuta un archivo desde su carpeta. En una terminal, que se queda abierta al terminar para poder leer lo que haya dicho.
pub fn run(p: &Path, console_too: bool) -> Result<(), String> {
    if runs(p) == Some(Runs::Entry) {
        let a = fs::read_to_string(p).ok().and_then(|t| desktop(&t, "", p)).ok_or("no se entiende el acceso directo")?;
        let mut v = orders(&a, &[]).into_iter().next().ok_or("no dice qué programa es")?;
        if a.terminal {
            let (t, how) = console().ok_or("no se encuentra ninguna terminal")?;
            v.splice(0..0, std::iter::once(t.into_os_string()).chain(how.run.iter().map(Into::into)));
        }
        return spawn(&v, Some(&home()));
    }
    let dir = p.parent();
    // Un guion que no dice con que se ejecuta es del interprete normal.
    let bare = runs(p) == Some(Runs::Script) && !shebang(p);
    if !console_too {
        return if bare { spawn(&["sh".into(), p.into()], dir) } else { spawn(&[p.into()], dir) };
    }
    let (t, how) = console().ok_or("no se encuentra ninguna terminal")?;
    let mut v = vec![t.into_os_string()];
    v.extend(how.run.iter().map(Into::into));
    let wait = r#"$0 "$1"; r=$?; printf '\n[Ha terminado con el código %s. Pulsa Intro para cerrar]' "$r"; read -r _"#;
    v.extend(["sh".into(), "-c".into(), wait.into(), if bare { "sh" } else { "env" }.into(), p.into()]);
    spawn(&v, dir)
}

/// Abre con su programa un archivo que KDE se niega a abrir porque ademas se puede ejecutar.
pub fn read(p: &Path) -> Result<(), String> {
    let a = programs(p).into_iter().next().ok_or("no hay ningún programa para abrirlo")?;
    launch(&a, &[p.into()])
}

/// Como se le pide a cada terminal que empiece en una carpeta, y que ejecute algo.
struct How {
    name: &'static str,
    dir: &'static [&'static str],
    run: &'static [&'static str],
}
const TERMINALS: [How; 16] = [
    How { name: "konsole", dir: &["--workdir"], run: &["-e"] },
    How { name: "gnome-terminal", dir: &["--working-directory"], run: &["--"] },
    How { name: "ptyxis", dir: &["--new-window", "-d"], run: &["--"] },
    How { name: "kgx", dir: &["--working-directory"], run: &["--"] },
    How { name: "xfce4-terminal", dir: &["--working-directory"], run: &["-x"] },
    How { name: "tilix", dir: &["-w"], run: &["-e"] },
    How { name: "terminator", dir: &["--working-directory"], run: &["-x"] },
    How { name: "wezterm", dir: &["start", "--cwd"], run: &["start", "--"] },
    How { name: "ghostty", dir: &[], run: &["-e"] },
    How { name: "alacritty", dir: &["--working-directory"], run: &["-e"] },
    How { name: "kitty", dir: &["--directory"], run: &[] },
    How { name: "foot", dir: &["-D"], run: &[] },
    How { name: "qterminal", dir: &["-w"], run: &["-e"] },
    How { name: "yakuake", dir: &[], run: &[] },
    How { name: "x-terminal-emulator", dir: &[], run: &["-e"] },
    How { name: "xterm", dir: &[], run: &["-e"] },
];

/// La que tenga puesta KDE, la de `$TERMINAL` o, si no, la primera que haya, empezando por la de este escritorio.
fn console() -> Option<(PathBuf, &'static How)> {
    let kde = conf_dirs().iter().find_map(|d| {
        let t = fs::read_to_string(d.join("kdeglobals")).ok()?;
        let v = section(&t, "General").find(|x| x.0 == "TerminalApplication").map(|x| x.1.to_string());
        v
    });
    let how = |p: &Path| TERMINALS.iter().find(|h| p.file_name().is_some_and(|n| n == h.name)).unwrap_or(&TERMINALS[TERMINALS.len() - 1]);
    let set = |s: Option<String>| s.and_then(|s| which(words(&s).first()?)).map(|p| (p.clone(), how(&p)));
    let kde_now = var("XDG_CURRENT_DESKTOP").is_some_and(|d| d.contains("KDE"));
    let gnome = var("XDG_CURRENT_DESKTOP").is_some_and(|d| d.contains("GNOME"));
    let first = |n: &str| if gnome { !matches!(n, "gnome-terminal" | "ptyxis" | "kgx") } else { n != "konsole" };
    let mut all: Vec<&How> = TERMINALS.iter().filter(|h| h.name != "yakuake").collect();
    all.sort_by_key(|h| first(h.name));
    set(kde.filter(|_| kde_now)).or_else(|| set(var("TERMINAL"))).or_else(|| all.into_iter().find_map(|h| Some((which(h.name)?, h))))
}

/// Abre una terminal en esa carpeta.
pub fn terminal(dir: &Path) -> Result<(), String> {
    let (t, how) = console().ok_or("no se encuentra ninguna terminal")?;
    let mut v = vec![t.into_os_string()];
    v.extend(how.dir.iter().map(Into::into));
    if let (Some(last), true) = (how.dir.last(), !how.dir.is_empty()) {
        // Unas quieren la carpeta aparte y otras, pegada con un igual.
        if matches!(how.name, "gnome-terminal" | "kgx" | "xfce4-terminal" | "terminator") {
            v.pop();
            let mut s = std::ffi::OsString::from(last);
            s.push("=");
            s.push(std::ffi::OsStr::from_bytes(dir.as_os_str().as_bytes()));
            v.push(s);
        } else {
            v.push(dir.into());
        }
    }
    spawn(&v, Some(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tipos() {
        let g = "# x\n50:application/gzip:*.gz\n50:application/x-compressed-tar:*.tar.gz\n50:text/x-c++src:*.C:cs\n50:text/x-csrc:*.c:cs\n50:text/x-makefile:makefile\n50:image/jpeg:*.jpg\n10:application/x-otro:*.jpg\n";
        let t = |n: &str| by_name(g, n).join(" ");
        assert_eq!([t("a.tar.GZ"), t("b.gz"), t("m.c"), t("m.C"), t("Makefile"), t("f.JPG"), t("nada")], ["application/x-compressed-tar", "application/gzip", "text/x-csrc", "text/x-c++src", "text/x-makefile", "image/jpeg", ""]);
        assert_eq!(related(vec!["text/markdown".into()], "text/x-markdown text/markdown\n", "text/markdown text/plain\ntext/plain application/octet-stream\n"), ["text/markdown", "text/x-markdown", "text/plain"]);
    }

    #[test]
    fn lo_que_se_ejecuta() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("runs-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let mut elf = b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x03\0>\0".to_vec();
        let is = |n: &str, b: &[u8], mode: u32| {
            fs::write(d.join(n), b).unwrap();
            fs::set_permissions(d.join(n), fs::Permissions::from_mode(mode)).unwrap();
            runs(&d.join(n))
        };
        assert_eq!(is("prog", &elf, 0o755), Some(Runs::Program(true)));
        assert_eq!(is("prog2", &elf, 0o644), Some(Runs::Program(false)));
        assert_eq!(is("libx.so.6", &elf, 0o755), None);
        elf[16] = 1;
        assert_eq!(is("objeto.o", &elf, 0o755), None);
        assert_eq!(is("guion", b"#!/bin/sh\necho $PWD > salida\n", 0o755), Some(Runs::Script));
        assert_eq!(is("guion.txt", b"#!/bin/sh\n", 0o644), None);
        assert_eq!(is("texto de una particion de Windows.txt", b"hola", 0o777), None);
        assert_eq!(is("vacio", b"", 0o755), None);
        assert_eq!(is("a.desktop", b"[Desktop Entry]\nName=A\nExec=true\n", 0o644), Some(Runs::Entry));
        run(&d.join("guion"), false).unwrap();
        for _ in 0..100 {
            if fs::read_to_string(d.join("salida")).is_ok_and(|s| s.trim_end() == d.canonicalize().unwrap().to_str().unwrap()) {
                fs::remove_dir_all(&d).unwrap();
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("no se ha ejecutado en su carpeta");
    }

    #[test]
    fn el_predeterminado_delante_y_los_quitados_fuera() {
        let l = "[Default Applications]\nimage/png=gwenview.desktop;\n[Added Associations]\nimage/png=gimp.desktop;krita.desktop;\n[Removed Associations]\nimage/png=firefox.desktop;\n".to_string();
        let c = "[MIME Cache]\nimage/png=krita.desktop;firefox.desktop;gwenview.desktop;okular.desktop;\n".to_string();
        assert_eq!(pick(&["image/png".into()], &[l], &[c]), ["gwenview.desktop", "gimp.desktop", "krita.desktop", "okular.desktop"]);
    }

    #[test]
    fn ordenes() {
        let a = |exec: &str| Program { id: "x".into(), name: "Mi programa".into(), icon: "ico".into(), exec: exec.into(), terminal: false, file: "/x.desktop".into(), hidden: false };
        let f = [PathBuf::from("/a b"), PathBuf::from("/c")];
        let o = |e: &str| orders(&a(e), &f).iter().map(|v| v.iter().map(|s| s.to_string_lossy().into_owned()).collect::<Vec<_>>().join("|")).collect::<Vec<_>>();
        assert_eq!(o("kate -b %U"), ["kate|-b|/a b|/c"]);
        assert_eq!(o("\"/opt/x y/z\" %i -caption %c %f"), ["/opt/x y/z|--icon|ico|-caption|Mi programa|/a b", "/opt/x y/z|--icon|ico|-caption|Mi programa|/c"]);
        assert_eq!(o("ver --file=%f 100%%"), ["ver|--file=/a b|100%", "ver|--file=/c|100%"]);
        assert_eq!(o("suelto"), ["suelto|/a b|/c"]);
    }
}
