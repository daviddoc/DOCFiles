# Cambios

Cada versión tiene [su release en GitHub](https://github.com/daviddoc/DOCFiles/releases) con estas mismas notas. Lo que se está preparando va en «Sin publicar»: al publicar, pasa a su número (ver [Publicar una versión](README.md#publicar-una-versión)).

## [Sin publicar]

## [0.26.0] - 2027-01-02

### Nuevas funcionalidades

- **Botones «Bandeja» y «Actividad»**, siempre abajo a la izquierda. El de la bandeja dice cuántos archivos hay, y se pueden soltar encima.
- **El menú del botón derecho se puede ordenar** en los ajustes: arrastrando o con `Alt+↑` y `Alt+↓`. También las rayas.
- **La ruta**: botones para copiarla y escribirla; al escribir propone carpetas (`Tab` completa); la flecha `›` enseña las carpetas del mismo nivel, «…» las que no caben, y el botón derecho abre un menú.
- **Bandeja nueva**: una tira baja con una ficha por archivo y su carpeta, y botones con icono. La flecha la despliega en una lista por carpetas, con lo que ocupa cada uno.
- **Actividad nueva**: cada trabajo con su barra, lo que queda y la velocidad. «Reintentar» prueba otra vez lo que falló al copiar, mover o borrar, y «Deshacer» está en lo último.

### Mejoras

- La bandeja y la actividad comparten el mismo sitio y se alternan con sus botones. La altura se cambia arrastrando el borde.
- `Espacio` marca el archivo sin pasar al siguiente, también en el visor rápido.
- Desaparece `Ctrl+Mayús+B`: para llevar a la bandeja está `Espacio`, y en el menú «Marcar (bandeja)».

## [0.25.1] - 2027-01-02

### Correcciones

- El cuadro de abrir y guardar (Linux) enseña los lugares, las pestañas y los recientes de la ventana de DOCFiles que esté abierta, aunque el programa haya cambiado de carpeta. Antes podía quedarse con los de otra configuración.
- «Guardar y mostrar» abre una pestaña en la ventana que ya hay. Por el mismo motivo, a veces abría otra ventana.

## [0.25.0] - 2027-01-02

### Nuevas funcionalidades

- **«Mover a» y «Copiar a»** en el menú: a tus Lugares, a las pestañas abiertas o a la carpeta que busques o escribas. Se puede deshacer.
- **«Crear acceso directo»**, aquí o en el Escritorio: `.lnk` en Windows; en Linux, un enlace o un `.desktop` si es un programa.
- **Propiedades de los discos**, con el botón derecho en la barra lateral.

### Mejoras

- En Windows, el acceso directo a una carpeta se abre en DOCFiles y no en el Explorador.

## [0.24.0] - 2027-01-02

### Nuevas funcionalidades

- **`Espacio` marca** el archivo (lo pone en la bandeja) y baja al siguiente. **La vista previa pasa a `Mayús+Espacio`.**
- **La bandeja** permite llevar a la papelera y comprimir, y se vacía de lo que sale bien; con «Conservar» no se vacía.
- **Con dos paneles, vista previa en tres estados**: ninguna, una común o dos para comparar.
- **Raya al arrastrar pestañas**, que indica dónde caerán.
- **«Guardar y mostrar»** (`Ctrl+Intro`) en el cuadro de guardar de Linux.
- **Extraer aquí y borrar el comprimido**: el comprimido va a la papelera, y solo si ha salido todo. «Deshacer» lo devuelve.
- **Fotos HEIC y AVIF con miniatura y vista previa.** En Linux hace falta `libheif`; en Windows, las extensiones HEIF y HEVC de Microsoft Store.
- **Agrupar por la fecha de la foto**: botón derecho, «Agrupar por fecha», «Por la fecha de la foto». Se recuerda en cada carpeta.
- **Lo borrado sale en la actividad**, con la hora y si fue a la papelera o para siempre.

## [0.23.0] - 2026-12-30

### Nuevas funcionalidades

- **Añadir a un comprimido que ya existe** (ZIP, 7Z, TAR y TAR.GZ): pega o suelta archivos y carpetas dentro, suéltalos encima, o usa «Añadir a un comprimido…» en el menú. Se prepara aparte y se comprueba antes de sustituir al de antes, que va a la papelera, así que «Deshacer» lo devuelve. Tus archivos siempre se copian.

## [0.22.0] - 2026-12-30

### Nuevas funcionalidades

- **`Ctrl+K` encuentra también los ajustes**, con su apartado y cómo están. `Intro` cambia ahí mismo los de sí o no; los demás se abren en su sitio.
- **Buscar en los ajustes**: ábrelos y escribe. Valen también otros nombres, como «oscuro», «fuente» o «fotos».

### Mejoras

- Los encabezados de los ajustes se ven mucho más.
- **Doble clic en el borde de una columna** para ajustarla a su contenido, en la vista detallada y en la de columnas.
- Al extraer salen también los **enlaces** (en Windows, solo los duros). Los que apuntan fuera de lo extraído se quedan dentro, y te lo dice.
- **Cerrar con trabajos en marcha** lo pregunta en un recuadro en el centro, con lo que se cancelaría.
- Con muchas pestañas, los nombres se siguen leyendo: la barra se desplaza con la rueda o con las flechas de los lados.
- Los volúmenes de un comprimido (`.zip.001`, `.r00`…) llevan el icono de su formato.
- Los avisos de la barra de abajo se quitan solos.

### Correcciones

- Con dos paneles, cambiar el ancho de una columna en uno cambiaba también el otro. Ahora cada panel tiene sus anchos y los recuerda.
- Los programas y guiones extraídos perdían el permiso para ejecutarse en Linux.
- De un comprimido con nombres repetidos o rutas peligrosas se dejaban archivos fuera sin decirlo. Ahora aparecen en el informe. De un TAR ampliado sale siempre la última versión de cada archivo.
- Al intercambiar nombres en bloque, cancelar o un fallo podían dejar un archivo oculto con un nombre provisional.
- Al cancelar justo cuando acababa la copia de un archivo suelto, «Deshacer» no lo quitaba.
- Si fallaba una compresión, «Actividad» daba por hechos algunos de sus archivos.
- Los archivos con huecos, como los discos de máquinas virtuales, ocupaban todo su tamaño al copiarlos en Linux.
- Las etiquetas de Dolphin de una carpeta no se copiaban a otro disco.
- La vista previa de un volumen (`.zip.001`…) decía que estaba dañado. Ahora enseña lo que hay en el juego entero, o qué volumen falta.

## [0.21.0] - 2026-12-29

### Nuevas funcionalidades

- **Comprimir** en ZIP, 7Z o TAR.GZ, en el botón derecho: con nivel, contraseña (en el 7Z oculta también los nombres), volúmenes del tamaño que quieras y comprobación al terminar.
- **Extraer sin otro programa**: «Extraer aquí» y «Extraer en…» en el botón derecho, también de varios a la vez, con progreso, pausa y cancelar, y pidiendo la contraseña si hace falta.
- **Comprobar un comprimido** sin sacar nada de él.
- **Todos los volúmenes**: `.part1.rar`, `.rar` + `.r00`, `.zip` + `.z01`, `.7z.001` y `.zip.001`, abriendo desde cualquiera. Si falta uno, dice cuál.
- Si tienes 7-Zip instalado, **«Extraer aquí con 7-Zip»** como alternativa.

### Mejoras

- Las opciones de Ark se llaman ahora «Extraer con Ark» y «Comprimir con Ark».

### Correcciones

- En Windows, copiar, mover, renombrar y extraer fallaban con rutas de más de 260 caracteres.
- Los volúmenes `.r00`, `.z01`, `.7z.001` y `.zip.001` no se reconocían y no se podía entrar en ellos.

## [0.20.0] - 2026-12-28

### Nuevas funcionalidades

- **Agrupar por fecha solo los archivos**: en el botón derecho, «Agrupar por fecha», «Solo archivos». Las carpetas van juntas en su propio grupo: delante si en los ajustes van primero, y si no, al final. Cada carpeta lo recuerda.

### Mejoras

- La ayuda explica qué significa cada color del icono de la barra de tareas, y ya no dice que el orden vale para todas las carpetas.

## [0.19.0] - 2026-12-28

### Nuevas funcionalidades

- **El progreso, en el icono de la barra de tareas**, en Windows y en KDE (también en Dash to Dock y Plank): copiar, mover, sincronizar, comparar, buscar duplicados y quitarlos. Con varios trabajos, el total de todos. Sigue con la ventana minimizada.
- **El icono avisa al terminar** si no tienes DOCFiles delante y el trabajo ha durado más de 10 segundos. Si algo ha fallado o hay un nombre repetido por decidir, se queda marcado hasta que vuelvas. Se quita en Ajustes, «Aspecto».

## [0.18.0] - 2026-12-28

### Nuevas funcionalidades

- **Agrupar por fecha**, carpeta a carpeta: Hoy, Ayer, Esta semana, La semana pasada, Este mes, El mes pasado y, más atrás, por meses. Está en el menú del botón derecho, también sobre la cabecera, y en `Ctrl+K`. Cada carpeta lo recuerda. Pulsar un título elige todo el grupo.
- **Cada carpeta recuerda su orden**, además de su vista. El de las demás se elige en Ajustes, «Listas».
- En la barra lateral, el botón derecho abre un lugar, un servidor, un reciente o un disco **en el otro panel**.
- **Al sacar una memoria USB, un disco o un teléfono**, se cierra lo que tuvieras abierto de ahí, y desaparece de Recientes.
- **Si un servidor deja de contestar**, su panel lo dice en vez de seguir enseñando los archivos, con «Reintentar» y «Cerrar». Cuando vuelve, la carpeta se abre sola.
- **Las pestañas de DOCFiles, en su ventana de abrir y guardar** (Linux): arriba del todo en la barra lateral y las primeras en `Ctrl+Mayús+F`. Con `Ctrl+G` se va a la carpeta que tienes delante en DOCFiles; otra vez, a la siguiente pestaña.
- **Cada elemento, a la vista**, al copiar, mover, sincronizar y quitar duplicados: en cola, en curso, hecho, sin tocar o con un problema y su motivo, con colores. Se despliega desde la barra de abajo y se acumula hasta cerrar el programa.
- **Informe al terminar** de sincronizar o de quitar duplicados, con «Reintentar» para lo que se quedó sin hacer. Se guarda en Markdown o en CSV, y los 30 últimos se guardan solos.

### Mejoras

- En Comparar y sincronizar, tachar «Copiar», «Sustituir» o «Borrar» deja esos cambios sin hacer: antes solo los escondía de la lista. El botón dice lo que se va a hacer («Sincronizar: borrar 12»).
- La barra de abajo dice qué archivo se está copiando.
- La flecha del sentido es mucho más grande, en un botón verde.
- La pregunta antes de borrar para siempre sale en el centro del panel, grande y en rojo, con los nombres. Lo que se va a borrar se marca en rojo en la lista.
- Los nombres repetidos al copiar y «¿Reemplazar?» al guardar salen también en el centro.
- En la vista detallada, lo modificado hace menos de una hora dice «Ahora mismo» o «Hace 7 minutos».

### Correcciones de errores

- Con dos paneles, pulsar un elemento que ya estaba elegido en el otro no pasaba a ese panel. Ahora basta con pulsar en cualquier sitio de él.

## [0.17.1] - 2026-12-27

### Correcciones de errores

- En KDE, las carpetas salían grises con algunos esquemas de color y las versiones nuevas de Breeze. Ahora tienen el mismo color que en Dolphin.

## [0.17.0] - 2026-12-27

### Nuevas funcionalidades

- **Buscador de archivos duplicados.** Encuentra los que tienen exactamente lo mismo dentro, aunque se llamen distinto, en una carpeta o entre dos pestañas, con sus subcarpetas. Tiene su botón a la derecha de la barra. Tú marcas lo que sobra, y de cada grupo se queda siempre al menos una copia.
- **Tema claro.** Se cambia al momento con `Ctrl+Mayús+D`, o en Ajustes, «Aspecto». De entrada sigue el oscuro.
- **Volver a abrir una pestaña cerrada**, con `Ctrl+Mayús+W`: en su sitio, con su carpeta y su vista. Recuerda las 30 últimas, hasta cerrar el programa.
- **Invertir la selección**, con `Ctrl+Mayús+A`.

### Mejoras

- La bandeja se oculta sola al quedarse vacía, si se había abierto al añadir algo. Si la abres tú, se queda.
- La bandeja tiene una × a la derecha para ocultarla con el ratón. Lo que hubiera dentro se conserva.
- En Linux, si una versión nueva cambia el icono del programa, KDE lo enseña sin tener que cerrar la sesión.
- En Windows, la barra del título va del mismo tono que el programa.

## [0.16.0] - 2026-12-26

### Nuevas funcionalidades

- **Versiones con número y con notas.** El aviso de la barra de abajo dice qué versión hay. Al pulsar en él, o en Ajustes, «Novedades de la versión nueva», se ve qué trae, de qué día es y cuánto ocupa.
- En Ajustes, «Ver las versiones en GitHub» lleva a la página con todas las versiones.

### Mejoras

- Antes de ofrecer una versión se comprueba más: que sea posterior a la tuya, de tu sistema, y que el archivo sea el publicado.
- Si GitHub no contesta por haber recibido demasiadas consultas desde tu conexión, lo dice.

### Problemas conocidos

- Si vienes de la 0.15.3 o de una anterior, el aviso dice «compilación 1000000». Es normal, y solo pasa esta vez.

## [0.15.3] - 2026-12-26

Hasta aquí, las versiones no tenían su propia release.

- Lo que abres desde DOCFiles va en su propio grupo: el monitor del sistema ya no le suma su memoria (Linux).
- La vista previa de vídeo gasta menos memoria, y la suelta tras un minuto en pausa.

## [0.15.2] - 2026-12-26

- La ayuda se abre también desde los ajustes, y la de la carpeta se pone al día al actualizar.

## [0.15.1] - 2026-12-26

- Dentro de un comprimido, la pestaña y la ruta lo indican.
- En los buscadores, `Tab` y `↑` vuelven al texto, con todo marcado.
- En la vista detallada se eligen varios arrastrando con el ratón.
- Icono nuevo.

## [0.15.0] - 2026-12-26

- DOCFiles se actualiza solo, cuando se le pide.
