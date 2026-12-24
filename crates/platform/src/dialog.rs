//! Llevar a una carpeta el cuadro de abrir o guardar que otro programa tenga delante. Con un atajo sale debajo un buscador pequeño; al
//! elegir, se escribe la carpeta en la casilla del nombre y se acepta, como haria una persona. Nada entra en el otro programa.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{w, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect, GetMonitorInfoW, InvalidateRect, MonitorFromWindow, SelectObject, SetBkColor, SetBkMode, SetTextColor, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DT_CALCRECT, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_PATH_ELLIPSIS, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HBRUSH, HDC, HFONT, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, RegisterHotKey, SetFocus, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Una carpeta que se puede elegir: como se llama y donde esta.
pub type Spot = (String, PathBuf);

/// Como ha ido.
#[derive(Debug, PartialEq, Clone)]
pub enum Said {
    Gone(PathBuf),
    /// En un cuadro de elegir carpeta se deja escrita: aceptarla es cosa del usuario.
    Written(PathBuf),
    /// No se ha dejado.
    Refused(PathBuf),
}

/// Modificadores y tecla, como los pide Windows.
pub type HotKey = (HOT_KEY_MODIFIERS, u32);

pub fn hot_key(ctrl: bool, shift: bool, alt: bool, name: &str) -> Option<HotKey> {
    let vk = match name.as_bytes() {
        [c] if c.is_ascii_alphanumeric() => u32::from(c.to_ascii_uppercase()),
        [b'F', rest @ ..] => std::str::from_utf8(rest).ok()?.parse::<u32>().ok().filter(|n| (1..=24).contains(n)).map(|n| 0x6F + n)?,
        _ => return None,
    };
    let mut m = MOD_NOREPEAT;
    for (on, k) in [(ctrl, MOD_CONTROL), (shift, MOD_SHIFT), (alt, MOD_ALT)] {
        if on {
            m |= k;
        }
    }
    // Una letra sola no se le puede quitar a quien esta escribiendo un nombre.
    (ctrl || alt || vk >= 0x70).then_some((m, vk))
}

type Find = Box<dyn Fn(&str) -> Vec<Spot> + Send>;
type Tell = Box<dyn Fn(Said) + Send>;

pub struct Jumper {
    thread: u32,
    key: Arc<Mutex<Option<HotKey>>>,
}

impl Jumper {
    /// `find`: las carpetas para lo escrito, la mejor delante.
    pub fn new(key: Option<HotKey>, find: impl Fn(&str) -> Vec<Spot> + Send + 'static, tell: impl Fn(Said) + Send + 'static) -> Option<Self> {
        let key = Arc::new(Mutex::new(key));
        let (tx, rx) = std::sync::mpsc::channel();
        let (k, find, tell): (_, Find, Tell) = (key.clone(), Box::new(find), Box::new(tell));
        std::thread::Builder::new().name("cuadros".into()).spawn(move || run(k, find, tell, tx)).ok()?;
        Some(Self { thread: rx.recv().ok()?, key })
    }
    pub fn key(&self, k: Option<HotKey>) {
        *self.key.lock().unwrap() = k;
        // SAFETY: un mensaje sin punteros para nuestro propio hilo.
        unsafe {
            let _ = PostThreadMessageW(self.thread, CHECK, WPARAM(0), LPARAM(0));
        }
    }
}

const CHECK: u32 = WM_APP + 1;
const HOT: i32 = 1;
const ROW: i32 = 26;
const ROWS: usize = 8;
const TOP: i32 = 38;
const FOOT: i32 = 24;
const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}
const BACK: COLORREF = rgb(0x18, 0x18, 0x1B);
const FIELD: COLORREF = rgb(0x12, 0x12, 0x14);
const PICKED: COLORREF = rgb(0x26, 0x46, 0x7C);
const TEXT: COLORREF = rgb(0xE4, 0xE4, 0xE7);
const DIM: COLORREF = rgb(0xA1, 0xA1, 0xAA);

/// El buscador abierto.
struct Seeker {
    win: HWND,
    edit: HWND,
    /// El cuadro al que sirve, y donde estaba.
    dialog: HWND,
    was: RECT,
    items: Vec<Spot>,
    sel: usize,
    font: HFONT,
    field: HBRUSH,
    k: f32,
}

struct State {
    key: Arc<Mutex<Option<HotKey>>>,
    /// El atajo que esta puesto en el sistema.
    set: Option<HotKey>,
    find: Find,
    tell: Tell,
    open: Option<Seeker>,
}

thread_local!(static STATE: RefCell<Option<State>> = const { RefCell::new(None) });

fn with<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

fn run(key: Arc<Mutex<Option<HotKey>>>, find: Find, tell: Tell, tx: std::sync::mpsc::Sender<u32>) {
    STATE.with(|s| *s.borrow_mut() = Some(State { key, set: None, find, tell, open: None }));
    // SAFETY: todo pasa en este hilo, que atiende sus mensajes hasta que acaba el programa.
    unsafe {
        let me = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: me.into(), lpszClassName: w!("DOCFilesSalto"), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&class);
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(front), 0, 0, WINEVENT_OUTOFCONTEXT);
        let _ = tx.send(GetCurrentThreadId());
        check();
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            match m.message {
                CHECK => check(),
                // Sin ventana: los relojes que esperan a que el cuadro acabe de hacerse.
                WM_TIMER if m.hwnd.is_invalid() => {
                    let _ = KillTimer(None, m.wParam.0);
                    check();
                }
                WM_HOTKEY if m.wParam.0 as i32 == HOT => {
                    let h = GetForegroundWindow();
                    if spot(h).is_some() {
                        show(h);
                    }
                }
                WM_KEYDOWN if key_down(m.wParam.0 as u16) => {}
                _ => {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
        }
    }
}

/// Otra ventana ha pasado delante.
unsafe extern "system" fn front(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    check();
    // Un cuadro recien abierto aun no tiene lo de dentro.
    for t in [150, 500, 1200] {
        SetTimer(None, 0, t, None);
    }
}

/// El atajo solo se le quita a los demas programas mientras hay un cuadro delante.
fn check() {
    let on = spot(unsafe { GetForegroundWindow() }).is_some();
    with(|s| {
        let want = (*s.key.lock().unwrap()).filter(|_| on);
        if want == s.set {
            return;
        }
        // SAFETY: es de este hilo.
        unsafe {
            if s.set.take().is_some() {
                let _ = UnregisterHotKey(None, HOT);
            }
            if let Some((m, vk)) = want {
                if RegisterHotKey(None, HOT, m, vk).is_ok() {
                    s.set = want;
                }
            }
        }
    });
}

fn class(h: HWND) -> String {
    let mut b = [0u16; 64];
    // SAFETY: un hueco del tamaño que se dice.
    let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
    String::from_utf16_lossy(&b[..n])
}

/// La casilla del nombre, y si el cuadro es de elegir una carpeta.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Name {
    edit: HWND,
    folder: bool,
}

/// `None`: no es un cuadro de los de Windows, o no se reconoce. Entonces no se toca nada.
fn spot(h: HWND) -> Option<Name> {
    const FILE_COMBO: i32 = 0x47C;
    const KIND_COMBO: i32 = 0x470;
    const EDIT: i32 = 0x480;
    const SAVE_EDIT: i32 = 1001;
    if h.is_invalid() || class(h) != "#32770" {
        return None;
    }
    let mut pid = 0;
    let mut kids: Vec<HWND> = Vec::new();
    unsafe extern "system" fn each(h: HWND, to: LPARAM) -> BOOL {
        // SAFETY: es la lista de abajo, que vive mientras dura la llamada.
        (*(to.0 as *mut Vec<HWND>)).push(h);
        true.into()
    }
    // SAFETY: `kids` vive hasta que vuelve.
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return None;
        }
        let _ = EnumChildWindows(Some(h), Some(each), LPARAM(&mut kids as *mut _ as isize));
    }
    // SAFETY: solo se pregunta por ventanas; si alguna ya no existe, contesta cero.
    let (id, up, seen) = unsafe { (|h| GetDlgCtrlID(h), |h| GetParent(h).unwrap_or_default(), |h| IsWindowVisible(h).as_bool()) };
    let names: Vec<(HWND, String)> = kids.iter().map(|k| (*k, class(*k))).collect();
    if !names.iter().any(|n| ["SHELLDLL_DefView", "DUIViewWndClassName"].contains(&n.1.as_str())) {
        return None;
    }
    let edits = || names.iter().filter(|n| n.1 == "Edit" && seen(n.0)).map(|n| n.0);
    let file = edits().find(|e| [up(*e), up(up(*e))].iter().any(|p| id(*p) == FILE_COMBO)).or_else(|| edits().find(|e| id(*e) == SAVE_EDIT && class(up(*e)) == "ComboBox"));
    if let Some(edit) = file {
        return Some(Name { edit, folder: false });
    }
    let edit = edits().find(|e| id(*e) == EDIT)?;
    Some(Name { edit, folder: !names.iter().any(|n| id(n.0) == KIND_COMBO && seen(n.0)) })
}

/// Un mensaje que no se queda esperando si el otro programa no contesta.
fn ask(h: HWND, m: u32, a: usize, b: isize) -> Option<usize> {
    let mut out = 0;
    // SAFETY: Windows copia el texto de estos mensajes de un proceso a otro.
    let ok = unsafe { SendMessageTimeoutW(h, m, WPARAM(a), LPARAM(b), SMTO_ABORTIFHUNG, 1500, Some(&mut out)) };
    (ok.0 != 0).then_some(out)
}
fn text(h: HWND) -> Option<String> {
    let mut b = vec![0u16; 2048];
    let n = ask(h, WM_GETTEXT, b.len(), b.as_mut_ptr() as isize)?;
    Some(String::from_utf16_lossy(&b[..n.min(b.len())]))
}
fn how() -> String { std::env::var("SALTO").unwrap_or_default() }
fn write(h: HWND, t: &str) -> bool {
    let w = HSTRING::from(t);
    match how().split('-').next().unwrap() {
        "sel" => { ask(h, 0xB1, 0, -1); return ask(h, 0xC2, 1, w.as_ptr() as isize).is_some(); }
        "char" => { ask(h, 0xB1, 0, -1); ask(h, 0xC2, 1, HSTRING::new().as_ptr() as isize); for c in t.encode_utf16() { ask(h, WM_CHAR, c as usize, 1); } return true; }
        _ => {}
    }
    ask(h, WM_SETTEXT, 0, w.as_ptr() as isize).is_some_and(|r| r != 0)
}

/// Lleva el cuadro a la carpeta y deja el nombre como estaba.
pub fn jump(dialog: HWND, to: &Path) -> Said {
    let no = || Said::Refused(to.into());
    let Some(n) = spot(dialog) else { return no() };
    let Some(old) = text(n.edit) else { return no() };
    let path = to.display().to_string();
    if n.folder && how() == "set" {
        return if write(n.edit, &path) && text(n.edit).as_deref() == Some(&path) { Said::Written(to.into()) } else { no() };
    }
    // Con la barra al final no hay duda de que es una carpeta, y no el nombre con el que guardar.
    let path = if path.ends_with('\\') { path } else { path + "\\" };
    if !write(n.edit, &path) || text(n.edit).as_deref() != Some(&path) {
        write(n.edit, &old);
        return no();
    }
    // SAFETY: como si se pulsara el boton de aceptar.
    unsafe {
        let ok = GetDlgItem(Some(dialog), IDOK.0).unwrap_or_default();
        if how().ends_with("-ret") {
            let _ = PostMessageW(Some(n.edit), WM_KEYDOWN, WPARAM(13), LPARAM(1));
            let _ = PostMessageW(Some(n.edit), WM_KEYUP, WPARAM(13), LPARAM(1));
        } else if how().ends_with("-clic") {
            let _ = PostMessageW(Some(ok), BM_CLICK, WPARAM(0), LPARAM(0));
        } else
        if PostMessageW(Some(dialog), WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(ok.0 as isize)).is_err() {
            write(n.edit, &old);
            return no();
        }
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(4) {
        std::thread::sleep(Duration::from_millis(40));
        // SAFETY: solo se pregunta.
        let (there, free) = unsafe { (IsWindow(Some(dialog)).as_bool(), IsWindowEnabled(dialog).as_bool()) };
        if !there || !free {
            // Se ha cerrado, o esta enseñando un aviso.
            return no();
        }
        // Al entrar en la carpeta, el cuadro quita la ruta de la casilla.
        if let Some(now) = text(n.edit).filter(|x| *x != path) {
            if !old.is_empty() && now != old {
                write(n.edit, &old);
            }
            return Said::Gone(to.into());
        }
    }
    write(n.edit, &old);
    no()
}

/// Abre el buscador debajo del cuadro.
fn show(dialog: HWND) {
    close();
    // SAFETY: ventanas de este hilo.
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(dialog, &mut r);
        let k = GetDpiForWindow(dialog).max(96) as f32 / 96.0;
        let px = |n: i32| (n as f32 * k).round() as i32;
        let (w, h) = ((r.right - r.left - px(16)).clamp(px(360), px(680)), px(TOP + ROW * ROWS as i32 + FOOT));
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(dialog, MONITOR_DEFAULTTONEAREST), &mut mi);
        let x = (r.left + (r.right - r.left - w) / 2).clamp(mi.rcWork.left, (mi.rcWork.right - w).max(mi.rcWork.left));
        // Si no cabe debajo, sobre la parte baja del cuadro.
        let y = if r.bottom + h <= mi.rcWork.bottom { r.bottom - px(2) } else { (r.bottom.min(mi.rcWork.bottom) - h).max(mi.rcWork.top) };
        let me: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let Ok(win) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, w!("DOCFilesSalto"), w!("Ir a una carpeta"), WS_POPUP | WS_BORDER | WS_CLIPCHILDREN, x, y, w, h, None, None, Some(me), None) else { return };
        let font = CreateFontW(-px(15), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
        let edit = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), PCWSTR::null(), WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32), px(12), px(9), w - px(26), px(22), Some(win), Some(HMENU(1 as *mut _)), Some(me), None).unwrap_or_default();
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        with(|s| s.open = Some(Seeker { win, edit, dialog, was: r, items: (s.find)(""), sel: 0, font, field: CreateSolidBrush(FIELD), k }));
        let _ = ShowWindow(win, SW_SHOW);
        let _ = SetForegroundWindow(win);
        let _ = SetFocus(Some(edit));
        // Mira si el cuadro se mueve o se cierra.
        SetTimer(Some(win), 1, 150, None);
    }
}

fn close() {
    let Some(Some(b)) = with(|s| s.open.take()) else { return };
    // SAFETY: es nuestro, y ya nadie lo usa.
    unsafe {
        let _ = DestroyWindow(b.win);
        let _ = DeleteObject(b.font.into());
        let _ = DeleteObject(b.field.into());
    }
}

fn accept() {
    let Some(Some((dialog, to))) = with(|s| s.open.as_ref().and_then(|b| Some((b.dialog, b.items.get(b.sel)?.1.clone())))) else { return };
    // SAFETY: el teclado esta aqui, asi que se puede ceder.
    unsafe {
        let _ = SetForegroundWindow(dialog);
    }
    close();
    let r = jump(dialog, &to);
    with(|s| (s.tell)(r));
}

/// Las teclas del buscador que no son de la casilla.
fn key_down(vk: u16) -> bool {
    let n = match with(|s| s.open.as_ref().map(|b| b.items.len())) {
        Some(Some(n)) => n,
        _ => return false,
    };
    let step = |d: isize| {
        with(|s| {
            if let Some(b) = &mut s.open {
                b.sel = b.sel.saturating_add_signed(d).min(n.saturating_sub(1));
                // SAFETY: es de este hilo.
                unsafe {
                    let _ = InvalidateRect(Some(b.win), None, false);
                }
            }
        });
    };
    match vk {
        k if k == VK_DOWN.0 => step(1),
        k if k == VK_UP.0 => step(-1),
        k if k == VK_RETURN.0 => accept(),
        k if k == VK_ESCAPE.0 => {
            let d = with(|s| s.open.as_ref().map(|b| b.dialog)).flatten();
            if let Some(d) = d {
                // SAFETY: devuelve el teclado a quien lo tenia.
                unsafe {
                    let _ = SetForegroundWindow(d);
                }
            }
            close();
        }
        _ => return false,
    }
    true
}

unsafe extern "system" fn proc(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    let low = |n: usize| (n & 0xFFFF) as u32;
    match m {
        WM_COMMAND if (a.0 >> 16) as u32 & 0xFFFF == EN_CHANGE => {
            let t = with(|s| s.open.as_ref().map(|b| b.edit)).flatten().and_then(text).unwrap_or_default();
            with(|s| {
                let v = (s.find)(t.trim());
                if let Some(b) = &mut s.open {
                    (b.items, b.sel) = (v, 0);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
        }
        // El teclado se ha ido a otra ventana.
        WM_ACTIVATE if low(a.0) == WA_INACTIVE => {
            let _ = PostMessageW(Some(h), WM_APP, WPARAM(0), LPARAM(0));
        }
        WM_APP => close(),
        WM_TIMER => {
            let gone = with(|s| s.open.as_ref().is_some_and(|b| {
                let mut r = RECT::default();
                !IsWindow(Some(b.dialog)).as_bool() || GetWindowRect(b.dialog, &mut r).is_err() || r != b.was
            }));
            if gone == Some(true) {
                close();
            }
        }
        WM_LBUTTONDOWN => {
            let y = (b.0 >> 16) as i16 as i32;
            let hit = with(|s| s.open.as_mut().is_some_and(|b| {
                let i = ((y as f32 / b.k) as i32 - TOP).div_euclid(ROW);
                let on = i >= 0 && (i as usize) < b.items.len().min(ROWS);
                if on {
                    b.sel = i as usize + first(b.sel);
                }
                on
            }));
            if hit == Some(true) {
                accept();
            }
        }
        WM_CTLCOLOREDIT => {
            let dc = HDC(a.0 as *mut _);
            SetTextColor(dc, TEXT);
            SetBkColor(dc, FIELD);
            return LRESULT(with(|s| s.open.as_ref().map_or(0, |b| b.field.0 as isize)).unwrap_or(0));
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => paint(h),
        _ => return DefWindowProcW(h, m, a, b),
    }
    LRESULT(0)
}

/// La primera fila que se ve.
fn first(sel: usize) -> usize {
    (sel + 1).saturating_sub(ROWS)
}

unsafe fn paint(h: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(h, &mut ps);
    let mut r = RECT::default();
    let _ = GetClientRect(h, &mut r);
    let fill = |r: &RECT, c: COLORREF| {
        let b = CreateSolidBrush(c);
        FillRect(dc, r, b);
        let _ = DeleteObject(b.into());
    };
    with(|s| {
        let Some(b) = &s.open else { return };
        let px = |n: i32| (n as f32 * b.k).round() as i32;
        fill(&r, BACK);
        fill(&RECT { left: px(6), top: px(6), right: r.right - px(6), bottom: px(TOP - 5) }, FIELD);
        let old = SelectObject(dc, b.font.into());
        SetBkMode(dc, TRANSPARENT);
        let put = |t: &str, mut q: RECT, c: COLORREF, how| -> i32 {
            let mut w: Vec<u16> = t.encode_utf16().collect();
            if w.is_empty() {
                return 0;
            }
            SetTextColor(dc, c);
            let how = how | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
            let mut m = q;
            DrawTextW(dc, &mut w, &mut m, how | DT_CALCRECT);
            DrawTextW(dc, &mut w, &mut q, how);
            (m.right - m.left).min(q.right - q.left)
        };
        let from = first(b.sel);
        for (i, (name, path)) in b.items.iter().enumerate().skip(from).take(ROWS) {
            let top = px(TOP + (i - from) as i32 * ROW);
            let row = RECT { left: 0, top, right: r.right, bottom: top + px(ROW) };
            if i == b.sel {
                fill(&row, PICKED);
            }
            let half = r.right * 2 / 5;
            let used = put(name, RECT { left: px(14), right: half, ..row }, TEXT, DT_LEFT | DT_END_ELLIPSIS);
            put(&path.display().to_string(), RECT { left: px(14) + used + px(14), right: r.right - px(12), ..row }, DIM, DT_LEFT | DT_PATH_ELLIPSIS);
        }
        let foot = RECT { left: px(14), top: r.bottom - px(FOOT), right: r.right - px(12), bottom: r.bottom };
        if b.items.is_empty() {
            put("Nada coincide", RECT { left: px(14), top: px(TOP), right: r.right, bottom: px(TOP + ROW) }, DIM, DT_LEFT);
        }
        put("Intro: llevar ahí el cuadro   Esc: cerrar", foot, DIM, DT_LEFT);
        put("DOCFiles", foot, DIM, DT_RIGHT);
        SelectObject(dc, old);
    });
    let _ = EndPaint(h, &ps);
}

/// Para probarlo desde fuera: lleva a `to` el cuadro que este delante.
pub fn jump_front(to: &Path) -> Option<Said> {
    // SAFETY: solo se pregunta.
    let h = unsafe { GetForegroundWindow() };
    spot(h).map(|_| jump(h, to))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atajos_de_windows() {
        assert_eq!(hot_key(true, false, false, "G"), Some((MOD_NOREPEAT | MOD_CONTROL, 0x47)));
        assert_eq!(hot_key(false, false, false, "F9").map(|k| k.1), Some(0x78));
        assert!(hot_key(false, true, false, "G").is_none() && hot_key(true, false, false, "Space").is_none() && hot_key(true, false, false, "F99").is_none());
        assert_eq!((first(0), first(7), first(8)), (0, 0, 1));
    }
}
