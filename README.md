# DOCFiles

Gestor de archivos nativo, portable y rápido para Windows y Linux, hecho en Rust con `egui`.

**Estado:** versión 0.1 (fase 1). Sirve para navegar, abrir y copiar. **Todavía no mueve, no borra y no renombra.**

## Qué hace la 0.1

- Navegación por columnas, con el ratón o con el teclado.
- Pestañas normales y fijadas, que se recuerdan al cerrar.
- Uno o dos paneles: arrastra una pestaña al borde izquierdo o derecho.
- Arrastrar archivos entre paneles, y hacia y desde otros programas (Windows y Linux con Wayland).
- Las carpetas se actualizan solas cuando algo cambia en el disco.
- Barra lateral con favoritos, carpetas habituales y discos.

Al copiar nunca sobrescribe: si el nombre ya existe, crea «nombre (2)».

## Teclado

| Tecla | Acción |
| --- | --- |
| Flechas | Moverse por las columnas |
| `Mayús` + flechas, `Ctrl+A` | Elegir varios |
| `Intro` | Entrar en la carpeta o abrir el archivo |
| `Ctrl+L` | Escribir una ruta |
| `Ctrl+T` / `Ctrl+W` | Abrir o cerrar pestaña |
| `Ctrl+Tab` | Pestaña siguiente |
| `Ctrl+Shift+P` | Fijar la pestaña |
| `Ctrl+\` | Uno o dos paneles |
| `Tab` | Pasar al otro panel |
| `Ctrl+H` | Archivos ocultos |
| `Alt+Inicio` | Carpeta personal |
| `F5` | Actualizar |
| `F12` | Medidas de rendimiento e informe |

Se cambian en `config.toml`, que se crea la primera vez que se abre el programa.

## Modo portable

Si junto al ejecutable hay un archivo `portable.flag` o `config.toml`, todo se guarda ahí. Si no, en `~/.config/docfiles` (Linux) o `%APPDATA%\DOCFiles` (Windows).

## Compilar

```sh
cargo test --workspace
cargo build --release
```

## Documentos

- [Requisitos (PRD)](docs/PRD.md)
- [Prototipo de la fase 0](prototipos/fase0)

Licencia [MIT](LICENSE).
