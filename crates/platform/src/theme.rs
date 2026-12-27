//! Los iconos del escritorio: que tema esta puesto, y que archivo le toca a cada cosa. Aqui solo se busca; dibujarlos es cosa de otro.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

struct Dir {
    path: PathBuf,
    size: u32,
    scale: u32,
    min: u32,
    max: u32,
}

/// Un tema o uno de los que hereda.
struct Part {
    dirs: Vec<Dir>,
}

pub struct Theme {
    parts: Vec<Part>,
    /// De la extension al tipo: `mkv` a `video/x-matroska`.
    kinds: HashMap<String, String>,
    icons: HashMap<String, String>,
    generic: HashMap<String, String>,
}

/// El valor de una clave de un archivo con secciones.
pub(crate) fn value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut on = false;
    text.lines().map(str::trim).find_map(|l| {
        if l.starts_with('[') {
            on = l.trim_matches(['[', ']']) == section;
            return None;
        }
        let (k, v) = l.split_once('=').filter(|_| on)?;
        (k.trim() == key).then(|| v.trim().to_string())
    })
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}
fn config() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or(home().map(|h| h.join(".config")))
}
fn data() -> Vec<PathBuf> {
    let own = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or(home().map(|h| h.join(".local/share")));
    let all = std::env::var("XDG_DATA_DIRS").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    own.into_iter().chain(all.split(':').map(PathBuf::from)).collect()
}

/// El tema que ha elegido el usuario en KDE o, si no, en los programas de GTK.
fn chosen() -> Option<String> {
    let c = config()?;
    let read = |p: PathBuf, s: &str, k: &str| value(&std::fs::read_to_string(p).ok()?, s, k).filter(|v| !v.is_empty());
    read(c.join("kdeglobals"), "Icons", "Theme")
        .or_else(|| read(c.join("kdedefaults/kdeglobals"), "Icons", "Theme"))
        .or_else(|| read(c.join("gtk-4.0/settings.ini"), "Settings", "gtk-icon-theme-name"))
        .or_else(|| read(c.join("gtk-3.0/settings.ini"), "Settings", "gtk-icon-theme-name"))
        .or_else(|| read("/etc/xdg/kdeglobals".into(), "Icons", "Theme"))
}

/// El color que KDE pone a los iconos que se dejan, como las carpetas: el de lo elegido. Breeze lo llama `Highlight` y, en las versiones nuevas, `Accent`;
/// para KDE son el mismo, y no el del borde de lo enfocado.
pub fn color() -> Option<[u8; 3]> {
    let c = config()?;
    let all: Vec<String> = [c.join("kdeglobals"), c.join("kdedefaults/kdeglobals"), "/etc/xdg/kdeglobals".into()].iter().filter_map(|f| std::fs::read_to_string(f).ok()).collect();
    paint(&all)
}

fn paint(all: &[String]) -> Option<[u8; 3]> {
    let get = |s: &str, k: &str| all.iter().find_map(|t| rgb(&value(t, s, k)?));
    get("Colors:Selection", "BackgroundNormal").or_else(|| get("General", "AccentColor"))
}

/// `61,174,233` o `#3daee9`.
fn rgb(s: &str) -> Option<[u8; 3]> {
    if let Some(h) = s.strip_prefix('#').filter(|h| h.is_ascii() && h.len() >= 6) {
        // Con ocho cifras, las dos primeras son la transparencia.
        let h = &h[h.len() - 6..];
        let n = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        return Some([n(0)?, n(2)?, n(4)?]);
    }
    let v: Vec<u8> = s.split(',').take(3).map_while(|x| x.trim().parse().ok()).collect();
    v.try_into().ok()
}

fn bases() -> Vec<PathBuf> {
    home().map(|h| h.join(".icons")).into_iter().chain(data().iter().map(|d| d.join("icons"))).collect()
}

/// Los temas instalados: como se llama su carpeta y como se llaman ellos. Los de cursores no valen.
pub fn installed() -> Vec<(String, String)> {
    themes(&bases())
}

fn themes(bases: &[PathBuf]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for e in bases.iter().filter_map(|b| std::fs::read_dir(b).ok()).flatten().flatten() {
        let id = e.file_name().to_string_lossy().into_owned();
        let Ok(t) = std::fs::read_to_string(e.path().join("index.theme")) else { continue };
        let get = |k| value(&t, "Icon Theme", k).filter(|v| !v.is_empty());
        if id == "hicolor" || get("Directories").is_none() || get("Hidden").as_deref() == Some("true") || out.iter().any(|o| o.0 == id) {
            continue;
        }
        let name = get("Name").unwrap_or_else(|| id.clone());
        out.push((id, name));
    }
    // Dos con el mismo nombre se distinguen por su carpeta.
    let twins: Vec<bool> = out.iter().map(|a| out.iter().filter(|b| b.1 == a.1).count() > 1).collect();
    out.iter_mut().zip(twins).filter(|x| x.1).for_each(|(o, _)| o.1 = format!("{} ({})", o.1, o.0));
    out.sort_by_key(|o| o.1.to_lowercase());
    out
}

impl Theme {
    /// `own`: el que se ha elegido en DOCFiles, en vez del que tenga el escritorio.
    pub fn load(own: Option<&str>) -> Self {
        let data = data();
        Self::from(&bases(), &data.iter().map(|d| d.join("mime")).collect::<Vec<_>>(), own.map(String::from).or_else(chosen).as_deref())
    }

    fn from(bases: &[PathBuf], mimes: &[PathBuf], name: Option<&str>) -> Self {
        // El elegido, los que hereda, y los de KDE y el comun por si acaso.
        let mut todo: std::collections::VecDeque<String> = name.map(String::from).into_iter().collect();
        let mut seen: Vec<String> = Vec::new();
        let mut parts = Vec::new();
        let mut more = vec!["hicolor", "Adwaita", "breeze", "breeze-dark"];
        while let Some(n) = todo.pop_front().or_else(|| more.pop().map(String::from)) {
            if seen.contains(&n) || n.contains('/') || seen.len() > 20 {
                continue;
            }
            let Some(index) = bases.iter().find_map(|b| std::fs::read_to_string(b.join(&n).join("index.theme")).ok()) else { continue };
            todo.extend(value(&index, "Icon Theme", "Inherits").unwrap_or_default().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && s != "hicolor"));
            parts.push(Part { dirs: dirs(&index, bases, &n) });
            seen.push(n);
        }
        let mut t = Self { parts, kinds: HashMap::new(), icons: HashMap::new(), generic: HashMap::new() };
        // Las primeras carpetas mandan: son las del usuario.
        for m in mimes {
            for l in std::fs::read_to_string(m.join("globs2")).unwrap_or_default().lines() {
                // De mas a menos importantes: la primera se queda.
                let mut f = l.splitn(4, ':');
                let (Some(_), Some(kind), Some(glob)) = (f.next(), f.next(), f.next()) else { continue };
                if let Some(ext) = glob.strip_prefix("*.").filter(|e| !e.contains(['*', '[', '?'])) {
                    t.kinds.entry(ext.to_lowercase()).or_insert_with(|| kind.into());
                }
            }
            for (f, to) in [("icons", &mut t.icons), ("generic-icons", &mut t.generic)] {
                for l in std::fs::read_to_string(m.join(f)).unwrap_or_default().lines() {
                    if let Some((k, v)) = l.split_once(':') {
                        to.entry(k.into()).or_insert_with(|| v.into());
                    }
                }
            }
        }
        t
    }

    /// Como se puede llamar el icono de un archivo con esa extension, de mejor a peor.
    pub fn names(&self, ext: &str) -> Vec<String> {
        let mut v = Vec::new();
        if let Some(k) = self.kinds.get(ext) {
            v.extend(self.icons.get(k).cloned());
            v.push(k.replace('/', "-"));
            v.extend(self.generic.get(k).cloned());
            let major = k.split('/').next().unwrap_or("");
            if major != "application" {
                v.push(format!("{major}-x-generic"));
            }
        }
        v.extend(["unknown".into(), "text-x-generic".into()]);
        v
    }

    /// El mejor archivo para dibujarlo a `size` puntos con `scale` pixeles por punto.
    pub fn find(&self, names: &[String], size: u32, scale: u32) -> Option<PathBuf> {
        self.parts.iter().find_map(|p| {
            names.iter().filter(|n| !n.is_empty() && !n.contains('/')).find_map(|n| {
                let far = |d: &Dir| {
                    let off = if size < d.min { d.min - size } else { size.saturating_sub(d.max) };
                    // A igual distancia, mejor reducir que agrandar.
                    (off, d.scale.abs_diff(scale), d.size < size, d.size.abs_diff(size))
                };
                let mut v: Vec<&Dir> = p.dirs.iter().collect();
                v.sort_by_key(|d| far(d));
                v.into_iter().find_map(|d| ["svg", "png"].iter().map(|e| d.path.join(format!("{n}.{e}"))).find(|f| f.is_file()))
            })
        })
    }
}

fn dirs(index: &str, bases: &[PathBuf], theme: &str) -> Vec<Dir> {
    let list = |k| value(index, "Icon Theme", k).unwrap_or_default();
    // De una vez: buscar cada seccion por separado seria recorrer el archivo cientos de veces.
    let mut at: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    let mut now = "";
    for l in index.lines().map(str::trim) {
        if let Some(s) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            now = s;
        } else if let Some((k, v)) = l.split_once('=') {
            at.entry(now).or_default().insert(k.trim(), v.trim());
        }
    }
    let mut out = Vec::new();
    for d in format!("{},{}", list("Directories"), list("ScaledDirectories")).split(',').map(str::trim).filter(|d| !d.is_empty() && !d.contains("..")) {
        let Some(s) = at.get(d) else { continue };
        let n = |k: &str| s.get(k).and_then(|v| v.parse::<u32>().ok());
        let Some(size) = n("Size") else { continue };
        let (min, max) = match s.get("Type").copied() {
            Some("Fixed") => (size, size),
            Some("Scalable") => (n("MinSize").unwrap_or(size), n("MaxSize").unwrap_or(size)),
            _ => (size.saturating_sub(n("Threshold").unwrap_or(2)), size + n("Threshold").unwrap_or(2)),
        };
        out.extend(bases.iter().map(|b| b.join(theme).join(d)).filter(|p| p.is_dir()).map(|path| Dir { path, size, scale: n("Scale").unwrap_or(1).max(1), min, max }));
    }
    out
}

/// Un lugar guardado en Dolphin.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub name: String,
    pub href: String,
    pub icon: String,
}

pub fn dolphin_file() -> Option<PathBuf> {
    data().into_iter().next().map(|d| d.join("user-places.xbel")).filter(|f| f.is_file())
}

/// Los lugares de Dolphin, en su orden y sin los que alli estan ocultos.
pub fn dolphin(text: &str) -> Vec<Saved> {
    // El archivo lo escribe siempre KDE, y lleva a veces una declaracion de tipo que un lector prudente rechaza.
    let o = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let Ok(d) = roxmltree::Document::parse_with_options(text, o) else { return Vec::new() };
    d.descendants()
        .filter(|n| n.has_tag_name("bookmark") && n.attribute("href").is_some())
        .filter(|n| !n.descendants().any(|x| x.tag_name().name() == "IsHidden" && x.text().is_some_and(|t| t.trim() == "true")))
        .map(|n| Saved {
            name: n.children().find(|c| c.has_tag_name("title")).and_then(|t| t.text()).unwrap_or_default().into(),
            href: n.attribute("href").unwrap_or_default().into(),
            icon: n.descendants().find(|x| x.tag_name().name() == "icon").and_then(|x| x.attribute("name")).unwrap_or_default().into(),
        })
        .collect()
}

/// El icono con que el escritorio distingue algunas carpetas del usuario.
pub fn special(p: &Path) -> Option<&'static str> {
    let home = home()?;
    if p == home {
        return Some("user-home");
    }
    let dirs = std::fs::read_to_string(config()?.join("user-dirs.dirs")).unwrap_or_default();
    [("DESKTOP", "user-desktop"), ("DOCUMENTS", "folder-documents"), ("DOWNLOAD", "folder-download"), ("PICTURES", "folder-pictures"), ("MUSIC", "folder-music"), ("VIDEOS", "folder-videos"), ("TEMPLATES", "folder-templates"), ("PUBLICSHARE", "folder-publicshare")].into_iter().find_map(|(k, icon)| {
        let k = format!("XDG_{k}_DIR=");
        let v = dirs.lines().find_map(|l| l.trim().strip_prefix(&k))?.trim_matches('"');
        let d = v.strip_prefix("$HOME").map_or_else(|| PathBuf::from(v), |r| home.join(r.trim_start_matches('/')));
        (d == p && d != home).then_some(icon)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busca_en_el_tema_y_en_los_que_hereda() {
        let d = std::env::temp_dir().join(format!("tema-{}", std::process::id()));
        let put = |p: &str, t: &str| {
            std::fs::create_dir_all(d.join(p).parent().unwrap()).unwrap();
            std::fs::write(d.join(p), t).unwrap();
        };
        let part = |n: &str, s: u32, more: &str| format!("[{n}]\nSize={s}\n{more}\n");
        put("icons/mio/index.theme", &format!("[Icon Theme]\nName=x\nInherits=padre,hicolor\nDirectories=p/16,p/48\nScaledDirectories=p/16@2x\n{}{}{}", part("p/16", 16, "Type=Fixed"), part("p/48", 48, "Type=Scalable\nMinSize=48\nMaxSize=256"), part("p/16@2x", 16, "Type=Fixed\nScale=2")));
        put("icons/padre/index.theme", &format!("[Icon Theme]\nDirectories=m\n{}", part("m", 22, "")));
        for f in ["mio/p/16/folder.svg", "mio/p/48/folder.svg", "mio/p/16@2x/folder.svg", "mio/p/48/video-x-generic.png", "padre/m/video-x-matroska.svg", "padre/m/texto.svg"] {
            put(&format!("icons/{f}"), "x");
        }
        put("mime/globs2", "# nada\n60:video/x-matroska:*.mkv\n50:otra/cosa:*.mkv\n50:application/x-compressed-tar:*.tar.gz\n10:raro/x:[a-z]*\n");
        put("mime/generic-icons", "application/x-compressed-tar:package-x-generic\n");
        let t = Theme::from(&[d.join("icons")], &[d.join("mime")], Some("mio"));
        let find = |n: &[&str], s, k| t.find(&n.iter().map(|n| n.to_string()).collect::<Vec<_>>(), s, k).map(|p| p.strip_prefix(d.join("icons")).unwrap().display().to_string());
        assert_eq!(find(&["folder"], 16, 1).as_deref(), Some("mio/p/16/folder.svg"));
        assert_eq!(find(&["folder"], 16, 2).as_deref(), Some("mio/p/16@2x/folder.svg"));
        assert_eq!(find(&["folder"], 22, 1).as_deref(), Some("mio/p/16/folder.svg"));
        assert_eq!(find(&["folder"], 128, 1).as_deref(), Some("mio/p/48/folder.svg"));
        assert_eq!(find(&["texto"], 48, 1).as_deref(), Some("padre/m/texto.svg"));
        assert_eq!(find(&["nada", "../folder"], 48, 1), None);
        assert_eq!(t.names("mkv")[..2], ["video-x-matroska", "video-x-generic"]);
        assert_eq!(t.names("tar.gz")[1], "package-x-generic");
        assert_eq!(t.names("zzz")[0], "unknown");
        put("icons/raton/index.theme", "[Icon Theme]\nName=Cursores\n");
        assert_eq!(themes(&[d.join("icons")]), [("padre".to_string(), "padre".to_string()), ("mio".into(), "x".into())]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn colores_de_kde() {
        let t = |s: &str| paint(&[s.to_string()]);
        // KritaDarker: el borde de lo enfocado es gris, y las carpetas no.
        assert_eq!(t("[Colors:Selection]\nBackgroundNormal=83,114,142\nDecorationFocus=160,160,160\n[Colors:View]\nDecorationFocus=160,160,160\n"), Some([83, 114, 142]));
        assert_eq!(t("[General]\nAccentColor=1,2,3\n"), Some([1, 2, 3]));
        assert_eq!(t("[General]\nAccentColor=1,2\n"), None);
        assert_eq!(rgb("#ff102030"), Some([16, 32, 48]));
        assert_eq!(rgb("#ñandúx"), None);
    }

    #[test]
    fn lugares_de_dolphin() {
        let x = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE xbel>
<xbel xmlns:bookmark="http://www.freedesktop.org/standards/desktop-bookmarks" xmlns:kdepriv="http://www.kde.org/kdepriv" dbusName="kfilePlaces">
 <info><metadata owner="http://www.kde.org"><kde_places_version>4</kde_places_version></metadata></info>
 <bookmark href="file:///home/ana/A%C3%B1o"><title>│█│ Año &amp; más</title><info><metadata owner="http://freedesktop.org"><bookmark:icon name="folder-red"/></metadata><metadata owner="http://www.kde.org"><ID>1/0</ID></metadata></info></bookmark>
 <bookmark href="smb://nas/Cine"><title>CINE</title><info><metadata owner="http://freedesktop.org"><bookmark:icon name="folder-remote"/></metadata><metadata owner="http://www.kde.org"><IsHidden>false</IsHidden></metadata></info></bookmark>
 <bookmark href="trash:/"><title>Trash</title><info><metadata owner="http://www.kde.org"><IsHidden>true</IsHidden><isSystemItem>true</isSystemItem></metadata></info></bookmark>
 <separator/>
</xbel>"#;
        let v = dolphin(x);
        assert_eq!(v.len(), 2, "{v:?}");
        assert_eq!(v[0], Saved { name: "│█│ Año & más".into(), href: "file:///home/ana/A%C3%B1o".into(), icon: "folder-red".into() });
        assert_eq!(v[1].icon, "folder-remote");
        assert!(dolphin("roto <").is_empty());
    }
}
