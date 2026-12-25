//! Un fallo por dentro (el de una biblioteca con un archivo retorcido, sobre todo) no tiene por que cerrar el programa: donde se pone esta
//! guarda se convierte en un error corriente.

use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};

thread_local!(static ON: Cell<u32> = const { Cell::new(0) });

/// Este hilo tiene quien recoja sus fallos, mientras esto viva.
pub struct Guard(());
impl Guard {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        ON.set(ON.get() + 1);
        Self(())
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        ON.set(ON.get() - 1);
    }
}

/// Si el fallo de este hilo ya lo recoge alguien.
pub fn guarded() -> bool {
    ON.get() > 0
}

/// `None`: ha fallado por dentro.
pub fn guard<T>(f: impl FnOnce() -> T) -> Option<T> {
    let _g = Guard::new();
    catch_unwind(AssertUnwindSafe(f)).ok()
}
