//! Un telefono de mentira para las pruebas: contesta con las mismas interfaces que Windows, con lo que hay en la carpeta de `DOCFILES_USB`.
//! Cada carpeta suya es una memoria. En `.orden`: `bloqueado`, `suelto` o `lento`.
//!
//! Es quisquilloso adrede: un archivo no existe hasta darlo por bueno, tiene que medir lo que se dijo, y no admite dos con el mismo nombre.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use windows::core::{implement, Error, IUnknownImpl, OutRef, Ref, Result, GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Devices::PortableDevices::*;
use windows::Win32::Foundation::{E_NOTIMPL, PROPERTYKEY, S_FALSE, S_OK};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE, STATFLAG, STATSTG, STGC, STREAM_SEEK};
use windows::Win32::System::Variant::{VT_DATE, VT_ERROR, VT_LPWSTR};

use super::super::Phone;
use super::{make, wide};

fn gone() -> Error {
    HRESULT(0x8007_0002_u32 as i32).into()
}
fn broken() -> Error {
    HRESULT(0x8007_001F_u32 as i32).into()
}
fn denied() -> Error {
    HRESULT(0x8007_0005_u32 as i32).into()
}

/// Que hay en cada numero. Al cambiar de nombre, el numero sigue.
static IDS: Mutex<BTreeMap<u32, PathBuf>> = Mutex::new(BTreeMap::new());

fn root() -> Option<PathBuf> {
    std::env::var_os("DOCFILES_USB").map(PathBuf::from)
}
fn order(what: &str) -> bool {
    root().and_then(|r| fs::read_to_string(r.join(".orden")).ok()).is_some_and(|s| s.contains(what))
}
fn slow(d: Duration) {
    if order("lento") {
        std::thread::sleep(d);
    }
}

pub fn plugged() -> Option<Vec<Phone>> {
    root()?;
    Some(if order("suelto") { Vec::new() } else { super::named(vec![("Galaxy de David".into(), r"\\?\usb#vid_04e8&pid_6860#pega".into())]) })
}
pub fn content() -> Option<io::Result<IPortableDeviceContent>> {
    root().map(|_| Ok(Content.into()))
}

fn id_of(p: &Path) -> String {
    let mut g = IDS.lock().unwrap();
    let n = g.iter().find(|x| x.1 == p).map(|x| *x.0).unwrap_or_else(|| {
        let n = g.keys().last().map_or(1, |n| n + 1);
        g.insert(n, p.into());
        n
    });
    format!("o{n:X}")
}
fn at(id: &PCWSTR) -> Result<PathBuf> {
    if order("suelto") {
        return Err(broken());
    }
    // SAFETY: lo dan acabado en cero.
    let id = unsafe { id.to_string() }.map_err(|_| gone())?;
    let n = id.strip_prefix('o').and_then(|n| u32::from_str_radix(n, 16).ok()).ok_or(gone())?;
    IDS.lock().unwrap().get(&n).filter(|p| p.exists()).cloned().ok_or(gone())
}
fn string(v: &IPortableDeviceValues, k: &PROPERTYKEY) -> Result<String> {
    // SAFETY: llamada normal.
    unsafe { v.GetStringValue(k) }.map(super::take)
}
/// Donde va algo nuevo, y como se llama.
fn place(v: &IPortableDeviceValues) -> Result<PathBuf> {
    let up = windows::core::HSTRING::from(string(v, &WPD_OBJECT_PARENT_ID)?);
    let up = at(&PCWSTR(up.as_ptr()))?;
    let p = up.join(string(v, &WPD_OBJECT_ORIGINAL_FILE_NAME)?);
    if p.exists() || !up.is_dir() || up == root().unwrap() { Err(denied()) } else { Ok(p) }
}

#[implement(IPortableDeviceContent)]
struct Content;
impl IPortableDeviceContent_Impl for Content_Impl {
    fn EnumObjects(&self, _: u32, parent: &PCWSTR, _: Ref<IPortableDeviceValues>) -> Result<IEnumPortableDeviceObjectIDs> {
        // SAFETY: lo dan acabado en cero.
        let top = unsafe { parent.to_string() }.unwrap() == "DEVICE";
        let mut v = Vec::new();
        if top {
            // Ademas de las memorias hay otras cosas.
            v.push("raro".into());
        }
        if !(top && order("bloqueado")) {
            let d = if top { root().unwrap() } else { at(parent)? };
            for e in fs::read_dir(d).map_err(|_| gone())?.flatten().filter(|e| !top || e.path().is_dir()) {
                v.push(id_of(&e.path()));
            }
        }
        Ok(Ids(Mutex::new(v)).into())
    }
    fn Properties(&self) -> Result<IPortableDeviceProperties> {
        Ok(Props.into())
    }
    fn Transfer(&self) -> Result<IPortableDeviceResources> {
        Ok(Data.into())
    }
    fn CreateObjectWithPropertiesOnly(&self, v: Ref<IPortableDeviceValues>, id: *mut PWSTR) -> Result<()> {
        let v = v.ok()?;
        let p = place(v)?;
        // SAFETY: llamada normal, y el hueco es de quien llama.
        unsafe {
            assert_eq!(v.GetGuidValue(&WPD_OBJECT_CONTENT_TYPE)?, WPD_CONTENT_TYPE_FOLDER);
            fs::create_dir(&p).map_err(|_| broken())?;
            *id = wide(&id_of(&p));
        }
        Ok(())
    }
    fn CreateObjectWithPropertiesAndData(&self, v: Ref<IPortableDeviceValues>, out: OutRef<IStream>, best: *mut u32, _: *mut PWSTR) -> Result<()> {
        let v = v.ok()?;
        let p = place(v)?;
        // SAFETY: llamada normal, y el hueco es de quien llama.
        let size = unsafe {
            *best = 100_000;
            v.GetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE)?
        };
        let s: IPortableDeviceDataStream = Stream(Mutex::new(Way::In { to: p, size, got: Vec::new() })).into();
        out.write(Some(s.into()))
    }
    fn Delete(&self, how: u32, v: Ref<IPortableDevicePropVariantCollection>, out: OutRef<IPortableDevicePropVariantCollection>) -> Result<()> {
        assert_eq!(how, 0);
        let v = v.ok()?;
        let mut p = PROPVARIANT::default();
        // SAFETY: rellena `p`, y se lee el campo que dice el tipo.
        let r = unsafe {
            v.GetAt(0, &raw mut p)?;
            assert_eq!(p.Anonymous.Anonymous.vt, VT_LPWSTR);
            at(&PCWSTR(p.Anonymous.Anonymous.Anonymous.pwszVal.0)).and_then(|p| if p.is_dir() { fs::remove_dir(p) } else { fs::remove_file(p) }.map_err(|_| denied()))
        };
        let c: IPortableDevicePropVariantCollection = make(&PortableDevicePropVariantCollection).unwrap();
        let scode = r.err().map_or(0, |e| e.code().0);
        let v = PROPVARIANT { Anonymous: PROPVARIANT_0 { Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 { vt: VT_ERROR, wReserved1: 0, wReserved2: 0, wReserved3: 0, Anonymous: PROPVARIANT_0_0_0 { scode } }) } };
        // SAFETY: llamada normal.
        unsafe { c.Add(&v)? };
        out.write(Some(c))
    }
    fn GetObjectIDsFromPersistentUniqueIDs(&self, _: Ref<IPortableDevicePropVariantCollection>) -> Result<IPortableDevicePropVariantCollection> {
        Err(E_NOTIMPL.into())
    }
    fn Cancel(&self) -> Result<()> {
        Ok(())
    }
    fn Move(&self, _: Ref<IPortableDevicePropVariantCollection>, _: &PCWSTR, _: OutRef<IPortableDevicePropVariantCollection>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Copy(&self, _: Ref<IPortableDevicePropVariantCollection>, _: &PCWSTR, _: OutRef<IPortableDevicePropVariantCollection>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

#[implement(IEnumPortableDeviceObjectIDs)]
struct Ids(Mutex<Vec<String>>);
impl IEnumPortableDeviceObjectIDs_Impl for Ids_Impl {
    fn Next(&self, n: u32, out: *mut PWSTR, got: *mut u32) -> HRESULT {
        let mut v = self.this_ids().lock().unwrap();
        let k = v.len().min(n as usize);
        for (i, id) in v.drain(..k).enumerate() {
            // SAFETY: hay hueco para `n`.
            unsafe { *out.add(i) = wide(&id) };
        }
        // SAFETY: el hueco es de quien llama.
        unsafe { *got = k as u32 };
        if k < n as usize { S_FALSE } else { S_OK }
    }
    fn Skip(&self, _: u32) -> HRESULT {
        E_NOTIMPL
    }
    fn Reset(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Clone(&self) -> Result<IEnumPortableDeviceObjectIDs> {
        Err(E_NOTIMPL.into())
    }
    fn Cancel(&self) -> Result<()> {
        Ok(())
    }
}
impl Ids_Impl {
    fn this_ids(&self) -> &Mutex<Vec<String>> {
        &self.get_impl().0
    }
}

#[implement(IPortableDeviceProperties)]
struct Props;
impl IPortableDeviceProperties_Impl for Props_Impl {
    fn GetSupportedProperties(&self, _: &PCWSTR) -> Result<IPortableDeviceKeyCollection> {
        Err(E_NOTIMPL.into())
    }
    fn GetPropertyAttributes(&self, _: &PCWSTR, _: *const PROPERTYKEY) -> Result<IPortableDeviceValues> {
        Err(E_NOTIMPL.into())
    }
    fn GetValues(&self, id: &PCWSTR, _: Ref<IPortableDeviceKeyCollection>) -> Result<IPortableDeviceValues> {
        slow(Duration::from_millis(3));
        let v: IPortableDeviceValues = make(&PortableDeviceValues).unwrap();
        // SAFETY: llamadas normales.
        unsafe {
            if id.to_string().unwrap() == "raro" {
                v.SetGuidValue(&WPD_FUNCTIONAL_OBJECT_CATEGORY, &GUID::from_u128(7))?;
                return Ok(v);
            }
            let p = at(id)?;
            let m = fs::metadata(&p).map_err(|_| gone())?;
            let name = windows::core::HSTRING::from(p.file_name().unwrap());
            v.SetStringValue(&WPD_OBJECT_NAME, &name)?;
            if p.parent() == root().as_deref() {
                v.SetGuidValue(&WPD_FUNCTIONAL_OBJECT_CATEGORY, &WPD_FUNCTIONAL_CATEGORY_STORAGE)?;
                v.SetGuidValue(&WPD_OBJECT_CONTENT_TYPE, &WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT)?;
                v.SetUnsignedLargeIntegerValue(&WPD_STORAGE_CAPACITY, 128 << 30)?;
                v.SetUnsignedLargeIntegerValue(&WPD_STORAGE_FREE_SPACE_IN_BYTES, 37 << 30)?;
                return Ok(v);
            }
            v.SetStringValue(&WPD_OBJECT_ORIGINAL_FILE_NAME, &name)?;
            v.SetGuidValue(&WPD_OBJECT_CONTENT_TYPE, if m.is_dir() { &WPD_CONTENT_TYPE_FOLDER } else { &WPD_CONTENT_TYPE_UNSPECIFIED })?;
            v.SetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE, m.len())?;
            let t = chrono::DateTime::<chrono::Local>::from(m.modified().unwrap()).naive_local();
            let date = (t - chrono::NaiveDate::from_ymd_opt(1899, 12, 30).unwrap().and_hms_opt(0, 0, 0).unwrap()).num_seconds() as f64 / 86_400.0;
            let d = PROPVARIANT { Anonymous: PROPVARIANT_0 { Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 { vt: VT_DATE, wReserved1: 0, wReserved2: 0, wReserved3: 0, Anonymous: PROPVARIANT_0_0_0 { date } }) } };
            v.SetValue(&WPD_OBJECT_DATE_MODIFIED, &d)?;
        }
        Ok(v)
    }
    fn SetValues(&self, id: &PCWSTR, v: Ref<IPortableDeviceValues>) -> Result<IPortableDeviceValues> {
        let (p, v) = (at(id)?, v.ok()?);
        let r: IPortableDeviceValues = make(&PortableDeviceValues).unwrap();
        // Como los de verdad: el nombre del objeto no se puede cambiar, y lo dice en la respuesta.
        // SAFETY: llamadas normales.
        unsafe {
            match string(v, &WPD_OBJECT_ORIGINAL_FILE_NAME) {
                Ok(n) => {
                    let to = p.with_file_name(n);
                    if to.exists() && !to.to_string_lossy().eq_ignore_ascii_case(&p.to_string_lossy()) {
                        return Err(denied());
                    }
                    fs::rename(&p, &to).map_err(|_| broken())?;
                    IDS.lock().unwrap().values_mut().for_each(|x| {
                        if let Ok(rest) = x.strip_prefix(&p) {
                            *x = if rest.as_os_str().is_empty() { to.clone() } else { to.join(rest) };
                        }
                    });
                    r.SetErrorValue(&WPD_OBJECT_ORIGINAL_FILE_NAME, S_OK)?;
                }
                Err(_) => r.SetErrorValue(&WPD_OBJECT_NAME, denied().code())?,
            }
        }
        Ok(r)
    }
    fn Delete(&self, _: &PCWSTR, _: Ref<IPortableDeviceKeyCollection>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Cancel(&self) -> Result<()> {
        Ok(())
    }
}

#[implement(IPortableDeviceResources)]
struct Data;
impl IPortableDeviceResources_Impl for Data_Impl {
    fn GetSupportedResources(&self, _: &PCWSTR) -> Result<IPortableDeviceKeyCollection> {
        Err(E_NOTIMPL.into())
    }
    fn GetResourceAttributes(&self, _: &PCWSTR, _: *const PROPERTYKEY) -> Result<IPortableDeviceValues> {
        Err(E_NOTIMPL.into())
    }
    fn GetStream(&self, id: &PCWSTR, key: *const PROPERTYKEY, _: u32, best: *mut u32, out: OutRef<IStream>) -> Result<()> {
        // SAFETY: lo da quien llama.
        unsafe {
            assert_eq!(*key, WPD_RESOURCE_DEFAULT);
            *best = 262_144;
        }
        let p = at(id)?;
        if p.is_dir() {
            return Err(denied());
        }
        let s: IPortableDeviceDataStream = Stream(Mutex::new(Way::Out(fs::File::open(p).map_err(|_| gone())?))).into();
        out.write(Some(s.into()))
    }
    fn Delete(&self, _: &PCWSTR, _: Ref<IPortableDeviceKeyCollection>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Cancel(&self) -> Result<()> {
        Ok(())
    }
    fn CreateResource(&self, _: Ref<IPortableDeviceValues>, _: OutRef<IStream>, _: *mut u32, _: *mut PWSTR) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

enum Way {
    Out(fs::File),
    In { to: PathBuf, size: u64, got: Vec<u8> },
    Done(String),
}
#[implement(IPortableDeviceDataStream)]
struct Stream(Mutex<Way>);
impl ISequentialStream_Impl for Stream_Impl {
    fn Read(&self, b: *mut core::ffi::c_void, n: u32, got: *mut u32) -> HRESULT {
        slow(Duration::from_millis(25));
        let mut g = self.get_impl().0.lock().unwrap();
        let Way::Out(f) = &mut *g else { return denied().code() };
        if order("suelto") {
            return broken().code();
        }
        // SAFETY: el hueco es de `n`.
        unsafe {
            let k = f.read(std::slice::from_raw_parts_mut(b.cast(), n as usize)).unwrap();
            *got = k as u32;
            if k < n as usize { S_FALSE } else { S_OK }
        }
    }
    fn Write(&self, b: *const core::ffi::c_void, n: u32, done: *mut u32) -> HRESULT {
        slow(Duration::from_millis(10));
        let mut g = self.get_impl().0.lock().unwrap();
        let Way::In { got, .. } = &mut *g else { return denied().code() };
        if order("suelto") {
            return broken().code();
        }
        // SAFETY: son `n` octetos.
        unsafe {
            got.write_all(std::slice::from_raw_parts(b.cast(), n as usize)).unwrap();
            *done = n;
        }
        S_OK
    }
}
impl IStream_Impl for Stream_Impl {
    fn Seek(&self, _: i64, _: STREAM_SEEK, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SetSize(&self, _: u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Commit(&self, _: &STGC) -> Result<()> {
        let mut g = self.get_impl().0.lock().unwrap();
        let Way::In { to, size, got } = &*g else { return Err(denied()) };
        if got.len() as u64 != *size || order("suelto") {
            return Err(broken());
        }
        fs::write(to, got).map_err(|_| broken())?;
        *g = Way::Done(id_of(to));
        Ok(())
    }
    fn Revert(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Stat(&self, _: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Clone(&self) -> Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}
impl IPortableDeviceDataStream_Impl for Stream_Impl {
    fn GetObjectID(&self) -> Result<PWSTR> {
        match &*self.get_impl().0.lock().unwrap() {
            Way::Done(id) => Ok(wide(id)),
            _ => Err(denied()),
        }
    }
    fn Cancel(&self) -> Result<()> {
        Ok(())
    }
}
