# Registro de cambios

## Sin publicar

### Rendimiento
- **Lo que solo se ha movido se traslada**, en vez de calcularse y dibujarse otra vez: al desplazar una página, al llegar un mensaje a un chat o al abrirse
  un apartado. La ventana llega a 60 imágenes por segundo donde se quedaba entre 19 y 50, y gasta entre la mitad y un tercio del procesador de antes.
- Las listas que crecen ya no obligan a recolocar la página entera. Mil elementos medidos uno a uno, de 1,5 s a 0,05.
- Una imagen que llega solo recoloca los elementos que la enseñan.
- Lo que no se ve ya no se recorre. La ventana se junta fila a fila al entregarla, sin guardar otra copia: entre 13 y 17 MB menos.
- Los errores de JavaScript ya no cuentan su columna desde el principio de la línea, que en un programa comprimido puede medir un mega.

### Cambia
- El desplazamiento se dibuja en píxeles enteros de la pantalla, y las imágenes ya no salen borrosas a medio camino. Con la página parada a medio píxel, un
  borde o un texto puede quedar un píxel más arriba o más abajo que antes.

### Correcciones
- **El vídeo se congelaba mientras la página estaba ocupada**: en los directos de Twitch, hasta tres segundos cada medio minuto. Su imagen va ahora directa a la
  ventana.
- **`fetch` no contestaba hasta tener la respuesta entera**, y `XMLHttpRequest` solo avisaba al final. Ahora entregan cada trozo en cuanto llega. Los
  directos ya no se cortan porque una descarga vaya lenta, y las webs que escriben poco a poco se ven escribir.
- Dejar una petición a medias, o quitar el marco que la había hecho, no cortaba la descarga, que seguía gastando red.
- `XMLHttpRequest` no se podía volver a usar sin esperar a que acabara la petición anterior.
- El fondo de una fila de tabla desaparecía al salir ella de la ventana, aunque una de sus celdas siguiera a la vista.
- Lo que `overflow` tenía que cortar se salía dentro de un elemento con `clip-path`.
- Los desenfoques, las sombras y los cristales se cortaban si había algo recortado dentro.
- Una caja fija dentro de otra que cuelga de un texto partido salía en otro sitio.
- Al girar o mover algo con `transform` no cambiaba hasta dónde se podía desplazar la página.
- Poner fondo o borde a un trozo de línea no volvía a colocar la línea.
- Tras un cambio de color, el texto suelto podía quedarse con un estilo aproximado.
- Al reutilizar una medida, los márgenes en porcentaje eran los de otra anterior.
- El reloj de los fotogramas sumaba los retrasos y nunca llegaba a 60 por segundo.
- El reparto de memoria usaba un puntero de una forma que el compilador no permite. Con la compilación normal no se notaba.

## 0.1.0 — primera versión estable

### Navegador
- Ventana de macOS con pestañas, barra de direcciones, historial, marcadores, búsqueda en la página, inspector y perfiles.
- Órdenes sin ventana: `captura`, `texto`, `dom` y `js`.
- Las ventanas y las descargas que nadie ha pedido se bloquean. La barra enseña enteras las direcciones que no son http ni https.
- Un archivo de perfil dañado se recupera hasta donde se puede leer, y tras un cierre brusco se ofrecen las pestañas que había.

### Motor
- TLS 1.2 y 1.3, HTTP/1.1 y HTTP/2, caché y cookies.
- HTML, CSS, SVG, canvas, formularios, marcos, `Worker`, `indexedDB` y `fetch`.
- Motor de JavaScript propio, con intérprete y traducción a código máquina de ARM64.
- Fuentes TrueType y OpenType, texto en cualquier sentido, y PNG, JPEG, GIF, WebP, BMP e ICO.

### Vídeo y sonido
- MP4 y WebM con H.264, HEVC, VP9 y AV1, descodificados por el chip.
- Vídeo por trozos (`MediaSource`), con reproductores de DASH y HLS. Controles y subtítulos.

### Rendimiento
- Las pestañas que no se miran se duermen y sueltan su memoria.
- Los elementos parecidos comparten el estilo.
- Al cambiar algo se recoloca solo el bloque afectado, si lo de fuera no se entera.
- Solo se dibuja lo que se ve, y solo se repinta lo que cambia.

### Correcciones
- El cursor de texto de un campo desplazado fuera de la vista se dibujaba sobre la barra del navegador.
- Bloques con un ancho equivocado al medirse dos veces, y tablas anidadas que perdían los bordes.
- Un guion compartido podía mezclar datos entre una página y otra incrustada en ella.
