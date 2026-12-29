//! Hacer archivos comprimidos: ZIP, 7Z y TAR.GZ, enteros o en volumenes. Escribe siempre en temporales; ponerles nombre es cosa de quien llama.

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::guard;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Zip,
    Seven,
    TarGz,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    /// Sin comprimir: solo juntarlo.
    Store,
    Fast,
    Normal,
    Max,
}

#[derive(Clone)]
pub struct How {
    pub format: Format,
    pub level: Level,
    /// Vacia: sin contraseña. En el 7Z tapa tambien los nombres.
    pub password: String,
    /// Lo que ocupa cada volumen. En el TAR.GZ no se usa.
    pub volume: Option<u64>,
}

impl How {
    pub fn ext(&self) -> &'static str {
        match (self.format, self.level) {
            (Format::Zip, _) => ".zip",
            (Format::Seven, _) => ".7z",
            (Format::TarGz, Level::Store) => ".tar",
            (Format::TarGz, _) => ".tar.gz",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Dir,
    File,
    Link,
}

/// Algo que meter. `name`: la ruta de dentro, con «/».
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub what: What,
    pub size: u64,
    pub when: Option<SystemTime>,
    pub mode: u32,
}

/// Lo que pone quien llama.
pub trait Work {
    /// Se han leido estos bytes. Un error lo corta todo.
    fn tick(&self, n: u64) -> io::Result<()>;
    fn start(&self, e: &Entry);
    fn end(&self, e: &Entry);
    /// Donde escribir el volumen siguiente.
    fn temp(&self) -> PathBuf;
}

/// Mas no caben en `.001`.
pub const MOST: u64 = 999;
/// Un 7Z se comprime por tandas de este tamaño: para sacar un archivo hay que leer su tanda entera.
const BATCH: u64 = 512 << 20;

type Fault = RefCell<Option<io::Error>>;

/// Devuelve los volumenes, en orden. Si falla, no queda ninguno.
pub fn pack(all: &[Entry], how: &How, w: &dyn Work) -> io::Result<Vec<PathBuf>> {
    let fault: Fault = RefCell::new(None);
    let made = RefCell::new(Vec::new());
    let r = guard::guard(|| {
        let out = BufWriter::with_capacity(1 << 20, Parts { size: how.volume.filter(|_| how.format != Format::TarGz).unwrap_or(u64::MAX), pos: 0, len: 0, open: None, made: &made, fault: &fault, w });
        let out = match how.format {
            Format::Zip => zip(all, how, out, w, &fault)?,
            Format::Seven => seven(all, how, out, w, &fault)?,
            Format::TarGz => tar(all, how, out, w, &fault)?,
        };
        out.into_inner().map(|_| ()).map_err(|e| e.into_error())
    });
    let made = made.into_inner();
    match r {
        Some(Ok(())) => Ok(made),
        r => {
            for p in &made {
                let _ = std::fs::remove_file(p);
            }
            // El primer fallo es el que importa: los demas vienen envueltos por la biblioteca.
            Err(fault.into_inner().unwrap_or_else(|| match r {
                Some(Err(e)) => e,
                _ => io::Error::other("ha fallado algo por dentro"),
            }))
        }
    }
}

/// Apunta el fallo de verdad y devuelve otro cualquiera. `Interrupted` no puede salir de aqui: quien lee lo intentaria otra vez, sin fin.
fn note(fault: &Fault, e: io::Error) -> io::Error {
    fault.borrow_mut().get_or_insert(e);
    io::Error::other("cortado")
}

/// La salida, partida en trozos. Se puede volver atras: el 7Z y el ZIP escriben al final lo que va al principio.
struct Parts<'a> {
    size: u64,
    pos: u64,
    len: u64,
    open: Option<(usize, u64, File)>,
    made: &'a RefCell<Vec<PathBuf>>,
    fault: &'a Fault,
    w: &'a dyn Work,
}

impl Parts<'_> {
    fn put(&mut self, b: &[u8]) -> io::Result<usize> {
        self.w.tick(0)?;
        let (n, at) = ((self.pos / self.size) as usize, self.pos % self.size);
        if self.open.as_ref().is_none_or(|o| o.0 != n) {
            let mut made = self.made.borrow_mut();
            let f = if n < made.len() {
                File::options().write(true).open(&made[n])?
            } else {
                if n as u64 >= MOST {
                    return Err(io::Error::other(format!("salen más de {MOST} volúmenes: elige un tamaño mayor")));
                }
                let p = self.w.temp();
                let f = File::options().write(true).create_new(true).open(&p)?;
                made.push(p);
                f
            };
            self.open = Some((n, 0, f));
        }
        let (_, was, f) = self.open.as_mut().unwrap();
        if *was != at {
            f.seek(SeekFrom::Start(at))?;
        }
        let k = f.write(&b[..b.len().min((self.size - at).min(1 << 30) as usize)])?;
        *was = at + k as u64;
        self.pos += k as u64;
        self.len = self.len.max(self.pos);
        Ok(k)
    }
}
impl Write for Parts<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if b.is_empty() {
            return Ok(0);
        }
        // Tras un fallo, la biblioteca todavia intenta cerrar el archivo: ya no se escribe nada mas.
        if self.fault.borrow().is_some() {
            return Err(io::Error::other("cortado"));
        }
        self.put(b).map_err(|e| note(self.fault, e))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Seek for Parts<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.pos = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.pos.checked_add_signed(n),
            SeekFrom::End(n) => self.len.checked_add_signed(n),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.pos)
    }
}

/// Un archivo que se abre al llegarle el turno. Da justo lo que media al empezar.
struct Src<'a> {
    e: &'a Entry,
    left: u64,
    file: Option<File>,
    w: &'a dyn Work,
    fault: &'a Fault,
}

impl<'a> Src<'a> {
    fn new(e: &'a Entry, w: &'a dyn Work, fault: &'a Fault) -> Self {
        Self { e, left: e.size, file: None, w, fault }
    }
    fn get(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.w.tick(0)?;
        if self.file.is_none() {
            self.w.start(self.e);
            self.file = Some(File::open(&self.e.path)?);
        }
        let most = b.len().min(self.left.min(1 << 30) as usize);
        let n = self.file.as_mut().unwrap().read(&mut b[..most])?;
        if n == 0 {
            return Err(io::Error::other("ha cambiado mientras se comprimía"));
        }
        self.left -= n as u64;
        self.w.tick(n as u64)?;
        if self.left == 0 {
            self.file = None;
            self.w.end(self.e);
        }
        Ok(n)
    }
}
impl Read for Src<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if b.is_empty() || self.left == 0 {
            return Ok(0);
        }
        self.get(b).map_err(|e| {
            let cut = e.kind() == io::ErrorKind::Interrupted;
            note(self.fault, if cut { e } else { io::Error::new(e.kind(), format!("«{}»: {e}", self.e.name)) })
        })
    }
}

/// A donde apunta un enlace.
fn target(e: &Entry) -> io::Result<String> {
    Ok(std::fs::read_link(&e.path)?.to_string_lossy().into_owned())
}

type Out<'a> = BufWriter<Parts<'a>>;

fn zip<'a>(all: &[Entry], how: &How, out: Out<'a>, w: &dyn Work, fault: &Fault) -> io::Result<Out<'a>> {
    use zip::write::SimpleFileOptions;
    let mut z = zip::ZipWriter::new(out);
    let mut buf = vec![0; 256 << 10];
    for e in all {
        let mut o = SimpleFileOptions::default().unix_permissions(e.mode & 0o7777).last_modified_time(e.when.and_then(dos).unwrap_or_default());
        if e.what == What::Dir {
            z.add_directory(format!("{}/", e.name), o)?;
            continue;
        }
        o = match how.level {
            Level::Store => o.compression_method(zip::CompressionMethod::Stored),
            _ if e.what == What::File && stiff(e) => o.compression_method(zip::CompressionMethod::Stored),
            l => o.compression_method(zip::CompressionMethod::Deflated).compression_level(Some(deflate(l).into())),
        };
        // Con margen: lo que no se deja comprimir crece un poco.
        o = o.large_file(e.size >= 0xF000_0000);
        if !how.password.is_empty() {
            o = o.with_aes_encryption(zip::AesMode::Aes256, &how.password);
        }
        if e.what == What::Link {
            z.add_symlink(&*e.name, target(e)?, o)?;
            w.end(e);
            continue;
        }
        z.start_file(&*e.name, o)?;
        let mut r = Src::new(e, w, fault);
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                break;
            }
            z.write_all(&buf[..n])?;
        }
        if e.size == 0 {
            w.end(e);
        }
    }
    Ok(z.finish()?)
}

/// Un video o una foto ya van comprimidos: volver a hacerlo tarda mucho y no gana nada. Se prueba con tres trozos.
fn stiff(e: &Entry) -> bool {
    const BIT: u64 = 64 << 10;
    if e.size < 4 * BIT {
        return false;
    }
    let packed = |at: u64| -> io::Result<usize> {
        let mut f = File::open(&e.path)?;
        f.seek(SeekFrom::Start(at))?;
        let mut b = Vec::new();
        f.take(BIT).read_to_end(&mut b)?;
        let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(1));
        z.write_all(&b)?;
        Ok(z.finish()?.len())
    };
    [e.size / 8, e.size / 2, e.size - BIT].into_iter().all(|at| packed(at).is_ok_and(|n| n as u64 * 100 > BIT * 98))
}

fn deflate(l: Level) -> u32 {
    match l {
        Level::Store => 0,
        Level::Fast => 1,
        Level::Normal => 6,
        Level::Max => 9,
    }
}

/// El ZIP guarda la hora local, sin decir de donde.
fn dos(t: SystemTime) -> Option<zip::DateTime> {
    use chrono::{Datelike, Timelike};
    let t = chrono::DateTime::<chrono::Local>::from(t);
    zip::DateTime::from_date_and_time(t.year().try_into().ok()?, t.month() as u8, t.day() as u8, t.hour() as u8, t.minute() as u8, t.second() as u8).ok()
}

fn seven<'a>(all: &[Entry], how: &How, out: Out<'a>, w: &dyn Work, fault: &Fault) -> io::Result<Out<'a>> {
    use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderConfiguration, EncoderMethod, NtTime, SourceReader};
    let bad = |e: sevenz_rust2::Error| io::Error::other(e.to_string());
    let mut z = ArchiveWriter::new(out).map_err(bad)?;
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
    let mut methods: Vec<EncoderConfiguration> = Vec::new();
    if !how.password.is_empty() {
        methods.push(AesEncoderOptions::new(how.password.as_str().into()).into());
    }
    // Cada hilo lleva su propio diccionario: a mas nivel, menos hilos, para no comerse la memoria.
    methods.push(match how.level {
        Level::Store => EncoderConfiguration::new(EncoderMethod::COPY),
        Level::Fast => Lzma2Options::from_level_mt(1, cores.min(8), 8 << 20).into(),
        Level::Normal => Lzma2Options::from_level_mt(5, cores.min(4), 32 << 20).into(),
        Level::Max => Lzma2Options::from_level_mt(7, cores.min(2), 128 << 20).into(),
    });
    z.set_content_methods(methods);
    z.set_encrypt_header(true);
    let made = |e: &Entry| {
        let mut a = if e.what == What::Dir { ArchiveEntry::new_directory(&e.name) } else { ArchiveEntry::new_file(&e.name) };
        if let Some(t) = e.when.and_then(|t| NtTime::try_from(t).ok()) {
            (a.last_modified_date, a.has_last_modified_date) = (t, true);
        }
        let kind = if e.what == What::Dir { 0x10 } else { 0x20 };
        (a.has_windows_attributes, a.windows_attributes) = (true, if cfg!(unix) { kind | 0x8000 | (e.mode & 0xFFFF) << 16 } else { kind });
        a
    };
    for e in all.iter().filter(|e| e.what != What::File || e.size == 0) {
        if e.what == What::Link {
            // Como lo guarda 7-Zip en Linux: el destino es el contenido, y los permisos dicen que es un enlace.
            z.push_archive_entry(made(e), Some(io::Cursor::new(target(e)?))).map_err(bad)?;
        } else {
            z.push_archive_entry::<&[u8]>(made(e), None).map_err(bad)?;
        }
        w.end(e);
    }
    let mut files: Vec<&Entry> = all.iter().filter(|e| e.what == What::File && e.size > 0).collect();
    // Los parecidos, juntos: se comprimen mejor.
    files.sort_by_cached_key(|e| Path::new(&e.name).extension().map(|x| x.to_ascii_lowercase()));
    let mut rest = &files[..];
    while !rest.is_empty() {
        let mut sum = 0;
        let n = rest.iter().take_while(|e| { sum += e.size; sum <= BATCH }).count().max(1);
        let (now, later) = rest.split_at(n);
        z.push_archive_entries(now.iter().map(|e| made(e)).collect(), now.iter().map(|e| SourceReader::new(Src::new(e, w, fault))).collect()).map_err(bad)?;
        rest = later;
    }
    z.finish()
}

fn tar<'a>(all: &[Entry], how: &How, out: Out<'a>, w: &dyn Work, fault: &Fault) -> io::Result<Out<'a>> {
    fn fill<W: Write>(all: &[Entry], to: W, w: &dyn Work, fault: &Fault) -> io::Result<W> {
        let mut t = tar::Builder::new(to);
        for e in all {
            let mut h = tar::Header::new_gnu();
            h.set_mode(e.mode & 0o7777);
            h.set_mtime(e.when.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()));
            h.set_size(0);
            match e.what {
                What::Dir => {
                    h.set_entry_type(tar::EntryType::Directory);
                    t.append_data(&mut h, format!("{}/", e.name), io::empty())?;
                }
                What::Link => {
                    h.set_entry_type(tar::EntryType::Symlink);
                    t.append_link(&mut h, &e.name, target(e)?)?;
                    w.end(e);
                }
                What::File => {
                    h.set_entry_type(tar::EntryType::Regular);
                    h.set_size(e.size);
                    t.append_data(&mut h, &e.name, Src::new(e, w, fault))?;
                    if e.size == 0 {
                        w.end(e);
                    }
                }
            }
        }
        t.into_inner()
    }
    if how.level == Level::Store {
        return fill(all, out, w, fault);
    }
    fill(all, flate2::write::GzEncoder::new(out, flate2::Compression::new(deflate(how.level))), w, fault)?.finish()
}
