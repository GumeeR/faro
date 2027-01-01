# Registro de cambios

## Sin publicar

### Rendimiento
- **Desplazarse ya no espera a la página.** La ventana mueve sola lo que hay dibujado, que se escribe con margen por arriba y por abajo: la página, las cajas con
  barra y lo que se queda pegado (`position: sticky`). Con una web ocupada tres segundos no se movía nada hasta que acababa; ahora sigue a 60 imágenes por
  segundo. Si la web atiende ella misma la rueda, hay que seguir preguntándole.
- **Las animaciones de transformación y de opacidad ya no esperan a la página.** Una rueda de carga sigue a 60 imágenes por segundo aunque la web esté ocupada; antes se paraba
  hasta que acababa. Vale también para las transiciones y para las tarjetas grises que laten mientras carga una web, y la barra de carga de Faro avanza seguida.
- **Una web con muchas tareas pendientes ya no deja la ventana parada.** Entre una y otra se mira si toca dibujar; antes se hacían todas de una vez, y con cientos de tareas cortas
  seguidas lo que se movía iba a tirones o se quedaba quieto.
- **Dibujar va en un hilo aparte**, así que desplazar YouTube va a 60 imágenes por segundo aunque la página esté ocupada.
- **Se dibuja en la misma memoria que enseña la pantalla**, sin copias de por medio, y una vez por cada refresco, sea a 60 o a 120 por segundo.
- **Con todo junto, desplazar gasta mucha menos energía del procesador:** un 48 % menos en YouTube, un 64 % en Wikipedia y un 81 % en GitHub. Cada web ocupa entre 35 y 75 MB menos, y una
  página sencilla, 94 MB en vez de 184.
- Con el equipo ocupado, los hilos que dibujan lo que se está viendo van por delante de los demás programas: al desplazar había parones de hasta 60 ms, y ya no los hay.
- Una página quieta no se despierta sin motivo. En GitHub lo hacía sesenta veces por segundo.
- **Con la ventana tapada, minimizada o la pantalla bloqueada, la web se da por escondida**, como en los demás navegadores: no se anima ni se dibuja, y `document.hidden` lo dice. Una
  página con algo que se mueve se despertaba 141 veces por segundo sin que nadie la viera; ahora, una. El sonido sigue.
- La rueda solo espera a la página encima de lo que la escucha, y no en toda ella.
- Una lista de opciones muy larga se recorría entera por cada opción: con 4.000, la página tardaba tres segundos en abrirse.
- Los temporizadores de una pestaña que no se ve saltan como mucho una vez por segundo, como en los demás navegadores.
- Lo que se mueve donde no se ve, como un GIF, un lienzo, un vídeo o un marco, ya no obliga a dibujar.
- Las pestañas que no se ven sueltan sus dibujos: cuatro de una página sencilla, de 318 a 277 MB.
- Ya no se calculan los estilos de lo que no se dibuja, y buscar qué hay bajo el ratón mira muchas menos cajas. Abrir una búsqueda de YouTube, de 5,4 a 4,9 s.
- No se abren varios hilos para dibujar algo pequeño.
- Con un GIF a la vista, si faltaba por llegar una hoja de estilos la página miraba sin parar si ya podía dibujarse, con un núcleo entero ocupado.
- **Lo que solo se ha movido se traslada**, en vez de calcularse y dibujarse otra vez: al desplazar una página, al llegar un mensaje a un chat o al abrirse
  un apartado. La ventana llega a 60 imágenes por segundo donde se quedaba entre 19 y 50, y gasta entre la mitad y un tercio del procesador de antes.
- Las listas que crecen ya no obligan a recolocar la página entera. Mil elementos medidos uno a uno, de 1,5 s a 0,05.
- Una imagen que llega solo recoloca los elementos que la enseñan.
- Lo que no se ve ya no se recorre. La ventana se junta fila a fila al entregarla, sin guardar otra copia: entre 13 y 17 MB menos.
- Los errores de JavaScript ya no cuentan su columna desde el principio de la línea, que en un programa comprimido puede medir un mega.

### Cambia
- **Lo que se anima cuenta como si llevara `will-change`,** como en los demás navegadores: desde que espera su retraso hasta que acaba, lo que tiene `z-index` alrededor no cambia de orden cada vez que
  pasa por el reposo.
- **Lo que estás leyendo ya no salta cuando cambia de alto lo que tiene por encima,** como una imagen o un anuncio que llegan tarde. Es lo que hace Chrome, y una web lo puede quitar con
  `overflow-anchor: none`.
- **La rueda mueve una sola caja por gesto**, la que elige al empezar, con las reglas de Chrome: pasa a la de fuera si a la de dentro no le queda a dónde ir, y
  hace caso de `overscroll-behavior`. Lo mismo dentro de los marcos.
- Todos los pasos de un gesto los oye el elemento en el que empezó, aunque al moverse la página quede otro debajo del ratón. Quien escucha la rueda sin poder pararla la oye
  cuando ya se ha movido, con `cancelable` a falso, y si entonces manda la página a otro sitio, va allí.
- **Con un ratón de rueda, y con el teclado, la página llega poco a poco a su sitio** en vez de ir a saltos, con la misma curva que Chrome y aunque la web esté ocupada. Otra muesca
  a medio camino alarga el recorrido sin frenarlo. Si en los ajustes del equipo se pide reducir el movimiento, va de una vez, como antes.
- Cada línea de una rueda de muescas mueve 40 píxeles y no 16, y `wheelDelta` cuenta 120 por muesca, como en los demás navegadores.
- El desplazamiento se dibuja en píxeles enteros de la pantalla, y las imágenes ya no salen borrosas a medio camino. Con la página parada a medio píxel, un
  borde o un texto puede quedar un píxel más arriba o más abajo que antes.

### Correcciones
- **Las listas de opciones abiertas** (`<select size>` y `<select multiple>`) salían como un desplegable de una línea. Ahora son una lista con su barra, con el ratón, el teclado y
  la búsqueda al escribir de los demás navegadores.
- **Las webs no se enteraban de que se había acabado de desplazar** (`scrollend`), salvo con lo que movían ellas poco a poco. Los carruseles que lo esperan para colocarse se
  quedaban a medias. Ahora se avisa también al levantar los dedos y pararse la inercia, al soltar la tecla, medio segundo después de la última muesca de una rueda y cuando un guion
  mueve algo de una vez.
- Una variable global con el nombre de varios elementos (`window.nombre`) daba solo el primero, y preguntar por una que no existe recorría el documento entero cada vez.
- Un vídeo corto con todas las imágenes estropeadas se quedaba cargando para siempre. Ahora llega al final sin enseñarlas, como en Chrome.
- En un `<select multiple>`, `value` y `selectedIndex` daban la última opción elegida y no la primera.
- Dentro de unas columnas, `elementFromPoint` y `getClientRects` ponían en otro sitio los bloques que parten una línea.
- `overflow: hidden` en la página entera no impedía moverla con la rueda.
- Una animación dentro de un marco no se veía moverse si lo demás estaba quieto.
- **Lo que se gira en 3D no se veía en perspectiva:** se aplanaba, y a veces ni salía. Ahora las tarjetas que se dan la vuelta, los carruseles y los cubos se ven como en Chrome, con
  lo de delante tapando a lo de detrás aunque se crucen (`preserve-3d`). El clic es para la cara que se ve.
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
- Una caja fija dentro de otra que se queda pegada (`position: sticky`) se movía a veces con ella. Y lo que se pegaba dentro de la fija, donde no era.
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
