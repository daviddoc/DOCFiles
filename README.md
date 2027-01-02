# DOCFiles

Gestor de archivos nativo, portable y rápido para Windows y Linux, hecho en Rust con `egui`.

**Estado:** versión 0.25.1 (fase 7). Copia, mueve, renombra, crea, borra y busca. Es reciente: **pruébala antes con archivos de los que tengas copia.**

## Qué hace

- Cuatro vistas, con el ratón o con el teclado: detallada (con las carpetas desplegables), lista, iconos con miniaturas y columnas. Cada carpeta recuerda la suya y cada panel puede tener una distinta.
- Pestañas normales y fijadas, que se recuerdan al cerrar. Lo que se abre después va a una pestaña de la ventana que ya hay; «Ventana nueva», en `Ctrl+K`, abre otra.
- Propiedades (`Alt+Intro`) de uno o varios archivos: permisos, dueño, programas con los que se abren y en qué orden, datos de fotos, música, vídeos, PDF y documentos, y huellas para comprobar descargas.
- Quitar la ubicación y los datos personales de fotos y documentos, muchos a la vez, sin perder calidad.
- Ayuda dentro del programa con `F1`, con buscador, capturas y tus propios atajos. Se abre por lo que estés haciendo.
- Se actualiza solo cuando se lo pides: avisa si hay una versión nueva, la descarga, la comprueba y vuelve a abrirse donde estabas.
- El móvil por USB, en Windows y en Linux con KDE: sale en Dispositivos, y se mira y se copia como una carpeta más.
- En KDE puede ser el gestor de archivos predeterminado: se pone y se quita en los ajustes.
- En Windows, `Ctrl+G` sobre el cuadro de abrir o guardar de otro programa lo lleva a una de tus carpetas.
- En Linux, su propia ventana de abrir y guardar enseña las pestañas que tienes en DOCFiles, y `Ctrl+G` va a la de delante.
- Uno o dos paneles: arrastra una pestaña al borde izquierdo o derecho.
- Arrastrar archivos entre paneles, y hacia y desde otros programas (Windows y Linux con Wayland).
- Las carpetas se actualizan solas cuando algo cambia en el disco.
- Barra de botones a tu gusto: cuáles salen, en qué orden y con qué separadores. Vale cualquier orden del programa y tus scripts.
- Barra lateral por secciones (Lugares, Remotos, Recientes y Dispositivos) que se pliegan y se ocultan. Los lugares se arrastran para ordenarlos y se les puede cambiar el nombre. Se importan los de Dolphin, sin tocar Dolphin.
- Los iconos del sistema: los de tu tema en Linux, con los colores de KDE, y los del Explorador en Windows. En Linux se puede elegir otro tema en los ajustes.
- Letra y tamaño a tu gusto, por separado para la interfaz y para los paneles. DejaVu Sans Mono va incluida.
- Empezar donde lo dejaste o siempre en una carpeta, con uno o dos paneles.
- Entrar en ZIP, 7Z, RAR y TAR (también GZ, BZ2, XZ y ZST) como si fueran carpetas.
- Carpetas de otros equipos: compartidas (SMB) y FTP, con cifrado o sin él.

- Vista previa de lo elegido en la última columna, y visor rápido con `Mayús+Espacio`. `Espacio` marca (bandeja). Con una carpeta, dice cuánto ocupa.
- Filtrar: escribe en cualquier lista y se queda lo que coincide. `Intro` abre lo primero y `Esc` quita el filtro.
- Filtrar por tamaño, fecha y tipo, también al buscar: `>10mb`, `:semana`, `:foto`. Con `:` sale la lista.
- Buscar en las subcarpetas, ir a las carpetas y archivos que más usas, y dar órdenes por su nombre.
- Cortar, copiar y pegar, también con Dolphin y el Explorador. Un texto o una imagen del portapapeles se pega como archivo.
- Crear carpetas y archivos de una vez: `docs/2026/notas.md`. Si termina en `/`, solo carpetas.
- Papelera del sistema y deshacer (las últimas 50 operaciones, hasta cerrar el programa).
- Renombrar muchos archivos de una vez (`Mayús+F2`), viendo antes cómo quedan.
- En la ruta: botones de copiar y escribir, carpetas propuestas al escribir, y las del mismo nivel con la flecha.
- «Mover a» y «Copiar a» desde el menú, a un lugar, a una pestaña abierta o a la carpeta que se busque. Accesos directos, aquí o en el Escritorio.
- Bandeja para reunir archivos de varias carpetas y copiarlos o moverlos juntos, en una tira baja o desplegada en lista por carpetas. Se abre sola al añadir algo y se oculta sola al vaciarse.
- Actividad: cada trabajo con su barra, pausar, cancelar, reintentar lo que falló y deshacer lo último.
- Tema oscuro o claro.
- Copias en cola por disco, con su velocidad y lo que falta, que se pueden pausar y cancelar.
- Comprobar cada copia (`Ctrl+,`, desactivado de entrada): la lee de vuelta del disco o del servidor y compara su huella BLAKE3 con la del original.

### Renombrar en bloque

`Mayús+F2` con varios elegidos los renombra a ellos; con uno o ninguno, a todos los archivos de la carpeta (los que deje el filtro). También se abre desde la bandeja, con archivos de varias carpetas. No cambia nada hasta `Ctrl+Intro`, y `Ctrl+Z` lo deshace todo junto.

- Los pasos se hacen de arriba abajo: buscar y reemplazar (con expresiones regulares si quieres), insertar o quitar texto, numerar, poner la fecha, mayúsculas y minúsculas, y plantilla. Cada uno, en el nombre, en la extensión o en los dos.
- Plantilla: `{nombre}`, `{ext}`, `{carpeta}`, `{n}`, `{n:03}`, `{fecha}`, `{modificado}` y `{foto}`. Las fechas admiten formato: `{foto:AAAA-MM-DD hh.mm}`.
- Formato de las fechas: en mayúsculas, el día (`AAAA`, `AA`, `MMMM`, `MMM`, `MM`, `DDDD`, `DD`); en minúsculas, la hora (`hh`, `mm`, `ss`).
- En la lista se puede quitar algún archivo, escribir un nombre a mano (pulsando el nuevo) y arrastrar por la izquierda para cambiar el orden de la numeración.
- Las combinaciones que guardes van a `renombrar.toml`, junto a la configuración.

Al filtrar y buscar no importan las mayúsculas ni las tildes, valen `*` y `?` (`*.pdf`), y varias palabras se buscan en cualquier orden. La búsqueda mira solo los nombres, no el contenido. Lo oculto se incluye si se está mostrando.

Las carpetas y los archivos frecuentes se guardan en `frecuentes.txt`, junto a la configuración, y no salen de tu equipo. Para borrarlos: `Ctrl+K` y «Olvidar las carpetas y los archivos frecuentes».

Al soltar archivos pregunta si copiar o mover; con `Ctrl` copia y con `Mayús` mueve. En Linux, si vienen de otro programa, puede preguntar aunque pulses la tecla.

Nunca sobrescribe por su cuenta. Los nombres repetidos se apartan, el resto sigue, y al final decides. Lo que sobrescribes va a la papelera; en un disco sin papelera se pierde.

## La barra de botones

Botón derecho en la barra, o `Ctrl+,` y «Qué botones tiene la barra». A la izquierda sale lo que se puede añadir (escribe para buscar) y a la derecha, lo que hay puesto.

- `Intro` añade, `Supr` quita, y `Ctrl+↑` y `Ctrl+↓` mueven. También se pueden arrastrar. Los cambios se ven en el momento.
- «Separador» es una raya. «Hueco» lleva lo que tenga detrás hacia la derecha.
- `F5` vuelve a los botones de siempre.
- El cuadro de abrir y guardar usa la misma barra, sin los botones que allí no sirven; se cambia desde la ventana normal.
- Lo que no quepa en una ventana estrecha queda en el botón `»` del final.

## Red

`Ctrl+Mayús+L`, o «Conectar…» en la barra lateral. También vale escribir la dirección con `Ctrl+L`:

| Dirección | Qué es |
| --- | --- |
| `smb://nas` o `\\nas` | Las carpetas compartidas de un equipo (SMB 2 y 3; SMB 1 no, por inseguro) |
| `ftps://nas` | FTP cifrado. La primera vez enseña la huella del certificado y pregunta; si un día cambia, avisa |
| `ftp://nas` | FTP sin cifrar: la contraseña y los archivos se pueden leer desde la misma red |

Al abrir ese cuadro salen los equipos de la red que se anuncian, los NAS y los Windows entre ellos. Se eligen con el ratón o con `↓` e `Intro`. Los que no se anuncian, como muchos servidores FTP, no salen: hay que escribir su dirección. Para esto DOCFiles pregunta a la red cada vez que se abre el cuadro; nunca prueba direcciones una a una. Si el sistema no sabe encontrar un equipo por su nombre, recuerda dónde estaba en `equipos.txt`, junto a la configuración.

Se pueden añadir el usuario y el puerto: `ftp://ana@nas:2121/fotos`. Una vez dentro se trabaja igual que en el disco: columnas, pestañas, filtro, búsqueda, vista previa, arrastrar, copiar y pegar, también de un servidor a otro.

- La contraseña se guarda en la cartera del sistema (KWallet o el llavero de GNOME; en Windows, el Administrador de credenciales). Si no hay cartera, dura hasta cerrar el programa. Nunca se escribe en un archivo de DOCFiles.
- **En otro equipo no hay papelera ni marcha atrás:** borrar pregunta siempre, y lo sobrescrito se pierde. Solo se puede deshacer renombrar o mover dentro del mismo servidor.
- Lo que se copia se escribe con un nombre temporal y se comprueba el tamaño antes de darle el suyo; si se corta la conexión, se reintenta.
- Abrir un archivo de un servidor trae una copia. Si la cambias y la guardas, DOCFiles pregunta si la sube.
- La vista previa trae el archivo entero, hasta 100 MB.
- Los cambios que haga otra persona se ven al actualizar con `F5`.
- En Windows, SMB lo lleva el propio sistema, y lo que está en un FTP no se puede arrastrar directamente a otro programa.

### El teléfono

Un Android conectado por USB sale el primero en Dispositivos. Si está bloqueado, DOCFiles dice qué hacer en él, y entra solo en cuanto se desbloquea. En Linux usa el mismo servicio de KDE que Dolphin (paquete `kio-extras`), y en Windows el mismo que el Explorador, así que pueden estar abiertos a la vez. Si DOCFiles es el gestor predeterminado en KDE, el aviso al conectar el teléfono lo abre aquí. Las ediciones N de Windows necesitan el «Paquete de características multimedia».

- No hay papelera: borrar pregunta siempre.
- El teléfono hace las cosas de una en una, y da los archivos de una carpeta uno a uno: la primera vez que se abre una con miles de fotos, tarda. Lo que haga el propio teléfono mientras tanto se ve con `F5`.
- En Linux, una copia cancelada para aquí al momento, pero el teléfono termina de pasar ese archivo antes de atender a otra cosa.
- Los vídeos y lo demás se abren trayendo una copia. Si la cambias, pregunta si la devuelve.
- La fecha de lo que se copia al teléfono la pone él. Por eso no se puede sincronizar una carpeta con el teléfono.

### Vídeos de un servidor

En Linux, un vídeo de una carpeta SMB o FTP se abre y se ve en la vista previa sin copiarlo antes: el reproductor pide solo lo que va enseñando. DOCFiles hace de intermediario dentro de tu equipo, así que tiene que seguir abierto; si lo cierras mientras, avisa.

Sirve con los reproductores que admiten direcciones web, como VLC, mpv o Haruna. Con los demás, el vídeo se trae entero, como antes. Los subtítulos sueltos (`.srt`) no se cargan solos.

En Windows, las carpetas compartidas ya las abre así el propio sistema. Los vídeos de un FTP se copian antes.

## Archivos comprimidos

`Intro`, doble clic o la flecha derecha entran en el archivo. Dentro se puede filtrar, buscar, ver con `Mayús+Espacio`, y sacar cosas copiando y pegando o arrastrando, también a otros programas (hasta 300 MB cada vez; para más, sácalo a una carpeta).

- Dentro, la pestaña y la ruta llevan el icono del comprimido, y la ruta, una línea ámbar y, si no se le puede añadir nada, «Solo lectura».
- Añadir a un ZIP, 7Z, TAR o TAR.GZ que ya existe: pegando o soltando dentro, soltando encima, o con «Añadir a un comprimido…». Se hace uno nuevo, se comprueba y sustituye al de antes, que va a la papelera. Borrar o cambiar lo de dentro no se puede.
- Con el botón derecho: «Extraer aquí», «Extraer aquí y borrar el comprimido» (va a la papelera, y solo si ha salido todo), «Extraer en…» (también varios a la vez) y «Comprobar el comprimido», con progreso, pausa y cancelar.
- Partidos en volúmenes: `.part1.rar`, `.rar` + `.r00`, `.zip` + `.z01`, `.7z.001` y `.zip.001`. Si falta uno, dice cuál.
- «Comprimir…» en ZIP, 7Z o TAR.GZ: cuatro niveles, contraseña (AES-256) y volúmenes de cualquier tamaño, y comprobándolo al terminar. El RAR no se puede crear.
- Con 7-Zip instalado, sale además «Extraer aquí con 7-Zip», por si algo no sale.
- Si tiene contraseña, la pide, y la recuerda hasta cerrar el programa.
- Los enlaces salen si apuntan a algo de lo extraído (en Windows, solo los duros). Los demás, lo que intente escribirse fuera de su carpeta y los nombres repetidos se quedan dentro, y el informe dice cuáles y por qué.
- Para mirar dentro de uno que está en un servidor hay que traerlo entero: hasta 300 MB.
- Para abrirlo con otro programa: botón derecho, «Abrir con el programa del sistema».

## Vista previa

| Tipo | Qué enseña | Qué necesita |
| --- | --- | --- |
| Texto y código | Entero (hasta 50 MB), con colores | Nada |
| PNG, JPG, WebP, GIF, BMP, SVG | La imagen | Nada |
| Word, PowerPoint, LibreOffice, EPUB | Títulos, negritas, listas, tablas e imágenes, no las páginas exactas | Nada |
| Excel, ODS, CSV | La cuadrícula, hoja por hoja | Nada |
| PDF | Todas las páginas | En Windows, nada. En Linux, Poppler (`pdftoppm` y `pdftotext`) |
| MP3, M4A, AAC, FLAC, WAV, OGG, AIFF | Reproductor | Nada |
| ZIP, 7Z, RAR, TAR (y GZ, BZ2, XZ, ZST) | Lo que hay dentro | Nada |
| Vídeo | Se reproduce, con sonido, barra de tiempo y volumen | FFmpeg en Linux. En Windows nada, salvo para los formatos que no conoce: ahí también usa FFmpeg si está |
| STL | La pieza en 3D: se gira arrastrando, se acerca con la rueda y se mueve con el botón derecho. Sus medidas y cuántos triángulos tiene | Nada |
| Opus (notas de voz de WhatsApp), WMA, AMR | Se reproduce | Lo mismo que el vídeo |
| Carpetas | Cuánto ocupan, por tipos, los archivos más grandes y el más reciente | Nada |

Poppler y FFmpeg se buscan en una carpeta `tools` junto al programa y, si no, entre los programas instalados. Para las fotos HEIC y AVIF hace falta `libheif` en Linux y las extensiones HEIF y HEVC de Microsoft Store en Windows. Los archivos que están solo en la nube no se descargan para enseñarlos.

### Elegir y copiar texto

Se elige arrastrando con el ratón y se copia con `Ctrl+C` o con el botón derecho. Sirve en texto, código, Word, PowerPoint, LibreOffice, EPUB, hojas de cálculo y PDF, también en el visor y en el buscador.

- Doble clic elige una palabra; triple, la línea o el párrafo; con `Mayús` se alarga lo elegido. En el visor, `Ctrl+A` lo elige todo.
- En las hojas de cálculo se eligen celdas, que se pueden pegar en Excel o LibreOffice.
- Mientras haya texto elegido, `Ctrl+C` copia ese texto y no el archivo. `Esc` lo suelta.
- Un PDF escaneado es una foto y no tiene texto que elegir. En él, arrastrar mueve la página, como antes.

`Mayús+Espacio` enseña siempre lo elegido: en las columnas, con un filtro y en el buscador. `Espacio` marca el archivo (va a la bandeja) sin mover el cursor. Mientras se escribe, el espacio es un espacio normal: `Tab` o una flecha pasan del texto a la lista.

## Archivos duplicados

El botón de las dos hojas, a la derecha de la barra (o `Ctrl+K`, «Buscar archivos duplicados»), busca en la carpeta de la pestaña y sus subcarpetas, o entre dos pestañas. Compara lo que hay dentro, no los nombres: primero el tamaño, después el principio y el final, y al final el archivo entero con BLAKE3. Dice por dónde va y lo que falta, y se puede cancelar.

- Los grupos salen por lo que ocupan de más. Se filtran como las listas: `>10mb`, `:foto`.
- No marca nada solo. «Marcar…» deja de una vez el más antiguo, el más reciente o los de una de las dos pestañas.
- No deja marcar todas las copias de un grupo. Antes de quitar cada una comprueba que la que se queda sigue ahí y no ha cambiado.
- Van a la papelera y se pueden deshacer. En un servidor se borran del todo, y lo avisa.
- No cuenta los vacíos, los enlaces, los enlaces duros ni lo que está solo en la nube. Lo oculto, solo si se está enseñando.

## Comparar y sincronizar

Con dos paneles, `Ctrl+D` compara la carpeta de uno con la del otro, con todo lo que llevan dentro, y enseña solo las diferencias. No se cambia nada hasta aceptarlo.

| Modo | Lo que falta | Lo más nuevo en el origen | Lo más nuevo en el destino | Lo que sobra en el destino |
| --- | --- | --- | --- | --- |
| Solo actualizar (`A`) | Se copia | Se sustituye | Se queda | Se queda |
| Espejo (`E`) | Se copia | Se sustituye | Se sustituye | Se borra |

- `←` y `→` dicen hacia dónde se copia. De entrada, desde el panel en el que estás.
- Cada línea se puede quitar de la lista con `Espacio` o pulsándola. Una carpeta arrastra lo que lleva dentro.
- Los botones «Copiar», «Sustituir» y «Borrar» tachan el grupo entero, que se queda sin hacer.
- Al terminar queda el informe: cómo ha ido cada elemento, con «Reintentar» para lo que falló, y guardarlo en Markdown o CSV. Los 30 últimos se guardan solos.
- Dos archivos son iguales si coinciden el tamaño y la fecha. «Comparar el contenido» los lee enteros en vez de fiarse de la fecha.
- Los archivos ocultos también cuentan.
- Antes de borrar o de sustituir sin vuelta atrás, pregunta. En este equipo, lo borrado y lo sustituido va a la papelera y todo se deshace con `Ctrl+Z`. **En un servidor no hay papelera ni se puede deshacer.**
- Lo que cambie entre la comparación y la copia no se toca: se avisa. Si algo no se puede copiar, no se borra nada.
- Una carpeta que no se puede leer se deja como está en los dos lados.
- Mientras se copia, la ventana enseña cada elemento (en cola, en curso, hecho, sin tocar o con un problema), lo que lleva, la velocidad y lo que falta. Con `Esc` sigue de fondo.
- El icono de la barra de tareas enseña el progreso, en Windows y en KDE, y avisa al terminar.

Muchos servidores FTP ponen a cada archivo la fecha en que se subió. Por eso, si ocupa lo mismo y el más nuevo es el del FTP, se da por igual.

## Vistas

| Vista | Qué enseña | Flechas |
| --- | --- | --- |
| Detallada (`Ctrl+3`) | Nombre, tamaño, fecha y tipo. Se ordena pulsando la cabecera, y las carpetas se despliegan dentro | `→` despliega y entra; `←` sale y pliega |
| Lista (`Ctrl+2`) | Solo nombres, en varias columnas | En las cuatro direcciones |
| Iconos (`Ctrl+1`) | Iconos grandes, con miniaturas de imágenes, vídeos y PDF | En las cuatro direcciones |
| Columnas (`Ctrl+4`) | Cada carpeta en su columna, y la vista previa en la última | `→` entra; `←` sube |

Cada carpeta recuerda la vista y el orden que se eligen en ella. Las demás se abren en la detallada y por nombre, o como se ponga en los ajustes. «Agrupar por fecha», en el menú del botón derecho o en `Ctrl+K`, reparte una carpeta en Hoy, Ayer, Esta semana y así hacia atrás; también se recuerda. Con «Solo archivos», las carpetas van aparte, juntas. Las fotos pueden agruparse por el día en que se hicieron. Desde las columnas se sigue en columnas al entrar y al subir.

El tamaño de los iconos se cambia con `Ctrl` y la rueda, con `Ctrl` y `+` o `-`, o con el mando de abajo a la derecha. Se pueden elegir varios arrastrando un recuadro desde un hueco; en la detallada, también desde la misma fila, a la derecha del nombre (del nombre o del icono se arrastran los archivos).

Las miniaturas se guardan solo en la memoria, y solo las de lo que se ve y poco más. En Linux se aprovechan las que ya hayan hecho Dolphin u otros programas, y en Windows, las del Explorador. En los servidores vienen quitadas, porque para hacerlas hay que traer cada foto entera; se activan en los ajustes, y nunca se hacen de los vídeos.

La vista detallada alterna dos tonos de fondo para seguir mejor cada fila; se quita en los ajustes.

En los ajustes se puede pedir que las carpetas vayan siempre delante y de la A a la Z, aunque los archivos se ordenen por fecha, tamaño o tipo.

## Barra lateral y dispositivos

Para añadir una carpeta a Lugares se arrastra hasta el título de la sección o entre dos lugares, donde sale una línea. Soltada encima de un lugar, pregunta si copiarla o moverla dentro, o ponerla en la barra.

En Linux, Dispositivos enseña todas las particiones con archivos. Las que no están montadas salen apagadas: al pulsarlas se montan y se abren, y es el sistema quien pide la contraseña si hace falta. Con el botón derecho se desmontan o se expulsan. Hace falta `udisksctl` (paquete `udisks2`), que ya traen los escritorios. Las cifradas no salen hasta que se desbloquean con otro programa. En Windows, los discos USB y las tarjetas tienen «Expulsar».

## Menú y otros programas

El menú sale con el botón derecho, con la tecla `Menú` o con `Mayús+F10`, también en el buscador. Se maneja con las flechas, `Intro` y `Esc`, y una letra lleva a lo que empieza por ella.

Sus elementos se eligen en los ajustes, donde hay algunos más que vienen quitados: vista previa, deshacer, borrar para siempre, seleccionar todo, subir, buscar, dividir, comparar y ajustes.

En Linux, un programa se ejecuta al abrirlo, desde su carpeta. Si no tiene permiso para ejecutarse, pregunta si dárselo. Con un guion (`.sh` y similares) pregunta si abrirlo, ejecutarlo o ejecutarlo en una terminal, y con un acceso directo (`.desktop`), si ejecutarlo o verlo como texto. Los programas de Windows necesitan Wine.

«Abrir con» enseña los programas que sirven para ese archivo, con los más usados para ese tipo delante. «Abrir terminal aquí» usa la terminal predeterminada (en Windows, Windows Terminal o PowerShell).

### Lo que añaden otros programas

- **Linux:** salen los menús que haya instalados para Dolphin, con sus mismas condiciones, y «Comprimir con Ark» y «Extraer con Ark» si está instalado. DOCFiles solo los lee.
- **Windows:** están en «Más opciones de Windows», al final del menú: 7-Zip, compartir, versiones anteriores, propiedades… Se le piden al sistema al abrir ese submenú, así que tarda un momento. Las que un programa haya hecho solo para el menú nuevo de Windows 11 pueden no salir.

Todas se pueden quitar y ordenar en los ajustes, «Elementos del menú contextual». Las de Windows aparecen en esa lista después de haberlas visto una vez. No salen con archivos de un servidor ni de dentro de un comprimido.

### Tus scripts

Se añaden en los ajustes, «Tus scripts», o con `Ctrl+K`. De cada uno se dice:

- **Qué ejecuta:** la ruta de un script o una orden. En ella, `%F` es lo elegido, `%f` solo el primero, `%d` la carpeta y `%o` la del otro panel; sin ninguna, lo elegido va al final. En Linux la orden la lee `bash`; en Windows es un programa con sus argumentos, y los `.ps1` y `.py` se pueden poner tal cual. `%F`, `%f`, `%d` y `%o` no necesitan comillas aunque haya espacios.
- **Cuándo sale:** con archivos, carpetas o las dos cosas; con uno, varios o los que sean; solo con unas clases (imágenes, vídeo, audio, documentos, código, comprimidos) o extensiones, y solo dentro de unas carpetas. Sin nada elegido, cuenta la carpeta en la que se está.
- **Cómo:** en un submenú o suelto, con un atajo, una vez con todo o una por archivo, y en una terminal o sin ella. Si falla, la barra de estado dice por qué.

También salen en `Ctrl+K`. Se guardan en `scripts.toml`, que se puede copiar a otro equipo.

## Abrir y guardar desde otros programas (Linux)

DOCFiles puede ser la ventana que sale al abrir o guardar en otros programas. Se pone en los ajustes, en «Otros programas».

- **Qué hace falta:** `xdg-desktop-portal` 1.20.1 o posterior.
- **En qué programas sale:** en los que usan el cuadro del escritorio, como los de Flatpak y los navegadores basados en Chromium. En Firefox hay que poner `widget.use-xdg-desktop-portal.file-picker` a `1` en `about:config`. Los programas de KDE llevan el suyo, y no cambia.
- **Qué se instala:** una copia del programa en `~/.local/share/docfiles`, para que siga funcionando aunque muevas o borres la tuya, y tres archivos de configuración del portal. Al quitarlo se borran, y vuelve lo que hubiera. La copia se actualiza sola al abrir una versión más nueva.
- **Si fallara,** se abre el cuadro de KDE o el de GTK.

La ventana tiene tus lugares, tus vistas, la vista previa y tus atajos. Al guardar, el teclado empieza en el nombre:

| Tecla | Acción |
| --- | --- |
| `Intro` | En el nombre, guardar o abrir. En la lista, entrar en la carpeta o elegir el archivo |
| `Ctrl+Intro` | Guardar, abrir o elegir la carpeta, estés donde estés |
| `Tab` | Pasar del nombre a la lista, y al revés |
| `Ctrl+↑` / `Ctrl+↓` | Cambiar el tipo de archivo |
| `Ctrl+Mayús+F`, `Ctrl+P`, `Ctrl+L` | Ir a otro sitio. Al guardar, después se sigue por el nombre |
| `Ctrl+N` | Crear una carpeta y entrar en ella |
| `Esc` | Cancelar |

En el nombre también se puede escribir una ruta. Para abrir sirven los servidores: se trae una copia, y lo que se cambie en ella no vuelve al servidor. Para guardar no, porque los demás programas no saben escribir en ellos.

## Teclado

| Tecla | Acción |
| --- | --- |
| Flechas | Moverse (ver las vistas) |
| `Retroceso` | Subir una carpeta |
| `Ctrl+1` a `Ctrl+4` | Iconos, lista, detallada y columnas |
| `Mayús` + flechas, `Ctrl+A` | Elegir varios |
| `Ctrl+Mayús+A` | Invertir la selección |
| `Ctrl+Mayús+D` | Cambiar entre el tema claro y el oscuro |
| `Intro` | Entrar en la carpeta o abrir el archivo |
| Escribir, o `/` | Filtrar la carpeta |
| `Ctrl+F` | Buscar en las subcarpetas. Con una barra al final (`informes/`), solo carpetas; también en `Ctrl+P` |
| `Ctrl+Mayús+F` | Elegir un lugar, un remoto o un disco, y buscar dentro |
| `Ctrl+P` | Ir a una carpeta o archivo frecuente |
| `Ctrl+K` | Buscar una orden o un ajuste por su nombre |
| `Espacio` | Marcar o desmarcar (bandeja) |
| `Mayús+Espacio` | Visor rápido |
| `Ctrl` y `+`, `-`, `0` o la rueda | Zoom de la vista previa o, si no hay ninguna, de los iconos. En el visor, también sin `Ctrl` |
| `Ctrl+AvPág` / `Ctrl+RePág` | Página u hoja siguiente o anterior. En el visor, también sin `Ctrl` |
| `Ctrl+Espacio` | Reproducir o parar el audio o el vídeo |
| `Ctrl+←` / `Ctrl+→` | Atrasar o adelantar 5 segundos lo que se reproduce |
| `Ctrl+U` | Ver el código de un SVG o el texto de un CSV |
| `Ctrl+L` | Escribir una ruta o una dirección |
| `Ctrl+Mayús+L` | Conectar con un servidor |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copiar, cortar y pegar |
| `Ctrl+Z` | Deshacer |
| `Alt+←` / `Alt+→` / `Alt+↑` | Atrás, adelante y subir una carpeta |
| `Alt+Inicio` | Ir a la carpeta de inicio |
| `F9` | Mostrar u ocultar la barra lateral |
| `F11` | Vista previa en la última columna o, en las demás vistas, al lado de la lista. Con dos paneles: ninguna, una común o dos |
| `F2` | Renombrar |
| `Mayús+F2` | Renombrar en bloque |
| `Ctrl+N` | Crear archivo o carpeta |
| `Supr` | A la papelera |
| `Mayús+Supr` | Borrar para siempre (pide confirmación) |
| `Ctrl+B` | Mostrar la bandeja |
| `Ctrl+Mayús+C` | Copiar la ruta |
| `Ctrl+T` / `Ctrl+W` | Abrir o cerrar pestaña |
| `Ctrl+Mayús+W` | Volver a abrir la última pestaña cerrada |
| `Ctrl+Tab` | Pestaña siguiente |
| `Ctrl+Mayús+P` | Fijar la pestaña |
| `F3`, `Ctrl+\` | Uno o dos paneles |
| `Menú`, `Mayús+F10` | Menú de lo elegido |
| `Ctrl+Mayús+T` | Abrir una terminal en esta carpeta |
| `Ctrl+D` | Comparar los dos paneles y sincronizarlos |
| `Tab` | Pasar al otro panel |
| `Ctrl+H` | Archivos ocultos |
| `Alt+Inicio` | Carpeta personal |
| `F5` | Actualizar |
| `F12` | Medidas de rendimiento e informe |
| `Ctrl+,` | Ajustes: letras, vistas, miniaturas, barra lateral, qué se abre al empezar… |

Con `Ctrl+Mayús+F` se escribe parte del nombre del sitio e `Intro`; después, lo que se busca. Debajo de los sitios salen también las carpetas frecuentes que casen: con ellas, `Intro` entra directamente. Ya dentro de un sitio y sin nada escrito, `Intro` va a él y `Retroceso` deja elegir otro.

Otras acciones no tienen atajo de fábrica, pero se dan con `Ctrl+K` y se les puede poner uno: duplicar la pestaña, abrir en otra pestaña o en el otro panel, añadir a Lugares, mover o copiar a otra carpeta, crear accesos directos, ver las propiedades del disco, ordenar, y copiar, mover, vaciar o desplegar la bandeja. Montar, desmontar y expulsar discos está solo en `Ctrl+K`.

En `Ctrl+F` y `Ctrl+P`, con lo elegido:

| Tecla | Acción |
| --- | --- |
| `Intro` / `Ctrl+Intro` | Abrirlo / verlo en su carpeta |
| `Tab` | Pasar del texto a la lista, y al revés. Al volver, el texto queda marcado. También se vuelve con `↑` en el primero |
| `Espacio`, en la lista | Marcar (bandeja) |
| `Mayús+Espacio`, en la lista | Vista previa |
| `Ctrl+C` / `Ctrl+X` | Copiarlo o cortarlo |
| `Ctrl+V` | Pegar archivos en la carpeta elegida o, si es un archivo, en la suya |
| `Ctrl+Mayús+C` | Copiar su ruta |

Se cambian en los ajustes (`Ctrl+,`, «Atajos de teclado»): `Intro` y la combinación nueva. Una acción puede tener varias, y si la combinación ya es de otra, pregunta. Quedan apuntados en `config.toml`, que también se puede editar a mano. No se cambian las teclas de moverse, `Intro`, `Esc`, las letras sueltas (sirven para filtrar) ni las propias de cada ventana. Con `modo_vim = true`, `H J K L` mueven como las flechas y el filtro empieza por `/`.

## Modo portable

Si junto al ejecutable hay un archivo `portable.flag` o `config.toml`, todo se guarda ahí. Si no, en `~/.config/docfiles` (Linux) o `%APPDATA%\DOCFiles` (Windows).

## Actualizaciones

Cada versión tiene su número y su [release en GitHub](https://github.com/daviddoc/DOCFiles/releases), con lo que trae. También está en [CHANGELOG.md](CHANGELOG.md).

| Sistema | Para actualizarse | La primera vez |
| --- | --- | --- |
| Linux | `DOCFiles-X.Y.Z-linux-x86_64` y `DOCFiles-linux-x86_64.json` | El mismo ejecutable, con permiso para ejecutarse (`chmod +x`). Se puede cambiar de nombre |
| Windows | `DOCFiles-X.Y.Z-windows-x64.exe` y `DOCFiles-windows-x64.json` | `DOCFiles-X.Y.Z-windows-x64.zip`, que trae la carpeta portable |

**Después**, al abrir DOCFiles, y al volver a su ventana si han pasado más de 6 horas, se pregunta a GitHub por la última. Si es más nueva y todos sus datos cuadran, sale en la barra de abajo con «Actualizar y reiniciar»; al pulsar en el texto se ven sus novedades. Nunca se actualiza sin pedirlo. Se puede buscar a mano, y quitar la comprobación, en Ajustes, «Actualizaciones». Ahí está también la versión instalada: `0.16.0 · compilación N · commit`, o `compilación local` si no la ha hecho GitHub. Una local no se actualiza.

Al actualizar:

1. Descarga el ejecutable nuevo en la misma carpeta, como `.DOCFiles.nuevo`. Si ahí no se puede escribir, lo dice y no hace nada más.
2. Comprueba que el tamaño y el SHA-256 son los publicados.
3. Lo pone en lugar del que hay, con el mismo nombre. En Linux le da permiso de ejecución y lo cambia aunque esté en marcha. En Windows, el que está en marcha se aparta como `.exe.old`, y se borra al abrir el nuevo.
4. Abre el nuevo con `--esperar` y el número del proceso anterior, que se cierra. El nuevo espera hasta 15 segundos a que termine, y vuelve a tus pestañas.

Los ajustes y lo demás no se tocan. Con una copia en marcha no se reinicia. Las ventanas abiertas con «Ventana nueva» siguen con la versión de antes hasta que se cierran. Si DOCFiles es el cuadro de abrir y guardar en Linux, su copia se pone al día sola. Si `ayuda.html` y `LICENCIAS.txt` siguen junto al programa, también se ponen al día al abrir el nuevo; si los has quitado, no vuelven.

**Lo que protege.** La conexión es HTTPS con GitHub, y el SHA-256 detecta una descarga dañada o a medias. No hay una firma propia: quien pudiera escribir en el repositorio podría publicar lo que quisiera.

## Publicar una versión

Subir algo a `main` no compila ni publica nada.

1. Lo que cambia se apunta en [CHANGELOG.md](CHANGELOG.md), en «Sin publicar».
2. En Actions se lanzan **Linux** y **Windows** sobre `main`. Compilan y pasan todas las pruebas. Tienen que acabar bien: si el fallo está en el código, la versión se pierde.
3. En Actions, **Publicar versión**, y se elige qué sube: parche, menor o mayor. Pone el número (la única fuente es `Cargo.toml`), pasa las notas a su versión, crea la etiqueta y una release en borrador, vuelve a compilar y probar, y solo si está todo la publica.
4. `git pull`, que ha dejado un commit en `main`.

Si algo falla, la release se queda en borrador y nadie la ve. Por algo pasajero, **Re-run failed jobs**, y no el flujo entero, que subiría otra versión. Si es del código, se arregla y se publica un parche. Una versión publicada no se cambia nunca.

Lo hacen `scripts/version.py` y `scripts/publicar.py`. Mientras haya instalaciones con la 0.15.3 o anterior, que solo leen la release «ultima», cada versión se deja también allí. Cuando no quede ninguna, se borra esa release y el último paso de `publicar.yml`.

## Compilar

```sh
cargo test --workspace
cargo build --release
```

## Documentos

- [Ayuda](docs/ayuda.html): todas las funciones, en un solo archivo HTML. Se escribe en `docs/ayuda/ayuda.md` y se hace con `python3 herramientas/ayuda.py`, que avisa si falta por explicar alguna acción, ajuste o elemento del menú.
- [Cambios de cada versión](CHANGELOG.md)
- [Requisitos (PRD)](docs/PRD.md)
- [Prototipo de la fase 0](prototipos/fase0)

Licencia [MIT](LICENSE). El lector de documentos es de [rustyfiles](https://github.com/gelenmedya/rustyfiles), de Özer Güzel, también [MIT](crates/core-docs/LICENSE-rustyfiles). Las licencias de todo lo que lleva dentro el ejecutable están en [LICENCIAS.txt](LICENCIAS.txt) y en los ajustes. Al cambiar las dependencias se rehace con `python3 herramientas/licencias.py`.
