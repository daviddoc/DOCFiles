# PRD: Gestor de Archivos Nativo, Portable y de Alto Rendimiento

**Versión del documento:** 1.1 (22 de diciembre de 2026)

**Nombre de trabajo:** DOCFiles (provisional)

**Plataformas objetivo:** Windows 10/11 (x64) y Linux (x64/ARM64, X11 y Wayland)

**Stack principal:** Rust + `egui` (GPU-accelerated), confirmado en la fase 0

**Punto de partida:** proyecto nuevo, con rustyfiles (licencia MIT) como referencia y algún módulo copiado de él. Los cambios respecto a la versión 1.0 están en la sección 10.

---

## 1. Visión y Objetivos No Negociables

Construir un gestor de archivos multiplataforma orientado a la **eficiencia extrema y cero fricción**. El usuario debe poder localizar, previsualizar y operar sobre cualquier archivo local o remoto en milisegundos, minimizando el uso del ratón y eliminando tiempos de espera.

### Presupuesto Técnico (KPIs)

| Métrica | Objetivo | Estrategia |
| --- | --- | --- |
| **Tamaño del binario** | **≤ 22 MB** | Compilación en Rust (`opt-level="z"`, `lto="fat"`, `strip=true`), sin WebView ni librerías multimedia embebidas. Referencia medida: 5,4 MB el prototipo de la fase 0; 9,99 MB una lista mínima con las librerías principales enlazadas. |
| **Memoria privada (reposo)** | **≤ 80 MB** (ideal: 50 MB) | Listas virtualizadas, caché de miniaturas acotada y liberación agresiva de buffers. Se mide la memoria privada, no la residente, que incluye la del controlador gráfico. |
| **Memoria privada en la vista de iconos con miniaturas** | **≤ 100 MB** | Solo se guardan las miniaturas de la pantalla y las de una pantalla antes y otra después. Se sueltan al cambiar de vista o de carpeta. |
| **Fluidez de interfaz** | **60 – 120 FPS** | Renderizado directo en GPU (`wgpu`/`glow`) con virtualización estricta (soporte fluido para +100.000 archivos por carpeta). |
| **Tiempo de arranque** | **< 150 ms** | Carga perezosa (*lazy loading*) de conexiones de red, plugins externos e índice de *frecency*. |
| **Portabilidad** | **100% Real, desde la fase 1** | Modo portable automático si existe `config.toml` o `portable.flag` junto al ejecutable: configuración, *frecency*, sesiones, historial y cachés se guardan a su lado (cero escritura en Registro o `~/.config`). El programa solo cambia en `config.toml` la línea de un atajo cuando se cambia desde los ajustes; lo que cambia con el uso (pestañas, favoritos, orden) va a `sesion.toml`. Si esa carpeta es de solo lectura, se avisa y no se escribe en otro sitio. |

---

## 2. Diseño Visual y Principios UX ("Dark Utilitarian")

Diseño sobrio, denso y funcional inspirado en herramientas de ingeniería (Sublime Text, Blender, Linear). **Prohibido el *AI Slop*** (degradados decorativos, sombras difusas, *glassmorphism*, exceso de *padding* o animaciones lentas).

* **Paleta de colores base:**
* Fondo principal (listas): `#121214`
* Fondo secundario (barra lateral, pestañas, pie): `#18181B`
* Bordes estructurales (1px sólidos, sin sombras): `#27272A`
* Texto primario: `#E4E4E7` | Texto secundario (tamaños/fechas): `#A1A1AA`
* Color de acento (foco activo y selección): único tono sobrio personalizable (ej. `#3B82F6` o `#EAB308`).


* **Tipografía:** De entrada, Ubuntu en la interfaz y DejaVu Sans Mono en los paneles, las dos incluidas. El usuario elige la letra y el tamaño de cada una entre las del sistema. Tamaños y fechas, siempre en ancho fijo.
* **Cero animaciones bloqueantes:** Transiciones instantáneas (0 ms) o micro-feedback < 60 ms.
* **Sin modales intrusivos:** Renombrado *inline* directo sobre el nombre, búsquedas y paleta de comandos en barras flotantes descartables con `Esc`, y notificaciones no bloqueantes en la barra de estado.

---

## 3. Especificación Funcional

### 3.1. Layout, Pestañas y Navegación

* **Cuatro vistas:** detallada (la de entrada, con carpetas desplegables), lista, iconos con miniaturas y columnas. Cada carpeta recuerda la suya, y cada panel puede tener una distinta.
* **Miller Columns virtuales:** Navegación jerárquica horizontal con scroll fluido y columna derecha de vista previa integrada.
* **Barra de botones configurable:** cualquier acción o script, con separadores y huecos, en el orden que se quiera, y vuelta a los de siempre. Lo que no cabe pasa a un menú al final.
* **Dual Pane opcional (Drag-to-Split estilo Vivaldi):**
* Arranque en 1 panel por defecto con barra de pestañas superior.
* Arrastrar cualquier pestaña hacia el borde izquierdo o derecho del área de contenido muestra una zona de acoplamiento translúcida; al soltar, divide la ventana en 2 paneles independientes con divisor redimensionable.
* Arrastrar la última pestaña de vuelta o cerrarla colapsa automáticamente a 1 panel.


* **Gestión de Pestañas y Sesiones:**
* **Pestañas fijadas (*Pinned Tabs*):** Compactas a la izquierda, protegidas contra cierre accidental.
* **Favoritos / Anclados:** Barra lateral con carpetas fijadas, conexiones de red y unidades detectadas en caliente (*hot-plug*) con barra de espacio libre y botón de expulsión segura.
* **Workspaces:** Guardar y restaurar conjuntos completos de pestañas, pestañas fijadas y estado de paneles (1 o 2).


* **Breadcrumbs interactivos:** Clic en cada segmento para subir, desplegable para carpetas hermanas y `Ctrl+L` para edición directa de rutas (locales o `smb://`, `ftp://`, `ftps://`, `sftp://`).

### 3.2. Vista Previa (Inline + Quick Look)

* **Preview integrado:** La última columna de las *Miller columns* muestra el archivo seleccionado al instante.
* **Quick Look con `Mayús+Espacio`** (`Espacio` marca: ver §8):
* Sobre un **archivo:** Abre/cierra un visor flotante centrado para lectura rápida (código con resaltado ligero, imágenes PNG/JPG/WebP, metadatos).
* Sobre una **carpeta:** Muestra una ficha instantánea con tamaño total calculado en vivo, conteo de elementos y fecha de modificación.


* **Texto elegible:** en texto, código, documentos, hojas y PDF se elige con el ratón y se copia con `Ctrl+C`.
* **Cancelación inmediata:** Todo cambio de foco dispara un `CancellationToken` que aborta la lectura/decodificación previa al milisegundo.
* **Extensibilidad ligera:** Formatos pesados (vídeo, PDF, Office) se delegan a binarios externos opcionales en el `PATH` o en una carpeta local `/tools` (ej. FFmpeg, Poppler), manteniendo el ejecutable principal diminuto.

### 3.3. Motor de Operaciones y Copia Secuencial

* **Cola FIFO por destino:** Los *trabajos* de copia y movimiento se ejecutan **uno detrás de otro** en cada disco físico o destino de red. Dos trabajos que no comparten disco ni servidor pueden avanzar a la vez.
* **Paralelismo dentro de cada trabajo:** En SSD, los archivos pequeños de un mismo trabajo se copian con varios hilos. En discos mecánicos se copia de uno en uno. En red, pocas transferencias simultáneas y configurables.
* **Ruta rápida nativa vs. Streaming VFS:**
* Local-a-Local: llamadas nativas del SO (`CopyFileEx` en Windows; en Linux, `copy_file_range` por bloques, para informar del progreso y poder cancelar, con copia normal como alternativa si el sistema de archivos no lo admite).
* Red (SMB/SFTP/FTP): *streaming* con buffers ajustables (256 KB – 1 MB) con soporte de pausa/reanudación cuando el servidor lo permite.


* **Resolución diferida de conflictos:** Si ocurre una colisión de nombres en medio de una cola, **no se pausa el lote**. El conflicto se aparta al final y, al terminar el resto, se muestra una vista compacta lado a lado (tamaño, fecha y miniatura) con acciones rápidas (*Renombrar*, *Sobrescribir si es más nuevo*, *Aplicar a todos*).
* **Verificación de integridad:** Opción en la cola para verificar copias críticas mediante hash **BLAKE3**.
* **Seguridad de los datos (no negociable):**
* Se copia a un archivo temporal en la carpeta de destino y se renombra al terminar: nunca queda a la vista un archivo a medias con el nombre definitivo.
* Al mover entre discos, el original se borra solo cuando la copia está completa y comprobada.
* Nada se sobrescribe sin una decisión explícita del usuario.
* Cada trabajo queda anotado en un diario: si el programa se cierra a mitad, al volver a abrirlo se informa de lo que quedó pendiente.
* Estas reglas tienen tests automáticos (disco lleno, permisos, cancelación, nombres repetidos, enlaces simbólicos, carpeta dentro de sí misma).


* **Operaciones avanzadas:**
* **Bandeja temporal (*Shelf*):** Zona colapsable para acumular archivos de distintas rutas y operarlos juntos.
* **Renombrado masivo (*Bulk Rename*):** Pasos encadenados (reemplazar con o sin regex, insertar o quitar, numerar, fecha de hoy, de modificación o de la foto, mayúsculas, plantilla), combinaciones guardadas y vista previa en vivo de cada nombre, con los repetidos y no válidos señalados.
* **Deshacer (`Ctrl+Z`):** Historial reversible para renombrados y movimientos locales.
* **Papelera nativa:** `Supr` envía a la papelera del SO (`trash`); `Shift+Supr` elimina definitivamente.
* **Comparar y sincronizar paneles:** Con dos paneles, una ventana con las diferencias, también de las subcarpetas (falta, sobra, más nuevo, distinto), y dos formas de llevarlas de un lado a otro: solo actualizar o en espejo.



### 3.4. Micro-interacciones de Cero Fricción

* **Creación rápida con rutas anidadas:** Un único input *inline* (`Ctrl+N`) que crea carpetas intermedias y archivo de golpe (`docs/2026/notas.md`) o solo carpeta si termina en `/`.
* **Pegar portapapeles como archivo (`Ctrl+V`):** Si el portapapeles contiene una imagen o texto plano, genera automáticamente `paste_YYYY-MM-DD_HHMMSS.png` o `.txt` en la carpeta activa.
* **Filtro en vivo:** Empezar a escribir en cualquier lista filtra los elementos visibles al instante sin abrir diálogos. Por eso ninguna letra suelta es un atajo.
* Con el filtro activo, `Espacio` escribe un espacio. `Enter` abre lo elegido (al principio, lo primero de la lista). Una flecha devuelve el foco a la lista filtrada, donde `Mayús+Espacio` abre Quick Look y `Espacio` marca. `Esc` borra el filtro.
* **Modo Vim opcional** (desactivado por defecto): `H J K L` navegan y solo se filtra con `/`.


* **Búsqueda paralela + Frecency:** Búsqueda recursiva multihilo (estilo `fd`) y salto instantáneo a carpetas frecuentes (estilo `zoxide`).
* **Spring-loaded folders/tabs:** Mantener un archivo arrastrado ~400 ms sobre una carpeta o pestaña la abre/activa automáticamente.
* **Drag & Drop bidireccional con el SO:** Arrastrar archivos hacia y desde aplicaciones externas (navegadores, editores, chat). Una imagen arrastrada desde el navegador se guarda como archivo, con su nombre. Al enviar, el programa de destino decide si copia o mueve; DOCFiles nunca borra el original por su cuenta.
* **Live Sync (File Watcher):** Actualización automática en tiempo real (`inotify` / `ReadDirectoryChangesW`) preservando scroll y selección.
* **Extras ligeros:** Selección por patrón (`*.ext`), menú contextual híbrido (propio ultrarrápido + acceso al menú nativo del SO), "Abrir con..." con memoria de uso, herramientas externas configurables y "Abrir terminal aquí".

---

## 4. Arquitectura de Software (Rust Workspace)

```text
file-manager/
├── Cargo.toml                 # Workspace + perfiles de optimización agresiva
├── config.toml                # Configuración portable (atajos, tema, favoritos, tools)
└── crates/
    ├── core-vfs/              # Trait VfsProvider: Local, local y core-remote (FTP/FTPS propio, SMB con smb2 o Windows); después ZIP/TAR
    ├── core-ops/              # Actor de cola FIFO, copias nativas, conflictos, BLAKE3, Undo
    ├── core-search/           # Búsqueda paralela propia, filtro, índice frecency
    ├── core-preview/          # Pipeline asíncrono con CancellationToken (texto, imagen, /tools)
    ├── platform/              # Lo propio de cada SO: arrastre, portapapeles, papelera, unidades, terminal
    └── app-ui/                # Interfaz egui, virtualización, Miller columns, drag-to-split

```

### Abstracciones Clave

1. **Capa VFS Unificada (`core-vfs`):** Todas las fuentes implementan un mismo *trait* (`list_dir`, `stat`, `open_read`, `open_write`, `mkdir`, `remove`, `rename`), declara qué admite cada una (reanudar, renombrar en el servidor, permisos) y acepta cancelación. La UI y el motor de copia operan de forma idéntica sobre discos locales, servidores SMB/FTP y archivos `.zip`/`.tar`.
2. **Árbol de Layout (`app-ui`):**
```rust
enum PaneLayout {
    Single(TabGroup),
    Split { left: TabGroup, right: TabGroup, ratio: f32 },
}

```


3. **Comunicación sin bloqueos:** La UI nunca ejecuta I/O en el hilo de renderizado. Toda lectura de directorio, cálculo de tamaño o preview corre en un *pool* de hilos de trabajo y envía actualizaciones mediante canales acotados (*bounded channels*) que despiertan el repintado de `egui`.
4. **Arrastre del sistema (`platform`):** `winit` 0.30, la base de `egui`, no implementa el arrastre en Wayland, y en ningún sistema permite iniciarlo hacia fuera. Se resuelve con un módulo propio que comparte la conexión de la ventana:

| Sistema | Recibir | Enviar | Estado |
| --- | --- | --- | --- |
| Linux, Wayland | Módulo propio (`wl_data_device`) | Módulo propio | Probado en la fase 0, también en el equipo real |
| Windows | Destino OLE propio, que da la posición y entiende las imágenes del navegador | OLE (`SHDoDragDrop`) | Probado en la fase 1 con el Explorador |
| Linux, X11 | XDND | XDND | Fase 6. Hasta entonces, solo dentro de la ventana |

### Librerías de red

| Protocolo | Librería | Motivo |
| --- | --- | --- |
| FTP / FTPS | Propio, con `rustls` y `ring` para el cifrado | `suppaftp` funcionaba, pero sumaba 1,2 MB al ejecutable por las librerías que arrastra |
| SFTP | `russh` + `russh-sftp`, si hace falta | Aplazado: el usuario no lo usa, y el ejecutable está cerca del límite |
| SMB 2/3 | `smb2` | Rust puro y con licencia MIT/Apache, en lugar de `libsmb2`, que está en C. Solo en Linux: Windows ya lo trae |

En Windows, las rutas `\\servidor\recurso` se abren además con el cliente del propio sistema.

### Código reutilizado de rustyfiles

| Módulo de origen | Uso en DOCFiles | Estado |
| --- | --- | --- |
| `rf-convert/doc.rs`, `doc_read.rs` y parte de `text.rs` | Leer documentos de Word y LibreOffice y libros EPUB (`core-docs`) | Copiado en la 0.4.1 |
| `rf-core/rename.rs` | Renombrado masivo | No se usa: es propio, en `core-rename` |
| `rf-core/panecompare.rs` | Comparación de paneles | No se usa. Hecho de nuevo en `core-ops`, para comparar también servidores y comprobar cada cambio antes de sincronizar |

Hasta la 0.4.0 no se había copiado nada: la papelera, la bandeja, la ordenación y todo lo demás están escritos de cero, con rustyfiles como referencia. También se usa `rarchive`, la librería del mismo autor para RAR y 7Z.

Cada archivo copiado indica su origen y sus cambios, y la licencia MIT de Özer Güzel va en `crates/core-docs/LICENSE-rustyfiles` y junto al ejecutable. No se sigue la rama del proyecto original: se toma una copia de una versión concreta.

---

## 5. Mapa de Atajos de Teclado (Default)

| Categoría | Atajo | Acción |
| --- | --- | --- |
| **Navegación** | `Flechas` | Moverse: entrar y subir en columnas, desplegar y plegar en la detallada, y en las cuatro direcciones en lista e iconos |
|  | `Ctrl+1` a `Ctrl+4` | Vista de iconos, lista, detallada y columnas |
|  | `Ctrl` + rueda | Tamaño de los iconos |
|  | `Espacio` | Marcar o desmarcar (la bandeja), sin mover el cursor |
|  | `Mayús+Espacio` | **Quick Look** (visor flotante para archivo / ficha de tamaño para carpeta) |
|  | `Ctrl+L` | Editar ruta en *breadcrumbs* |
|  | `Ctrl+P` | Salto rápido por *frecency* (estilo `zoxide`) |
|  | `Ctrl+F` | Búsqueda recursiva paralela en carpeta actual |
|  | `Ctrl+Shift+F` | Elegir un lugar, un remoto o un disco y buscar dentro |
|  | Escribir directo o `/` | Filtro en vivo en la carpeta actual (`Esc` lo borra) |
|  | `Tab`, en el buscador o con un filtro | Pasar del texto a la lista |
|  | `Ctrl+K` | Paleta de comandos, con los ajustes |
|  | `Ctrl` y `+`, `-`, `0` o la rueda | Zoom de la vista previa |
|  | `Ctrl+AvPág` / `Ctrl+RePág` | Página u hoja siguiente / anterior de la vista previa |
|  | `Ctrl+Espacio` | Reproducir o parar el audio o el vídeo |
|  | `Ctrl+←` / `Ctrl+→` | Atrasar o adelantar 5 segundos lo que se reproduce |
|  | `Ctrl+U` | Ver el código de un SVG o el texto de un CSV |
|  | `Ctrl+,` | Ajustes |
|  | `Ctrl+Shift+D` | Tema claro u oscuro |
|  | `Ctrl+Shift+A` | Invertir la selección |
| **Pestañas y Paneles** | `Ctrl+T` / `Ctrl+W` | Nueva pestaña / Cerrar pestaña |
|  | `Ctrl+Shift+W` | Volver a abrir la última pestaña cerrada |
|  | `Tab` | Cambiar foco entre panel izquierdo y derecho (en Dual Pane) |
|  | `F3`, `Ctrl+\` | Alternar Dual Pane por teclado (complemento al drag-to-split) |
| **Operaciones** | `Ctrl+N` | Crear archivo o carpeta (soporta rutas anidadas `a/b/c.txt`) |
|  | `F2` | Renombrado *inline* (`Shift+F2` para renombrar en bloque) |
|  | `Ctrl+C` / `X` / `V` | Copiar / Cortar / Pegar (o crear archivo desde portapapeles) |
|  | `Ctrl+Z` | Deshacer última operación local |
|  | `Supr` / `Shift+Supr` | Papelera del SO / Borrado permanente |
|  | `Ctrl+B` / `Espacio` | Mostrar la bandeja / Marcar, que es llevar a la bandeja |
|  | `Ctrl+Shift+C` | Copiar ruta completa al portapapeles |
|  | `Ctrl+Shift+T` | Abrir terminal del sistema en la carpeta actual |
|  | `Menú`, `Shift+F10` | Menú contextual, también en el buscador |

Todos los atajos de acciones se pueden cambiar en los ajustes o en `config.toml`. Si dos puestos a mano coinciden, el programa lo avisa al arrancar.

### 5.1. Selector de archivos del sistema (en la 0.10.0)

En Linux, DOCFiles puede sustituir al cuadro de abrir y guardar de otros programas, con la interfaz `org.freedesktop.impl.portal.FileChooser` de XDG Desktop Portal. Es la misma ventana en otro modo, no un programa aparte.

* **Aspecto:** como el cuadro de KDE, sin el botón de marcadores: atrás, adelante, subir e inicio; las vistas y el zoom; vista previa; ajustes; la barra lateral de DOCFiles; nombre, tipo de archivo y extensión automática; Guardar y Cancelar.
* **Teclado:** los atajos que el usuario tenga en DOCFiles. Al elegir una carpeta con un buscador, el teclado vuelve al nombre, e `Intro` guarda.
* **Procesos:** D-Bus arranca `docfiles --portal`, sin ventana, que abre un `docfiles --elegir` por cada petición y se cierra a los dos minutos sin ninguna. El cliente de D-Bus es propio (`platform/src/bus.rs`).
* **Que nadie se quede sin poder guardar:** el que atiende es una copia en `~/.local/share/docfiles`, y si la ventana falla se pasa la petición al cuadro de KDE, al de GTK o al de GNOME.
* **La ventana que lo pide:** en Wayland, el cuadro queda unido a ella con `xdg-foreign`.
* **Servidores:** para abrir se trae una copia. Para guardar no se ofrecen.
* **Alcance:** los programas que usan el portal. Los de KDE llevan su propio cuadro. Hace falta `xdg-desktop-portal` 1.20.1, la primera que mira en la carpeta personal.

### 5.2. Los cuadros de abrir y guardar de Windows (en la 0.12.0)

Windows no deja sustituir su cuadro. Con uno delante, `Ctrl+G` abre debajo un buscador pequeño con las carpetas de DOCFiles; al elegir, el cuadro va a esa carpeta.

* **Cómo:** sustituye el nombre por la carpeta con los mensajes de la casilla que usa el teclado, acepta y devuelve el nombre que había. No entra nada en el otro programa.
* **Cuándo:** solo si reconoce el cuadro, por sus controles. La combinación se reserva mientras hay uno delante y se suelta después.
* **Si no va:** lo comprueba mirando la casilla. Si el cuadro no ha cambiado, deja todo como estaba y copia la ruta.
* **Alcance:** no llega a los programas de administrador ni a los que tienen un cuadro propio, y no ofrece carpetas remotas de FTP.

---

## 6. Hoja de Ruta de Implementación

| Fase | Versión | Entregables Principales | Criterio de Salida (Done) |
| --- | --- | --- | --- |
| **Fase 0** | prototipo | Arrastre real en Wayland en ambos sentidos y **drag-to-split** en `egui`. | **Superada**, también en el equipo real (KDE con Wayland, Intel UHD 770). |
| **Fase 1** | `v0.1` | Workspace Rust + `egui`, **modo portable (`config.toml`)**, tema oscuro utilitario, *Miller columns* virtualizadas, pestañas, pestañas fijadas, **drag-to-split (Vivaldi)**, **Drag & Drop con el SO** (Wayland y Windows), **File Watcher en tiempo real** y barra lateral con lugares, discos y favoritos. Solo copia: todavía no mueve ni borra. | Abrir carpeta con 50.000 archivos a 60+ FPS, dividir/colapsar paneles arrastrando pestañas y arrastrar archivos hacia y desde Dolphin, el Explorador y el navegador. |
| **Fase 2** | `v0.2` | `core-ops`: cola secuencial FIFO, copias nativas del SO, resolución diferida de conflictos, `Ctrl+Z`, papelera nativa, creación anidada (`Ctrl+N`), *Shelf*, diario de operaciones y elección entre copiar y mover al arrastrar. | Copiar lotes grandes sin bloquear UI ni pausar ante colisiones, y pasar todos los tests de seguridad de los datos de la sección 3.3. **Superada**, también en el equipo real. |
| **Fase 3** | `v0.3` | `core-search` (propio, sin librerías), *frecency*, Paleta de comandos (`Ctrl+K`), filtro en vivo y modo Vim opcional. | Localizar y abrir cualquier archivo frecuente en < 3 pulsaciones sin usar el ratón. **Superada** en el entorno de desarrollo (`Ctrl+P`, `Intro`) y en el equipo real. |
| **Fase 4** | `v0.4` | `core-preview`: columna integrada + **Quick Look (`Espacio`)** con cancelación inmediata, soporte texto/imagen nativo y puente a `/tools` externos. | Navegar rápido por carpetas de imágenes/código sin *stuttering* ni fugas de RAM. **Superada** en el entorno de desarrollo; falta el equipo real. |
| **Fase 5** | `v0.5` | Red: SMB (`smb2` en Linux, el propio sistema en Windows), FTP y FTPS (cliente propio), en la 0.5.0. Comprimidos como carpetas de solo lectura y verificación BLAKE3 opcional, en la 0.5.1. Reproducción de vídeo en la vista previa, en la 0.5.2. | Arrastrar archivos entre local, SMB y ZIP usando la misma cola secuencial. **Superado** en el entorno de desarrollo, y SMB en el equipo real. |
| **Aspecto** | `v0.7` | 0.7.0: barra superior (atrás, adelante, inicio, vistas, buscar, ajustes), barra lateral por secciones que se ocultan (Lugares, Remotos, Recientes, Dispositivos) con iconos de tamaño configurable, iconos del tema del sistema, importar los lugares de Dolphin, letra y tamaño de la interfaz y de los paneles (DejaVu Sans Mono incrustada, de entrada en los paneles), carpeta y disposición al abrir. 0.7.1: vistas de lista, detallada (la de entrada, con carpetas desplegables) e iconos con miniaturas, además de las columnas, con zoom y recordadas por carpeta. | Los presupuestos de memoria, medidos con cada vista. |
| **Comparar** | `v0.8` | Comparar dos paneles, también en las subcarpetas; sincronizar en espejo o solo actualizar. Siempre con la lista de cambios delante. Lo que sobra en el destino se borra del todo si es un servidor, y va a la papelera si es este equipo. | Sincronizar una carpeta con un servidor SMB sin perder nada que no se haya enseñado antes. |
| **Fase 6** | `v1.0` | *Bulk Rename* (en la 0.6.0), abrir vídeos de un servidor sin copiarlos (en la 0.6.1), menú del sistema dentro del contextual, scripts propios y avisos de licencia (en la 0.9.0), Workspaces y *builds* portables Win/Linux. | Binario release ≤ 20 MB en Windows y Linux, probado en uso diario. |

---

Tamaño, memoria y arranque se miden al cerrar **cada** fase, no solo al final.

---

## 7. Configuración de Compilación (Release)

Base obligatoria en el `Cargo.toml` raíz para garantizar el presupuesto de tamaño desde el día uno:

```toml
[profile.release]
opt-level = "z"       # Optimizar para tamaño mínimo de binario
lto = "fat"           # Link-Time Optimization completa entre crates
codegen-units = 1     # Máxima optimización de código
panic = "abort"       # Elimina tablas de unwinding
strip = true          # Elimina símbolos de depuración del ejecutable final

```

* Si `opt-level = "z"` frena la decodificación de imágenes, BLAKE3 o la compresión, se sube a `3` solo en esas librerías (`[profile.release.package.<nombre>]`), midiendo antes y después.
* Con `panic = "abort"`, un fallo en cualquier hilo cierra el programa entero. Por eso son obligatorios el archivo temporal y el diario de operaciones de la sección 3.3.
* **Linux:** se distribuye un ejecutable suelto, sin AppImage.

---

## 8. Riesgos

| Riesgo | Impacto | Respuesta |
| --- | --- | --- |
| Equipos sin aceleración gráfica superan los 80 MB de memoria | Bajo | Se acepta: es el coste de dibujar por software. |
| Pérdida de datos por un error propio al copiar, mover o borrar | Muy alto | Reglas y tests de la sección 3.3. Uso con archivos de prueba hasta superar la fase 2. |
| El binario supera los 22 MB | Medio | Medir en cada fase. Primeros recortes: resaltado de sintaxis y formatos de imagen poco usados. |
| Diferencias entre servidores SMB y NAS | Medio | Probar con los servidores que se vayan a usar de verdad al empezar la fase 5. |
| `egui` cambia su API con frecuencia | Bajo | Fijar la versión y actualizar entre fases. |

---

## 9. Resultado de la Fase 0

### En el equipo real

KDE con Wayland, GPU Intel UHD 770, 22 de diciembre de 2026. Las seis pruebas, correctas.

| Medida | Resultado |
| --- | --- |
| Primer fotograma | 52 ms |
| Memoria privada | 33 MB |
| Desplazar 100.000 elementos | 0,62 ms de CPU por fotograma |

### En el entorno de desarrollo

Prototipo ejecutado en KWin 5.27 (Wayland), con dibujo por software y sin tarjeta gráfica.

| Prueba | Resultado |
| --- | --- |
| Recibir archivos de Dolphin, con tildes y espacios en el nombre | Correcto |
| Enviar archivos a Dolphin (ofrece mover, copiar o enlazar) | Correcto |
| Enviar un archivo a una web en Chromium | Correcto: la página leyó su contenido |
| Recibir una imagen de Chromium | Correcto: archivo idéntico y con su nombre |
| Arrastrar un archivo de un panel a otro | Correcto |
| Dividir arrastrando una pestaña y volver a un panel | Correcto |
| Desplazar 100.000 elementos | 0,83 ms de CPU por fotograma |
| Primer fotograma | 50 ms |
| Memoria privada | 55 MB, con la lista de 100.000 elementos abierta |
| Tamaño del ejecutable | 5,4 MB |

**Sin probar todavía:** escalado fraccionario, Firefox, arrastre en X11 y Windows.

### Fase 1 (versión 0.1.0), en el entorno de desarrollo

| Prueba | Linux (KWin 5.27, sin GPU) | Windows (servidor de GitHub, sin GPU) |
| --- | --- | --- |
| Arrastrar hacia y desde Dolphin o el Explorador | Correcto | Correcto |
| Arrastrar dentro de la ventana | Correcto | Correcto |
| Recibir una imagen de Chromium | Correcto | Sin probar |
| Desplazar 100.000 archivos reales | 60 FPS, 0,76 ms de CPU por fotograma | Sin probar |
| Copiar 60.000 archivos y cancelar a medias | Correcto, sin restos | Sin probar |
| Memoria privada | 83 MB con 100.000 archivos abiertos | 63 MB con una carpeta pequeña |
| Tamaño del ejecutable | 5,9 MB | 4 MB |

**En el equipo real, Linux** (KDE con Wayland, Intel UHD 770, escala 1,1): primer fotograma en 30 ms, 25 MB de memoria privada y 60 FPS al desplazar 1150 elementos.

**Windows sin tarjeta gráfica (0.1.1):** con DirectX por software, 96 MB de memoria privada. En el equipo real, dentro de una máquina virtual con Windows 11: primer fotograma en 202 ms, 101 MB, 32 FPS sin tarjeta gráfica, y arrastre correcto con el Explorador en ambos sentidos.

### Fase 2 (versión 0.2.0), en el entorno de desarrollo

| Prueba | Linux (KWin 5.27) | Windows Server |
| --- | --- | --- |
| Tests automáticos de seguridad de los datos | Correctos | Correctos |
| Renombrar, crear, papelera y deshacer | Correcto | Correcto |
| Cortar, copiar y pegar con otros programas | Correcto, con Dolphin | Correcto, con el portapapeles del sistema |
| Pegar texto o imagen como archivo | Texto probado | Imagen probada |
| Arrastrar al Explorador sin perder el original | No aplica | Correcto |
| Pausar, cancelar y cortar el programa a mitad de 6 GB | Correcto, sin restos | Sin probar |
| Copiar 60.000 archivos de 2 KB / deshacerlo | 2,3 s / 0,4 s | Sin probar |
| Memoria privada, carpeta pequeña | 41 MB | 65 MB con OpenGL, 97 MB con DirectX por software |
| Tamaño del ejecutable | 6,3 MB | 6,3 MB |

### Fase 3 (versión 0.3.0), en el entorno de desarrollo

| Prueba | Resultado |
| --- | --- |
| Buscar en un disco entero de 806.552 elementos, con 2 núcleos | 6,3 s la primera lectura; entre 0,1 y 0,3 s cada cambio de texto |
| Memoria del índice de esa búsqueda | 28 MB; al cerrar el buscador se devuelve al sistema la mayor parte |
| Escribir un filtro de 6 letras en una carpeta de 100.000 archivos | 120 ms de CPU en total |
| Escribir una orden e `Intro` sin pausa | Correcto: `Intro` espera a la respuesta de lo escrito |
| Filtro, paleta, búsqueda y frecuentes en Windows Server | Correctos, con DirectX y con OpenGL |
| Tamaño del ejecutable | 6,4 MB |

### Búsqueda en Windows (versión 0.3.1), disco `C:` de 1.466.000 elementos

| Prueba | Windows Server, 4 núcleos |
| --- | --- |
| Primera lectura, con el disco en frío | 386 s (disco virtual lento) |
| **En el equipo real**, máquina virtual con Windows 11 y 138.395 elementos | 13,8 s la primera vez y 0,5 s la siguiente |
| Lectura siguiente | 6,6 s |
| Cambiar el texto | entre 0,5 y 1,1 s |
| 32 hilos en lugar de 4 | No mejora en frío (409 s) y empeora después (15,5 s) |

El informe (`F12`) anota lo que tarda cada búsqueda. La vista previa sube el ejecutable a unos 7,7 MB en Linux.

### Versión 0.20.0 (agrupar por fecha solo los archivos)

| Prueba | Resultado |
| --- | --- |
| Solo archivos, con y sin carpetas primero | Las carpetas, en su grupo: delante o al final. Dentro, el orden elegido, o de la A a la Z si así está en los ajustes |

### Versión 0.19.0 (progreso en el icono de la barra de tareas)

En Windows, `ITaskbarList3` y `FlashWindowEx`. En Linux, la señal `com.canonical.Unity.LauncherEntry.Update`, que entienden Plasma, Dash to Dock y Plank. Va en un hilo propio: minimizada en Wayland, la ventana no se dibuja ni sabe que ya no se tiene delante.

| Prueba | Resultado |
| --- | --- |
| Copia de 28 s a un FTP lento con la ventana minimizada, en Plasma 5.27 | El icono se rellena hasta el final, avisa y a los 5 s se queda como estaba |
| La misma, con un nombre repetido | Se queda marcado, y se quita al volver a la ventana |
| Buscar duplicados entre una carpeta y el FTP lento | Enseña lo leído |
| Copiar 4,5 GB en Windows con la ventana minimizada (automática) | Windows 11 dibuja una línea bajo el icono, con el color de realce. Al acabar parpadea y se queda marcado hasta volver; con algo por decidir, línea amarilla |

### Versión 0.18.0 (grupos por fecha, orden por carpeta, preguntas a la vista, actividad e informes)

| Prueba | Resultado |
| --- | --- |
| Grupos por fecha con cualquier día de hoy (test, 40 días seguidos) | Nunca se repite ni se desordena un título |
| Colocación de los grupos en detallada, lista e iconos (test) | Nada se pisa, y se dibuja todo lo que se ve |
| Modificar un archivo antiguo con la carpeta abierta | Pasa solo a «Hoy», el primero, con «Ahora mismo» |
| Pulsar en el otro panel el elemento que ya estaba elegido | Pasa el foco |
| Desmontar una unidad con dos pestañas abiertas en un panel | El panel se cierra en menos de 5 s y se avisa |
| Parar un servidor FTP con su carpeta a la vista, y volver a encenderlo | A los 17 s dice «Sin conexión»; en menos de 9 s desde que vuelve, enseña la carpeta |
| Sincronizar con «Copiar» y «Sustituir» tachados | Solo se borra lo que sobra |
| Pestañas de la ventana normal en la de guardar, y `Ctrl+G` dos veces | Salen con la de delante marcada; va a cada una sin tocar el nombre escrito |
| Cuentas de cada elemento al acabar, en todas las pruebas de copiar, mover, sincronizar y duplicados, también con SMB, FTP y FTPS (test) | Cuadran con lo que ha pasado en el disco |
| Sincronizar con un archivo que desaparece, y reintentar | Falla solo ese, no se borra lo que sobra; al reintentar se hacen los 5 que faltaban |
| Copiar 80.000 archivos con la lista desplegada, y otra vez encima (80.000 nombres repetidos) | 78 MB de memoria privada |

### Versión 0.17.1 (color de las carpetas)

| Prueba | Resultado |
| --- | --- |
| Carpetas con el esquema KritaDarker y los iconos nuevos de Breeze | `#53728e`, como en Dolphin; antes, `#a0a0a0` |

### Versión 0.17.0 (tema claro y bandeja)

| Prueba | Resultado |
| --- | --- |
| Contraste de los textos y colores con cada fondo, en los dos temas (test) | 4,5 a 1 o más, lo que pide la WCAG |
| Cambiar de tema en KDE con las ventanas abiertas: listas, vista previa, menú, buscador, renombrar, ajustes, ayuda | Al momento, y todo se lee |
| Aviso a KDE al cambiar el icono | Llega al bus de la sesión |
| Duplicados en `/usr`: 178.058 archivos, 9,2 GB, sin nada en memoria | Menos de 24 s: 12.212 de más. Leyendo por carpetas; en desorden, a los 32 s iba por el 31 % |
| Dos archivos de 700 MB que se diferencian en un byte del medio | No salen como duplicados |
| Duplicados entre una carpeta del equipo y una de un servidor SMB, y quitar uno del servidor | Bien; avisa de que se borra del todo |
| Quitar cuando el que se queda, o el que sobra, ha cambiado (test) | No se toca nada |

### Versión 0.16.0 (versiones numeradas)

| Prueba | Resultado |
| --- | --- |
| Qué versión es más nueva, y datos que no cuadran: otra etiqueta, otro sistema, otro tamaño, otra dirección, sin suma | No se ofrece nada |
| Subir la versión y publicar, con un `gh` simulado: borrador, ya publicada, incompleta | Solo se sube a un borrador |
| Windows, con escritorio: buscar, descargar, sustituir y reiniciar | Pasa en cada compilación (`pruebas/actualizar.ps1`) |

### Versión 0.15.3 (memoria de lo que se abre y del vídeo)

| Prueba | Resultado |
| --- | --- |
| **En el equipo real, Linux:** memoria propia de DOCFiles | 30 MB recién abierto; Dolphin, 40 MB |
| Lo que se abre desde DOCFiles, con systemd | En su grupo desde antes de empezar, con todo lo que abra (se comprueba en cada compilación) |
| FFmpeg, imagen de 1080p y de 4K: 16 hilos y 4 hilos | 255 y 167 MB; 577 y 293 MB |
| 4K HEVC de 10 bits a 21 Mbit/s con 4 hilos, en dos núcleos sin tarjeta gráfica | 9,2 s para 8 s de vídeo; con 16 hilos, 8,3 s |
| Si la imagen no llega a tiempo durante 2 s | Se quita el tope de hilos y sigue por el mismo punto |
| Un minuto en pausa | FFmpeg se cierra. Al seguir, el sonido empalma sin repetirse ni saltar |

### Versión 0.15.2 (la ayuda, al día y a la vista)

| Prueba | Resultado |
| --- | --- |
| `ayuda.html` y `LICENCIAS.txt` antiguos junto al programa | Se ponen al día al abrir. Si no están, no se crean; si no son de DOCFiles, no se tocan |
| Ayuda desde los ajustes: abrirla, «Primeros pasos» y «Todos los atajos» | Funciona, y al cerrarla se vuelve a los ajustes |

### Versión 0.15.1 (comprimidos a la vista, selección con ratón e icono)

| Prueba | Resultado |
| --- | --- |
| Buscador: `Tab` y `↑` vuelven al texto, con todo marcado, en `Ctrl+F` y `Ctrl+Mayús+F`; lo escrito justo detrás lo sustituye | Funciona. Antes el foco volvía, pero no se dibujaba hasta la tecla siguiente |
| Vista detallada: recuadro desde una fila o desde un hueco, sumar con `Ctrl`, y seguir al llegar al borde (301 archivos) | Funciona |
| Arrastrar varios desde el nombre | Igual que antes |
| Marcas de comprimido en detallada, columnas, dos pestañas y dos paneles | Se ven |

### Versión 0.15.0 (actualizaciones)

| Prueba | Resultado |
| --- | --- |
| Linux (KDE): aviso, descarga, sustituir el ejecutable en marcha y reiniciar | Vuelve a la misma carpeta |
| Cancelar la descarga a medias, y una descarga cambiada, corta o larga | Sigue la versión de antes, sin restos |
| Windows, con escritorio: apartar el `.exe`, reiniciar esperando al anterior y borrar el apartado | Pasa en cada compilación (`pruebas/actualizar.ps1`) |
| Tamaño | 0,4 MB más |

### Versión 0.14.1 (teléfono en Windows), con un aparato simulado que contesta con las interfaces de Windows

| Prueba | Resultado |
| --- | --- |
| La batería de los servidores, y la del teléfono: bloqueado, listas largas, dejar copias a medias, desenchufarlo | Pasan enteras |
| En la ventana: bloqueado y desbloqueado, copiar en los dos sentidos, borrar y desenchufar | Funciona |
| Las piezas de Windows para aparatos portátiles | Están y contestan |
| Tamaño del ejecutable de Windows | 16,36 MB |
| Con un teléfono de verdad en Windows | Pendiente del equipo del usuario |

### Versión 0.14.0 (teléfono en Linux), con un `kmtpd` simulado (`pruebas/telefono.py`)

| Prueba | Resultado |
| --- | --- |
| La batería de los servidores: subir, bajar, mover, conflictos, renombrar, crear, borrar, comprobar y cancelar | Pasa entera |
| Bloqueado, y desbloqueado con la carpeta a la vista | Dice qué hacer y entra solo |
| Carpeta de 3.000 archivos a 3 ms cada uno | Enseña cuántos lleva. La segunda vez, al momento |
| Dejar a medias una lista de 1.500 | La siguiente carpeta sale en menos de 2 s |
| Desenchufarlo a mitad de una copia | Error en menos de 3 s, sin cerrar nada. Al volver, funciona |
| Servicio de KDE anterior a 2023 | Funciona, sin el contador |
| Con un teléfono de verdad | Probado por el usuario en su equipo: funciona |

### Versión 0.13.2 (dibujo propio en Windows)

| Prueba | Resultado |
| --- | --- |
| Windows sin tarjeta gráfica: memoria privada tras toda la prueba | 45 MB. Con DirectX 12 eran 145 |
| Lo mismo, en iconos con miniaturas y tras ver siete vídeos | 33 y 25 MB. Eran 114 y 107 |
| Primer fotograma en Windows | 32 ms |
| Quieto, en Windows y en Linux | No gasta procesador |
| Cambios seguidos en una carpeta de 100.000 archivos (Linux, sin tarjeta gráfica) | Una cuarta parte de un núcleo. Era uno y medio |
| Lo mismo con 5.000 archivos | Menos de medio núcleo. Era 0,8 |
| Perder la tarjeta gráfica con el programa abierto (simulado) | Sigue, con todas sus imágenes |
| Tamaño del ejecutable | 17,4 MB en Linux y 16,29 MB en Windows, de los 20 previstos |

### Versión 0.13.1 (auditoría)

| Prueba | Resultado |
| --- | --- |
| Servidor FTP que manda nombres con `..\` o `C:` (Windows) | Se descartan. Antes se podía escribir fuera de la carpeta elegida |
| PNG de 74 bytes que dice medir 60000 × 60000 | Un aviso, con 8 MB de memoria. Antes se cerraba el programa |
| ZIP de 128 KB con 32000 carpetas, una dentro de otra | No se abre: el límite es de 256. Antes gastaba 1,6 GB y, al sacarlo, se cerraba |
| Word de 337 KB con 127 MB de texto dentro | Un aviso, con 344 MB. Antes, 1,6 GB |
| SVG con efectos sin fin | Se enseña el código al momento. Antes, 40 segundos |
| Programa cortado a la fuerza 120 veces al mover, sobrescribir o sincronizar | Ningún archivo perdido ni a medias |
| Tamaño del ejecutable | 17,4 MB en Linux y 19,31 MB en Windows, de los 20 previstos |

### Versión 0.13.0 (propiedades)

| Prueba | Resultado |
| --- | --- |
| Quitar ubicación y datos de JPEG, PNG y WebP | Correcto, comprobado con otro programa (Pillow y piexif): sin rastro, con la misma imagen punto por punto y el mismo giro |
| Cambiar y quitar datos de Word, Excel, PowerPoint y LibreOffice | Correcto: LibreOffice y las librerías de Python los abren. Los firmados no se tocan |
| Fotos y documentos dañados a propósito, byte a byte | Ningún fallo del programa |
| Permisos de una carpeta con todo lo de dentro, y deshacerlo | Correcto, también sin ser administrador. Los enlaces no se tocan |
| Deshacer cambios de datos en varios archivos | Quedan idénticos a los de antes |
| Tamaño del ejecutable | 18,1 MB en Linux y 19,99 MB en Windows, de los 20 previstos |

### Versión 0.12.1 (ayuda con `F1`)

| Prueba | Resultado |
| --- | --- |
| Abrirla desde la lista, los ajustes, el buscador y el renombrado, y volver a ellos | Correcto, sin perder lo escrito |
| Buscar, enlaces entre apartados, elegir y copiar texto | Correcto |
| Memoria privada en KDE, sin tarjeta gráfica | 68 MB antes; 79 MB al abrirla; 93 MB tras recorrerla entera, y entre 74 y 91 MB al cerrarla |
| Lo que suma al ejecutable | 0,3 MB, casi todo las capturas |

### Versión 0.12.0 (filtro por datos, una ventana, predeterminado y cuadros de Windows)

| Prueba | Resultado |
| --- | --- |
| Filtrar por tamaño, fecha y tipo, en la carpeta y con `Ctrl+F` | Correcto en KDE y en Windows |
| Abrir DOCFiles otra vez con una carpeta | Un solo proceso y una pestaña más, en KDE y en Windows |
| «Ventana nueva» | Otro proceso con una pestaña, que no toca las que se recuerdan |
| Gestor predeterminado en KDE: abrir carpetas, «Mostrar en la carpeta», y quitarlo | Correcto con D-Bus y GIO; `mimeapps.list` y el lanzador quedan idénticos. Falta en un Plasma completo |
| `Ctrl+G` en Windows Server 2025: Bloc de notas, Edge, y cuadros de guardar, de guardar antiguo, de abrir y de elegir carpeta | Correcto; se conserva el nombre escrito. Falta probar Word |
| Tamaño del ejecutable | 19,4 MB en Windows, de los 20 previstos |

### Versión 0.11.0 (barra y texto elegible)

| Prueba | Resultado |
| --- | --- |
| Elegir y copiar en código, Word, hoja de cálculo y PDF a dos columnas, en KDE | Correcto |
| El lector propio de PDF (el de Windows) con cinco archivos, comparado con Poppler en Linux | Las mismas palabras en el mismo sitio |
| Barra con más de 30 botones: añadir, quitar, mover, y en una ventana estrecha | Correcto |
| Memoria privada con esa barra, en KDE | 71 MB |
| Tamaño del ejecutable | 18,3 MB en Linux y 19,3 MB en Windows, de los 20 previstos |

### Versión 0.10.0 (selector de archivos), en el entorno de desarrollo

Con `xdg-desktop-portal` 1.18.4, indicándole a mano la carpeta que las versiones nuevas miran solas.

| Prueba | Resultado |
| --- | --- |
| Elegir y guardar desde Chrome 159 en Wayland | Correcto |
| Abrir uno, varios, una carpeta o de un FTP; guardar, reemplazar y guardar varios | Correcto |
| Matar la ventana a medias | Se abre el cuadro de KDE |
| Desde que se pide hasta que se ve la ventana | 0,2 s |
| Memoria privada de la ventana, y del proceso que atiende | 43 MB y 1 MB |
| Tamaño del ejecutable | 18,1 MB en Linux y 19,99 MB en Windows, de los 20 previstos |

### Versión 0.9.0 (menús de otros programas y scripts)

| Prueba | Resultado |
| --- | --- |
| Menús de Dolphin y Ark en KDE: comprimir, extraer y uno propio con submenú | Correcto |
| Órdenes de esos menús con nombres que llevan comillas, espacios o `$( )` | Correcto con las doce formas de poner comillas probadas; no se ejecuta nada del nombre |
| Opciones del Explorador en Windows Server 2025: leerlas y abrir las propiedades | Correcto |
| Scripts desde el menú y desde `Ctrl+K`, en los dos sistemas | Correcto |
| Expulsar en Windows un disco virtual | Correcto; falta probarlo con un USB de verdad |
| Tamaño del ejecutable | 18,0 MB en Linux y 18,2 MB en Windows |
| Memoria privada en la vista de iconos, en KDE | 69 MB, y 72 MB después de abrir el menú y las licencias |

### Versión 0.8.3 (red, STL y buscar en un sitio), en el entorno de desarrollo

| Prueba | Resultado |
| --- | --- |
| Encontrar un equipo que se anuncia por mDNS (Avahi) y otro por WS-Discovery (`wsdd`) | Menos de 0,1 s cada uno; falta probarlo en una red de verdad |
| Conectar con un equipo de la lista | Correcto, con Samba |
| Dibujar una pieza de 320.000 triángulos a 800 × 700 | 38 ms quieta y 12 ms girando |
| Memoria privada con una pieza de 2.000.000 de triángulos (95 MB) a la vista | 107 MB; 71 MB al pasar a otro archivo |
| Tamaño del ejecutable de Linux | 17,8 MB |

### Versión 0.8.2 (detalles), en el entorno de desarrollo

| Prueba | Resultado |
| --- | --- |
| Actualizar una carpeta de 4.000 archivos en una partición NTFS (`ntfs-3g`) al crear o borrar uno | Antes, unos 200 ms y 4.000 consultas al disco por panel; ahora, 1 ms y unas pocas |
| Crear, renombrar o tirar un archivo en esa partición | Entre 0,2 y 2 ms: lo lento era volver a leer la carpeta |
| Memoria privada con dos paneles | 68 MB; con una foto de 24 Mpx en uno y un PDF en el otro, 85 MB |
| Tamaño del ejecutable de Linux | 17,7 MB |

### Versión 0.8.1 (menú, particiones y programas), en el entorno de desarrollo

| Prueba | Resultado |
| --- | --- |
| Montar, desmontar y expulsar con UDisks2 | Correcto, con discos en archivos; falta probarlo con discos de verdad |
| Tamaño del ejecutable | 17,6 MB en Linux y 17,7 MB en Windows |

### Versión 0.8.0 (comparar y sincronizar), en el entorno de desarrollo

| Prueba | Resultado |
| --- | --- |
| Comparar dos carpetas locales de 50.000 archivos en 250 subcarpetas | Menos de 0,3 s, y 68 MB de memoria |
| Subir, repetir (nada que hacer), espejo y bajar, con SMB, FTP y FTPS | Correcto; lo que sobra se borra solo si estaba en la lista |
| Cambios hechos en el destino después de comparar | No se tocan |
| Tamaño del ejecutable | 17,4 MB en Linux y 17,6 MB en Windows |

### Versión 0.7.1 (vistas), en el entorno de desarrollo

Aquí dibuja el procesador, y solo eso ocupa unos 20 MB que en un equipo con tarjeta gráfica no hacen falta.

| Prueba | Resultado |
| --- | --- |
| Memoria privada con 135 archivos: columnas, detallada, lista e iconos | 69, 70, 75 y 78 MB (la 0.7.0, en columnas: 68 MB) |
| Iconos de 256 puntos, después de recorrer 120 fotos de hasta 24 Mpx | 87 MB |
| Dos paneles, uno con 50.000 archivos, y la vista previa de una foto de 24 Mpx | 91 MB |
| Desplazar 50.000 archivos en columnas, detallada, iconos y lista | 60, 59, 56 y 48 FPS |
| Procesador parado en la vista de iconos | 0 |
| Tamaño del ejecutable de Linux | 17,3 MB |
| Windows: memoria privada en iconos, con miniaturas | 69 MB con OpenGL y 114 MB con DirectX por software (sin tarjeta gráfica, abrirse ya cuesta 98 MB) |
| Tamaño del ejecutable de Windows | 17,5 MB |

### Versión 0.7.0 (aspecto), en el entorno de desarrollo

| Prueba | Resultado |
| --- | --- |
| Memoria privada en columnas, con iconos del tema | 46 a 49 MB |
| Tamaño del ejecutable de Linux | 16,9 MB |

### Versión 0.6.1 (vídeos de un servidor), en el entorno de desarrollo

| Prueba | Resultado |
| --- | --- |
| Abrir una película 4K de 4,2 GB en SMB con mpv y con VLC, y saltar por ella | Correcto, sin copiarla |
| Verla en la vista previa | Correcto |
| Memoria privada de DOCFiles mientras se ve, y unos segundos después | 82 MB y 57 MB |

### Versión 0.6.0 (renombrar en bloque), en el entorno de desarrollo

| Prueba | Resultado |
| --- | --- |
| Vista previa de 10.000 nombres | 70 ms de CPU por letra tecleada, con el dibujo de la ventana |
| Renombrar 10.000 archivos | Menos de medio segundo, y se deshacen de una vez |
| Intercambiar nombres entre archivos, en el disco, SMB, FTP y FTPS | Correcto, y se deshace |
| Tamaño del ejecutable de Linux | 16,6 MB |

### Versión 0.5.2 (vídeo), en el entorno de desarrollo, con 2 núcleos y sin tarjeta gráfica

| Prueba | Resultado |
| --- | --- |
| Motor solo, vídeo de 1080p a 30 por segundo | Arranca en 0,3 s y ningún fotograma se salta. La imagen se separa del sonido 19 ms como mucho |
| Programa entero, comparado con `ffplay` en el mismo equipo | La imagen llega unos 65 ms más tarde que con él, dibujando sin tarjeta gráfica |
| CPU en pausa | 0 ms |
| Windows: el vídeo de prueba en la ventana, con DirectX y con OpenGL | Se ve entero y en orden, sin FFmpeg |
| Windows: memoria privada mientras hay un vídeo abierto, y después de siete | 112 MB, y 80 MB al cerrarlos (dibujando por software) |
| Memoria privada con un vídeo de 1080p en marcha | 61 MB, más los dos procesos de FFmpeg |

Los vídeos se descodifican al tamaño del hueco donde se ven, con 1920 × 1080 como tope. En Linux van siempre a 30 fotogramas por segundo.

### Versión 0.5.1, en el entorno de desarrollo

El usuario vio que copiar por SMB era mucho más lento que con Dolphin. La causa: el cifrado y la firma estaban compilados para ocupar poco. También se obligaba al servidor a guardar en su disco cada archivo antes de seguir, y se comprimía sin necesidad.

| SMB con Samba en el mismo equipo, 2 núcleos | 0.5.0 | 0.5.1 |
| --- | --- | --- |
| Subir | 96 MB/s | 298 MB/s |
| Bajar | 114 MB/s | 529 MB/s |

Son medidas del motor de red, sin ventana. Copiando desde la ventana, con 2 ms de retardo simulado: 205 MB/s.

### Fase 5 (versión 0.5.0), en el entorno de desarrollo

| Prueba | Resultado |
| --- | --- |
| Samba 4.19, vsftpd y pyftpdlib, estos dos con cifrado y sin él | Copiar, mover, juntar carpetas, repetidos, renombrar, borrar y cancelar, también de un servidor a otro |
| Windows Server: carpeta compartida del sistema, FTP y FTPS | Lo mismo, y la contraseña en el Administrador de credenciales |
| Un servidor que no contesta | No retrasa la lectura del disco ni sus copias |
| Tamaño del ejecutable | 14,6 MB en Linux y 14,9 MB en Windows, de los 15 previstos, tras guardar comprimidas las letras y escribir el cliente de FTP |

### Versión 0.4.1, en el entorno de desarrollo

| Prueba | Resultado |
| --- | --- |
| PDF de 40 páginas, texto de 700.000 líneas, hoja de 3000 filas y documento de 60 apartados | Se recorren enteros; solo se dibuja lo que se ve |
| Audio | Se lee y se entrega bien al sistema; falta oírlo en un equipo real |
| Tamaño del ejecutable | 12,8 MB en Linux y 14 MB en Windows, de los 15 previstos. Queda poco margen: habrá que revisarlo en la fase 5 |

### Fase 4 (versión 0.4.0), en el entorno de desarrollo

| Prueba | Resultado |
| --- | --- |
| Recorrer 400 fotos de 12 Mpx a 30 por segundo | Memoria estable: 58 MB al empezar y al acabar |
| Sumar una carpeta de 162.615 archivos | Correcto, contando a la vista |
| CPU en reposo con todo abierto | 0 ms |
| Tamaño del ejecutable de Linux | 7,9 MB |

**Límites conocidos:** KWin 5 no comunica `Ctrl` ni `Mayús` cuando el arrastre viene de otro programa, así que ahí siempre sale el menú. El historial de deshacer se pierde al cerrar.

---

### Comprimidos: extraer y comprimir (sin publicar)

- Extraer aquí y en otra carpeta, varios a la vez, por la cola de copias; comprobar sin escribir; contraseña al vuelo; RAR (los dos tipos de volúmenes), ZIP (`.z01` y `.001`) y 7Z en volúmenes, con aviso del que falte; 7-Zip instalado como alternativa.
- Comprimir en ZIP (`zip`), 7Z (`sevenz-rust2`) y TAR.GZ, con niveles, contraseña AES-256, volúmenes `.001` y comprobación al terminar. Escribe en temporales y les pone nombre al final. El RAR no se puede crear.
- Medido con 227 MB de código y 2 núcleos: ZIP normal, 1,7 s y 24 MB (7-Zip: 8,6 s y 25 MB); 7Z normal, 26 s y 17 MB (7-Zip: 34 s y 18 MB).
- Todas las combinaciones de formato, nivel, contraseña y volúmenes se han leído también con 7-Zip 23.01.

## 10. Cambios respecto a la versión 1.0

| Cambio | Motivo |
| --- | --- |
| Cuadro de propiedades completo, con edición de fotos y documentos | Petición del usuario. La de música se descarta: su librería suma 0,75 MB |
| Los metadatos de los PDF y los vídeos solo se ven | Reescribir un PDF puede anular su firma |
| Ayuda dentro del programa, con texto y capturas | Decisión del usuario. Sale del mismo archivo que `ayuda.html` |
| Filtro por tamaño, fecha y tipo con `:`, `<` y `>` | Elegido por el usuario entre varias propuestas |
| Una sola ventana; «Ventana nueva» empieza con una pestaña | Petición del usuario. Dos ventanas con la misma sesión se pisaban las pestañas |
| Gestor predeterminado en KDE, desde los ajustes | Petición del usuario, con la condición de que se pueda deshacer |
| `Ctrl+G` en los cuadros de Windows | Petición del usuario, como hace Listary. Se descartó dejar un buscador pegado a todos los cuadros |
| La barra de botones se configura, y tiene uno para buscar en otro sitio (`Ctrl+Mayús+F`) | Petición del usuario |
| Se puede elegir el texto de las vistas previas. En Windows, el de los PDF lo lee DOCFiles con `pdf-extract` | Petición del usuario. Windows dibuja los PDF, pero no da su texto a los programas |
| Una barra al final busca solo carpetas (`informes/`), en `Ctrl+F` y en `Ctrl+P` | Elección del usuario, entre eso, repetir `Ctrl+F` y un `!f`. Es lo mismo que ya hace al crear |
| El selector de archivos va antes que los espacios de trabajo | Petición del usuario |
| Cliente de D-Bus propio | Son unas 400 líneas; las librerías que hay traen un motor asíncrono entero |
| Los menús de otros programas y los scripts propios entran en el menú contextual | Petición del usuario, como en Dolphin; todos se pueden quitar |
| Las opciones del Explorador las pide otro proceso, que es el mismo programa sin ventana | Son bibliotecas ajenas: si una falla, no se lleva DOCFiles por delante |
| Fuera los indicadores de Git | Decisión del usuario |
| Fuera el arrastre hacia fuera en X11 | En Wayland, que es lo que usa el usuario, ya funciona |
| Las particiones se piden a `lsblk` y `udisksctl`, sin hablar D-Bus directamente | Vienen con el sistema y no engordan el programa |
| Las particiones cifradas no se enseñan hasta que se desbloquean | Pedir la contraseña del disco le toca al sistema |
| El panel que no se usa se ve apagado, y se puede quitar en los ajustes | Un marco se confundía con el del arrastre |
| La comparación se enseña en su propia ventana, y no con colores en los paneles | Hay que ver también las subcarpetas, y elegir |
| Al sincronizar, de entrada «solo actualizar» | Es lo que no puede perder nada |
| Si algo no se puede copiar, no se borra lo que sobra | Puede ser el mismo archivo con otro nombre |
| Las miniaturas no se guardan en el disco; se aprovechan las que ya tenga el escritorio | No llenar la caché de Dolphin ni crear otra |
| En los servidores no hay miniaturas mientras no se pida, y nunca de los vídeos | Habría que traer los archivos enteros |
| Desde las columnas se sigue en columnas al entrar y al subir, aunque la carpeta no tenga vista propia | Si no, cambiaría de vista a cada paso |
| Límite de memoria de la vista de iconos: 100 MB. Las demás siguen en 80 MB | Acordado con el usuario |
| En Windows, al cerrar se termina el proceso en cuanto está todo guardado | Lo que Windows carga para las miniaturas y los PDF fallaba a veces al descargarse |
| Los favoritos pasan a ser «Lugares», con nombre e icono propios | Así caben los de Dolphin, y todo se ordena junto |
| Los iconos son los del sistema; donde no hay uno, se dibuja con trazo propio | Petición del usuario. No ocupan en el ejecutable |
| Los equipos de la red se buscan preguntando, no probando direcciones | Probarlas todas encontraría también los FTP, pero en una red de trabajo parece un ataque |
| Las piezas STL las dibuja el procesador | Así se ven igual con tarjeta gráfica y sin ella, en OpenGL y en DirectX |
| `Ctrl+Shift+F` elige primero dónde buscar | Petición del usuario. Servirá igual en el selector de archivos |
| Al cambiar algo en una carpeta solo se pregunta por lo que ha cambiado | En las particiones de Windows vistas desde Linux, preguntar por todos los archivos era casi todo lo que se tardaba |
| Una acción puede tener varios atajos, y se cambian desde los ajustes | Petición del usuario. El programa pasa a escribir en `config.toml`, pero solo la línea de ese atajo |
| Los programas y los guiones los ejecuta DOCFiles, no `xdg-open` | KDE se niega a ejecutar lo que le pasa otro programa |
| Cada panel tiene su propia vista previa | Petición del usuario: comparar dos archivos |
| Los iconos toman los colores de KDE y no el de realce de DOCFiles, y las carpetas pequeñas son de color | Petición del usuario: no se parecían a los de Dolphin |
| El aspecto se acerca a Dolphin, y las columnas pasan a ser una vista entre cuatro; de entrada, la detallada | Petición del usuario |
| El espejo borra del todo lo que sobra en un servidor, tras enseñarlo y confirmarlo | Decisión del usuario |
| Los vídeos de un servidor se leen a trozos por una dirección de `127.0.0.1`, con una clave al azar en cada una | Abrir una película de 4 GB obligaba a copiarla entera |
| En Linux, al arrancar se crean el icono y la entrada del menú en `~/.local/share` si faltan | En Wayland no hay otra forma de que la ventana tenga icono. Aprobado por el usuario |
| En el visor, las cuatro flechas pasan de archivo y se saltan las carpetas | Petición del usuario: ir al siguiente y al anterior sin cerrar la vista previa |
| El renombrado en bloque no incluye limpiar tildes y símbolos ni sobrescribir texto | Decisión del usuario |
| Límite del binario: de 15 a 20 MB | Decisión del usuario: la 0.5.1 ya ocupaba 15,6 MB |
| Límite del binario: de 20 a 22 MB | Decisión del usuario: la 0.22.0 ocupaba 19,96 MB, y los recortes posibles no aportaban nada más que tamaño |
| El vídeo se reproduce dentro del programa | Petición del usuario. Lo descodifica FFmpeg en Linux y Media Foundation, que ya trae Windows, en Windows: no suma casi nada al ejecutable |
| Añadir a un comprimido que ya existe, sin borrar ni cambiar lo de dentro | Decisión del usuario; antes se había descartado escribir en ellos. Se hace un archivo nuevo, se lee entero y sustituye al de antes |
| Los comprimidos son de solo lectura en la 0.5.1 | Escribir en ellos es otro trabajo: solo el ZIP y el TAR sin comprimir admiten añadir sin rehacerlos, y el RAR no se puede crear con programas libres |
| Cifrado, compresión y huellas se compilan para ir rápido, no para ocupar poco | Con lo contrario, SMB iba a una quinta parte de la velocidad |
| La verificación es opcional y está desactivada de entrada | Lee cada copia otra vez: tarda cerca del doble |
| El FTP es propio, no de `suppaftp` | 1,2 MB menos en el ejecutable, que se pasaba del límite |
| En Windows, SMB lo lleva el sistema | Entra con las cuentas que Windows ya tiene, y no suma nada al ejecutable |
| SFTP se aplaza | El usuario usa SMB y FTP |
| En otro equipo, `Supr` pregunta y no se puede deshacer | Allí no hay papelera |
| Los certificados se aceptan a mano la primera vez, como en SSH | Los servidores de casa usan certificados que nadie firma |
| Con un filtro, `Enter` abre directamente | Una pulsación menos: filtrar e `Intro` basta para entrar |
| Búsqueda propia en lugar de `jwalk`/`ignore` | Son unas 300 líneas, y evita sumar librerías al ejecutable |
| `Ctrl+G` deja de ser otro atajo para saltar | Cada acción tiene un solo atajo, que se puede cambiar |
| `Espacio` marca y `Mayús+Espacio` es la vista previa, en todas partes; al escribir, un espacio | Petición del usuario: marcar salteados sin ratón. Marcar es estar en la bandeja, que así sirve también para borrar y comprimir sin duplicar funciones. Sustituye a «`Espacio` es la vista previa» |
| Word, PowerPoint, LibreOffice y EPUB se ven con formato, y Excel en cuadrícula, sin programas externos | El usuario descartó convertirlos con LibreOffice o Word |
| Zoom, todas las páginas de los PDF, textos completos, SVG, audio y el contenido de 7Z, TAR y RAR | Petición del usuario |
| En Windows, los PDF y las miniaturas de vídeo las hace el propio sistema | Así no hace falta instalar Poppler ni FFmpeg |
| Se elimina la integración con *Everything* | Decisión del usuario, confirmada con la medida en su equipo |
| El buscador enseña, copia, corta, pega y manda a la bandeja | Petición del usuario: trabajar con lo encontrado sin salir de él |
| Cuadro de ajustes (`Ctrl+,`) | Petición del usuario: elegir si las carpetas van primero, en las listas y en el buscador |
| La vista previa de texto, imágenes y carpetas se adelanta en el buscador | La fase 4 la lleva a las columnas y a Quick Look |
| Los fallos al leer un archivo dañado ya no cierran el programa | Con vistas previas se leen archivos de cualquier origen |
| Lo que se sobrescribe va a la papelera | Así `Ctrl+Z` también deshace una sobrescritura |
| En Windows se usa DirectX 12 si no hay OpenGL 2 | Sin controlador gráfico (máquinas virtuales, por ejemplo) el programa se cerraba sin avisar |
| En Windows, desde la 0.13.2, dibuja un módulo propio con Direct3D 11, sin `eframe` | Está en todos los Windows 10 y 11, con tarjeta gráfica o sin ella. Un solo camino en vez de dos, 3 MB menos de ejecutable y un tercio de la memoria |
| La vigilancia de carpetas pasa de la fase 3 a la 1 | En la fase 0, la lista mostraba un archivo que ya no estaba en la carpeta |
| En Windows, arrastrar hacia fuera solo copia hasta la fase 2 | El Explorador mueve sin preguntar cuando el disco es el mismo |
| Los favoritos y las pestañas se guardan en `sesion.toml` | Así el programa nunca reescribe `config.toml` ni pierde sus comentarios |
| Límite del binario: de 10 a 15 MB | Las librerías principales, sin apenas funciones, ya suman 9,99 MB |
| Límite de memoria: de 40 a 80 MB, medido como memoria privada | Deja margen para las funciones: el prototipo ocupa 33 MB en el equipo real y entre 37 y 55 MB sin GPU |
| Crear archivo pasa de `N` a `Ctrl+N` | Chocaba con filtrar al escribir |
| `H J K L` pasan a un modo Vim opcional | Mismo conflicto |
| Regla para `Espacio` cuando hay un filtro activo | Los nombres con espacios no se podían filtrar |
| Paralelismo dentro de cada trabajo de copia | La copia estrictamente secuencial es lenta con muchos archivos pequeños en SSD |
| SFTP con `russh` y SMB con `smb2` | `suppaftp` no cubre SFTP; `libsmb2` añade código en C |
| Drag & Drop pasa de la fase 6 a las fases 0 y 1 | Era el mayor riesgo técnico |
| Modo portable pasa de la fase 3 a la 1 | Condiciona dónde se guarda todo |
| Nuevo apartado de seguridad de los datos | Es el principal riesgo de un gestor de archivos nuevo |
| Reutilización de módulos de rustyfiles | Solo donde ahorra trabajo de verdad: ver «Código reutilizado» |
| El teléfono por USB entra en el programa, a través del servicio de KDE | Petición del usuario. Un teléfono solo admite un programa a la vez: con el servicio de KDE, Dolphin y DOCFiles lo comparten |
| En la vista detallada, arrastrar fuera del nombre elige varios en vez de llevarse el archivo | Petición del usuario. Es lo que hace Dolphin |
| Icono nuevo, con degradado. A 16 y 24 píxeles el trazo se encaja en la cuadrícula | Petición del usuario. `herramientas/icono.py` saca el `.ico` y el `.png` del SVG |
| El orden es de cada carpeta, y no uno para todas | Petición del usuario, junto con agrupar por fecha: Descargas por fecha y el resto como estaba |
| Las preguntas salen en el centro, y no en una franja abajo | El usuario no las veía. La de subir un archivo cambiado sigue abajo, porque sale sola |
| Buscador de archivos duplicados, por contenido, en una carpeta o entre dos pestañas | Petición del usuario. No marca nada solo, y siempre queda una copia |
| Tema claro, además del oscuro | Petición del usuario. Los colores se eligen al usarlos (`ink.rs`), y los iconos de un trazo se vuelven a pintar |
| Volver a abrir pestañas con `Ctrl+Shift+W` | `Ctrl+Shift+T`, lo habitual, ya era la terminal |
| La bandeja se oculta al vaciarse solo si se abrió sola | Petición del usuario: que no ocupe sitio sin usarse |
| Una release por versión, con notas y publicada solo cuando se pide, en lugar de «ultima» | Petición del usuario: el mismo sistema en todas sus aplicaciones. Subir a `main` ya no publica |
| Cada programa que se abre va en su propio grupo de systemd | El monitor de KDE le sumaba a DOCFiles su memoria: 201 MB cuando ocupaba 37 |
| FFmpeg, con 4 hilos como mucho y cerrado tras un minuto en pausa | Petición del usuario: que la vista previa de un vídeo gaste menos |
| «Ayuda» es el primer grupo de los ajustes | Petición del usuario: que no haga falta conocer `F1` |
| El ejecutable lleva dentro la página de ayuda entera (28 KB más; las capturas ya iban) | Al actualizar solo cambia el ejecutable, y la página de la carpeta se quedaba antigua |
| «Mover a» y «Copiar a» usan el cuadro de buscar, y no uno nuevo | Petición del usuario. Ya conoce los sitios que más usa; solo se le añade seguir una ruta escrita |
| Un acceso directo en Linux es un enlace, salvo a un programa, que es un `.desktop` | Petición del usuario. El enlace lo entiende todo; un programa necesita su orden y su carpeta |
| El cuadro de archivos usa la configuración de la ventana abierta, no la de cuando se activó | El programa es portable y cambia de carpeta. Cada ventana se apunta al abrirse en `~/.local/share/docfiles/ventanas` |
| `Espacio` marca sin mover el cursor, y no hay otra tecla para llevar a la bandeja | Petición del usuario, después de probarlo |
| La bandeja es una tira baja que se despliega en lista | Petición del usuario, que eligió entre dos dibujos: que ocupe poco y que se pueda ver todo |
| La bandeja y la actividad comparten sitio, y se alternan | Las dos a la vez dejaban poca altura para los archivos |
| «Deshacer» solo en el último trabajo de la actividad | Se deshace en orden: uno anterior podría contar con archivos que después han cambiado |
| «Reintentar» no se ofrece si falló algo de dentro de una carpeta que se movía | Dejaría atrás las carpetas vacías de la de origen |
| El orden del menú contextual es uno solo para todos los menús | Petición del usuario. Lo nuevo se coloca detrás de lo que lleva delante en el orden de siempre |
| El programa se actualiza desde GitHub, solo si se le pide, y publica lo que llega a `main` | Petición del usuario, como en DOClipboard. Se publica solo lo ya probado en los dos sistemas |
