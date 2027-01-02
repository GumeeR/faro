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
- **Lo que una web quita de la página se suelta de la memoria.** Antes se quedaba hasta cerrar la pestaña: un chat que solo conserva sus sesenta últimos mensajes crecía 300 MB por minuto, y
  ahora no crece. Con diez búsquedas seguidas en YouTube se acaba con unos 250 MB menos, y yendo y viniendo por Twitch, con más de 400.
- **La memoria de JavaScript se limpia en los ratos tranquilos**, y si mientras tanto haces algo, lo deja y te atiende. Antes podía parar la página más de medio segundo en cualquier momento.
- **Menos huecos en la memoria.** Lo que Faro usa solo un momento para entender los programas de una web va aparte y se devuelve entero. Twitch recién cargado ocupa 140 MB menos.
- **Cada objeto de JavaScript ocupa 160 octetos en vez de 224.** Las webs grandes conservan más de un millón: YouTube tras diez búsquedas ocupa otros 115 MB menos.
- **Definir clases ya no deja más lento lo demás.** Cada clase nueva hacía olvidar dónde estaba todo lo que se hereda, y a la cuarta las llamadas a métodos se quedaban en el camino lento para siempre:
  costaban dos veces y media más. Ahora solo se olvida lo que depende de lo que ha cambiado. Abrir YouTube gasta un 3 % menos de instrucciones.
- **Llamar a una función desde otra cuesta entre tres y siete veces menos** cuando no se hace escribiendo su nombre: las que dan o cambian una propiedad (`get` y `set`), `call`, `apply`, las atadas con
  `bind` y las que pasan sus argumentos a otra (`arguments` y `...resto`). Las de Rust, como `Math.max` o `push`, cuestan un tercio menos. Abrir YouTube gasta un 5 % menos de instrucciones, y Twitch, un 4 %.
- **Abrir un marco cuesta la sexta parte,** y ocupa un tercio menos. Cada anuncio, botón de red social o vídeo incrustado estrenaba un mundo de JavaScript desde cero; ahora, a partir del tercero
  del mismo sitio, se copia uno ya preparado. Una portada de periódico con muchos anuncios se abre con un 44 % menos de instrucciones y 120 MB menos.
- **Abrir una página cuesta menos.** A cada elemento se le calculaban estilos que solo puede enseñar un diálogo o un campo de archivo. Abrir Wikipedia gasta un 11 % menos de instrucciones, y
  GitHub y YouTube, un 5 %.
- **Las webs con muchas hojas de estilo se abren con mucho menos trabajo.** En qué `@scope` está cada elemento y qué idioma habla se preguntaba de nuevo por cada regla, y tocar uno de los que se cuentan
  con `:nth-child(… of …)` obligaba a calcular la página entera. Abrir Notion gasta un 76 % menos de instrucciones.
- **Bajar por una web ya no vuelve a medir todo lo que vigila.** Muchas piden que se les avise de lo que entra en pantalla: YouTube vigila 660 cosas, y se medían todas en cada imagen. Mientras solo se
  desplaza, basta con saber cuánto se ha movido la caja que las lleva. Bajar por YouTube gasta un 48 % menos de instrucciones; por GitHub, un 34 %, y por Airbnb, un 63 %.
- **Definir un elemento propio ya no recorre la página entera.** Las webs hechas con ellos definen cientos mientras se abren.
- **Mil componentes con las mismas hojas de estilo cuestan casi como uno.** Se preparaban las reglas de cada uno por separado, y cada uno nuevo obligaba a calcular y a recolocar la página entera. Poner mil
  de golpe pasa de 450 a 63 ms; añadir otro, de 27 a 0,2; y la memoria, de 854 a 103 MB. La portada de Reddit, que tiene otros mil, ocupa unos 530 MB donde ocupaba 1.100.
- **Meter hojas de estilo y mirar lo que llevan ya no prepara las reglas cada vez.** Doscientas de una en una, en una página con 6.000 reglas, de 180 a 2 ms.
- **Escribir en un objeto con una clave calculada** (`lista[nombre] = valor`) **cuesta menos de la mitad.** Con las dos cosas, abrir YouTube gasta un 15 % menos de instrucciones, Airbnb, un 16, y GitHub, un 14.
- **Una web quieta con algo que se mueve gasta menos.** Girar un trozo de un dibujo obligaba a repasar todas las cajas de la página, y un borde con degradado se calculaba entero en cada imagen. La portada de Steam, sin
  tocarla, pasa de ocupar casi un núcleo del procesador a la cuarta parte de uno.
- **Buscar en la página cuesta entre dos y seis veces menos.** `querySelector`, `matches` y `closest` volvían a entender el mismo selector cada vez, y comparaban cada elemento con todo él; ahora los
  últimos se recuerdan y se mira antes lo que más distingue. Abrir GitHub gasta cerca de un 3 % menos de instrucciones, YouTube un 2 %, y Wikipedia un 1 %.
- **Leer o cambiar `element.style` cuesta la mitad.** Cada vez había que volver a entender todo lo que dice el atributo `style`; ahora se recuerdan los últimos. Y lo
  que escribe un guion ya no se lee otra vez para aplicarlo: mover mil cosas en cada imagen gasta cerca de un tercio menos.
- Preguntar cómo se llama un elemento o de qué espacio de nombres es ya no hace un texto nuevo cada vez: hay webs que lo preguntan cientos de miles de veces mientras se abren.
- Volver a pedir a un `IntersectionObserver` o a un `ResizeObserver` que mire lo que ya mira no cuesta casi nada. Airbnb lo hace veinte mil veces al abrirse, y gasta un 2 % menos.
- **Cambiar un estilo ya no cuesta más cuanto más hondo está el elemento.** Para saber si se podía escribir en él se subía hasta el principio de la página, una vez por cada uno de los que lo contienen.
- **Cambiar algo y preguntar cuánto mide cuesta la mitad.** Cada vez que cambiaba el estilo de una caja se repasaban todos sus textos anteriores.
- **De las imágenes que no se ven se conserva el archivo, y no los píxeles.** Después de recorrer una página con doscientas fotos, de 1.463 a 437 MB. Se vuelven a leer en otro hilo antes de que hagan falta.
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
- **Una lista de JavaScript con grandes huecos ya no ocupa como si estuviera llena.** La portada de Steam, que usa números muy separados como nombres, pasa de 802 a 252 MB; antes se
  quedaba sin memoria.

### Cambia
- **Faro no pide los anuncios ni los programas que siguen a la gente de una web a otra.** La lista es propia y va dentro del programa. En doce periódicos, abrir la portada gasta un 59 % menos de
  instrucciones y un 45 % menos de memoria; en BBC Mundo, un 85 % y un 73 %. También quita los huecos que dejan, sin lista: los reconoce porque hablan de anuncios y están vacíos. El escudo de la barra de
  direcciones dice cuántas cosas ha parado, y desde él se deja de bloquear en una web o en todas.
- **Faro se presenta igual a los servidores que a las páginas.** Decía un nombre en la red y otro en `navigator.userAgent`, y muchas webs mandaban su versión recortada o decían que el navegador no
  valía: ahora abren Netflix, Canva y WhatsApp, y llegan enteras Instagram, Facebook, Spotify y Office. Lleva los nombres de siempre y el suyo. A unas pocas webs que comprueban que quien
  nombra a Chrome lo sea se les dice solo el propio. `navigator.languages` también coincide con `Accept-Language`.
- **Los `IntersectionObserver` dicen lo mismo que en Chromium.** Lo que se ve de algo lo deciden las cajas que de verdad lo recortan: un menú sujeto fuera de su caja se ve, y lo de dentro de un componente lo tapa la caja
  de fuera. También cuentan `clip-path`, `clip` y `overflow-clip-margin`. Lo que hay en un marco que no está a la vista ya no dice que se ve, así que los vídeos y los anuncios de más abajo no trabajan para nadie.
- **Las webs se piden en el idioma del equipo.** Antes, a todas se les decía que la persona hablaba español de España. Se dice el primero de los que hay en los ajustes y los que lo contienen (`es-CO`,
  `es-419` y `es`), y lo mismo en `navigator.languages`, en `Intl`, en los campos de fecha y dentro de los `Worker`.
- **Los rangos, la selección y `NodeIterator` siguen al documento cuando cambia,** como en los demás navegadores: al quitar lo que señalaban se mudan a lo que queda, y deja de
  sujetarse en memoria. Un `MutationObserver` con `subtree` sigue viendo lo que se acaba de quitar hasta que se le avisa.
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

### Navegador
- **Pantalla completa.** La piden las webs (`requestFullscreen`), el botón nuevo de los vídeos con controles y ⌃⌘F para la ventana entera. Se dice qué web la ocupa, y con Esc se sale
  siempre, lo quiera ella o no. Un marco de otro sitio solo puede si se lo permite la página que lo lleva.
- **El puntero se esconde en los vídeos sin tener que mover el ratón.** Antes la web lo pedía y no se hacía caso hasta el movimiento siguiente.

### Correcciones
- **El texto que va junto a una imagen ya no desaparece.** Si una línea llenaba justo el hueco, se cortaba a medias y debajo quedaba en blanco lo que faltaba del párrafo: pasaba en artículos de Wikipedia. Y un texto
  que cabe entero ya no acaba en «…».
- **Las letras se acercan también de un enlace a lo que lo sigue.** El ajuste entre letras se perdía donde empezaba o acababa un enlace o una negrita, las líneas salían hasta dos píxeles más anchas y a veces hacía falta
  una más. Los artículos de Wikipedia quedan ya casi todos al píxel como en Chromium.
- **Lo que una web coloca con un guion cae donde ella dice.** Las medidas con muchas cifras (`style.width = '1234567px'`) se redondeaban a seis.
- **Las tablas con columnas en tanto por ciento miden lo mismo que en Chromium** también dentro de una rejilla, de una caja flexible o de otra tabla, y los atributos antiguos de colocar (`align`, `valign` y `clear`) valen en
  los mismos elementos y con las mismas palabras.
- **Vaciar lo que va detrás de la almohadilla de una dirección ya no vuelve a cargar la página.** Muchas webs hacen `location.hash = ''` al cerrar una ventana suya, y se perdía lo que hubiera en ella.
- **Se llega al final de las listas.** Lo desplazado va en puntos enteros de la pantalla, como en Chromium. Antes, en casi la mitad de los tamaños con decimales faltaba menos de un píxel, y una web que
  carga más al llegar abajo podía quedarse esperando. Lo que una web mueve al compás del desplazamiento ya no baila un píxel, y al deslizar despacio no se la avisa hasta que cambia de punto.
- **Al copiar se respetan las líneas.** Las separadas con `<br>` salían pegadas, las celdas de una tabla iban cada una en una línea y los párrafos, seguidos. Ahora se copia lo mismo que en Chromium: también lo de
  dentro de los componentes, lo escrito en los campos y lo que dice el `alt` de las imágenes, que es como ponen muchas webs los emojis; y no lo que no se deja elegir. `Selection.toString()` sigue las mismas reglas.
- **El tabulador y el foco recorren los componentes web como en los demás navegadores:** cada uno y cada hueco, en su orden, con `delegatesFocus` y con `tabindex`. Después de pulsar en un sitio, o de ir a él con
  un enlace, se sigue desde ahí. El borde del foco sale al usar el teclado y no el ratón (`:focus-visible`).
- **El teclado suelta lo que ya no se ve.** Si una web esconde, quita, mueve o desactiva lo que tiene el foco, el teclado vuelve a la página; antes se quedaba en ello. Mientras el foco pasa de un sitio a otro,
  cada aviso encuentra lo mismo que en Chromium, y si entonces se le da a un tercero, ahí se queda.
- **Lo que se elige en un campo es lo elegido en la página,** como en los demás navegadores: lo dice `getSelection()`, avisan `select` y `selectionchange`, y `setSelectionRange`, `setRangeText` y `selectionStart`
  siguen la norma en cada tipo de campo. Al entrar en un texto que se puede editar (`contenteditable`), el cursor se pone al principio.
- **Cambiar de hueco (`slot`) lo que enseña un componente lo recoloca.** Se quedaba donde estaba y con los estilos de antes.
- Las sombras escritas en el HTML se leen y se escriben desde JavaScript (`setHTMLUnsafe`, `getHTML`, `Document.parseHTMLUnsafe`), `:host` vale en `querySelector` y compañía, y cada sombra dice lo que hay elegido en
  ella (`ShadowRoot.getSelection`).
- Escribir solo espacios en una propiedad de `style` ya no la quita, `removeProperty` quita una abreviada aunque solo esté una parte de ella, `style` se puede recorrer con `for…of`, y los errores de
  `querySelector` y compañía dicen lo mismo que en Chromium.
- **Con `zoom`, los guiones miden lo mismo que en los demás navegadores.** `offsetWidth`, `clientHeight`, `scrollTop`, `ResizeObserver` y compañía dan el tamaño natural, `currentCSSZoom` dice lo ampliado, los `<svg>`
  sin `viewBox` y el interior de los `<iframe>` se amplían, `layerX` cuenta desde su capa, y lo desplazado sigue en su sitio al cambiarlo. La ilustración de la portada de Notion salía mal por esto.
- **Se ven los iconos que una web guarda en otro archivo** (`<use href="iconos.svg#lupa">`). Quedaban en blanco, como muchos de Notion y de El Tiempo. El archivo se pide
  una vez, aunque lo usen cien, y al llegar se rehacen solo los dibujos en los que faltaba.
- **Cada interfaz está donde la tienen los demás navegadores.** Las propiedades de `navigator`, `screen`, `history`, `XMLHttpRequest` y muchas más estaban puestas en el objeto y no en su clase. Hay webs que lo miran
  antes de funcionar: así abren enteras Notion y Bing. `FileList`, `CSSRuleList`, `DOMRectList` y las demás listas que solo se pueden leer ya no son arrays corrientes.
- **Se llega por su nombre a los campos de un formulario, a las imágenes y a los marcos** (`formulario.campo`, `document.nombre`), y tapan lo mismo que en los demás navegadores. `formulario.action = …` cambia el
  formulario aunque tenga un campo que se llame así.
- **Escribir en un documento que no se ve ya no escribe en la página.** `document.open`, `write` y `close` valen también en los que crea la web para analizar algo.
- `cookieStore` avisa cuando la página cambia una cookie, y `navigator.clipboard.writeText` dice que no si no viene de algo que has hecho tú.
- **Las rejillas que usan las columnas o las filas de la que las contiene (`subgrid`) ya se alinean con ella.** Muchas portadas ponen así sus noticias, y cada una salía por su cuenta: todo en una
  columna, o con los títulos y las fotos a distinta altura.
- **Los menús y los avisos que una web ancla a un botón salen junto a él** (`anchor-name`, `position-area`, `anchor()`), y se ponen al otro lado si no caben. Antes salían en una esquina. Siguen a
  su botón al desplazar, también con la página ocupada.
- **Un botón puede abrir o cerrar un menú o un diálogo sin guiones** (`commandfor` y `command`).
- **Lo que lleva una proporción dentro de una columna flexible ya no se estira de más.** Con `aspect-ratio`, lo que ocupa su contenido es lo mínimo que puede medir: las portadas que guardan así el sitio de sus
  fotos dejaban huecos enormes hasta que llegaban.
- **`align-content` sirve también en las cajas corrientes, en las celdas y en las columnas,** y lo que no cabe se queda arriba en vez de salirse por los dos lados. Lo mismo en los botones y en los desplegables.
- **`ResizeObserver` avisa como en Chromium.** Lo que cambia la web al enterarse de un tamaño se coloca y se vuelve a contar antes de dibujar: antes se veía el paso intermedio. Mide lo mismo aunque la caja esté
  girada o ampliada, da los puntos de la pantalla (un `<canvas>` que los usa se veía borroso en una de alta densidad), las partes de un `<svg>` y las cajas que empiezan a cero.
- **`:lang()`, `@scope` y `@starting-style`** siguen al documento en todos los casos, también al mover un elemento a otro sitio con lo que lleva en su sombra.
- **`:read-write` y `:read-only` dicen lo mismo que en Chromium** en los campos y en los dibujos de dentro de un editor, y con un `contenteditable` mal escrito.
- **`getComputedStyle` da lo que mide de verdad un lado de algo `relative` o `sticky`** (`top`, `left`…), donde decía `auto`, y `auto` en `min-width` solo cuando significa algo.
- `document.body = …` con algo que no vale ya no borra la página.
- Lo que cae en unas columnas dentro de una caja con barra está en su sitio cuando se desplaza. Un `border-image` con degradado se corta como en Chromium.
- **Una imagen que aún no tiene dirección no ocupa nada,** como en los demás navegadores. Muchas webs las dejan así hasta que te acercas, y Faro les guardaba un cuadrado tan alto como ancho: la portada de
  ESPN medía 1.500 píxeles de más y daba saltos al bajar. La que falla deja su icono, sin estirarlo, y si tiene título se lee.
- **Muchas cosas pequeñas que una web daba por hechas y detenían su guion ya están:** sucesos creados a la antigua, la lista de opciones de un desplegable, mover un elemento sin recargar su
  marco (`moveBefore`), esperar a que acabe un desplazamiento, los atributos antiguos de tablas e imágenes y los ajustes de texto de los lienzos, entre otras.
- **Los botones de «copiar» de las webs copian de verdad.** Ni `execCommand('copy')` ni `navigator.clipboard.writeText` llegaban al portapapeles del equipo. Solo pueden justo después de que hagas algo.
- **`console` tiene todo lo que tiene en los demás navegadores**: `assert`, `table`, `group`, `count`, `time`, `trace`, `dir`… Solo sabía escribir mensajes, y una web que llamara a lo demás se quedaba a
  medias, como Steam.
- **Una web que cambia las herramientas de JavaScript ya no rompe lo de Faro.** Hay añadidos muy comunes que sustituyen los métodos de las listas o de las promesas, y con ellos los observadores, los
  avisos de la red y los mensajes dejaban de llegar. Así salen enteras Telegram y Airbnb.
- **Las cabeceras que una web no puede poner se dejan de lado, como en los demás navegadores.** Hay webs que intentan poner `Accept-Encoding` o `User-Agent` en todas sus peticiones, y Faro no las dejaba
  salir: weather.com no enseñaba el tiempo. Las cabeceras de una respuesta ya no se pueden cambiar, `Request` mira que sus opciones existan, y `Headers`, `FormData` y `URLSearchParams` se recorren igual que en Chromium.
- **Los objetos de una ventana sirven en otra del mismo sitio:** se puede dibujar en un marco la imagen de otro, pasarle un archivo o cortar una petición con una señal suya.
- **Lo que hace la propia web con una dirección `blob:`** sirve también para guiones, módulos, hojas de estilo y `Worker`, y lo que hace un `Worker` lo puede usar la página.
- `<meta http-equiv="refresh">` y la cabecera `Refresh`, con los que una página se va sola a otra.
- `document.write` y `document.open` desde cualquier sitio, y el orden de los guiones que añade otro guion (`script.async`).
- **Ir a un campo o a un elemento lo deja donde lo dejan los demás navegadores:** en el centro si no se veía, y sin mover nada si ya se veía.
- Los cerrojos de `navigator.locks` los comparten los marcos y los `Worker` de una pestaña. A un `Worker` se le pueden dar un `OffscreenCanvas`, un `ImageBitmap` o un flujo, y lo que dibuja en el
  lienzo de una página se ve en ella.
- **Las listas de opciones abiertas** (`<select size>` y `<select multiple>`) salían como un desplegable de una línea. Ahora son una lista con su barra, con el ratón, el teclado y
  la búsqueda al escribir de los demás navegadores.
- **El texto de un buscador ya no se sale ni desaparece.** El de un campo de una línea no se parte nunca, se ve solo por dentro de su relleno y sigue al cursor. En algunas webs, como Twitch o
  Mercado Libre, el texto de ejemplo no salía, y en otras se metía debajo del botón. Tampoco hacían caso las casillas que dibuja la propia web de la medida que les daba.
- `text-box-trim` y `text-box-edge`, que quitan el hueco de encima y de debajo de las letras.
- Una línea o un botón con un emoji medía un píxel más de alto con letra de 14 y de 17.
- **Las imágenes que hace la propia web** (direcciones `blob:`) no se veían.
- Una web que pedía que la avisaran de un cambio de tamaño con `matchMedia` y no guardaba la respuesta no se enteraba nunca.
- Lo que una web apuntaba en la lista de atributos de un elemento se perdía.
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
- Lo que una web escribe en `onclick="…"` se ejecuta antes que lo que apunta después con `addEventListener`; iba detrás. Y `onclick = null` lo quita aunque nadie lo hubiera mirado antes.
- El aviso de que la página ha cargado espera al de la última imagen y al de la última hoja de estilos, y su destino es el documento, como en los demás navegadores.
- `-webkit-line-clamp` recortaba el texto de cualquier bloque. Solo tiene que hacerlo en los de `display: -webkit-box` en vertical: un titular de ESPN salía en una línea, con la segunda a
  medias. Y en esas cajas antiguas, puestas en horizontal, cada hijo mide como mucho lo que ellas.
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
