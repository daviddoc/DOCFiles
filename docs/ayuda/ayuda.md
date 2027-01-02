# Primeros pasos

## Qué es DOCFiles
Un gestor de archivos para Windows y Linux que se maneja entero con el teclado o con el ratón. Es un solo programa, sin instalador. Es libre, con licencia MIT.

## Ponerlo en marcha
Descomprime la carpeta donde quieras y abre `docfiles` (en Windows, `docfiles.exe`).

- En Linux, la primera vez se añade él solo al menú de aplicaciones, con su icono. Si luego mueves la carpeta, ábrelo desde el sitio nuevo y el acceso se corrige.
- Hacen falta Windows 10 u 11 de 64 bits, o Linux de 64 bits.
- Las versiones nuevas se ponen desde el propio programa: «Actualizar y reiniciar», en la barra de abajo. Tu configuración se queda.
- Se le puede pasar una carpeta o una dirección al abrirlo: `docfiles /home/ana/Documentos` o `docfiles smb://nas`. Se abre en una pestaña más.

## Llevarlo en una memoria USB
Si junto al ejecutable hay un archivo que se llame `portable.flag` (ya viene en la carpeta), todo lo que DOCFiles guarda se queda ahí: ajustes, pestañas, atajos, scripts. Copia la carpeta entera a otro equipo y lo tendrás igual.

Si borras `portable.flag` y no hay un `config.toml` al lado, lo guarda en `~/.config/docfiles` (Linux) o en `%APPDATA%\DOCFiles` (Windows).

![La ventana, con la vista detallada y la vista previa a la derecha](ventana)

## Las partes de la ventana
- **Barra de botones**, arriba. Eliges tú qué lleva.
- **Barra lateral**, a la izquierda: lugares, remotos, recientes y dispositivos.
- **Pestañas** y, debajo, la **ruta** de la carpeta.
- **La lista** de archivos, y a su derecha la **vista previa**.
- **Barra de estado**, abajo: a la izquierda, lo último que ha pasado; a la derecha, cuántos elementos hay, cuánto ocupa lo elegido, el tamaño de los iconos y las copias en marcha.

## Lo imprescindible
| Tecla | Para qué |
| --- | --- |
| Escribir | Filtrar la carpeta |
| {{vista_previa}} | Ver lo elegido sin abrirlo |
| {{marcar}} | Marcarlo: va a la bandeja |
| {{buscar}} | Buscar en las subcarpetas |
| {{saltar}} | Ir a una carpeta que uses a menudo |
| {{ordenes}} | Hacer cualquier cosa escribiendo su nombre |
| {{dos_paneles}} | Uno o dos paneles |
| {{deshacer}} | Deshacer |

Si no recuerdas un atajo, {{ordenes}} lo enseña junto a cada orden.

## Esta ayuda
@ ayuda
Se abre con {{ayuda}} o desde los ajustes, donde es lo primero que sale. Con la tecla, empieza por el apartado de lo que estés haciendo: en los ajustes, por «Los ajustes»; al renombrar en bloque, por esa parte. Si no, por donde la dejaste.

- Escribe para buscar. [[↑]] y [[↓]] pasan de un apartado a otro, y [[AvPág]] y [[RePág]] desplazan el texto.
- Enseña los atajos que tengas puestos, aunque los hayas cambiado.
- El texto se puede elegir con el ratón y copiar.
- [[Esc]] borra la búsqueda y, si no hay nada escrito, cierra.
- Es la misma que la de `ayuda.html`, el archivo que viene en la carpeta y se abre con el navegador. Al actualizar DOCFiles se pone al día también.

# Moverse

## Entrar, salir y volver
@ subir atras adelante carpeta_personal
- [[Intro]] o doble clic entran en una carpeta. En la vista de columnas basta un clic.
- [[Retroceso]] sube una carpeta.
- Los botones laterales del ratón van atrás y adelante.
- «Inicio» lleva a tu carpeta de inicio, que se elige en los ajustes. Si no has puesto ninguna, es la personal.

## Flechas y saltos
Las flechas dependen de la vista (mira «Las cuatro vistas»). [[AvPág]] y [[RePág]] avanzan una pantalla, e [[Inicio]] y [[Fin]] van al principio y al final.

## La ruta
@ editar_ruta copiar_direccion
- Pulsa en cualquier carpeta de la ruta para ir a ella.
- La flecha de detrás de cada carpeta enseña las que hay en ella: así pasas a otra del mismo nivel. Una letra lleva a las que empiezan por ella.
- Con el botón derecho en una carpeta de la ruta puedes abrirla en otra pestaña o en el otro panel, copiar su dirección, abrir un terminal o añadirla a Lugares.
- Si la ruta no cabe, «…» enseña las carpetas que faltan.
- A la derecha hay dos botones: copiar la dirección y escribirla.
- El lápiz, pulsar en el hueco o {{editar_ruta}} sirven para escribir una ruta. Valen también las direcciones de red: `smb://nas`, `ftp://nas`, `\\nas`.
- Al escribir se proponen carpetas: [[Tab]] completa la primera o la señalada, y sigue desde ahí; [[↓]] y [[↑]] eligen otra, e [[Intro]] va a ella.
- Puedes soltar archivos encima de cualquier carpeta de la ruta.

## Pestañas
@ nueva_pestana cerrar_pestana reabrir_pestana pestana_siguiente pestana_anterior duplicar_pestana abrir_en_pestana
- El botón `+` y {{nueva_pestana}} abren otra en la misma carpeta.
- Con el botón central del ratón, sobre una carpeta la abres en otra pestaña, y sobre una pestaña la cierras.
- {{reabrir_pestana}} vuelve a abrir la última que cerraste, en su sitio. Púlsalo más veces para las anteriores. Se olvidan al cerrar el programa.
- Arrástralas para ordenarlas o para pasarlas al otro panel.
- El botón derecho sobre una pestaña da «Fijar pestaña», «Duplicar pestaña» y «Cerrar».
- Si no caben, gira la rueda encima o pulsa las flechas de los lados. La activa se ve siempre.
- Al cerrar el programa se recuerdan todas.
- Si abres una carpeta desde otro programa, o DOCFiles otra vez, va a una pestaña de la ventana que ya hay. Si esa carpeta ya estaba abierta, pasa a su pestaña.

## Otra ventana
@ ventana_nueva
{{ordenes}} y «Ventana nueva». Empieza con una sola pestaña: la carpeta en la que estás.

- Las pestañas que se recuerdan son las de la primera ventana. Las de las demás se pierden al cerrarlas.
- Los ajustes que cambies en cualquiera se guardan.

## Pestañas fijadas
@ fijar_pestana
Una pestaña fijada se encoge a dos letras, se queda a la izquierda y no se cierra sin querer. Siguen ahí aunque DOCFiles empiece siempre en la carpeta de inicio.

## Dos paneles
@ dos_paneles otro_panel abrir_en_otro_panel
- También se dividen arrastrando una pestaña al borde izquierdo o derecho de la ventana.
- [[Tab]] pasa de un panel a otro. El activo tiene la ruta sobre un fondo de color, y el otro se ve algo apagado (se quita en los ajustes).
- La raya de en medio se arrastra para repartir el sitio.
- Cada panel tiene sus pestañas y su vista. Para la vista previa hay tres estados: ver «La vista previa al lado».
- Al llevarse la última pestaña de un panel, se vuelve a uno solo.

## Volver a leer la carpeta
@ actualizar
Las carpetas de tu equipo se actualizan solas cuando algo cambia. En los servidores, lo que haga otra persona se ve al pulsar {{actualizar}}.

# Vistas y orden

## Las cuatro vistas
@ vista_iconos vista_lista vista_detallada vista_columnas
| Vista | Qué enseña | Flechas |
| --- | --- | --- |
| Detallada | Nombre, tamaño, fecha y tipo. Las carpetas se despliegan dentro de la propia lista | [[→]] despliega y luego entra; [[←]] pliega y luego sale |
| Lista | Solo nombres, en varias columnas | En las cuatro direcciones |
| Iconos | Iconos grandes, con miniaturas | En las cuatro direcciones |
| Columnas | Cada carpeta en su columna, y la vista previa en la última | [[→]] entra; [[←]] sube |

Cada carpeta recuerda la vista y el orden que elijas en ella (las 500 últimas). Las demás se abren con la que pongas en los ajustes. Si estás en columnas, sigues en columnas al entrar y al subir.

![La vista de iconos, con miniaturas](iconos)

## Ordenar
@ ordenar_nombre ordenar_tamano ordenar_fecha ordenar_tipo
- En la vista detallada, pulsa la cabecera. Otra vez, al revés.
- En las demás, botón derecho en un hueco y «Ordenar por», o {{ordenes}}.
- Cada carpeta recuerda su orden. El de las que no has tocado se elige en los ajustes, «Listas».
- «Ordenar por», «Como las demás carpetas», olvida lo que habías elegido en esa.
- Lo modificado hace menos de una hora dice «Ahora mismo» o «Hace 7 minutos», y después la fecha.
- En los nombres, los números se ordenan por su valor: `foto 2` va antes que `foto 10`.

## Agrupar por fecha
@ agrupar_fecha agrupar_archivos agrupar_foto
Muy cómodo en Descargas: reparte la carpeta en Hoy, Ayer, Esta semana, La semana pasada, Este mes, El mes pasado y, más atrás, por meses, con lo último arriba.

Botón derecho en un hueco, en la cabecera o en un título, y «Agrupar por fecha»:

| Opción | Qué hace |
| --- | --- |
| Archivos y carpetas | Las carpetas van en su fecha, mezcladas con los archivos |
| Solo archivos | Las carpetas van juntas en su propio grupo, «Carpetas». Sale delante si en los ajustes están «Carpetas primero en las listas» o las carpetas por orden alfabético; si no, al final |
| Sin agrupar | Como estaba. Sale cuando la carpeta está agrupada |
| Por la fecha del archivo | La de siempre: cuándo se modificó |
| Por la fecha de la foto | Las fotos, por el día en que se hicieron |

**La fecha de la foto** es la que guarda la cámara dentro de la imagen. Con ella van los grupos, el orden por fecha y la columna «Fecha». Lo que no la tiene (documentos, vídeos, capturas, fotos sin ese dato) sigue con la del archivo. Se lee al abrir la carpeta: si hay muchas, la lista sale antes y algunas fotos cambian de grupo al terminar. En los servidores y dentro de un comprimido se usa la del archivo.

- Las dos primeras están también en {{ordenes}}, y puedes ponerles un botón en la barra o un atajo. Otra vez, lo quitan.
- Es de cada carpeta, y se recuerda.
- Pulsando la cabecera cambias el orden dentro de los grupos.
- Un clic en un título elige todo el grupo.
- Funciona en detallada, lista e iconos. En columnas no salen los títulos.

## Carpetas delante
En los ajustes puedes pedir «Carpetas primero en las listas» y «Carpetas siempre por orden alfabético, delante de los archivos». Con lo segundo, los archivos pueden ir por fecha y las carpetas seguir de la A a la Z.

## Tamaño de los iconos y ancho de las columnas
- [[Ctrl]] y la rueda, [[Ctrl +]] y [[Ctrl -]], o el mando de abajo a la derecha. [[Ctrl 0]] vuelve al de siempre.
- Con una vista previa abierta, [[Ctrl +]] y [[Ctrl -]] amplían la vista previa, no los iconos.
- Los bordes de las columnas se arrastran, y con doble clic se ajustan a lo que contienen. Con dos paneles, cada uno tiene sus anchos y los recuerda. En una ventana estrecha, la vista detallada esconde las que no quepan.

## Miniaturas
Salen en la vista de iconos: imágenes, vídeos, PDF y piezas STL.

- Se guardan solo en la memoria. En Linux se aprovechan las que ya hayan hecho Dolphin u otros programas; en Windows, las del Explorador.
- En los servidores vienen quitadas, porque hay que traer cada foto entera. Se activan en los ajustes, para fotos de hasta 20 MB y nunca para vídeos.

## Archivos ocultos
@ ocultos
Enseña o esconde los archivos ocultos en todas las carpetas. El buscador hace lo mismo que la lista.

# Elegir y filtrar

## Elegir varios
@ seleccionar_todo invertir_seleccion
- [[Ctrl]] y clic añade o quita uno. [[Mayús]] y clic, o [[Mayús]] y flechas, elige un tramo.
- Con el ratón, arrastra un recuadro desde un hueco en las vistas detallada, de lista y de iconos. Con [[Ctrl]] se suma a lo que ya había.
- En la detallada también vale empezar en la misma fila, a la derecha del nombre. Para arrastrar los archivos, tira del nombre o del icono.
- {{seleccionar_todo}} elige todo lo que se ve. Con un filtro puesto, solo lo filtrado.
- {{invertir_seleccion}} cambia lo elegido por lo que no lo estaba. Para quedarte con todo menos dos archivos, elige esos dos e invierte.

## Filtrar la carpeta
@ filtrar
Empieza a escribir y se queda solo lo que coincide.

- No importan las mayúsculas ni las tildes, y varias palabras valen en cualquier orden: `acta mar` encuentra «Marzo, acta 2».
- También valen `*` y `?`, y entonces tiene que coincidir el nombre entero: `*.pdf`, `img_????.jpg`.
- [[Intro]] abre lo primero, una flecha o [[Tab]] pasan a la lista, y [[Esc]] quita el filtro.
- Para elegir por tipo: escribe `*.jpg`, pulsa una flecha y {{seleccionar_todo}}.

## Filtrar por tamaño, fecha y tipo
Escribe `:` y sale la lista de lo que se puede poner. [[Tab]] completa. Vale igual en el filtro de la carpeta y en {{buscar}}.

| Escribe | Se quedan |
| --- | --- |
| `>10mb`, `<500kb`, `>1gb` | Los de más o menos de ese tamaño. Sin unidad, son MB |
| `:hoy`, `:ayer`, `:semana`, `:mes`, `:año` | Los cambiados en ese tiempo. La semana empieza el lunes |
| `:7d` | Los de los últimos 7 días, o los que pongas |
| `:2026`, `:2026-11`, `:2026-11-03` | Los de ese año, ese mes o ese día |
| `:foto`, `:vídeo`, `:audio`, `:doc`, `:código`, `:zip`, `:programa` | Los de ese tipo |
| `:carpeta` | Solo carpetas |

- Se juntan con el nombre y entre sí: `acta :doc :2026 >1mb`.
- Dos tipos suman: `:foto :vídeo` enseña los dos.
- En {{buscar}}, si solo pones datos, salen primero los más grandes, o los más nuevos si has puesto una fecha.

# Buscar y saltar

## Buscar en las subcarpetas
@ buscar
Escribe parte del nombre. Mira en la carpeta en la que estás y en todo lo que cuelga de ella.

- Valen las mismas reglas que en el filtro. Si pones varias palabras, alguna puede estar en el nombre de una carpeta: `2026 presupuesto`.
- Con una barra al final, solo carpetas: `informes/`.
- Mira los nombres, no lo que hay dentro de los archivos.
- Enseña los 500 resultados que más se parecen.

![El buscador, con la vista previa del resultado](buscar)

## Buscar en otro sitio
@ buscar_en
1. Escribe parte del nombre de un lugar, un remoto o un disco, y pulsa [[Intro]].
2. Escribe lo que buscas.

Entre los sitios salen también tus carpetas frecuentes: con ellas, [[Intro]] entra directamente. [[Ctrl+Intro]] va al sitio sin buscar. Con el sitio ya elegido y nada escrito, [[Intro]] va a él y [[Retroceso]] deja elegir otro.

## Ir a lo que más usas
@ saltar olvidar_frecuentes
DOCFiles aprende qué carpetas y archivos usas más. Una carpeta cuenta cuando pasas en ella segundo y medio. Basta con unas letras del nombre, aunque no vayan seguidas. También vale la barra final para ver solo carpetas.

La lista está en `frecuentes.txt`, junto a tu configuración, y no sale de tu equipo. Se borra con {{ordenes}} y «Olvidar las carpetas y los archivos frecuentes».

## Trabajar con lo encontrado
En los dos buscadores, sin cerrarlos:

| Tecla | Qué hace |
| --- | --- |
| [[Intro]] / [[Ctrl+Intro]] | Abrirlo / verlo en su carpeta |
| [[Tab]] | Pasar del texto a la lista, y al revés. Al volver, el texto queda marcado, para escribir otra cosa |
| [[↑]], en el primero de la lista | Volver al texto |
| {{vista_previa}}, en la lista | Vista previa |
| {{marcar}}, en la lista | Marcarlo: va a la bandeja |
| {{copiar}} / {{cortar}} | Copiarlo o cortarlo |
| {{pegar}} | Pegar archivos en esa carpeta o, si es un archivo, en la suya |
| {{copiar_ruta}} | Copiar su ruta |
| [[Menú]] | El menú de lo elegido |

## Dar órdenes por su nombre
@ ordenes
Escribe lo que quieres hacer y pulsa [[Intro]]. Están todas las acciones del programa, los ajustes, tus scripts, y montar, desmontar o expulsar cada disco.

- Los ajustes salen con su apartado delante y, a la derecha, cómo están. Con [[Intro]], los de sí o no cambian ahí mismo; los demás se abren en su sitio.

# Copiar, mover y cambiar

## Copiar, cortar y pegar
@ copiar cortar pegar
Funciona entre carpetas, entre servidores y con otros programas, como Dolphin o el Explorador.

- Lo que se corta se ve apagado hasta que lo pegas.
- Si hay texto elegido en la vista previa, {{copiar}} copia ese texto. [[Esc]] lo suelta.

## Mover o copiar a otra carpeta
@ mover_a copiar_a
En el menú del botón derecho, «Mover a» y «Copiar a» llevan lo elegido sin salir de donde estás. Salen tus Lugares, los servidores de la barra lateral y las carpetas que tienes abiertas en otras pestañas. {{deshacer}} lo devuelve.

Con «Elegir carpeta…» escribes una parte del nombre, y busca entre tus sitios y las carpetas que más usas. También vale una ruta, como `/datos/fotos` o `~/Documentos`:

- [[Tab]] entra en la carpeta señalada y enseña las que tiene.
- [[Intro]] lleva ahí lo elegido.

## Crear accesos directos
@ acceso_aqui acceso_escritorio
En el menú, «Crear acceso directo»: «Aquí» o «En el Escritorio». {{deshacer}} lo quita.

- **Windows:** hace un `.lnk`. Si lleva a una carpeta, al abrirlo desde DOCFiles entras en ella aquí mismo.
- **Linux:** hace un enlace. Si es un programa, un `.desktop`, que se ejecuta desde el escritorio. Los discos con formato FAT o exFAT no admiten enlaces.

Borrar un acceso directo no borra el original. Si mueves el original, deja de funcionar.

## Pegar un texto o una imagen
Copia un texto o una imagen en cualquier programa y pulsa {{pegar}} en una carpeta: se crea un archivo, `paste_` con la fecha y la hora, en `.txt` o como imagen.

## Arrastrar
Entre paneles, a una carpeta, a la ruta, a una pestaña, a la barra lateral, y hacia o desde otros programas.

- En la vista detallada, tira del nombre o del icono. Desde el resto de la fila se eligen varios.
- Al soltar pregunta: [[M]] mueve, [[C]] copia y [[Esc]] lo deja. En un comprimido siempre copia. Con [[Ctrl]] copia sin preguntar y con [[Mayús]] mueve.
- En `config.toml` puedes hacer que copie o mueva siempre, sin preguntar.
- Una imagen arrastrada desde el navegador se guarda como archivo.
- En Linux, arrastrar y pegar archivos entre DOCFiles y otros programas funciona en Wayland. En X11, solo dentro de DOCFiles.
- En Windows, lo de un FTP no se puede arrastrar a otro programa: cópialo antes a una carpeta.

## Crear archivos y carpetas
@ crear
Escribe el nombre y pulsa [[Intro]]:

- `notas.md` crea un archivo vacío.
- `informes/` crea una carpeta.
- `docs/2026/notas.md` crea las carpetas que falten y el archivo, todo de una vez.

## Renombrar
@ renombrar
Se cambia en la propia lista, con el nombre ya elegido y sin la extensión. Para varios a la vez, mira «Renombrar en bloque».

## Papelera y borrado
@ papelera borrar
- {{papelera}} los lleva a la papelera del sistema. Se abre con el programa del sistema: Dolphin o el que uses en Linux, el Explorador en Windows.
- {{borrar}} los borra para siempre. Antes pregunta en el centro del panel, con sus nombres, y los marca en rojo: [[Intro]] borra y [[Esc]] cancela.
- En los servidores no hay papelera: borrar pregunta siempre y no tiene vuelta atrás.
- DOCFiles no borra un disco entero, tu carpeta personal ni las que la contienen.
- «Papelera», en Lugares, abre la del sistema.

## Deshacer
@ deshacer
Vuelve atrás las últimas 50 operaciones: copiar, mover, renombrar (también en bloque), crear, llevar a la papelera, sincronizar, extraer, comprimir y quitar duplicados. Se olvidan al cerrar el programa. Lo hecho en un servidor no se deshace, salvo renombrar o mover dentro del mismo.

## Nombres repetidos
Nunca se sobrescribe nada sin preguntarte. Los repetidos se apartan, el resto de la copia sigue, y al final decides en un recuadro, viendo los dos (tamaño, fecha, cuál es más nuevo y, si son fotos, la imagen):

- **Conservar los dos:** el que llega se llama «acta (2)».
- **Sobrescribir si es más nuevo.**
- **Sobrescribir:** el que estaba va a la papelera. En un servidor se pierde.
- **Omitir.**

«Aplicar a los…» usa la misma respuesta para todos.

## Las copias en marcha
@ actividad
El botón «Actividad», abajo a la izquierda, la abre. Mientras se copia, abajo a la derecha salen el archivo que se está copiando, el porcentaje y la velocidad. Púlsalo y se despliega la actividad: todo lo que has copiado, movido, borrado, sincronizado o quitado por duplicado desde que abriste DOCFiles. De lo borrado dice si fue a la papelera o para siempre; de una carpeta, solo su nombre.

- Pulsa un trabajo para ver cada elemento: en cola (gris), en curso (azul), hecho (verde), sin tocar (naranja) o con un problema (rojo), con el motivo. Lo que falla sale arriba.
- Cada trabajo lleva su barra, lo que queda y la velocidad. «Pausar» y «Cancelar» están en su fila. Lo ya copiado se queda.
- «Reintentar» prueba otra vez lo que ha fallado, sin repetir lo que salió bien. No sale al extraer o comprimir, ni si falló algo de dentro de una carpeta que se movía.
- «Deshacer» está solo en lo último que se puede deshacer, porque se deshace en orden. Es lo mismo que {{deshacer}}.
- «Solo los problemas» esconde lo demás. «Vaciar» olvida lo terminado, y al cerrar DOCFiles se olvida solo.
- De los trabajos enormes se apuntan los 50.000 primeros elementos, y todos los que fallen.

La actividad y la bandeja comparten el mismo sitio: al abrir una se oculta la otra. Arrastra el borde de arriba para cambiar la altura de la actividad o de la bandeja desplegada; con dos clics en él vuelve a la suya.

- En un mismo disco van una detrás de otra; en discos distintos, a la vez.
- Si cierras con algo en marcha, te lo pregunta: [[Intro]] lo cancela y sale, [[Esc]] sigue.
- Un archivo a medio copiar nunca aparece con su nombre definitivo.
- Al mover a otro disco, el original solo se borra cuando la copia está completa.
- Si se va la luz, al volver a abrir te dice qué se quedó a medias.

## El progreso en la barra de tareas
El icono de DOCFiles en la barra de tareas enseña cuánto llevan los trabajos, aunque la ventana esté minimizada: copiar, mover, sincronizar, comparar y buscar o quitar duplicados. Con varios a la vez, el total de todos.

| | En KDE | En Windows 11 |
| --- | --- | --- |
| Trabajando | El icono se va llenando | Una línea avanza bajo el icono |
| Ha terminado | Naranja 5 segundos | Parpadea y se queda en rojo hasta que vuelvas. Ese rojo es el de cualquier aviso, no un fallo |
| Algo ha fallado | Naranja hasta que vuelvas | Marcado hasta que vuelvas |
| Hay un nombre repetido por decidir | Naranja hasta que vuelvas | Línea amarilla hasta que vuelvas |

- Al terminar bien, solo avisa si el trabajo ha durado más de 10 segundos y estás en otra ventana.
- Lo que dura menos de un segundo no se enseña.
- Los colores pueden cambiar con el tema del escritorio.
- Se quita en los ajustes, «Aspecto».

## Comprobar las copias
En los ajustes, «Comprobar cada copia leyéndola de nuevo». Lee del disco lo que acaba de escribir y lo compara con el original (con BLAKE3). Tarda más. Si no coinciden, descarta la copia y te lo dice.

## La bandeja
@ marcar bandeja bandeja_copiar bandeja_mover bandeja_papelera bandeja_comprimir bandeja_vaciar bandeja_lista
La bandeja junta archivos, aunque sean de varias carpetas, para hacer algo con todos de una vez. **Marcar un archivo es ponerlo en la bandeja**: se ve en la lista con una franja de color.

- {{marcar}} marca el archivo del cursor, que no se mueve. Otra vez, le quita la marca. Con varios elegidos, los marca todos.
- En el visor rápido también: pasa de uno a otro con las flechas, marca los que quieras y cierra con [[Esc]].
- También puedes usar el botón derecho, «Marcar (bandeja)», o arrastrarlos hasta la bandeja o hasta su botón.
- El botón «Bandeja», abajo a la izquierda, dice cuántos hay y la abre o la oculta.

De entrada es una tira baja, con una ficha por archivo y su carpeta debajo del nombre. La flecha de la derecha la **despliega en lista**: por carpetas, con lo que ocupa cada archivo. Se queda como la dejes.

- Pulsa un archivo para verlo en su carpeta, o el nombre de una carpeta para ir a ella.
- La × de un archivo le quita la marca; la de una carpeta, a todos los suyos.
- Arrastra un archivo para llevarte solo ese, o el nombre «Bandeja» para llevártelos todos.
- Si la ventana es estrecha, algunos botones se quedan en el icono: su nombre sale al pasar por encima.

Con lo marcado:

| Botón | Qué hace |
| --- | --- |
| Copiar aquí / Mover aquí | Lo lleva a la carpeta en la que estás |
| Papelera… | Enseña la lista con la carpeta de cada uno y pregunta antes. Donde no hay papelera, avisa de que se borra para siempre |
| Comprimir… | Lo mete todo en un comprimido nuevo |
| Renombrar… | Los renombra en bloque |
| Vaciar | Quita las marcas, sin tocar los archivos |

Al terminar cualquiera de ellas, lo que ha salido bien **sale de la bandeja**. Lo que falla, se omite o se cancela sigue marcado. Si quieres copiar lo mismo a varios sitios, marca «Conservar».

[[Supr]] en la lista actúa solo sobre lo elegido ahí, no sobre la bandeja.

La bandeja se abre sola al añadir algo, y entonces se oculta sola al quedarse vacía. Si la abres tú con {{bandeja}}, se queda hasta que la ocultes, con la misma tecla, con su botón o con la × de la derecha. Ocultarla no la vacía. Se conserva al cerrar.

## Copiar la ruta
@ copiar_ruta
Copia la ruta completa de lo elegido. Si son varios, una por línea.

# Propiedades

## Propiedades
@ propiedades
Con uno o varios elegidos. Sin ninguno, las de la carpeta en la que estás. También en el buscador.

- Pasa de una pestaña a otra con [[Ctrl+Tab]] o [[Ctrl+AvPág]].
- Nada cambia hasta que pulsas «Aplicar» ([[Ctrl+Intro]]). {{deshacer}} lo deshace, salvo el programa con el que se abre.
- Cualquier valor se puede elegir con el ratón y copiar.
- Con varios, lo que no es igual en todos sale como «varios valores», y solo cambia lo que toques.
- En un servidor o dentro de un comprimido solo se puede mirar.

![Los datos de una foto, y lo que se puede quitar](propiedades)

## General
El nombre, dónde está, cuánto ocupa, las fechas y el espacio libre del disco. De una carpeta, cuántos archivos tiene y de qué clase.

- «Se abre con» cambia el programa para todos los archivos de ese tipo. Con «Otro programa…» hay más opciones. En Windows se elige en el cuadro del sistema.
- «Se puede ejecutar como programa» solo está en Linux.

## Se abre con
Solo en Linux. Los programas que abren ese tipo de archivo, por orden: el primero es el predeterminado y los demás salen en «Abrir con». Vale para todo el escritorio, no solo para DOCFiles.

- Elige uno con [[↑]] y [[↓]]. [[Intro]], o doble clic, lo hace predeterminado; [[Alt+↑]] y [[Alt+↓]] lo mueven; [[Supr]] lo quita de la lista, sin desinstalarlo.
- En «Añadir», busca entre los programas instalados o escribe una orden, como `gimp -n %f`. `%f` es el archivo.
- «Volver a lo que trae el sistema» olvida lo que hayas elegido para ese tipo.

![Los programas que abren un tipo de archivo](programas)

## Permisos
- **Linux:** elige qué puede hacer el dueño, el grupo y los demás, o marca las casillas una a una. En una carpeta se puede aplicar a todo lo que hay dentro; los enlaces no se tocan. Los discos NTFS, FAT y exFAT no guardan estos permisos.
- **Windows:** «Solo lectura» y «Oculto», y la lista de quién tiene acceso. Para cambiar la seguridad, «Propiedades de Windows…».

## Datos de fotos y documentos
| Archivo | Se ve | Se cambia |
| --- | --- | --- |
| JPEG, PNG y WebP | Medidas, cámara, exposición, fecha y ubicación | La fecha de la toma, si la lleva. En un JPEG sin datos se puede poner |
| HEIC y AVIF | Lo mismo | La fecha. Se puede quitar la ubicación, pero no lo demás |
| TIFF y RAW | Lo mismo | Nada |
| Word, Excel, PowerPoint y LibreOffice | Título, autor, fechas, páginas y palabras | Título, autor, asunto y palabras clave |
| Música, vídeo y PDF | Duración, etiquetas, calidad, medidas, páginas | Nada |

## Quitar los datos personales
En «Detalles», antes de publicar o enviar un archivo. Sirve para muchos a la vez: elígelos y abre las propiedades.

- **Quitar la ubicación** borra dónde se hizo la foto y deja lo demás.
- **Quitar todos los datos personales** deja solo la imagen, sus colores y cómo hay que girarla. En una foto con movimiento quita también el vídeo, y en las que tienen más brillo en pantallas HDR, ese añadido. En un documento quita el autor, quién lo modificó y la empresa.
- La imagen no pierde calidad: se comprueba punto por punto antes de guardar.
- El archivo de antes va a la papelera, **con sus datos**. Vacíala si no quieres que queden.
- Los comentarios y los cambios anotados en un documento llevan el nombre de quien los hizo. Si los hay, se avisa: solo se quitan con su programa. Tampoco se miran las fotos que haya dentro.
- Un documento firmado no se toca, porque se anularía la firma.

## Comprobar una descarga
«Comprobación» calcula las huellas MD5, SHA-1, SHA-256 y BLAKE3. Pega debajo la que dé la página de la descarga y dirá si coincide.

# Renombrar en bloque

## Cómo funciona
@ renombrar_en_bloque
Con varios elegidos, los renombra a ellos. Con uno o ninguno, a todos los archivos de la carpeta que deje el filtro. También se abre desde la bandeja, con archivos de varias carpetas.

Añade pasos con «Añadir paso». Se aplican de arriba abajo, y a la derecha ves cómo queda cada nombre. Nada cambia hasta [[Ctrl+Intro]], y {{deshacer}} lo deshace todo junto.

![Renombrar en bloque: los pasos arriba y los nombres nuevos abajo](bloque)

## Los pasos
| Paso | Qué hace |
| --- | --- |
| Buscar y reemplazar | Cambia un texto por otro, o lo quita. Con «Expresión regular», lo que va entre paréntesis se pone con `$1`, `$2`… Puede distinguir mayúsculas |
| Insertar texto | Pone un texto tras las letras que digas, desde el principio o desde el final |
| Quitar texto | Quita unas letras, saltando las que digas |
| Numerar | Delante, detrás o en lugar del nombre. Eliges por dónde empieza, de cuánto en cuánto, con cuántas cifras, y si vuelve a empezar en cada carpeta |
| Poner la fecha | La de hoy, la de modificación o la de la foto, con el formato que quieras |
| Mayúsculas y minúsculas | Todo en minúsculas, todo en mayúsculas, Cada Palabra, o solo la primera |
| Plantilla | Escribe el nombre entero con piezas |

Cada paso se aplica al nombre, a la extensión o a los dos. Se puede desactivar sin quitarlo, y cambiar de sitio.

## Piezas de la plantilla
| Pieza | Qué pone |
| --- | --- |
| `{nombre}` `{ext}` `{carpeta}` | El nombre, la extensión y la carpeta en la que está |
| `{n}` `{n:03}` | Un número; con tres cifras, `001` |
| `{fecha}` `{modificado}` `{foto}` | La fecha de hoy, la de modificación y la de la foto |
| `{foto:AAAA-MM-DD hh.mm}` | Cualquiera de las tres, con su formato |

En las fechas, el día va en mayúsculas y la hora en minúsculas: `AAAA` `AA` año, `MMMM` `MMM` `MM` mes, `DDDD` `DD` día, `hh` hora, `mm` minutos, `ss` segundos.

## La lista de nombres
- Quita la marca a los que no quieras cambiar.
- Pulsa un nombre nuevo para escribirlo a mano.
- Arrastra por la izquierda para cambiar el orden de la numeración, o elige un orden: como en la lista, por nombre, por fecha de modificación, por fecha de la foto o por tamaño, y «Al revés».
- «Lo de dentro de las carpetas» renombra los archivos que hay en las carpetas elegidas y sus subcarpetas.
- Los nombres repetidos o que no valen salen en rojo, y no te deja seguir.

## Guardar combinaciones
«Guardar estos pasos…» les pone nombre, y después están en «Combinaciones». Se guardan en `renombrar.toml`, que puedes copiar a otro equipo.

# Archivos duplicados

## Buscar archivos duplicados
@ duplicados
Encuentra los archivos que tienen exactamente lo mismo dentro, aunque se llamen distinto. Está en el botón de las dos hojas, a la derecha de la barra, o en {{ordenes}}. Si has cambiado los botones de la barra, añádelo en los ajustes, «Qué botones tiene la barra».

- En «Buscar en» sale la carpeta de tu pestaña. En «y en» puedes elegir la de otra pestaña abierta; con dos paneles, ya sale la del otro.
- Con dos pestañas, enseña solo lo que está en las dos. Marca «También los repetidos dentro de cada una» si quieres verlo todo.
- Entra en las subcarpetas. Quita «Con las subcarpetas» para mirar solo la carpeta.
- [[Intro]] empieza. Dice por dónde va y lo que falta, y [[Esc]] cancela.

Dos fotos parecidas no son duplicados: tienen que ser iguales del todo. Tampoco cuentan los archivos vacíos, los enlaces, lo que hay dentro de un comprimido ni lo que está solo en la nube. Lo oculto se mira si lo estás viendo en las listas.

## Quitar los que sobran
Al terminar no hay nada marcado. Cada grupo tiene sus copias, con su carpeta y su fecha, y primero salen los que más ocupan de más.

- [[Intro]], o un clic en la casilla, marca una copia o le quita la marca.
- «Marcar…» lo hace de una vez: dejar el más antiguo de cada grupo, el más reciente, o los de una de las dos pestañas.
- [[Espacio]] también marca; {{vista_previa}} enseña la vista previa. Con el botón derecho puedes verlo en su carpeta: al volver a pulsar el botón de duplicados, la lista sigue como estaba.
- Escribe para filtrar, como en las listas: `>10mb`, `:foto`, `informe`. «Marcar…» y «Quitar los marcados» solo tocan lo que se ve.
- [[Ctrl+Intro]] quita los marcados, después de preguntar.

De cada grupo se queda siempre al menos una copia, y antes de quitar cada archivo se comprueba que la que se queda sigue ahí y no ha cambiado. Van a la papelera, y {{deshacer}} los devuelve. **En un servidor se borran del todo.**

# Comparar y sincronizar

## Comparar dos carpetas
@ comparar
Pon una carpeta en cada panel. DOCFiles las compara con todo lo que llevan dentro, incluido lo oculto, y enseña solo las diferencias. No cambia nada hasta que lo aceptes con [[Ctrl+Intro]].

![Comparar: qué se copiará, sustituirá o borrará](comparar)

## Actualizar o espejo
| | Solo actualizar ([[A]]) | Espejo ([[E]]) |
| --- | --- | --- |
| Falta en el destino | Se copia | Se copia |
| Más nuevo en el origen | Se sustituye | Se sustituye |
| Más nuevo en el destino | Se queda | Se sustituye |
| Sobra en el destino | Se queda | Se borra |

## Elegir qué se hace
- La flecha verde, o [[←]] y [[→]], dicen hacia dónde se copia.
- [[Espacio]], o pulsar una línea, la quita o la pone. Una carpeta arrastra lo que lleva dentro.
- Los botones de arriba tachan un grupo entero: lo tachado sale de la lista y **no se hace**. Con «Copiar» y «Sustituir» tachados, solo se borra lo que sobra. «Se quedan» y «Sin comparar» solo se enseñan o se esconden.
- «Comparar el contenido» lee los archivos enteros. Sin ello, dos archivos son iguales si coinciden el tamaño y la fecha.
- [[F5]] compara otra vez.

## Mientras se hace, y el informe
La ventana se queda abierta con cada elemento y cómo va. [[Esc]] la cierra y sigue de fondo: al acabar, abajo sale «Ver el informe». Lo mismo al quitar archivos duplicados.

![El informe de una sincronización](informe)

- Los botones de arriba dejan en la lista solo lo que falló, lo que no se ha tocado o lo hecho.
- «Reintentar» prueba otra vez con lo que se quedó sin hacer. Lo que haya cambiado desde que se comparó no se toca: compara de nuevo.
- «Guardar el informe…» lo guarda donde digas, en Markdown para leerlo o en CSV para Excel.
- Los 30 últimos se guardan solos, en la carpeta de la configuración. Ábrelos con «Informes guardados», en la actividad. Se puede quitar en los ajustes.

## Lo que no se puede perder
- Antes de borrar o sustituir, pregunta, y da la opción de seguir sin borrar nada.
- En tu equipo, lo borrado y lo sustituido va a la papelera, y {{deshacer}} lo devuelve todo. **En un servidor no hay papelera ni se puede deshacer.**
- Lo que haya cambiado desde que se comparó no se toca. Si algo no se puede copiar, no se borra nada.
- Muchos FTP ponen a cada archivo la fecha en que se subió. Si ocupa lo mismo y el más nuevo es el del FTP, se da por igual.

# Ver sin abrir

## El visor rápido
@ vista_previa
{{vista_previa}} enseña lo elegido, en cualquier vista y en el buscador. Las flechas pasan al archivo siguiente o al anterior, [[Intro]] lo abre, [[Espacio]] lo marca, y {{vista_previa}} o [[Esc]] lo cierran. Con una carpeta, dice cuánto ocupa.

Mientras escribes un filtro, el espacio es un espacio normal.

## La vista previa al lado
@ ultima_columna
La enseña junto a la lista o, en la vista de columnas, en la última columna.

Con dos paneles, {{ultima_columna}} va pasando por tres estados:

1. **Ninguna.**
2. **Una**, a la derecha de todo, con lo elegido en el panel activo. Las listas no cambian de ancho al pasar de un panel a otro.
3. **Dos**, una en cada panel, para comparar dos archivos.

## Qué se puede ver
| Tipo | Qué enseña |
| --- | --- |
| Texto y código | Entero (hasta 50 MB), con colores en más de cuarenta extensiones |
| PNG, JPG, WebP, GIF, BMP, SVG | La imagen, girada como diga la cámara |
| HEIC y AVIF | La imagen y su miniatura |
| Word, PowerPoint, LibreOffice, EPUB | El texto con títulos, negritas, listas, tablas e imágenes. No son las páginas exactas |
| Excel, ODS, CSV | La cuadrícula, hoja por hoja (hasta 50.000 filas) |
| PDF | Todas las páginas |
| MP3, M4A, AAC, FLAC, WAV, OGG, AIFF, Opus, WMA, AMR | Un reproductor, con la portada. Sirve para las notas de voz de WhatsApp |
| Vídeo | Un reproductor con sonido |
| STL | La pieza en 3D, con sus medidas |
| ZIP, 7Z, RAR, TAR | Lo que llevan dentro |
| Carpetas | Cuánto ocupan, por tipos, los archivos más grandes, el más reciente y el más antiguo |

**Qué hace falta.** En Windows, nada, salvo FFmpeg para algún vídeo que Windows no conozca. En Linux, Poppler (`pdftoppm` y `pdftotext`) para los PDF, y FFmpeg para los vídeos y los audios Opus, WMA y AMR. Se buscan en una carpeta `tools` junto al programa y, si no, en el sistema. Para las fotos **HEIC** (las del iPhone y muchos móviles): en Linux, `libheif1` y su descodificador (`libheif-plugin-libde265`; en algunas distribuciones se llaman de otra forma); en Windows, «Extensiones de imagen HEIF» y «Extensiones de vídeo HEVC», de Microsoft Store. Si falta algo, la vista previa te lo dice.

## Zoom y páginas
| Tecla | Qué hace |
| --- | --- |
| [[Ctrl +]] / [[Ctrl -]], o [[Ctrl]] y la rueda | Ampliar o reducir |
| [[Ctrl 0]] | Ajustar al sitio |
| [[Ctrl+AvPág]] / [[Ctrl+RePág]] | Página u hoja siguiente o anterior |
| [[Inicio]] / [[Fin]], en el visor | Principio o final |

En el visor no hace falta [[Ctrl]]. Debajo están los mismos botones.

## Elegir y copiar texto
Arrastra con el ratón y pulsa {{copiar}}. Sirve en texto, código, documentos, hojas de cálculo y PDF.

- Doble clic elige una palabra; triple, la línea o el párrafo; con [[Mayús]] se alarga lo elegido. En el visor, {{seleccionar_todo}} lo elige todo.
- En las hojas se eligen celdas, que se pueden pegar en Excel o LibreOffice.
- Un PDF escaneado es una foto y no tiene texto. En él, arrastrar mueve la página.

## Audio y vídeo
@ reproducir
{{reproducir}} reproduce o para. [[Ctrl+←]] y [[Ctrl+→]] atrasan o adelantan 5 segundos. Hay barra de tiempo y volumen.

Con FFmpeg, tras un minuto en pausa se libera la memoria del vídeo. Al seguir, continúa por el mismo punto.

## Ver el código
@ ver_codigo
En un SVG enseña su código, y en un CSV, su texto. Otra vez vuelve al dibujo o a la cuadrícula.

## Piezas en 3D
Arrastra para girar, acerca con la rueda y mueve con el botón derecho. Doble clic la deja como al principio.

# Barra lateral y discos

## Las secciones
@ barra_lateral
- **Lugares:** tus carpetas.
- **Remotos:** los servidores a los que te has conectado.
- **Recientes:** las últimas carpetas. «Todo lo reciente…» abre la lista entera.
- **Dispositivos:** el teléfono, si está conectado, y los discos, con una barra de lo que llevan ocupado. Se pone roja por encima del 90 %.

Pulsa un título para plegar la sección. Con el botón derecho se ocultan secciones y se cambia el tamaño de los iconos. El borde se arrastra para cambiar el ancho. Clic abre, y el botón central abre en otra pestaña.

## Lugares
@ a_lugares lugares_dolphin
- Para añadir una carpeta, arrástrala al título o entre dos lugares, donde sale una línea. También con el botón derecho, «Añadir a Lugares».
- El botón derecho los abre en otra pestaña o en el otro panel. Si solo hay un panel, crea el segundo.
- Arrástralos para ordenarlos. El botón derecho también les cambia el nombre o los quita (la carpeta no se borra).
- Soltar archivos encima de un lugar los lleva dentro.
- En Linux se pueden importar los de Dolphin. A Dolphin no se le cambia nada.

## El teléfono
En Windows y en Linux con KDE. Conecta un Android por USB y saldrá el primero en Dispositivos. Al entrar verás sus memorias: la interna y, si tiene, la tarjeta.

- **Si no se puede leer**, desbloquéalo y toca «Permitir». Si no pregunta nada, elige «Transferir archivos» en su aviso de USB. DOCFiles entra solo en cuanto puede.
- Se copia, se pega, se arrastra, se crean carpetas y se cambian nombres como en cualquier sitio. Las fotos salen con miniatura.
- **No hay papelera.** Borrar pregunta siempre.
- La primera vez que abres una carpeta con miles de fotos, tarda: el teléfono da los archivos de uno en uno. Verás cuántos lleva.
- Las fotos que hagas con él conectado salen al pulsar {{actualizar}}.
- Hace una cosa a la vez. En Linux, si cancelas la copia de un vídeo grande, el teléfono termina de pasarlo antes de atender a lo siguiente.
- Abrir un archivo trae una copia. Si la cambias y la guardas, te pregunta si la devuelve al teléfono.
- No se puede comparar ni sincronizar con él, ni guardar en él desde otros programas.
- Se puede desconectar cuando no haya ninguna copia en marcha.
- Si DOCFiles es tu gestor predeterminado en KDE, «Abrir en el gestor de archivos», en el aviso de KDE al conectarlo, lo abre aquí.

En Linux hace falta el paquete `kio-extras`, que es el que usa Dolphin para lo mismo. En las ediciones N de Windows, el «Paquete de características multimedia», que se añade en Configuración, «Características opcionales».

## Discos y particiones
- **Linux:** salen todas las particiones con archivos. Las que no están montadas se ven apagadas: al pulsarlas se montan y se abren. Con el botón derecho se desmontan o se expulsan. Hace falta `udisksctl`, que ya traen los escritorios. Las cifradas no salen hasta que las desbloqueas con otro programa.
- **Windows:** los USB y las tarjetas tienen «Expulsar».
- Si sacas uno con su carpeta abierta, esa pestaña se cierra sola a los pocos segundos. Con el teléfono pasa lo mismo.

Todo esto está también en {{ordenes}}.

## Propiedades de un disco
@ propiedades_disco
Con el botón derecho sobre un disco de la barra lateral, «Propiedades»: cuánto está ocupado y cuánto queda, el sistema de archivos, dónde está montado, el dispositivo y el modelo. En Windows, la unidad, el tipo y el número de serie.

Desde {{ordenes}}, las del disco de la carpeta en la que estás.

# Servidores y red

## Conectar
@ conectar
Al abrir el cuadro salen los equipos de la red que se anuncian, entre ellos los NAS y los Windows. Elige uno con el ratón o con [[↓]] e [[Intro]], o escribe su dirección:

| Dirección | Qué es |
| --- | --- |
| `smb://nas` o `\\nas` | Carpetas compartidas (SMB 2 y 3) |
| `ftps://nas` | FTP cifrado |
| `ftp://nas` | FTP sin cifrar: la contraseña se puede leer desde la misma red |

Se pueden añadir el usuario y el puerto: `ftp://ana@nas:2121/fotos`. Muchos FTP no se anuncian, y a esos hay que escribirles la dirección.

![Conectar con un servidor](conectar)

## Contraseñas y certificados
- Si quieres, la contraseña se guarda en la cartera del sistema (KWallet, el llavero de GNOME o el Administrador de credenciales de Windows). DOCFiles nunca la escribe en sus archivos.
- La primera vez que entras en un FTPS enseña la huella de su certificado y pregunta. Si un día cambia, avisa.
- Con el botón derecho sobre un remoto: «Cambiar de usuario…» y «Quitar y olvidar la contraseña».

## Trabajar en un servidor
Igual que en el disco: vistas, pestañas, filtro, búsqueda, vista previa, copiar, pegar y arrastrar, también de un servidor a otro. Lo distinto es esto:

- **No hay papelera.** Borrar pregunta siempre, y lo sobrescrito se pierde.
- Para la vista previa trae el archivo entero, hasta 100 MB.
- Abrir un archivo trae una copia. Si la cambias y la guardas, te pregunta si la sube.
- Cada archivo se copia con un nombre temporal y se comprueba el tamaño. Si se corta la conexión, lo reintenta.
- Si el servidor deja de contestar, a los pocos segundos el panel dice «Sin conexión», con «Reintentar» y «Cerrar». No hace falta pulsar nada: cuando vuelve, la carpeta se abre sola.
- No se pueden usar scripts, ni los menús de otros programas, ni abrir una terminal.

## Ver un vídeo sin copiarlo
En Linux, un vídeo de un servidor se abre en tu reproductor sin traerlo antes, con VLC, mpv, Haruna y los demás que admitan direcciones web. DOCFiles tiene que seguir abierto mientras tanto. En Windows ya funciona así en las carpetas compartidas, y los de un FTP se copian antes.

# Archivos comprimidos

## Entrar en un ZIP
Los ZIP, 7Z, RAR, CBZ, CBR, CB7 y TAR (también con GZ, BZ2, XZ y ZST) se abren como carpetas con [[Intro]], doble clic o la flecha derecha. Dentro puedes filtrar, buscar, ver con {{vista_previa}} y sacar archivos copiando o arrastrando.

- Se nota que estás dentro por el icono del comprimido en la pestaña y en la ruta, la línea ámbar y, si no se le puede añadir nada, «Solo lectura».
- En un ZIP, 7Z, TAR o TAR.GZ puedes añadir archivos. Borrar, renombrar o cambiar lo de dentro, no.
- Si tiene contraseña, la pide y la recuerda hasta cerrar el programa.
- Arrastrar a otro programa llega hasta 300 MB. Para más, sácalo antes a una carpeta.
- De un servidor, hay que traerlo entero: hasta 300 MB.

![Dentro de un comprimido](comprimido)

## Extraer y comprobar
@ extraer_aqui extraer_borrar extraer_en comprobar_comprimido
Con el botón derecho sobre un comprimido, sin necesidad de otro programa:

- **Extraer aquí**: lo saca junto a él, en una carpeta con su nombre. Si dentro ya viene todo en una sola carpeta o archivo, sale tal cual.
- **Extraer aquí y borrar el comprimido**: lo mismo, y después el comprimido (con todos sus volúmenes) va a la papelera. Solo si ha salido todo: si algo falla, se omite o queda por decidir, o lo cancelas, se conserva. «Deshacer» lo devuelve y quita lo extraído. Donde no hay papelera, se conserva y te lo dice.
- **Extraer en…**: eliges la carpeta, escribiéndola o pulsando uno de tus lugares. Con dos paneles, propone la del otro.
- **Comprobar el comprimido**: lo lee entero sin escribir nada y dice si está bien.

Puedes elegir **varios a la vez**. Si tienen contraseña, la pide. El progreso se ve como el de una copia, y se puede pausar y cancelar.

- En Linux, los programas conservan su permiso para ejecutarse.
- Los enlaces salen si apuntan a algo de lo extraído. En Windows, los simbólicos no; los de un RAR moderno, en ninguno de los dos.
- Lo que no puede salir aparece en el informe con su motivo: enlaces que llevan fuera, rutas que se salen de la carpeta y nombres repetidos.

## Comprimidos partidos en volúmenes
Valen `.part1.rar`, `.rar` con `.r00`, `.zip` con `.z01`, `.7z.001` y `.zip.001`. Da igual por cuál empieces: tienen que estar todos en la misma carpeta, y si falta uno te dice cuál. Elegir varios del mismo juego cuenta como uno.

Si algo no sale y tienes 7-Zip instalado, el menú ofrece **Extraer aquí con 7-Zip**.

## Comprimir
@ comprimir
Botón derecho sobre lo elegido, **Comprimir…**. Eliges el nombre, la carpeta y:

- **Formato**: **ZIP** se abre en cualquier equipo; **7Z** suele ocupar menos, pero tarda más; **TAR.GZ** es el habitual en Linux. Un RAR no se puede crear.
- **Nivel**: de «Sin comprimir» a «Máximo». En un ZIP, los vídeos, fotos y demás que ya van comprimidos se guardan tal cual, que es mucho más rápido.
- **Partir** en volúmenes de 25 MB, 100 MB, 1 GB, 4 GB o el tamaño que quieras. Para extraerlos hacen falta todos. Solo en ZIP y 7Z.
- **Contraseña**, en ZIP y 7Z. El 7Z oculta también los nombres de los archivos; en el ZIP se siguen viendo. El Explorador de Windows no abre un ZIP con esta contraseña: hace falta 7-Zip o DOCFiles. Si la olvidas, no hay forma de recuperarla.
- **Comprobar al terminar**: lo lee entero para asegurarse de que se puede extraer.

Nunca pisa otro archivo: si el nombre está cogido, le pone un número. Si cancelas, no queda nada a medias. Recuerda lo último que elegiste, menos la contraseña.

En Linux, si tienes Ark, siguen saliendo sus opciones como «Comprimir con Ark» y «Extraer con Ark». Se quitan en los ajustes, «Elementos del menú contextual».

## Añadir a un comprimido
@ anadir_comprimido
Mete archivos y carpetas en un ZIP, 7Z, TAR o TAR.GZ que ya existe:

- Entra en él y **pega** o **suelta** lo que quieras, en la carpeta de dentro que elijas.
- O suéltalo **encima** del comprimido, sin abrirlo.
- O botón derecho, **Añadir a un comprimido…**: salen los que tienes a la vista y los abiertos en pestañas. Escribe parte del nombre, o la ruta de otro, e [[Intro]].

Siempre copia: tus archivos se quedan donde están, aunque los hayas cortado.

- Se prepara uno nuevo al lado y se lee entero antes de sustituir al de antes. Si algo falla o cancelas, el tuyo queda como estaba. Mientras tanto hace falta sitio para los dos.
- El de antes va a la papelera, y {{deshacer}} lo devuelve. En un disco sin papelera, no.
- Si ya hay algo con el mismo nombre, pregunta. Las carpetas se juntan.
- Si tiene contraseña, la pide, y lo nuevo queda con la misma.
- Un TAR.GZ hay que comprimirlo otra vez entero, y tarda más.
- No se puede en un RAR, en uno partido en volúmenes ni en uno que esté en un servidor.

# Abrir, menú y scripts

## Abrir con otro programa
[[Intro]] o doble clic abren con el programa de siempre (hasta diez archivos a la vez). En el menú, «Abrir con» enseña los que sirven para ese tipo, con los que más usas delante.

## Ejecutar programas (Linux)
- Un programa se ejecuta al abrirlo. Si no tiene permiso, pregunta si dárselo.
- Con un guion (`.sh` y similares) pregunta si abrirlo, ejecutarlo, o ejecutarlo en una terminal.
- Lo que abras va aparte: su memoria no cuenta como de DOCFiles en el monitor del sistema, si el equipo usa systemd.
- Con un acceso directo (`.desktop`), si ejecutarlo o verlo como texto.
- Los programas de Windows necesitan Wine.

## Abrir una terminal
@ terminal
Abre tu terminal en la carpeta. En Windows, Windows Terminal o PowerShell.

## El menú del botón derecho
@ menu elementos_menu
También sale con la tecla [[Menú]]. Se maneja con las flechas, [[Intro]] y [[Esc]], y una letra lleva a lo que empieza por ella. En los ajustes, «Elementos del menú contextual», eliges cuáles salen y en qué orden:

- [[Espacio]] lo pone o lo quita.
- Para moverlo, arrástralo o usa [[Alt+↑]] y [[Alt+↓]]. Vale para todos los menús.
- Las rayas se mueven igual: [[Insert]] pone una y [[Supr]] la quita.
- [[F5]] vuelve al orden de siempre, sin cambiar lo que has quitado.

{menu}

## Lo que añaden otros programas
- **Linux:** los menús instalados para Dolphin, con sus mismas condiciones, y «Comprimir con Ark» y «Extraer con Ark» si lo tienes.
- **Windows:** en «Más opciones de Windows», al final: 7-Zip, compartir, versiones anteriores, propiedades… Tarda un momento en salir. Las que un programa haya hecho solo para el menú nuevo de Windows 11 pueden faltar.

Todas se pueden quitar en los ajustes. Las de Windows aparecen en esa lista después de haberlas visto una vez.

## Tus scripts
@ scripts
Órdenes propias para lo que tengas elegido. Salen en el menú y en {{ordenes}}, pueden tener atajo y ponerse en la barra. [[Insert]] crea uno, [[Intro]] lo cambia y [[Supr]] lo quita.

![Un script nuevo](script)

- **Qué ejecuta:** la ruta de un script o una orden. `%F` es todo lo elegido, `%f` solo el primero, `%d` la carpeta y `%o` la del otro panel. Sin ninguna, lo elegido va al final. No necesitan comillas.
- **Sale con:** archivos, carpetas o las dos cosas; uno, varios o los que sean.
- **Solo de tipo:** imágenes, vídeo, audio, documentos, código o comprimidos, o las extensiones que escribas.
- **Solo dentro de:** unas carpetas y lo que cuelga de ellas.
- **Submenú e icono**, si quieres.
- **Una vez por cada archivo**, o una con todos. **En una terminal**, o sin ella. Si falla, lo dice abajo.

En Linux, la orden la lee `bash`. En Windows, los `.ps1` y `.py` se pueden poner tal cual. Un ejemplo para Linux, que reduce las fotos elegidas: `mogrify -resize 1600x1600 %F`.

Se guardan en `scripts.toml`, que puedes copiar a otro equipo.

# Abrir y guardar desde otros programas

## Usar la ventana de DOCFiles (Linux)
En los ajustes, «Abrir y guardar con la ventana de DOCFiles». Es la que saldrá cuando otro programa te pida elegir un archivo.

- Hace falta `xdg-desktop-portal` 1.20.1 o posterior.
- Sale en los programas que usan el cuadro del escritorio: los de Flatpak y los navegadores como Chrome o Vivaldi. En Firefox, pon `widget.use-xdg-desktop-portal.file-picker` a `1` en `about:config`. Los programas de KDE llevan el suyo, y ese no cambia.
- Deja una copia de DOCFiles en `~/.local/share/docfiles` y tres archivos de configuración. Al quitarlo se borran.
- Si fallara, sale el cuadro de KDE o de GTK.
- Los programas que estén abiertos hay que cerrarlos y volver a abrirlos.

![Guardar desde otro programa](guardar)

## Guardar y mostrar
Al guardar hay un botón «Guardar y mostrar» ([[Ctrl+Intro]]): guarda y abre esa carpeta en DOCFiles, con el archivo elegido. Si ya había una pestaña con ella, va a esa.

El archivo lo escribe el otro programa, así que puede tardar un momento en aparecer; cuando lo haga, queda elegido. En algunos escritorios (Wayland) la ventana no salta delante y solo se resalta en la barra de tareas.

## Teclas en esa ventana
| Tecla | Qué hace |
| --- | --- |
| [[Intro]] | En el nombre, guardar o abrir. En la lista, entrar en la carpeta o elegir el archivo |
| [[Ctrl+Intro]] | Al guardar: **guardar y mostrar**. Al abrir o elegir una carpeta: aceptar, estés donde estés |
| [[Tab]] | Pasar del nombre a la lista, y al revés |
| [[Ctrl+↑]] / [[Ctrl+↓]] | Cambiar el tipo de archivo |
| {{ir_desde_cuadro}} | Ir a la carpeta que tienes delante en DOCFiles. Otra vez: a la del otro panel, y a las demás pestañas |
| {{buscar_en}}, {{saltar}}, {{editar_ruta}} | Ir a otro sitio |
| {{crear}} | Crear una carpeta y entrar en ella |
| [[Esc]] | Cancelar |

**Tus pestañas de DOCFiles** salen arriba en la barra lateral, con una raya azul en la que tienes delante. También son las primeras al pulsar {{buscar_en}}. Con DOCFiles cerrado, son las últimas que tuviste. Al guardar no salen las de un servidor ni las de dentro de un comprimido.

En el nombre se puede escribir una ruta entera. Para abrir sirven los servidores, que traen una copia. Para guardar, no.

## Ir a una carpeta desde el cuadro de Windows
@ ir_desde_cuadro
Con el cuadro de abrir o guardar de otro programa delante, pulsa {{ir_desde_cuadro}}. Debajo sale un buscador pequeño.

1. La primera es la carpeta que tienes en DOCFiles. Debajo están las de las demás pestañas, tus lugares, las que más usas y los discos.
2. Escribe para buscar otra.
3. [[Intro]] lleva el cuadro a esa carpeta. [[Esc]] cierra el buscador.

- El nombre que ya tuvieras escrito se queda.
- DOCFiles tiene que estar abierto, aunque sea minimizado.
- Solo cambia de carpeta: guardar, abrir o elegir lo haces tú después.
- No sale en los programas que se ejecutan como administrador, ni en los que llevan un cuadro propio. No ofrece carpetas de un FTP.
- Si un cuadro no se deja, DOCFiles lo dice y copia la ruta, para pegarla en el nombre.
- La combinación solo se la quita al otro programa mientras hay un cuadro delante. Se cambia, o se quita, en «Atajos de teclado».

## Gestor de archivos predeterminado (Linux)
En los ajustes, «Gestor de archivos predeterminado». Desde entonces, las carpetas que abran otros programas y «Mostrar en la carpeta» de los navegadores salen en DOCFiles.

- Solo cambia archivos de tu carpeta personal. Al quitarlo, todo vuelve a como estaba, con el gestor que tenías antes.
- La papelera de KDE y las direcciones que DOCFiles no entiende siguen abriéndose con el gestor de antes.
- Los programas que estén abiertos quizá haya que cerrarlos y volver a abrirlos.
- Si mueves DOCFiles de sitio, ábrelo una vez y se pone al día.

# Ajustes y personalizar

## Los ajustes
@ ajustes
Muévete con las flechas y cambia con [[Espacio]], [[←]] y [[→]]. Se aplican en el momento.

- **Escribe para buscar**: quedan solo los que coinciden. Vale el nombre del apartado, y también otras palabras, como «oscuro», «fuente» o «fotos». Mientras escribes se cambia con [[Intro]]; [[Esc]] vuelve a enseñarlos todos.
- También salen en {{ordenes}}.

Están todos aquí:

| Ayuda | |
| --- | --- |
| Abrir la ayuda | Por donde la dejaste. También con {{ayuda}} |
| Primeros pasos | Para empezar |
| Todos los atajos | La lista entera |

| Al abrir | |
| --- | --- |
| Empezar con | Lo que había la última vez, o la carpeta de inicio (las pestañas fijadas salen siempre) |
| Paneles | Uno o dos, si se empieza en la carpeta de inicio |
| Carpeta de inicio | [[Espacio]] pone la carpeta en la que estás. Otra vez, vuelve a la personal |

| Aspecto | |
| --- | --- |
| Tema claro | Fondo claro y letra oscura. También con {{tema_claro}} |
| Letra de la interfaz | Cualquiera del sistema, o las dos que trae |
| Tamaño de la interfaz | De 9 a 24. Lo agranda todo |
| Letra de los paneles | Salen primero las de ancho fijo. De entrada, DejaVu Sans Mono |
| Tamaño de la letra de los paneles | De 9 a 28 |
| Iconos | En Linux, los del escritorio u otro tema que tengas |
| Barra de botones | Ponerla o quitarla |
| Qué botones tiene la barra | Mira «La barra de botones» |
| Progreso de los trabajos en el icono de la barra de tareas | También el aviso al terminar. Mira «El progreso en la barra de tareas» |
| Con dos paneles, apagar un poco el que no se usa | La vista previa no se apaga, para poder comparar |

| Listas | |
| --- | --- |
| Vista de las carpetas en las que no has elegido otra | Detallada, lista, iconos o columnas |
| Orden de las carpetas en las que no has elegido otro | Por nombre, fecha, tamaño o tipo, en los dos sentidos |
| Carpetas primero en las listas | Delante de los archivos |
| Carpetas siempre por orden alfabético, delante de los archivos | Aunque los archivos vayan por fecha, tamaño o tipo |
| Filas de dos tonos en la vista detallada | Una más clara y otra más oscura |
| Carpetas primero en el buscador (Ctrl+F y Ctrl+P) | Si no, sale primero lo que más se parece |
| Mostrar archivos ocultos | También en el buscador |
| Vista previa en la última columna | En la vista de columnas |
| Vista previa al lado de la lista en las demás vistas | Lo mismo que {{ultima_columna}} |
| Miniaturas en la vista de iconos | Ponerlas o quitarlas |
| También miniaturas de las fotos de los servidores (las trae enteras) | Puede ir lento |

| Barra lateral | |
| --- | --- |
| Mostrar la barra lateral | También con {{barra_lateral}} |
| Tamaño de los iconos | 16, 22, 32 o 48 |
| Sección «Lugares», «Remotos», «Recientes», «Dispositivos» | Enseñar u ocultar cada una |
| Importar los lugares de Dolphin | Solo en Linux |

| Menú y teclado | |
| --- | --- |
| Elementos del menú contextual | Poner, quitar y ordenar |
| Tus scripts: añadir órdenes propias al menú | Mira «Tus scripts» |
| Atajos de teclado | Mira «Cambiar los atajos» |

| Lo demás | |
| --- | --- |
| Gestor de archivos predeterminado | Solo en Linux. Mira «Gestor de archivos predeterminado (Linux)» |
| Abrir y guardar con la ventana de DOCFiles | Solo en Linux. Mira «Usar la ventana de DOCFiles (Linux)» |
| Versión instalada | Mira «Actualizar DOCFiles». Al pulsarla se copia |
| Buscar actualizaciones | Si hay una nueva, aquí pone «Actualizar y reiniciar» |
| Novedades de la versión nueva | Qué trae, de qué día es y cuánto ocupa. Solo sale si la hay |
| Ver las versiones en GitHub | Todas, en el navegador |
| Mirar al abrir DOCFiles si hay una versión nueva | Quítalo si no quieres que se conecte a GitHub |
| Comprobar cada copia leyéndola de nuevo (tarda más) | Mira «Comprobar las copias» |
| Guardar solos los 30 últimos informes de sincronizar y de quitar duplicados | En la carpeta `informes`, junto a la configuración |
| Color de realce y otras cosas: abrir config.toml | Mira «Color y otras cosas» |
| Licencias de lo que lleva dentro el programa | La lista entera |

## Actualizar DOCFiles
@ actualizaciones
Al abrirlo, y al volver a él si han pasado más de 6 horas, DOCFiles mira si hay una versión nueva. Si la hay, lo dice en la barra de abajo, y al pulsar en el texto se ven sus novedades. **No se actualiza hasta que pulsas «Actualizar y reiniciar».** La equis quita el aviso hasta la siguiente.

- Descarga el programa, comprueba que ha llegado bien, lo cambia y vuelve a abrirse con tus pestañas. Tus ajustes no se tocan.
- Con una copia en marcha no se reinicia: espera a que acabe.
- Para mirarlo en el momento, «Buscar actualizaciones», en Ajustes o con {{ordenes}}.
- La versión que tienes está en Ajustes. Si pone «compilación local», no la ha hecho GitHub y no se actualiza: descarga una de la página del programa.
- Si dice que no se puede escribir en la carpeta, mueve DOCFiles a una tuya, como Descargas o tu carpeta personal.
- Las ventanas que abras con «Ventana nueva» siguen con la versión de antes hasta que las cierres.

## La barra de botones
@ botones
Botón derecho en la barra y «Cambiar los botones…». A la izquierda, lo que se puede añadir (escribe para buscar); a la derecha, lo que hay puesto.

![Cambiar los botones de la barra](barra)

- [[Intro]] añade, [[Supr]] quita, y [[Ctrl+↑]] y [[Ctrl+↓]] mueven. También se arrastran. [[Tab]] pasa de una lista a otra.
- Vale cualquier acción y tus scripts. «Separador» es una raya, y «Hueco» lleva lo de detrás a la derecha.
- [[F5]] vuelve a los de siempre.
- En una ventana estrecha, lo que no quepa queda en el botón `»`.
- El cuadro de abrir y guardar usa la misma barra.

## Cambiar los atajos
@ atajos
En los ajustes, «Atajos de teclado». Elige una acción, pulsa [[Intro]] y después la combinación nueva. [[Insert]] añade otra más, [[Supr]] la deja sin atajo y [[F5]] pone la de siempre. Si la combinación es de otra acción, pregunta.

No se cambian las flechas, [[Intro]], [[Esc]], [[Retroceso]], las letras sueltas (sirven para filtrar) ni las teclas propias de cada ventana.

## Tema claro u oscuro
@ tema_claro
{{tema_claro}} cambia de uno a otro al momento. Está también en los ajustes, en «Aspecto», y puedes ponerle un botón en la barra. De entrada es el oscuro. El color de lo elegido es el mismo en los dos.

## Color y otras cosas
En los ajustes, «abrir config.toml». Se edita a mano y se aplica al volver a abrir el programa:

| Línea | Qué hace |
| --- | --- |
| `acento = "#3B82F6"` | El color de lo elegido |
| `al_soltar = "preguntar"` | Al soltar archivos: `preguntar`, `copiar` o `mover` |
| `modo_vim = false` | Con `true`, `H J K L` mueven como las flechas y para filtrar hay que empezar por `/` |
| `[atajos]` | Los atajos, uno por línea |

## Los archivos que guarda
Todos están en la carpeta del programa o en la de configuración:

| Archivo | Qué lleva |
| --- | --- |
| `config.toml` | El color, los atajos y poco más |
| `sesion.toml` | Los ajustes, las pestañas, los lugares y la vista de cada carpeta |
| `scripts.toml` | Tus scripts |
| `renombrar.toml` | Las combinaciones de renombrar en bloque |
| `frecuentes.txt` | Las carpetas y archivos que más usas |
| `equipos.txt` | Dónde estaba cada equipo de la red |

Para llevar tus ajustes a otro equipo, cópialos con el programa cerrado. DOCFiles no envía tus datos a Internet. Solo mira en GitHub si hay una versión nueva, y se puede quitar.

# Si algo no va bien

## No se abre
Mira si hay un `error.txt` junto a la configuración: dice por qué. En Windows, si la tarjeta gráfica falla al abrirse, DOCFiles prueba solo sin ella. Para obligarlo, pon la variable `DOCFILES_DIBUJO` a `procesador`.

## No se ve un PDF o un vídeo
En Linux instala `poppler-utils` y `ffmpeg`. Si no puedes instalar nada, pon los programas en una carpeta `tools` junto a DOCFiles.

## Mi color y mis atajos han vuelto a los de fábrica
Hay un error en `config.toml`, y mientras lo haya se usan los valores normales. Al abrir, la barra de abajo dice cuál es. Si borras el archivo, se crea uno nuevo.

## Va lento, o quiero avisar de un fallo
@ diagnostico
{{diagnostico}} enseña la memoria y lo que ha tardado en abrirse. «Guardar informe» crea `informe.txt` junto a la configuración, con las medidas y lo último que ha hecho el programa. Léelo antes de enviarlo: lleva rutas de tus carpetas.

## Licencias
@ licencias
En los ajustes está la lista de todo lo que DOCFiles lleva dentro, con sus licencias. Es la misma de `LICENCIAS.txt`.

# Todos los atajos

## De fábrica
Los que no tienen atajo se dan con {{ordenes}}, y se les puede poner uno. El nombre de la derecha es el que llevan en `config.toml`.

{atajos}
