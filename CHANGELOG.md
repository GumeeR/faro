# Registro de cambios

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
