//! El almacen de contraseñas del sistema: la cartera de KDE o el llavero de GNOME, y el Administrador de credenciales de Windows.
//! Si no hay ninguno, la contraseña dura lo que el programa abierto; nunca se escribe en un archivo.

#[cfg(target_os = "linux")]
mod sys {
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::ptr::null;

    /// `SecretSchema`, de libsecret.
    #[repr(C)]
    struct Schema {
        name: *const c_char,
        flags: c_int,
        attributes: [Attribute; 32],
        reserved: c_int,
        pad: [*const c_void; 7],
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Attribute {
        name: *const c_char,
        kind: c_int,
    }

    type Store = unsafe extern "C" fn(*const Schema, *const c_char, *const c_char, *const c_char, *const c_void, *mut *mut c_void, ...) -> c_int;
    type Lookup = unsafe extern "C" fn(*const Schema, *const c_void, *mut *mut c_void, ...) -> *mut c_char;
    type Clear = unsafe extern "C" fn(*const Schema, *const c_void, *mut *mut c_void, ...) -> c_int;
    type Free = unsafe extern "C" fn(*mut c_char);
    type FreeError = unsafe extern "C" fn(*mut c_void);

    struct Lib {
        store: Store,
        lookup: Lookup,
        clear: Clear,
        free: Free,
        free_error: FreeError,
    }

    fn lib() -> Option<&'static Lib> {
        static L: std::sync::OnceLock<Option<Lib>> = std::sync::OnceLock::new();
        L.get_or_init(|| {
            // SAFETY: nombres y firmas de la interfaz publica de libsecret y GLib, estables desde hace años.
            unsafe {
                let h = libc::dlopen(c"libsecret-1.so.0".as_ptr(), libc::RTLD_NOW);
                if h.is_null() {
                    return None;
                }
                let f = |n: &CStr| Some(libc::dlsym(h, n.as_ptr())).filter(|p| !p.is_null());
                Some(Lib {
                    store: std::mem::transmute::<*mut c_void, Store>(f(c"secret_password_store_sync")?),
                    lookup: std::mem::transmute::<*mut c_void, Lookup>(f(c"secret_password_lookup_sync")?),
                    clear: std::mem::transmute::<*mut c_void, Clear>(f(c"secret_password_clear_sync")?),
                    free: std::mem::transmute::<*mut c_void, Free>(f(c"secret_password_free")?),
                    free_error: std::mem::transmute::<*mut c_void, FreeError>(f(c"g_error_free")?),
                })
            }
        })
        .as_ref()
    }

    /// Llama con el esquema y la direccion ya preparados; `None` si no hay almacen o falla.
    fn call<T>(key: &str, f: impl FnOnce(&Lib, *const Schema, *const c_char, *const c_char, *mut *mut c_void) -> T) -> Option<T> {
        let l = lib()?;
        let k = CString::new(key).ok()?;
        let field = c"direccion";
        let mut s = Schema { name: c"io.github.daviddoc.docfiles".as_ptr(), flags: 0, attributes: [Attribute { name: null(), kind: 0 }; 32], reserved: 0, pad: [null(); 7] };
        s.attributes[0].name = field.as_ptr();
        let mut e = std::ptr::null_mut();
        let r = f(l, &s, field.as_ptr(), k.as_ptr(), &mut e);
        if e.is_null() {
            return Some(r);
        }
        // SAFETY: lo ha creado la llamada y es nuestro.
        unsafe { (l.free_error)(e) };
        None
    }

    pub fn load(key: &str) -> Option<(String, String)> {
        let s = call(key, |l, s, f, k, e| {
            // SAFETY: cadenas validas y la lista acabada en nulo; lo devuelto se copia y se libera.
            unsafe {
                let p = (l.lookup)(s, null(), e, f, k, null::<c_char>());
                (!p.is_null()).then(|| {
                    let t = CStr::from_ptr(p).to_string_lossy().into_owned();
                    (l.free)(p);
                    t
                })
            }
        })??;
        s.split_once('\n').map(|(u, p)| (u.into(), p.into()))
    }
    pub fn save(key: &str, user: &str, pass: &str) -> bool {
        let (Ok(what), Ok(label)) = (CString::new(format!("{user}\n{pass}")), CString::new(format!("DOCFiles: {key}"))) else { return false };
        // SAFETY: como arriba.
        call(key, |l, s, f, k, e| unsafe { (l.store)(s, c"default".as_ptr(), label.as_ptr(), what.as_ptr(), null(), e, f, k, null::<c_char>()) }).is_some_and(|r| r != 0)
    }
    pub fn remove(key: &str) {
        // SAFETY: como arriba.
        call(key, |l, s, f, k, e| unsafe { (l.clear)(s, null(), e, f, k, null::<c_char>()) });
    }
}

#[cfg(windows)]
mod sys {
    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::Security::Credentials::*;

    fn name(key: &str) -> HSTRING {
        HSTRING::from(format!("DOCFiles:{key}"))
    }
    pub fn load(key: &str) -> Option<(String, String)> {
        // SAFETY: lo que devuelve se copia antes de liberarlo.
        unsafe {
            let mut c = std::ptr::null_mut();
            CredReadW(&name(key), CRED_TYPE_GENERIC, None, &mut c).ok()?;
            let r = &*c;
            let user = r.UserName.to_string().unwrap_or_default();
            let b = if r.CredentialBlobSize == 0 { &[] } else { std::slice::from_raw_parts(r.CredentialBlob, r.CredentialBlobSize as usize) };
            let pass = String::from_utf8_lossy(b).into_owned();
            CredFree(c.cast());
            Some((user, pass))
        }
    }
    pub fn save(key: &str, user: &str, pass: &str) -> bool {
        write(name(key), CRED_TYPE_GENERIC, user, pass.as_bytes())
    }
    pub fn write(name: HSTRING, kind: CRED_TYPE, user: &str, blob: &[u8]) -> bool {
        let user = HSTRING::from(user);
        let mut b = blob.to_vec();
        let c = CREDENTIALW {
            Type: kind, TargetName: PWSTR(name.as_ptr().cast_mut()), UserName: PWSTR(user.as_ptr().cast_mut()), CredentialBlobSize: b.len() as u32, CredentialBlob: b.as_mut_ptr(), Persist: CRED_PERSIST_LOCAL_MACHINE, ..Default::default()
        };
        // SAFETY: todo lo señalado vive hasta que vuelve.
        unsafe { CredWriteW(&c, 0) }.is_ok()
    }
    pub fn remove(key: &str) {
        let _ = unsafe { CredDeleteW(&name(key), CRED_TYPE_GENERIC, None) };
    }
}

pub use sys::*;
