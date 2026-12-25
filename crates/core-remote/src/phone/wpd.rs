//! Los moviles en Windows: los lleva el sistema (WPD, el mismo que usa el Explorador), que reparte entre los programas que los miran a la vez.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek};
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Once;
use std::time::SystemTime;

use windows::core::{w, Interface, GUID, HRESULT, HSTRING, PWSTR};
use windows::Win32::Devices::PortableDevices::*;
use windows::Win32::Foundation::{GENERIC_READ, PROPERTYKEY};
use windows::Win32::Storage::FileSystem::SECURITY_IMPERSONATION;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{CoCreateInstance, CoIncrementMTAUsage, CoTaskMemAlloc, CoTaskMemFree, IStream, CLSCTX_INPROC_SERVER, STGC_DEFAULT, STGM_READ};
use windows::Win32::System::Variant::{VT_DATE, VT_ERROR, VT_LPWSTR};

use super::{clean_name, locked, Go, Phone};
use crate::{Item, Sink};

#[cfg(any(test, feature = "pega"))]
mod pega;

/// Lo que ha contestado Windows.
#[derive(Debug)]
struct Said(HRESULT, String);
impl std::fmt::Display for Said {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}
impl std::error::Error for Said {}

/// El codigo de Windows, si es uno de los de siempre.
fn code(h: HRESULT) -> Option<u32> {
    (h.0 as u32 >> 16 == 0x8007).then_some(h.0 as u32 & 0xFFFF)
}

/// Se ha soltado, o el sistema lo ha abierto de nuevo: lo que se sabia ya no vale.
fn cut(h: HRESULT) -> bool {
    // Sin conectar, no listo, orden rara, fallo general, sin aparato, sin servicio, manejador malo.
    matches!(code(h), Some(6 | 21 | 22 | 31 | 433 | 1117 | 1167 | 1722 | 1726)) || h.0 as u32 == 0x802A_0002
}

fn told(e: windows::core::Error) -> io::Error {
    use io::ErrorKind as K;
    let h = e.code();
    let (kind, text) = match code(h) {
        Some(2 | 3 | 1168) => return K::NotFound.into(),
        Some(5) => (K::PermissionDenied, "el teléfono no lo permite".into()),
        Some(32 | 170) => (K::ResourceBusy, "otro programa está usando el teléfono".into()),
        Some(39 | 112) => (K::StorageFull, "no cabe en el teléfono".into()),
        Some(1223) => (K::Interrupted, "el teléfono ha cortado la copia".into()),
        _ if cut(h) => (K::NotConnected, "el teléfono no contesta".into()),
        _ => (K::Other, format!("el teléfono ha contestado: {} (0x{:08X})", e.message(), h.0)),
    };
    io::Error::new(kind, Said(h, text))
}

pub fn lost(e: &io::Error) -> bool {
    e.get_ref().and_then(|e| e.downcast_ref::<Said>()).is_some_and(|s| cut(s.0))
}
/// El mismo fallo, a mitad de una copia: repetirla desde el principio daria dos veces lo mismo.
fn halfway(e: io::Error) -> io::Error {
    if lost(&e) { io::Error::new(e.kind(), "se ha perdido la conexión con el teléfono") } else { e }
}
fn no(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, format!("el teléfono {what}"))
}

/// Los objetos de Windows se crean aqui, desde el hilo que sea.
fn make<T: Interface>(id: &GUID) -> io::Result<T> {
    static COM: Once = Once::new();
    // SAFETY: vale para todos los hilos, hasta el final del programa.
    COM.call_once(|| drop(unsafe { CoIncrementMTAUsage() }));
    // SAFETY: llamada normal.
    unsafe { CoCreateInstance(id, None, CLSCTX_INPROC_SERVER) }.map_err(|e| io::Error::new(io::ErrorKind::Unsupported, format!("Windows no tiene lo necesario para teléfonos. En las ediciones N hay que instalar el «Paquete de características multimedia» ({:08X})", e.code().0)))
}

/// Un texto que da Windows, y se le devuelve la memoria.
fn take(s: PWSTR) -> String {
    if s.is_null() {
        return String::new();
    }
    // SAFETY: acaba en cero, y es nuestro.
    unsafe {
        let t = String::from_utf16_lossy(s.as_wide());
        CoTaskMemFree(Some(s.0 as _));
        t
    }
}

fn wide(s: &str) -> PWSTR {
    let v: Vec<u16> = s.encode_utf16().chain([0]).collect();
    // SAFETY: el hueco es del tamaño de lo que se copia.
    unsafe {
        let p = CoTaskMemAlloc(v.len() * 2).cast::<u16>();
        assert!(!p.is_null());
        p.copy_from_nonoverlapping(v.as_ptr(), v.len());
        PWSTR(p)
    }
}

fn text_value(s: &str) -> PROPVARIANT {
    // Al soltarlo, libera el texto.
    PROPVARIANT { Anonymous: PROPVARIANT_0 { Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 { vt: VT_LPWSTR, wReserved1: 0, wReserved2: 0, wReserved3: 0, Anonymous: PROPVARIANT_0_0_0 { pwszVal: wide(s) } }) } }
}

/// La fecha viene en dias desde el 30 de diciembre de 1899, en la hora de aqui.
fn date(v: &PROPVARIANT) -> Option<SystemTime> {
    // SAFETY: se lee el campo que dice el tipo.
    let days = unsafe { (v.Anonymous.Anonymous.vt == VT_DATE).then(|| v.Anonymous.Anonymous.Anonymous.date)? };
    day(days)
}
fn day(days: f64) -> Option<SystemTime> {
    use chrono::{Local, NaiveDate, TimeDelta, TimeZone};
    // Antes de 1970 es que no la sabe.
    if !(25_570.0..100_000.0).contains(&days) {
        return None;
    }
    let t = NaiveDate::from_ymd_opt(1899, 12, 30)?.and_hms_opt(0, 0, 0)? + TimeDelta::seconds((days * 86_400.0).round() as i64);
    Local.from_local_datetime(&t).earliest().map(Into::into)
}

fn manager_text(m: &IPortableDeviceManager, id: PWSTR) -> String {
    for name in [IPortableDeviceManager::GetDeviceFriendlyName::<PWSTR>, IPortableDeviceManager::GetDeviceDescription::<PWSTR>] {
        let mut b = [0u16; 260];
        let mut n = b.len() as u32;
        // SAFETY: el hueco es del tamaño que se dice.
        if unsafe { name(m, id, PWSTR(b.as_mut_ptr()), &mut n) }.is_ok() {
            let t = String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]);
            if !t.trim().is_empty() {
                return t;
            }
        }
    }
    String::new()
}

/// Las memorias USB tambien salen entre los aparatos, pero ya tienen su letra.
fn is_disk(id: &str) -> bool {
    id.to_ascii_lowercase().contains("wpdbusenum")
}

pub fn plugged() -> Vec<Phone> {
    #[cfg(any(test, feature = "pega"))]
    if let Some(v) = pega::plugged() {
        return v;
    }
    let Ok(m) = make::<IPortableDeviceManager>(&PortableDeviceManager) else { return Vec::new() };
    let mut ids = Vec::new();
    // SAFETY: primero se pregunta cuantos hay, y se pasa un hueco para esos.
    unsafe {
        let _ = m.RefreshDeviceList();
        let mut n = 0;
        if m.GetDevices(std::ptr::null_mut(), &mut n).is_ok() && n > 0 {
            ids = vec![PWSTR::null(); n as usize];
            if m.GetDevices(ids.as_mut_ptr(), &mut n).is_err() {
                return Vec::new();
            }
            ids.truncate(n as usize);
        }
    }
    let v = ids.into_iter().filter(|p| !p.is_null()).map(|p| (manager_text(&m, p), take(p))).filter(|x| !is_disk(&x.1)).collect();
    named(v)
}

/// Dos con el mismo nombre se distinguen con un numero, siempre el mismo.
fn named(mut v: Vec<(String, String)>) -> Vec<Phone> {
    v.sort_by(|a, b| a.1.cmp(&b.1));
    let mut out: Vec<Phone> = Vec::new();
    for (name, id) in v {
        let name = clean_name(&name);
        let n = out.iter().filter(|p| p.label == name).count();
        out.push(Phone { host: if n == 0 { name.clone() } else { format!("{name} {}", n + 1) }, id, label: name, free: 0, total: 0 });
    }
    out
}

struct Open {
    host: String,
    id: String,
    label: String,
    device: Option<IPortableDevice>,
    content: IPortableDeviceContent,
    props: IPortableDeviceProperties,
    data: IPortableDeviceResources,
    /// El nombre de cada memoria y su numero.
    stores: Vec<(String, String)>,
    /// De cada carpeta ya leida, `memoria/ruta`, el numero de lo que tiene.
    kids: HashMap<String, HashMap<String, String>>,
}
impl Drop for Open {
    fn drop(&mut self) {
        if let Some(d) = &self.device {
            // SAFETY: se deja de usar aqui.
            let _ = unsafe { d.Close() };
        }
    }
}

pub struct Link {
    open: Option<Open>,
    /// Lo que se pregunta de cada archivo.
    keys: IPortableDeviceKeyCollection,
}
// SAFETY: son objetos que Windows deja usar desde cualquier hilo, y aqui los usa uno cada vez.
unsafe impl Send for Link {}

fn keys(v: &[&PROPERTYKEY]) -> io::Result<IPortableDeviceKeyCollection> {
    let k: IPortableDeviceKeyCollection = make(&PortableDeviceKeyCollection)?;
    for x in v {
        // SAFETY: llamada normal.
        unsafe { k.Add(*x) }.map_err(told)?;
    }
    Ok(k)
}

fn get_text(v: &IPortableDeviceValues, k: &PROPERTYKEY) -> Option<String> {
    // SAFETY: llamada normal; el texto pasa a ser nuestro.
    unsafe { v.GetStringValue(k) }.ok().map(take).filter(|t| !t.is_empty())
}

impl Open {
    fn values(&self, id: &str, k: &IPortableDeviceKeyCollection) -> io::Result<IPortableDeviceValues> {
        // SAFETY: llamada normal.
        unsafe { self.props.GetValues(&HSTRING::from(id), k) }.map_err(told)
    }
    /// Los numeros de lo que hay dentro.
    fn inside(&self, id: &str, go: &mut Go) -> io::Result<Vec<String>> {
        let mut out = Vec::new();
        // SAFETY: el hueco es del tamaño que se dice, y cada texto se libera al leerlo.
        unsafe {
            let e = self.content.EnumObjects(0, &HSTRING::from(id), None).map_err(told)?;
            loop {
                let (mut b, mut n) = ([PWSTR::null(); 64], 0);
                let r = e.Next(&mut b, &mut n);
                out.extend(b[..(n as usize).min(64)].iter().map(|p| take(*p)));
                r.ok().map_err(told)?;
                // S_FALSE: eran los ultimos.
                if r.0 != 0 || n == 0 {
                    return Ok(out);
                }
                go()?;
            }
        }
    }
    fn find_stores(&mut self, go: &mut Go) -> io::Result<()> {
        let k = keys(&[&WPD_FUNCTIONAL_OBJECT_CATEGORY, &WPD_OBJECT_NAME, &WPD_STORAGE_DESCRIPTION])?;
        // SAFETY: lo da Windows, acabado en cero.
        let top = unsafe { WPD_DEVICE_OBJECT_ID.to_string() }.unwrap_or_default();
        for id in self.inside(&top, go)? {
            let v = self.values(&id, &k)?;
            // SAFETY: llamada normal.
            if unsafe { v.GetGuidValue(&WPD_FUNCTIONAL_OBJECT_CATEGORY) }.ok() != Some(WPD_FUNCTIONAL_CATEGORY_STORAGE) {
                continue;
            }
            let name = get_text(&v, &WPD_OBJECT_NAME).or_else(|| get_text(&v, &WPD_STORAGE_DESCRIPTION)).unwrap_or_else(|| "Memoria".into());
            let name = clean_name(&name);
            let n = self.stores.iter().filter(|x| x.0 == name || x.0.starts_with(&format!("{name} "))).count();
            self.stores.push((if n == 0 { name } else { format!("{name} {}", n + 1) }, id));
        }
        Ok(())
    }
}

/// `/a/b` en `/a` y `b`.
fn cut_name(p: &str) -> (&str, &str) {
    p.rsplit_once('/').unwrap_or(("", p))
}

impl Link {
    pub fn new() -> io::Result<Self> {
        Ok(Self { open: None, keys: keys(&[&WPD_OBJECT_ORIGINAL_FILE_NAME, &WPD_OBJECT_NAME, &WPD_OBJECT_CONTENT_TYPE, &WPD_OBJECT_SIZE, &WPD_OBJECT_DATE_MODIFIED])? })
    }
    pub fn id(&self) -> &str {
        self.open.as_ref().map_or("", |o| &o.id)
    }
    pub fn host(&self) -> &str {
        self.open.as_ref().map_or("", |o| &o.host)
    }
    pub fn stores(&self) -> Vec<String> {
        self.open.iter().flat_map(|o| &o.stores).map(|s| s.0.clone()).collect()
    }

    /// Bloqueado, el movil se deja abrir, pero no enseña ninguna memoria.
    pub fn open(&mut self, p: &Phone, go: &mut Go) -> io::Result<()> {
        if self.open.as_ref().is_some_and(|o| o.id == p.id && o.host == p.host) {
            return Ok(());
        }
        self.open = None;
        let (device, content) = reach(p)?;
        // SAFETY: llamadas normales.
        let (props, data) = unsafe { (content.Properties().map_err(told)?, content.Transfer().map_err(told)?) };
        let mut o = Open { host: p.host.clone(), id: p.id.clone(), label: p.label.clone(), device, content, props, data, stores: Vec::new(), kids: HashMap::new() };
        o.find_stores(go)?;
        if o.stores.is_empty() {
            return Err(locked());
        }
        self.open = Some(o);
        Ok(())
    }
    fn on(&self) -> io::Result<&Open> {
        self.open.as_ref().ok_or_else(locked)
    }

    pub fn about(&mut self, _: &mut Go) -> io::Result<(String, u64, u64)> {
        let k = keys(&[&WPD_STORAGE_FREE_SPACE_IN_BYTES, &WPD_STORAGE_CAPACITY])?;
        let o = self.on()?;
        let (mut free, mut total) = (0, 0);
        for (_, id) in &o.stores {
            let v = o.values(id, &k)?;
            // SAFETY: llamadas normales. Quien no lo sabe, no lo dice.
            unsafe {
                free += v.GetUnsignedLargeIntegerValue(&WPD_STORAGE_FREE_SPACE_IN_BYTES).unwrap_or(0);
                total += v.GetUnsignedLargeIntegerValue(&WPD_STORAGE_CAPACITY).unwrap_or(0);
            }
        }
        Ok((o.label.clone(), free, total))
    }

    /// El numero de esa ruta. Baja por las carpetas que aun no conozca.
    fn find(&mut self, store: &str, path: &str, go: &mut Go) -> io::Result<String> {
        let mut id = self.on()?.stores.iter().find(|s| s.0 == store).map(|s| s.1.clone()).ok_or(io::ErrorKind::NotFound)?;
        let mut at = store.to_string();
        for name in path.split('/').filter(|x| !x.is_empty()) {
            if !self.on()?.kids.contains_key(&at) {
                self.read(&at, &id, go, &AtomicUsize::new(0))?;
            }
            let Some(next) = self.on()?.kids.get(&at).and_then(|k| k.get(name)).cloned() else {
                // Puede haber aparecido despues de leerla: la proxima vez se mira de nuevo.
                self.forget(&at);
                return Err(io::ErrorKind::NotFound.into());
            };
            id = next;
            at = format!("{at}/{name}");
        }
        Ok(id)
    }
    fn forget(&mut self, at: &str) {
        if let Some(o) = &mut self.open {
            o.kids.retain(|k, _| k.strip_prefix(at).is_none_or(|r| !r.is_empty() && !r.starts_with('/')));
        }
    }
    fn note(&mut self, store: &str, path: &str, id: Option<String>) {
        let (up, name) = cut_name(path);
        if let Some(k) = self.open.as_mut().and_then(|o| o.kids.get_mut(&format!("{store}{up}"))) {
            match id {
                Some(id) => drop(k.insert(name.into(), id)),
                None => drop(k.remove(name)),
            }
        }
    }
    fn read(&mut self, at: &str, id: &str, go: &mut Go, count: &AtomicUsize) -> io::Result<Vec<Item>> {
        let o = self.on()?;
        let (mut v, mut kids) = (Vec::new(), HashMap::new());
        for id in o.inside(id, go)? {
            go()?;
            let p = match o.values(&id, &self.keys) {
                Ok(p) => p,
                // Lo han borrado mientras se leia.
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let Some(name) = get_text(&p, &WPD_OBJECT_ORIGINAL_FILE_NAME).or_else(|| get_text(&p, &WPD_OBJECT_NAME)).filter(|n| !n.contains(['/', '\\'])) else { continue };
            // SAFETY: llamadas normales.
            let (kind, size, when) = unsafe { (p.GetGuidValue(&WPD_OBJECT_CONTENT_TYPE).unwrap_or_default(), p.GetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE).unwrap_or(0), p.GetValue(&WPD_OBJECT_DATE_MODIFIED).ok()) };
            let dir = kind == WPD_CONTENT_TYPE_FOLDER || kind == WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT;
            v.push(Item { hidden: name.starts_with('.'), name: name.clone(), dir, link: false, size: if dir { 0 } else { size }, modified: when.as_ref().and_then(date) });
            kids.insert(name, id);
            count.store(v.len(), Relaxed);
        }
        if let Some(o) = &mut self.open {
            o.kids.insert(at.into(), kids);
        }
        Ok(v)
    }

    pub fn list(&mut self, store: &str, path: &str, go: &mut Go, count: &AtomicUsize) -> io::Result<Vec<Item>> {
        let id = self.find(store, path, go)?;
        if !path.is_empty() {
            // SAFETY: llamada normal.
            let kind = unsafe { self.on()?.values(&id, &self.keys)?.GetGuidValue(&WPD_OBJECT_CONTENT_TYPE) }.unwrap_or_default();
            if kind != WPD_CONTENT_TYPE_FOLDER && kind != WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT {
                return Err(io::ErrorKind::NotADirectory.into());
            }
        }
        self.read(&format!("{store}{path}"), &id, go, count)
    }

    pub fn get(&mut self, store: &str, path: &str, from: u64, sink: &mut Sink, go: &mut Go) -> (io::Result<()>, Option<Rest>) {
        let id = match self.find(store, path, go) {
            Ok(id) => id,
            Err(e) => return (Err(e), None),
        };
        (self.pull(&id, from, sink, go), None)
    }
    fn pull(&self, id: &str, from: u64, sink: &mut Sink, go: &mut Go) -> io::Result<()> {
        let (mut best, mut s) = (0, None);
        // SAFETY: llamada normal.
        unsafe { self.on()?.data.GetStream(&HSTRING::from(id), &WPD_RESOURCE_DEFAULT, STGM_READ.0, &mut best, &mut s) }.map_err(told)?;
        let s: IStream = s.ok_or_else(|| no("no lo deja leer"))?;
        let mut b = vec![0u8; best.clamp(1 << 16, 1 << 22) as usize];
        let mut at = 0u64;
        let mut all = || -> io::Result<()> {
            loop {
                let mut n = 0u32;
                // SAFETY: el hueco es del tamaño que se dice.
                unsafe { s.Read(b.as_mut_ptr().cast(), b.len() as u32, Some(&mut n)) }.ok().map_err(told)?;
                let n = (n as usize).min(b.len());
                let skip = from.saturating_sub(at).min(n as u64) as usize;
                // Aunque no haya nada, se pregunta si aun lo quieren.
                sink(&b[skip..n])?;
                if n == 0 {
                    return Ok(());
                }
                at += n as u64;
                go()?;
            }
        };
        all().map_err(halfway).inspect_err(|_| stop(&s))
    }
    #[allow(clippy::unused_self)]
    pub fn finish(&mut self, _: &Rest, _: &mut Go) -> io::Result<()> {
        Ok(())
    }

    /// Lo que hay que decir de algo nuevo.
    fn fresh(&self, up: &str, name: &str, kind: &GUID) -> io::Result<IPortableDeviceValues> {
        let v: IPortableDeviceValues = make(&PortableDeviceValues)?;
        let name = HSTRING::from(name);
        // SAFETY: llamadas normales.
        unsafe {
            v.SetStringValue(&WPD_OBJECT_PARENT_ID, &HSTRING::from(up)).map_err(told)?;
            v.SetStringValue(&WPD_OBJECT_ORIGINAL_FILE_NAME, &name).map_err(told)?;
            v.SetStringValue(&WPD_OBJECT_NAME, &name).map_err(told)?;
            v.SetGuidValue(&WPD_OBJECT_CONTENT_TYPE, kind).map_err(told)?;
        }
        Ok(v)
    }

    pub fn put(&mut self, store: &str, path: &str, src: &File, size: u64, tick: &mut dyn FnMut(u64) -> io::Result<()>, go: &mut Go) -> io::Result<()> {
        let (up, name) = cut_name(path);
        let (up, root) = (self.find(store, up, go)?, self.find(store, "", go)?);
        let v = self.fresh(&up, name, &WPD_CONTENT_TYPE_GENERIC_FILE)?;
        let o = self.on()?;
        let (mut best, mut s) = (0, None);
        // SAFETY: llamadas normales.
        unsafe {
            let free = o.values(&root, &keys(&[&WPD_STORAGE_FREE_SPACE_IN_BYTES])?)?.GetUnsignedLargeIntegerValue(&WPD_STORAGE_FREE_SPACE_IN_BYTES);
            if free.is_ok_and(|f| f < size) {
                return Err(io::Error::new(io::ErrorKind::StorageFull, "no cabe en el teléfono"));
            }
            v.SetGuidValue(&WPD_OBJECT_FORMAT, &WPD_OBJECT_FORMAT_UNSPECIFIED).map_err(told)?;
            v.SetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE, size).map_err(told)?;
            o.content.CreateObjectWithPropertiesAndData(&v, &mut s, &mut best, std::ptr::null_mut()).map_err(told)?;
        }
        let s: IStream = s.ok_or_else(|| no("no lo admite"))?;
        let mut src = src;
        let mut b = vec![0u8; best.clamp(1 << 16, 1 << 22) as usize];
        let mut all = || -> io::Result<()> {
            src.rewind()?;
            let mut left = size;
            while left > 0 {
                let want = left.min(b.len() as u64) as usize;
                src.read_exact(&mut b[..want])?;
                let mut done = 0;
                while done < want {
                    let mut n = 0u32;
                    // SAFETY: lo que queda del hueco.
                    unsafe { s.Write(b[done..want].as_ptr().cast(), (want - done) as u32, Some(&mut n)) }.ok().map_err(told)?;
                    if n == 0 {
                        return Err(io::ErrorKind::WriteZero.into());
                    }
                    done += n as usize;
                }
                left -= want as u64;
                tick(want as u64)?;
                go()?;
            }
            // Hasta aqui el movil no la da por buena.
            // SAFETY: llamada normal.
            unsafe { s.Commit(STGC_DEFAULT) }.map_err(told)
        };
        all().map_err(halfway).inspect_err(|_| stop(&s))?;
        // SAFETY: llamadas normales.
        let id = s.cast::<IPortableDeviceDataStream>().and_then(|d| unsafe { d.GetObjectID() }).map(take).ok().filter(|i| !i.is_empty());
        match id {
            Some(id) => self.note(store, path, Some(id)),
            None => self.forget(&format!("{store}{}", cut_name(path).0)),
        }
        Ok(())
    }

    pub fn mkdir(&mut self, store: &str, path: &str, go: &mut Go) -> io::Result<()> {
        // Hay moviles que harian otra con el mismo nombre.
        match self.find(store, path, go) {
            Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let (up, name) = cut_name(path);
        let up = self.find(store, up, go)?;
        let v = self.fresh(&up, name, &WPD_CONTENT_TYPE_FOLDER)?;
        let mut id = PWSTR::null();
        // SAFETY: llamada normal; el numero pasa a ser nuestro.
        unsafe { self.on()?.content.CreateObjectWithPropertiesOnly(&v, &mut id) }.map_err(told)?;
        self.note(store, path, Some(take(id)).filter(|i| !i.is_empty()));
        Ok(())
    }

    pub fn remove(&mut self, store: &str, path: &str, go: &mut Go) -> io::Result<()> {
        let id = self.find(store, path, go)?;
        let v: IPortableDevicePropVariantCollection = make(&PortableDevicePropVariantCollection)?;
        let mut r = None;
        // SAFETY: llamadas normales. Sin recursion: lo de dentro se ha borrado antes.
        unsafe {
            v.Add(&text_value(&id)).map_err(told)?;
            self.on()?.content.Delete(PORTABLE_DEVICE_DELETE_NO_RECURSION.0 as u32, &v, &mut r).map_err(told)?;
        }
        // Que no haya podido con alguno no es un error de la llamada: lo dice aparte.
        if let Some(h) = r.and_then(|r| first_error(&r)) {
            return Err(told(h.into()));
        }
        self.note(store, path, None);
        self.forget(&format!("{store}{path}"));
        Ok(())
    }

    pub fn rename(&mut self, store: &str, path: &str, name: &str, go: &mut Go) -> io::Result<()> {
        let id = self.find(store, path, go)?;
        let mut last = no("no deja cambiarle el nombre");
        // Casi todos cambian el del archivo. Algunos, solo el del objeto.
        for k in [WPD_OBJECT_ORIGINAL_FILE_NAME, WPD_OBJECT_NAME] {
            let v: IPortableDeviceValues = make(&PortableDeviceValues)?;
            // SAFETY: llamadas normales.
            let r = unsafe {
                v.SetStringValue(&k, &HSTRING::from(name)).map_err(told)?;
                self.on()?.props.SetValues(&HSTRING::from(id.as_str()), &v).and_then(|r| r.GetErrorValue(&k).unwrap_or(HRESULT(0)).ok())
            };
            match r.map_err(told) {
                Ok(()) => {
                    self.note(store, path, None);
                    self.note(store, &format!("{}/{name}", cut_name(path).0), Some(id));
                    self.forget(&format!("{store}{path}"));
                    return Ok(());
                }
                Err(e) if lost(&e) || e.kind() == io::ErrorKind::NotFound => return Err(e),
                Err(e) => last = e,
            }
        }
        Err(last)
    }
}

/// Aqui una copia si se puede cortar, y no queda nada pendiente.
pub struct Rest;

fn stop(s: &IStream) {
    if let Ok(d) = s.cast::<IPortableDeviceDataStream>() {
        // SAFETY: llamada normal.
        let _ = unsafe { d.Cancel() };
    }
}

fn first_error(r: &IPortableDevicePropVariantCollection) -> Option<HRESULT> {
    let mut p = PROPVARIANT::default();
    // SAFETY: rellena `p`; se lee el campo que dice el tipo.
    unsafe {
        r.GetAt(0, &raw mut p).ok()?;
        let p = std::ptr::read_volatile(&raw const p.Anonymous.Anonymous.vt).eq(&VT_ERROR).then(|| HRESULT(p.Anonymous.Anonymous.Anonymous.scode))?;
        p.is_err().then_some(p)
    }
}

/// Lo abre, si hace falta solo para leer.
fn reach(p: &Phone) -> io::Result<(Option<IPortableDevice>, IPortableDeviceContent)> {
    #[cfg(any(test, feature = "pega"))]
    if let Some(c) = pega::content() {
        return c.map(|c| (None, c));
    }
    let d: IPortableDevice = make(&PortableDeviceFTM)?;
    let v: IPortableDeviceValues = make(&PortableDeviceValues)?;
    // SAFETY: llamadas normales.
    unsafe {
        v.SetStringValue(&WPD_CLIENT_NAME, w!("DOCFiles")).map_err(told)?;
        v.SetUnsignedIntegerValue(&WPD_CLIENT_MAJOR_VERSION, 1).map_err(told)?;
        v.SetUnsignedIntegerValue(&WPD_CLIENT_MINOR_VERSION, 0).map_err(told)?;
        v.SetUnsignedIntegerValue(&WPD_CLIENT_REVISION, 0).map_err(told)?;
        v.SetUnsignedIntegerValue(&WPD_CLIENT_SECURITY_QUALITY_OF_SERVICE, SECURITY_IMPERSONATION.0).map_err(told)?;
        let id = HSTRING::from(p.id.as_str());
        let mut r = d.Open(&id, &v);
        if r.as_ref().is_err_and(|e| code(e.code()) == Some(5)) {
            v.SetUnsignedIntegerValue(&WPD_CLIENT_DESIRED_ACCESS, GENERIC_READ.0).map_err(told)?;
            r = d.Open(&id, &v);
        }
        r.map_err(told)?;
        let c = d.Content().map_err(told)?;
        Ok((Some(d), c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres() {
        let v = named(vec![("Pixel 7".into(), r"\\?\usb#b".into()), ("Pixel 7".into(), r"\\?\usb#a".into()), ("A/B".into(), "c".into()), (String::new(), "d".into())]);
        assert_eq!(v.iter().map(|p| (p.host.as_str(), p.id.as_str())).collect::<Vec<_>>(), [("Pixel 7", r"\\?\usb#a"), ("Pixel 7 2", r"\\?\usb#b"), ("A-B", "c"), ("Teléfono", "d")]);
        assert!(is_disk(r"\\?\SWD#WPDBUSENUM#_??_USBSTOR#Disk") && !is_disk(r"\\?\usb#vid_04e8&pid_6860#ms_comp_mtp"));
    }

    #[test]
    fn fechas() {
        use chrono::{Local, TimeZone};
        assert_eq!(day(46_381.5), Some(Local.with_ymd_and_hms(2026, 12, 25, 12, 0, 0).unwrap().into()));
        assert_eq!((day(0.0), day(f64::NAN)), (None, None));
    }

    /// Lo de Windows esta y contesta, aunque no haya ninguno enchufado.
    #[test]
    fn de_windows() {
        if let Ok(m) = make::<IPortableDeviceManager>(&PortableDeviceManager) {
            let mut n = 0;
            // SAFETY: solo pregunta cuantos hay.
            unsafe { m.GetDevices(std::ptr::null_mut(), &mut n) }.unwrap();
            println!("aparatos: {n}, sin los discos: {:?}", plugged());
            Link::new().unwrap();
            let e = reach(&Phone { id: r"\\?\usb#vid_0000&pid_0000#nada".into(), ..Phone::default() }).err();
            println!("uno que no hay: {e:?}");
        } else {
            println!("este Windows no trae los aparatos portatiles");
        }
    }
}
