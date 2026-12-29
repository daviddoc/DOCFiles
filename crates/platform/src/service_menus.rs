//! Lo que otros programas añaden al menu de Dolphin, lo de Ark, y los scripts del usuario.

use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{console, data_dirs, home, mimes, section, spawn, var, which, Program};

/// Un elemento de otro programa.
#[derive(Clone, PartialEq, Debug)]
pub struct Service {
    /// Con que se recuerda si se ha quitado.
    pub id: String,
    /// El submenu en el que lo pone su programa. Vacio: directamente en el menu.
    pub group: String,
    pub program: Program,
    /// De que tipos, y de cuales no.
    kinds: Vec<String>,
    except: Vec<String>,
    /// Cuantos archivos admite.
    count: (usize, usize),
}

fn list(s: Option<&str>) -> Vec<String> {
    s.unwrap_or_default().split([';', ',']).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

/// Un nombre en el idioma del sistema.
fn local<'t>(all: &[(&'t str, &'t str)], key: &str) -> Option<&'t str> {
    let lang = var("LC_ALL").or_else(|| var("LC_MESSAGES")).or_else(|| var("LANG")).unwrap_or_default();
    let full = lang.split(['.', '@']).next().unwrap_or("").to_string();
    let short = full.split('_').next().unwrap_or("").to_string();
    let get = |k: String| all.iter().find(|x| x.0 == k).map(|x| x.1);
    get(format!("{key}[{full}]")).or_else(|| get(format!("{key}[{short}]"))).or_else(|| get(key.into()))
}

fn parse(t: &str, file: &Path) -> Vec<Service> {
    let all: Vec<(&str, &str)> = section(t, "Desktop Entry").collect();
    let get = |k: &str| all.iter().find(|x| x.0 == k).map(|x| x.1);
    let gone = |v: Option<&str>| v.is_some_and(|t| which(t).is_none());
    if get("Hidden") == Some("true") || get("NoDisplay") == Some("true") || gone(get("TryExec")) {
        return Vec::new();
    }
    // Los que solo sirven para otra cosa que no sean archivos de aqui.
    let far = list(get("X-KDE-Protocols").or(get("X-KDE-Protocol")));
    if !far.is_empty() && !far.iter().any(|p| p == "file" || p == ":local") {
        return Vec::new();
    }
    let number = |k: &str| get(k).and_then(|n| n.trim().parse::<usize>().ok());
    let exact = list(get("X-KDE-RequiredNumberOfUrls")).iter().filter_map(|n| n.parse().ok()).collect::<Vec<usize>>();
    let count = (exact.iter().min().copied().or(number("X-KDE-MinNumberOfUrls")).unwrap_or(1), exact.iter().max().copied().or(number("X-KDE-MaxNumberOfUrls")).unwrap_or(usize::MAX));
    let mut kinds = list(get("MimeType"));
    kinds.extend(list(get("ServiceTypes").or(get("X-KDE-ServiceTypes"))).into_iter().filter(|k| k.contains('/') && !k.starts_with("KonqPopupMenu") && !k.starts_with("KFileItemAction")));
    let group = local(&all, "X-KDE-Submenu").map_or_else(|| if get("X-KDE-Priority") == Some("TopLevel") { String::new() } else { "Acciones".into() }, String::from);
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    list(get("Actions"))
        .iter()
        .filter(|a| *a != "_SEPARATOR_")
        .filter_map(|a| {
            let one: Vec<(&str, &str)> = section(t, &format!("Desktop Action {a}")).collect();
            let of = |k: &str| one.iter().find(|x| x.0 == k).map(|x| x.1);
            if gone(of("TryExec")) {
                return None;
            }
            let program = Program { id: format!("{stem}:{a}"), name: local(&one, "Name")?.into(), icon: of("Icon").or(get("Icon")).unwrap_or_default().into(), exec: of("Exec")?.into(), terminal: false, file: file.into(), hidden: false };
            Some(Service { id: format!("kde:{stem}:{a}"), group: group.clone(), program, kinds: kinds.clone(), except: list(get("ExcludeServiceTypes").or(get("X-KDE-ExcludeMimeTypes"))), count })
        })
        .collect()
}

/// Todos los instalados. Uno puesto por el usuario tapa al del sistema que se llame igual.
pub fn services() -> Vec<Service> {
    use std::os::unix::fs::PermissionsExt;
    let mut out: Vec<Service> = Vec::new();
    let mut seen: Vec<OsString> = Vec::new();
    for d in data_dirs().iter().flat_map(|d| ["kio/servicemenus", "kservices5/ServiceMenus"].map(|s| d.join(s))) {
        let mut v: Vec<PathBuf> = fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "desktop")).collect();
        v.sort();
        for p in v {
            let name = p.file_name().unwrap_or_default().to_os_string();
            // Como Dolphin: uno de la carpeta personal solo vale si se le ha dado permiso de ejecucion.
            let own = p.starts_with(home()) && !fs::metadata(&p).is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
            if own || seen.contains(&name) {
                continue;
            }
            seen.push(name);
            out.extend(fs::read_to_string(&p).map(|t| parse(&t, &p)).unwrap_or_default());
        }
    }
    out
}

fn fits(kinds: &[String], mimes: &[String]) -> bool {
    let dir = mimes.iter().any(|m| m == "inode/directory");
    kinds.iter().any(|k| match k.as_str() {
        "all/all" | "*/*" | "*" => true,
        "all/allfiles" | "application/octet-stream" => !dir,
        k => match k.strip_suffix("/*") {
            Some(pre) => mimes.iter().any(|m| m.split('/').next() == Some(pre)),
            None => mimes.iter().any(|m| m == k),
        },
    })
}

/// Los tipos de lo elegido, uno por cada extension: no hace falta mirar cien fotos.
fn types(files: &[PathBuf]) -> Vec<Vec<String>> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for f in files {
        let key = (f.is_dir(), f.extension().map(|e| e.to_ascii_lowercase()));
        if key.1.is_none() && !key.0 && out.len() < 40 || !seen.contains(&key) {
            seen.push(key);
            out.push(mimes(f));
        }
    }
    out
}

/// Los que valen para todo lo elegido.
pub fn for_files(files: &[PathBuf]) -> Vec<Service> {
    let all = services();
    if all.is_empty() || files.is_empty() {
        return Vec::new();
    }
    let t = types(files);
    all.into_iter().filter(|s| (s.count.0..=s.count.1).contains(&files.len()) && t.iter().all(|m| fits(&s.kinds, m) && !fits(&s.except, m))).collect()
}

/// Lo de Ark, que en Dolphin no es un menu instalado sino una parte del programa. La extension de cada uno: comprimir o extraer.
pub fn ark(archives: bool) -> Vec<Service> {
    if which("ark").is_none() {
        return Vec::new();
    }
    let one = |id: &str, group: &str, name: &str, icon: &str, exec: &str| Service {
        id: id.into(),
        group: group.into(),
        program: Program { id: id.into(), name: name.into(), icon: icon.into(), exec: exec.into(), terminal: false, file: PathBuf::new(), hidden: false },
        kinds: Vec::new(),
        except: Vec::new(),
        count: (1, usize::MAX),
    };
    let mut v = Vec::new();
    if archives {
        v.push(one("ark_extraer", "Extraer con Ark", "Aquí", "archive-extract", "ark --batch --autodestination %F"));
        v.push(one("ark_extraer", "Extraer con Ark", "Aquí, en su propia carpeta", "archive-extract", "ark --batch --autodestination --autosubfolder %F"));
        v.push(one("ark_extraer", "Extraer con Ark", "Elegir dónde…", "archive-extract", "ark --batch --autodestination --dialog %F"));
    }
    v.push(one("ark_comprimir", "Comprimir con Ark", "En un ZIP, aquí", "archive-insert", "ark --add --changetofirstpath --autofilename zip %F"));
    v.push(one("ark_comprimir", "Comprimir con Ark", "En un TAR.GZ, aquí", "archive-insert", "ark --add --changetofirstpath --autofilename tar.gz %F"));
    v.push(one("ark_comprimir", "Comprimir con Ark", "Con otras opciones…", "archive-insert", "ark --add --changetofirstpath --dialog %F"));
    v
}

/// La orden de un menu, como la entiende KDE: la lee el interprete, con sus dos clases de comillas. Los nombres de los archivos van en
/// variables: puestos tal cual, uno como «$(algo)» se ejecutaria.
fn order(a: &Program, n: usize) -> String {
    #[derive(PartialEq, Clone, Copy)]
    enum Q {
        No,
        One,
        Two,
    }
    // Lo que va entre comillas, ¿es a su vez una orden para otro interprete?
    let inner = |out: &str| {
        let mut w = out.split_whitespace().rev();
        w.next().is_some_and(|x| x.starts_with('-') && x.ends_with('c')) && w.take(2).any(|x| ["sh", "bash", "dash", "zsh"].contains(&x.rsplit('/').next().unwrap_or("")))
    };
    let t: Vec<char> = a.exec.replace("\\\\", "\\").chars().collect();
    let (mut out, mut q, mut shell, mut iq, mut deep, mut put, mut i) = (String::new(), Q::No, false, Q::No, 0usize, false, 0);
    while i < t.len() {
        let c = t[i];
        let next = t.get(i + 1).copied().unwrap_or(' ');
        i += 1;
        match c {
            '%' => {
                i += 1;
                let vars: Vec<String> = match next {
                    '%' => {
                        out.push('%');
                        continue;
                    }
                    'f' | 'u' | 'F' | 'U' => {
                        put = true;
                        (1..=n).map(|k| format!("$DOCFILES_{k}")).collect()
                    }
                    'c' => vec!["$DOCFILES_NOMBRE".into()],
                    'k' => vec!["$DOCFILES_MENU".into()],
                    'i' if !a.icon.is_empty() => {
                        out.push_str("--icon ");
                        vec!["$DOCFILES_ICONO".into()]
                    }
                    _ => continue,
                };
                let (pre, sep, post) = match (q, shell && deep == 0, iq) {
                    (Q::No, ..) => ("\"", "\" \"", "\""),
                    (Q::Two, _, _) if deep > 0 => ("\"", "\" \"", "\""),
                    (Q::One, true, Q::Two) => ("", "\" \"", ""),
                    (Q::One, true, _) => ("\"", "\" \"", "\""),
                    (Q::One, false, _) => ("'\"", "\"' '\"", "\"'"),
                    (Q::Two, false, _) => ("", " ", ""),
                    (Q::Two, true, Q::No) => ("\\\"\\", "\\\" \\\"\\", "\\\""),
                    (Q::Two, true, Q::One) => ("'\\\"\\", "\\\"' '\\\"\\", "\\\"'"),
                    (Q::Two, true, Q::Two) => ("\\", "\\\" \\\"\\", ""),
                };
                out += &format!("{pre}{}{post}", vars.join(sep));
                continue;
            }
            '\'' if q == Q::No => (shell, iq, q) = (inner(&out), Q::No, Q::One),
            '"' if q == Q::No => (shell, iq, deep, q) = (inner(&out), Q::No, 0, Q::Two),
            '\'' if q == Q::One => q = Q::No,
            '"' if q == Q::One && iq != Q::One => iq = if iq == Q::Two { Q::No } else { Q::Two },
            '"' if q == Q::Two && deep == 0 => q = Q::No,
            '\'' if q == Q::Two && deep == 0 && iq != Q::Two => iq = if iq == Q::One { Q::No } else { Q::One },
            '$' if q == Q::Two && next == '(' => deep += 1,
            ')' if deep > 0 => deep -= 1,
            '\\' if q != Q::One && i < t.len() => {
                if q == Q::Two && next == '"' && iq != Q::One {
                    iq = if iq == Q::Two { Q::No } else { Q::Two };
                }
                out.push(c);
                out.push(next);
                i += 1;
                continue;
            }
            _ => {}
        }
        out.push(c);
    }
    if !put {
        (1..=n).for_each(|k| out += &format!(" \"$DOCFILES_{k}\""));
    }
    out
}

/// Hace lo de un menu de otro programa. Si solo admite un archivo, una vez por cada uno.
pub fn launch(a: &Program, files: &[PathBuf]) -> Result<(), String> {
    let e = a.exec.replace("%%", "");
    let one = e.contains("%f") || e.contains("%u");
    let sets: Vec<&[PathBuf]> = if one { files.chunks(1).collect() } else { vec![files] };
    for files in sets {
        let mut c = Command::new("sh");
        c.arg("-c").arg(order(a, files.len())).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        c.env("DOCFILES_NOMBRE", &a.name).env("DOCFILES_MENU", &a.file).env("DOCFILES_ICONO", &a.icon);
        c.envs(files.iter().enumerate().map(|(i, f)| (format!("DOCFILES_{}", i + 1), f)));
        if let Some(d) = files.first().and_then(|f| f.parent()) {
            c.current_dir(d);
        }
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        let mut c = crate::scope::spawn(&mut c, &a.name).map_err(|e| e.to_string())?;
        std::thread::spawn(move || c.wait());
    }
    Ok(())
}

/// Un script del usuario: lo que hay que ejecutar y con que.
pub struct Script<'a> {
    pub line: &'a str,
    pub files: &'a [PathBuf],
    pub dir: &'a Path,
    /// La carpeta del otro panel.
    pub other: &'a Path,
    pub console: bool,
}

/// La orden, con las señas cambiadas por variables del interprete: asi un nombre con espacios o comillas no la rompe.
fn shell(line: &str) -> String {
    let line = line.trim();
    if Path::new(line).is_file() {
        // Solo la ruta de un archivo, quiza con espacios.
        let q = format!("'{}'", line.replace('\'', r"'\''"));
        let how = if which(line).is_some() { "" } else if line.ends_with(".py") { "python3 " } else { "bash " };
        return format!("{how}{q} \"$@\"");
    }
    let marks = [("%F", "$@"), ("%f", "$1"), ("%d", "$DOCFILES_CARPETA"), ("%o", "$DOCFILES_OTRO")];
    let (mut out, mut rest, mut any) = (String::new(), line, false);
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("%%") {
            out.push('%');
            rest = r;
            continue;
        }
        // Con comillas alrededor o sin ellas, es lo mismo.
        let quoted = marks.iter().find_map(|(m, v)| ["\"", "'"].iter().find_map(|q| rest.strip_prefix(q)?.strip_prefix(m)?.strip_prefix(q)).map(|r| (*v, r)));
        if let Some((v, r)) = quoted.or_else(|| marks.iter().find_map(|(m, v)| Some((*v, rest.strip_prefix(m)?)))) {
            // Dentro de unas comillas dobles ya abiertas no hacen falta otras.
            let open = out.matches('"').count() % 2 == 1;
            out += &if open { v.to_string() } else { format!("\"{v}\"") };
            (rest, any) = (r, true);
            continue;
        }
        let c = rest.chars().next().unwrap();
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    if any { out } else { out + " \"$@\"" }
}

/// Lo ejecuta en la carpeta. `done`: al terminar, con lo que haya dicho si ha ido mal.
pub fn run(s: &Script, done: impl FnOnce(Result<(), String>) + Send + 'static) -> Result<(), String> {
    let line = shell(s.line);
    let args = |c: &mut Command| {
        c.arg("docfiles").args(s.files).env("DOCFILES_CARPETA", s.dir).env("DOCFILES_OTRO", s.other).stdin(Stdio::null()).current_dir(s.dir);
        std::os::unix::process::CommandExt::process_group(c, 0);
    };
    if s.console {
        let (t, how) = console().ok_or("no se encuentra ninguna terminal")?;
        let wait = format!("{line}\nr=$?; printf '\\n[Ha terminado con el código %s. Pulsa Intro para cerrar]' \"$r\"; read -r _");
        // Algunas terminales no pasan las variables a lo que ejecutan: van dentro de la orden.
        let mut v = vec![t.into_os_string()];
        v.extend(how.run.iter().map(Into::into));
        let var = |k: &str, p: &Path| {
            let mut o = OsString::from(k);
            o.push(p);
            o
        };
        v.extend(["env".into(), var("DOCFILES_CARPETA=", s.dir), var("DOCFILES_OTRO=", s.other), "bash".into(), "-c".into(), wait.into(), "docfiles".into()]);
        v.extend(s.files.iter().map(|f| f.clone().into_os_string()));
        return spawn(&v, Some(s.dir), "");
    }
    let mut c = Command::new("bash");
    c.arg("-c").arg(line);
    args(&mut c);
    let mut c = crate::scope::spawn(c.stdout(Stdio::null()).stderr(Stdio::piped()), "script").map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let mut said = Vec::new();
        if let Some(e) = c.stderr.take() {
            let _ = e.take(64 << 10).read_to_end(&mut said);
        }
        let r = c.wait();
        done(match r {
            Ok(r) if r.success() => Ok(()),
            Ok(r) => {
                let t = String::from_utf8_lossy(&said);
                let last = t.lines().rev().map(str::trim).find(|l| !l.is_empty()).map(|l| l.chars().take(200).collect::<String>());
                Err(last.unwrap_or_else(|| r.code().map_or("lo han parado".into(), |c| format!("ha terminado con el código {c}"))))
            }
            Err(e) => Err(e.to_string()),
        });
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_de_dolphin() {
        let t = "[Desktop Entry]\nType=Service\nMimeType=image/*;application/pdf;\nActions=uno;_SEPARATOR_;dos;tres;\nX-KDE-Submenu=Convert\nX-KDE-Submenu[es]=Convertir\nX-KDE-MinNumberOfUrls=2\n[Desktop Action uno]\nName=One\nIcon=x\nExec=true %F\n[Desktop Action dos]\nName=Two\nExec=true\nTryExec=no-existe-esto\n[Desktop Action tres]\nName=Three\nExec=true %u\n";
        let v = parse(t, Path::new("/x/mio.desktop"));
        assert_eq!(v.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["kde:mio:uno", "kde:mio:tres"]);
        assert!(v[0].group.starts_with("Convert"));
        assert_eq!((v[0].count, v[0].program.name.as_str()), ((2, usize::MAX), "One"));
        let m = |s: &str| vec![s.to_string()];
        assert!(fits(&v[0].kinds, &m("image/png")) && fits(&v[0].kinds, &m("application/pdf")) && !fits(&v[0].kinds, &m("text/plain")));
        assert!(fits(&m("all/allfiles"), &m("text/plain")) && !fits(&m("all/allfiles"), &m("inode/directory")) && fits(&m("all/all"), &m("inode/directory")));
        assert!(parse("[Desktop Entry]\nX-KDE-Protocol=trash\nActions=a;\n[Desktop Action a]\nName=A\nExec=true\n", Path::new("/a.desktop")).is_empty());
    }

    #[test]
    fn la_orden_de_un_script() {
        assert_eq!(shell("convertir %F"), "convertir \"$@\"");
        assert_eq!(shell("a \"%f\" '%d' 100%%"), "a \"$1\" \"$DOCFILES_CARPETA\" 100%");
        assert_eq!(shell("a \"%d/salida\" %f"), "a \"$DOCFILES_CARPETA/salida\" \"$1\"");
        assert_eq!(shell("suelto -x"), "suelto -x \"$@\"");
    }

    /// Con nombres raros y todas las formas de poner comillas que se ven por ahi.
    #[test]
    fn las_ordenes_de_los_menus() {
        let d = std::env::temp_dir().join(format!("menus {}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let files = [d.join("uno 'raro\".txt"), d.join("$(dos) `x`.txt")];
        let (a, b) = (files[0].to_str().unwrap(), files[1].to_str().unwrap());
        for (exec, many) in [
            ("printf '%%s\\n' %F", true),
            ("printf '%%s\\n'", true),
            ("sh -c 'for f in \"$@\"; do echo \"$f\"; done' x %F", true),
            ("sh -c 'printf \"%%s\\n\" %F'", true),
            ("sh -c 'printf \"%%s\\n\" \"%F\"'", true),
            ("bash -c \"printf '%%s\\n' %F\"", true),
            ("bash -c \"printf '%%s\\n' \\\"%F\\\"\"", true),
            ("bash -c 'printf \"%%s\\n\" \"%f\"'", false),
            ("bash -c \"printf '%%s\\n' '%f'\"", false),
            ("printf '%%s\\n' \"%f\"", false),
            ("printf '%%s\\n' '%f'", false),
            ("printf '%%s\\n' \"$(printf '%%s' %f)\"", false),
        ] {
            let p = Program { id: String::new(), name: "x".into(), icon: String::new(), exec: exec.into(), terminal: false, file: PathBuf::new(), hidden: false };
            let line = order(&p, if many { 2 } else { 1 });
            let o = Command::new("sh").arg("-c").arg(&line).env("DOCFILES_1", a).env("DOCFILES_2", b).output().unwrap();
            let want = if many { format!("{a}\n{b}\n") } else { format!("{a}\n") };
            assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{exec} -> {line}");
        }
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn scripts() {
        let d = std::env::temp_dir().join(format!("script propio {}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let files = [d.join("uno 'raro\".txt"), d.join("$(dos).txt")];
        let go = |line: &str| {
            let (tx, rx) = std::sync::mpsc::channel();
            run(&Script { line, files: &files, dir: &d, other: Path::new("/tmp"), console: false }, move |r| drop(tx.send(r))).unwrap();
            rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap()
        };
        go("printf '%%s\\n' %F %o > lista; echo \"%d\" >> lista").unwrap();
        let want = format!("{}\n{}\n/tmp\n{}\n", files[0].display(), files[1].display(), d.display());
        assert_eq!(fs::read_to_string(d.join("lista")).unwrap(), want);
        // La ruta de un archivo con espacios, sin permiso de ejecucion.
        fs::write(d.join("mi guion.sh"), "echo \"$#\" > cuantos\n").unwrap();
        go(d.join("mi guion.sh").to_str().unwrap()).unwrap();
        assert_eq!(fs::read_to_string(d.join("cuantos")).unwrap(), "2\n");
        assert_eq!(go("echo %F > /dev/null; echo malo >&2; false"), Err("malo".into()));
        assert_eq!(go("exit 3 #"), Err("ha terminado con el código 3".into()));
        fs::remove_dir_all(d).unwrap();
    }
}
