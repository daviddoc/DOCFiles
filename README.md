# DOCFiles

Gestor de archivos nativo, portable y rápido para Windows y Linux, hecho en Rust con `egui`.

**Estado:** versión 0.2 (fase 2). Ya copia, mueve, renombra, crea y borra. Es reciente: **pruébala antes con archivos de los que tengas copia.**

## Qué hace la 0.2

- Navegación por columnas, con el ratón o con el teclado.
- Pestañas normales y fijadas, que se recuerdan al cerrar.
- Uno o dos paneles: arrastra una pestaña al borde izquierdo o derecho.
- Arrastrar archivos entre paneles, y hacia y desde otros programas (Windows y Linux con Wayland).
- Las carpetas se actualizan solas cuando algo cambia en el disco.
- Barra lateral con favoritos, carpetas habituales y discos.

- Cortar, copiar y pegar, también con Dolphin y el Explorador. Un texto o una imagen del portapapeles se pega como archivo.
- Crear carpetas y archivos de una vez: `docs/2026/notas.md`. Si termina en `/`, solo carpetas.
- Papelera del sistema y deshacer (las últimas 50 operaciones, hasta cerrar el programa).
- Bandeja para reunir archivos de varias carpetas y copiarlos o moverlos juntos.
- Copias en cola por disco, que se pueden pausar y cancelar.

Al soltar archivos pregunta si copiar o mover; con `Ctrl` copia y con `Mayús` mueve. En Linux, si vienen de otro programa, puede preguntar aunque pulses la tecla.

Nunca sobrescribe por su cuenta. Los nombres repetidos se apartan, el resto sigue, y al final decides. Lo que sobrescribes va a la papelera; en un disco sin papelera se pierde.

## Teclado

| Tecla | Acción |
| --- | --- |
| Flechas | Moverse por las columnas |
| `Mayús` + flechas, `Ctrl+A` | Elegir varios |
| `Intro` | Entrar en la carpeta o abrir el archivo |
| `Ctrl+L` | Escribir una ruta |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copiar, cortar y pegar |
| `Ctrl+Z` | Deshacer |
| `F2` | Renombrar |
| `Ctrl+N` | Crear archivo o carpeta |
| `Supr` | A la papelera |
| `Mayús+Supr` | Borrar para siempre (pide confirmación) |
| `Ctrl+B` | Mostrar la bandeja |
| `Ctrl+Mayús+B` | Llevar la selección a la bandeja |
| `Ctrl+Mayús+C` | Copiar la ruta |
| `Ctrl+T` / `Ctrl+W` | Abrir o cerrar pestaña |
| `Ctrl+Tab` | Pestaña siguiente |
| `Ctrl+Mayús+P` | Fijar la pestaña |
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
