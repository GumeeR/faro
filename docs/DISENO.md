# Diseño de Faro

Faro es un navegador web escrito desde cero en Rust **sin una sola dependencia**: ni crates externas, ni `libc`, ni bibliotecas
del sistema más allá de `std` y, para abrir la ventana, los frameworks de macOS. Todo lo que hay entre una URL y los píxeles está
en este repositorio: TLS, HTTP, HTML, CSS, JavaScript, fuentes, imágenes, maquetación y dibujo.

Es un proyecto didáctico. Se busca que páginas reales (Wikipedia, documentación, blogs, foros) se vean bien y funcionen, y que el
código se pueda leer para aprender cómo lo hace un navegador. No se busca competir en velocidad ni en cobertura con Chromium, y
**no está auditado**: no es para iniciar sesión en ningún sitio.

## El recorrido de una página

```text
 URL ──► url ──► http ──► tls ──► crypto                 bytes
                  │  └──► compress (gzip, deflate, brotli)
                  ▼
                html ───► dom ◄──────────── web ◄──────► js ◄── js-syntax, regex
                           │     mutaciones  │  llamadas
                  css ───► style             │ eventos, temporizadores, fetch, canvas
                           │ ComputedStyle   │
             font ──► layout ◄── unicode     │
                           │ árbol de cajas  │
            image, svg ─► paint ──► gfx ─────┴──► window ──► pantalla
                             lista de dibujo   píxeles
```

## Las crates

Cada una vive en `crates/<nombre>` y se llama `faro-<nombre>`. Una crate solo depende de las que tiene en su `Cargo.toml`, y
ahí ya están puestas: no se añaden otras sin necesidad, y **nunca** externas.

| Crate | Responsabilidad | Tipos principales |
|---|---|---|
| `base` | Geometría, color, trazados, imagen, JSON, azar | `Rect`, `Lu`, `Affine`, `Color`, `Path`, `Image`, `Rng` |
| `unicode` | Tablas y algoritmos de Unicode | corte de líneas, bidi, grafemas, normalización, guiones |
| `intl` | Zonas horarias, fechas y números según el idioma | `TimeZone`, `Locales`, `NumberFormat`, `DateTimeFormat` |
| `compress` | Descomprimir (y comprimir en DEFLATE) | `gzip`, `zlib`, `inflate`, `brotli`, `deflate` |
| `image` | Decodificar imágenes y codificar PNG | `decode`, `foresee`, `Animation`, `png::encode` |
| `crypto` | Primitivas para TLS y para `crypto.subtle` | hashes, HKDF, PBKDF2, AEAD, X25519, ECDSA, RSA |
| `tls` | Cliente TLS sin E/S y certificados X.509 | `Client`, `RootStore`, `Stream` |
| `url` | URL de WHATWG | `Url`, `Origin`, `Host` |
| `http` | HTTP/1.1, HTTP/2, caché, cookies, esquemas | `Client`, `Request`, `Response` |
| `filter` | Decidir qué peticiones son de anuncios o de rastreadores | `Blocker`, `Choice` |
| `font` | Leer fuentes, componer texto, elegir fuente | `Font`, `FontContext`, `ShapedRun` |
| `gfx` | Dibujar en 2D por software | `Surface`, `Canvas`, `Paint`, `Stroke` |
| `regex` | Expresiones regulares de ECMAScript | `Regex` |
| `native` | Escribir código máquina de ARM64 y ejecutarlo (con `unsafe`) | `Assembler`, `Space` |
| `js-syntax` | De texto a árbol sintáctico | `parse_script`, `ast::Program` |
| `js` | Compilar y ejecutar JavaScript | `Context`, `Value`, `Object` |
| `dom` | El árbol del documento | `Document`, `NodeId` |
| `html` | De bytes a DOM y de vuelta | `parse_document`, `parse_fragment`, `serialize` |
| `css` | De texto a valores calculados | `Stylesheet`, `Stylist`, `ComputedStyle` |
| `style` | Aplicar CSS a un DOM concreto | `StyleTree`, `Mover` |
| `layout` | De estilos a cajas con posición | `LayoutTree`, `BoxId` |
| `svg` | Dibujar SVG y preguntar por sus piezas | `compile`, `Drawing`, `Figure` |
| `paint` | De cajas a una lista de dibujo y a píxeles | `DisplayList` |
| `web` | La página viva y sus API para JavaScript | `Page` |
| `media` | Abrir archivos de vídeo y sonido, y guardar lo que llega | `Demuxer`, `Store` |
| `codec` | Descodificar con el chip y sonar (con `unsafe`) | `VideoDecoder`, `AudioDecoder`, `Speaker` |
| `window` | Ventana de macOS (con `unsafe`) | `Window`, `Event`, `Film` |
| `faro` | El programa: pestañas, barra, inspector, CLI | — |

## Decisiones que afectan a todos

**Maquetación en coma fija.** Los valores de CSS son `f32`; las cajas se calculan en `Lu` (1/64 de píxel, como Blink) y se
vuelve a `f32` al pintar. Así las filas que ocupan justo el ancho no saltan de línea por un redondeo y dos maquetaciones del mismo
documento dan bits idénticos, se haga entera o por partes.

**Identificadores en vez de punteros.** El DOM y el árbol de cajas son arenas: `Vec` de nodos e índices con tipo propio. No hay
ciclos de `Rc`, y pasar un nodo de una crate a otra es copiar un número.

**El motor de JavaScript cuenta referencias y además busca ciclos**, como QuickJS y CPython. Un `Object` es un `Rc`: el código
nativo guarda valores donde quiera sin registrar raíces, y un objeto se libera en cuanto deja de usarse. De vez en cuando, un
recolector encuentra los ciclos aislados y los rompe. Con un recolector de marcado puro, olvidar una raíz en una sola de los
cientos de funciones nativas sería un fallo imposible de reproducir.

**Se limpia cuando no se nota.** Mirar un millón y medio de objetos para encontrar unos pocos ciclos pararía la página más de medio segundo.
- **Por edades** (`crates/js/src/gc.rs`). En mitad de un guion solo se mira lo nuevo, que son unos milisegundos. Lo reciente, que es lo que muere al cambiar de sitio sin volver a cargar la página,
  y de vez en cuando todo, esperan a que no haya nada que hacer enseguida ni la persona esté haciendo nada (`crates/web/src/frames/upkeep.rs`).
- **Se puede dejar a medias.** Buscar no cambia ningún objeto: cada pocos se pregunta si la persona ha vuelto y, si es así, se deja y se reintenta cuando pare.
- **Cada montón lleva su cuenta** (`crates/js/src/tally.rs`), con lo que ha crecido él. Lo que se crea al cargar se da por bueno sin mirarlo.

**Un objeto de JavaScript cabe en 160 octetos** (`crates/js/src/object`). Las propiedades con índice van en el mismo sitio que los datos propios de las demás clases (`Kind`): un objeto corriente o un array no tiene
datos, y una función, un nodo o un `Map` casi nunca tienen índices. Si alguno de estos llega a tener uno, va aparte, con lo que casi ningún objeto necesita (`Rare`). Una prueba fija la medida.

**Lo que se recuerda de un prototipo vale mientras no cambien los suyos** (`crates/js/src/object/lineage.rs`). Cada sitio del programa se apunta dónde encontró una propiedad con cada forma. Si estaba en un prototipo, hace
falta además que no haya cambiado ninguno de los del camino: cada uno apunta la época de su último cambio, o del de aquellos de los que hereda, y basta con preguntar al primero. Solo avisan de sus cambios los que tienen alguna caché
que depende de ellos, así que definir una clase, que es cambiar cuarenta veces un prototipo que nadie ha usado, no cuesta nada ni estropea lo de los demás.

**Lo que una web quita de la página se suelta.** El mundo recuerda el objeto de cada nodo, para dar siempre el mismo, pero recordarlo no es usarlo. Un árbol suelto vive o muere entero, porque desde uno
de sus nodos se llega a todos: vive si alguien tiene el objeto de alguno, si algo vivo guarda el número de alguno, o si está a medias, como una imagen que aún no ha llegado (`crates/web/src/js/loose.rs`).
Solo se sueltan con la pila vacía. Así una función de Rust puede tener números de nodos en sus variables, y solo hay que pensar en lo que se guarda para después: eso guarda el objeto (`held.rs`), o
cuenta con que el nodo ya no exista. `crates/web/tests/soltar.rs` comprueba que se suelta todo lo que debe, y `tests/programas/sueltos`, con las respuestas de Chromium, que no se pierde nada que la
página pueda volver a usar: se pasa limpiando a cada paso.

**El vídeo no pasa por el procesador.** `media` parte el archivo en muestras y el chip las descodifica. Cada `<video>` tiene su hilo
(`crates/web/src/player`), con el sonido como reloj. En la lista de dibujo el fotograma es un `Film`, y `DisplayList::float` lo deja fuera: la página
se dibuja con un hueco y `Window::show` pone la imagen en una capa del sistema por debajo. Un fotograma nuevo no obliga a dibujar nada, salvo lo que
haya encima con `backdrop-filter`. Los que se mezclan, se giran o se tapan entre ellos se dibujan como una imagen más. Dibujarlos todos costaba entre 15 y 25 veces más.

**Y tampoco por la página.** Al dibujar, la pestaña se apunta en el `Screen` de cada vídeo que ha dejado fuera, y desde entonces su hilo avisa derecho a la ventana,
que coge de ahí la última imagen. Un guion que tiene la página ocupada tres segundos ya no congela el vídeo. La página solo se entera de las imágenes que le hacen
falta: si cambian de medidas, si lleva los controles encima o si tiene que pintarlas ella.

**El código que nadie usa no ocupa sitio.** Una web trae megas de JavaScript y llama a una pequeña parte. Cada función se analiza al leer el programa y se
compila la primera vez que se llama; si en dos segundos nadie la ha llamado, se suelta su árbol y se guarda solo dónde está escrita. Si hace falta más
tarde, se vuelve a leer de ahí. Las pruebas ejecutan todos los programas también así, con cada función leída dos veces.

**El intérprete manda, y el código máquina lo imita.** Lo que se usa mucho (`WARM`, en `crates/js/src/vm/native`) se traduce a ARM64 mientras se ejecuta, por
trozos y mirando los valores que hay en ese momento. Cada comprobación que falla sale a un sitio que se traduce solo si se llega a él, y lo raro lo hace la
misma función de Rust que usa el intérprete. Las dos formas comparten registros, marcos y cuentas de referencias, así que se puede pasar de una a otra en
cualquier instrucción. `FARO_NATIVE=0` lo traduce todo desde el principio y `FARO_NATIVE=4294967295`, nada: las pruebas pasan de las dos maneras. Todo el
`unsafe` está en esa carpeta y en la crate `native`.

**De lo que escribe un guion se recuerda lo que significa, y nunca de qué elemento era.** Los últimos selectores (`World::selectors`) y los últimos atributos `style` (`core/inline.rs`) se buscan por su texto, así que da igual por
dónde haya cambiado un atributo: no hay nada que invalidar, ningún nodo se queda sujeto y los dos tienen un tope. De lo que se escribe en `style` solo se guarda el bloque si al volver a leer ese texto saldría el mismo
(`css_text_and_back`).

**Un guion compartido no recuerda nada de un solo mundo.** El código compilado de un guion sirve para varios documentos. Lo que se guarda en él (formas de
los literales, puestos de las variables, traducciones) lleva el número del mundo (`Realm::id`), nunca su dirección, que otro mundo puede volver a ocupar.

**Un hilo para la página, varios para lo demás.** DOM, estilos, maquetación y JavaScript viven en un hilo. La red va en hilos
aparte y contesta por canales. Dibujar va en otro, y si hay bastante se reparte. El rasterizado se reparte por baldosas con hilos de `std::thread::scope`, así que la lista de
dibujo solo contiene datos `Send + Sync` (imágenes y fuentes en `Arc`).

**A un guion, la respuesta le llega según llega.** Quien contesta a una petición lo hace por un `Reply`: el principio, los trozos y el final. Las hojas de estilo, las
imágenes y los guiones lo reciben junto cuando está entero; `fetch` y `XMLHttpRequest`, cada parte en cuanto la hay. En JavaScript el contenido se reparte en ramas, una
por copia (`clone`), y cuando ninguna quiere más se corta la descarga. Si la página está ocupada, lo que se acumula se le da de una vez. Lo que ve una página en cada
paso está copiado de Chromium. Está en `crates/web/src/network.rs` y en `prelude/network.js`.

**Un montón de JavaScript por origen, un mundo por documento.** Cada `<iframe>` tiene su documento y su ámbito global (`Realm`).
Los del mismo origen comparten `Context`, de modo que `contentDocument` es el documento de verdad; los de orígenes distintos están
en montones separados y solo se cruzan mensajes ya copiados. Así, un fallo en una comprobación no da acceso a nada: no hay ningún
objeto al que llegar. Un objeto del anfitrión recuerda su mundo (`Object::home`) y se atiende en él, llame quien llame. Está en
`crates/web/src/frames`.

**El mundo de un marco se copia, no se vuelve a preparar.** Prepararlo es ejecutar toda la parte del navegador escrita en JavaScript, y sale siempre igual. Con el
segundo marco de un origen se guarda uno que nadie ha tocado, y los siguientes se duplican de él sin ejecutar nada (`Context::fork_realm`): se copian los objetos, los
ámbitos y las formas, y se comparte lo que no cambia, que son los programas, los textos y los símbolos. Lo que depende de en qué documento se está va en `faro.start`,
que se hace al preparar y otra vez en cada copia: si algo de `prelude` pregunta por la dirección, el marco o la hora fuera de ahí, todas las copias dirían lo del
primero. Si aparece algo que no se sabe copiar, se prepara como siempre. Está en `crates/js/src/fork.rs` y `crates/web/src/frames/model.rs`.

**Cada cosa del navegador está donde la busca una web.** Hay guiones que, antes de funcionar, miran en qué prototipo está una propiedad, si tiene `get` y si se queja al llamarla con otro objeto. Así que los
datos de un objeto van dentro, donde la página no los ve (`js/secret.rs`), y se leen con propiedades de su clase: se hacen con `faro.closed`, `faro.fields`, `faro.slots` y `faro.dataClass`, que están en
`prelude/base.js`. Las listas que solo se pueden leer, como `FileList` o `CSSRuleList`, son objetos propios (`js/listing.rs`) y no arrays.

**A un elemento se llega también por su nombre, y lo que no es un nombre tiene que seguir siendo rápido** (`js/named.rs`). Desde `window` se busca al final, cuando nadie más tiene esa propiedad. En `document`, que
tapa con ellos lo suyo, cada nombre es una propiedad de verdad que se pone y se quita con sus elementos. A un formulario se le pregunta (`NamedAccess::knows`), y lo que no es un campo suyo se recuerda como en un
objeto corriente hasta que pueda serlo: cuando cambia la página se avisa solo a los formularios de los que se recordaba algo. Quién se llama cómo lo dice el índice del documento (`dom/src/ids.rs`), sin recorrerlo.

**Un `Worker` es otra pestaña sin nada que ver.** Tiene su hilo, su `Context` y un documento vacío que no se enseña, y reutiliza todo
lo demás: `fetch`, temporizadores, puertos. Con quien lo creó solo comparte buzones acotados (`mailbox.rs`) por los que pasan copias;
la página nunca espera por él. Está en `crates/web/src/workers.rs`.

**Lo que guardan las páginas es un diario por base de datos.** `indexedDB` y `caches` van sobre un almacén común a todas las pestañas
(`Vault`, en `crates/web/src/database`), partido por origen y por el sitio que lo rodea. Las claves están en memoria y los valores en un
archivo al que solo se le añade: cada transacción se escribe entera y acaba en una marca, así que un corte se lleva como mucho las
últimas, nunca media. No se espera al disco en cada una salvo que la página pida `durability: 'strict'`. Todo tiene cupo, y las reglas de
la norma (turnos, sucesos, vuelta atrás) se comprueban contra Chromium.

**Lo parecido se calcula una vez.** En una página grande casi todos los elementos se parecen a otro: en la búsqueda de YouTube se pedían las
reglas de 422.000 elementos y solo había 1.780 respuestas distintas. Bajando por el árbol, cada elemento recibe un número que resume todo lo
que los selectores pueden preguntar de él y de lo que lo rodea (`Lineage`), como el estado de un autómata que se construye según hace falta.
Mismo número, mismas reglas; y con las mismas reglas y la misma herencia, el mismo estilo, compartido y no copiado. Los niveles de los que
ningún selector habla no cambian el número. Está en `crates/css/src/cascade/sharing.rs`. Lo que depende de los hermanos, de un atributo leído
con `attr()` o de un contenedor se queda fuera. En las compilaciones de prueba cada estilo compartido se calcula también por el camino largo.
Los pseudoelementos que solo pueden tener algunos, como el telón de un diálogo, se calculan solo en ellos, aunque sus reglas valgan para cualquiera.
Lo que un elemento toma de los que lo contienen sin que nadie lo escriba en él se apunta donde cambia, y no se sube a buscarlo desde cada uno: el idioma, si se puede escribir en él (`contenteditable`) y en qué
ámbitos de `@scope` está. Las raíces de un ámbito en las que está un elemento son las de su padre y, si acaso, él (`crates/css/src/selectors/scope.rs`). Y un selector que cuenta hermanos
(`:nth-child(… of …)`) solo obliga a mirar a los de la misma familia (`Effect::family`).

**Mil componentes con las mismas hojas son un juego de reglas.** Las webs hechas con componentes le ponen a cada uno su raíz de sombra y en todas repiten las mismas hojas. Una hoja escrita igual se lee una
vez (`crates/web/src/sheets/library.rs`) y se copia si la web cambia una desde JavaScript; una misma lista de hojas se prepara una vez (`RuleSet`) y la llevan todas las raíces que la tienen. Como la clave es
qué hojas son y en qué versión, cambiar una da otra lista en todas las que la usan y en ninguna más. Solo va aparte lo que depende de dónde esté el `<style>`, que es un `@scope` sin raíz dicha. «¿A quién afecta
este cambio?» se pregunta una vez por lista (`crates/style/src/scopes.rs`), y cambiar las de una raíz recalcula su anfitrión y lo que cuelga de él al dibujarse, que es hasta donde llegan: `:host`, lo que
entra por los huecos y las piezas de los componentes de dentro. La página entera, solo si con eso cambian las fuentes que ofrece. Si una lista la usan muchas raíces para las reglas que tiene, los elementos de
todas comparten estilos igual que los del documento, cada uno con los de su árbol: al pasar del anfitrión a su sombra se empieza de nuevo, y al entrar por un hueco se sigue por donde iba. Lo que viene de otro
árbol (`::slotted`, `::part`, `:host`) se busca siempre. Las reglas se preparan cuando alguien pide un estilo: una web que mete doscientos `<style>` y mira lo que hay en cada uno no las rehace doscientas veces.

**Lo que se vigila se mide cuando puede haber cambiado.** Una web pide que la avisen de lo que entra en pantalla (`IntersectionObserver`) o cambia de tamaño (`ResizeObserver`), y hay que contestar en cada
imagen. Tres cuentas dicen qué ha pasado desde la última vez: cuántas veces se ha recolocado, cuántas ha podido moverse algo sin que nadie desplazara nada y cuántas ha podido moverse, a secas. Sin
recolocar no hay tamaños nuevos. Y si solo se ha desplazado una caja con barra, lo que lleva dentro se ha movido lo mismo que ella: cada cosa vigilada tiene apuntado desde qué punto del recorrido hasta cuál
contesta lo mismo, y solo se miden las que se salen (`crates/web/src/js/sights.rs`). En las compilaciones de prueba se mide también lo que se salta, y tiene que dar lo mismo.

**Recolocar es repetir un interrogatorio.** Lo de fuera de un bloque solo sabe de lo de dentro por lo que pregunta: cuánto mides con este ancho,
dónde está tu línea base. El motor apunta las preguntas y las respuestas. Si cambia algo dentro, se rehace solo ese bloque y se le vuelve a
preguntar lo mismo: si contesta igual, el resto de la página saldría igual y no se toca. Si no, se repiten las cuentas de los que lo contienen, y en
ellas sus hermanos valen lo que valían. Está en `crates/layout/src/again.rs`, con la lista de lo que mira dentro sin preguntar y por eso se queda
fuera. En las compilaciones de prueba cada recolocación se compara con hacerla entera.

**Colocar bloques es sumar letras.** Dos márgenes que se tocan no se suman: se queda el mayor. Por eso parece que la posición de cada bloque depende de
todos los anteriores. Pero de uno ya colocado solo hacen falta tres medidas: el margen con el que empieza, su alto y el margen con el que acaba. Eso es su
`Letter` (`crates/layout/src/block.rs`), y poner una detrás de otra es una operación:

```text
(a, alto₁, b) · (c, alto₂, d) = (a, alto₁ + mayor(b, c) + alto₂, d)
```

Da igual en qué orden se junten, y como son números enteros no hay redondeos: un bloque lleno de bloques es otra letra. Los márgenes negativos y los
bloques vacíos siguen la misma regla con algún caso más. Al llegar un mensaje a una lista de mil se coloca ese mensaje y se suman las mil letras, sin mirar
dentro de ninguno. No vale donde hay flotantes, que se meten entre los bloques sin preguntar.

**El texto de un bloque es una sola tira, aunque lo formen varios elementos** (`crates/layout/src/inline/paragraph.rs`). Las letras de elementos seguidos se componen juntas si llevan la
misma fuente y nada las separa, y después se reparte lo que mide cada una: así el punto que sigue a un enlace se le acerca como a cualquier palabra. Al mirar si algo cabe en una línea se
perdona un paso, que es 1/64 de píxel, como en Chromium, y lo dice una sola función (`breaker::limit`): si quien reparte las líneas y quien las coloca no perdonan lo mismo, una que
llene justo el hueco se queda sin sitio y lo que falta del párrafo no se ve. En los bloques, las cajas flexibles y las rejillas no se perdona ninguno.

**Solo se escribe lo que se va a ver.** La lista de dibujo se rehace en cada fotograma, así que lo que cae lejos de la ventana se salta
(`crates/paint/src/painter/sight.rs`), con margen para sombras, contornos y letras que se salen de su línea. De cada caja se sabe hasta dónde llega lo que
lleva dentro, y con eso se salta una rama entera sin recorrerla. Dentro de un filtro se escribe todo, porque un filtro puede traer a la vista algo de
fuera.

**Lo que solo se ha movido se copia.** Al desplazar una página, al llegar un mensaje o al abrirse un apartado, casi todo lo que hay que dibujar está ya en el
lienzo, unas filas más arriba o más abajo. Se emparejan los elementos de la lista de dibujo de antes y los de la nueva, y cada pareja vota cuánto se ha
movido, con más peso cuanto más ocupa. La zona que gana se copia a su sitio nuevo (`Surface::slide`) y se dibuja solo lo que asoma y lo que no se ha movido
con lo demás, como una cabecera fija. Da igual quién lo haya movido: no hay que saber si ha sido la rueda o un guion. Está en `crates/paint/src/motion.rs`.
Solo se mueven filas enteras, así que la página va siempre en píxeles enteros de la pantalla, y eso es también lo que ven los guiones: lo que una web mueve al compás de `scrollY` no baila respecto a lo
demás. Un trackpad avanza menos de uno por vez; lo que lleve de más se guarda aparte (`ScrollOffsets::exact`), y a la web no se la avisa hasta que cambia de píxel. Hasta dónde se puede llegar
(`LayoutTree::scroll_range`) y lo que pide un guion también son enteros: así, en el final, `scrollTop` más `clientHeight` dan `scrollHeight`, que es en lo que se fijan las páginas que cargan más al acabarse
una lista.

**Desplazarse no espera a la página.** La página no escribe solo lo que se ve: escribe un `Roll`, con margen de más por arriba y por abajo, en el que cada cosa
va en las coordenadas de lo que la mueve. Al desplazar algo no cambia ninguna orden, solo cómo se pasa de unas coordenadas a otras (`Roll::through`, unas
centésimas de milisegundo), y eso lo hace otro hilo. Mientras quede margen, moverse no es cambiar y la página no tiene que escribir nada (`Page::needs_roll`).

- **Lo pegado también se mueve solo.** De una caja `sticky` se guarda lo justo para saber dónde queda sin tener el árbol (`faro_layout::Peg`). Lo que lleva dentro se
  ajusta a los píxeles según dónde haya quedado, así que al pegarse puede bailar un píxel hasta que la página lo vuelve a escribir: el rollo lo dice
  (`Roll::is_exact`).
- **Lo que se anima, si solo son transformaciones u opacidad, también.** El rollo no lleva una lista de posturas, sino con qué se calculan (`Motion`): son las mismas
  cuentas que hace la página, así que sale lo mismo píxel a píxel a cualquier hora, y ocupa igual dure lo que dure. Se pide con `Roll::at` antes de `through`. Hay un tope
  de 1.024 por rollo. De paso se guarda por dónde pasa cada cosa (`Sweep`), para saber si está a la vista (`Roll::next_move`) y para que nadie se dibuje en un orden que
  solo valga a una hora. Lo que se anima tiene su capa desde que espera hasta que acaba, valga lo que valga en ese instante (`faro_css::Stirring`): así se puede separar de lo demás también cuando
  parte del reposo, como una tarjeta que late desde opacidad 1.
- **Lo que no solo se traslada, se pregunta.** Con columnas o perspectiva por medio, la caja con barra no es libre (`Scroller::is_free`) y la mueve la página.
- **Hay dos caminos para la rueda y tienen que decir lo mismo:** el de la ventana, con lo que lleva el rollo, y el de la página, con el árbol. Las reglas son las que se han
  medido en Chrome, y `crates/web/tests/rueda.rs` pasa cada caso por los dos.
- **Un gesto es de quien empieza** (`Claim`, en `crates/web/src/frames/wheel.rs`). Cada paso lleva el número del suyo: los oye todos el mismo elemento y mueven todos la misma caja,
  esté en la página o en un marco, mientras siga ahí.
- **Quién mueve algo decide cuándo se ha acabado** (`crates/web/src/js/scrolls.rs`). Lo de un guion acaba en el mismo fotograma; lo de la persona, cuando lo suelta. De los dedos y
  las teclas se sabe; una rueda de muescas no lo dice, y se espera medio segundo.

Está en `crates/paint/src/{roll,sheet,builder}.rs` y `crates/web/src/core/{roll,slope}.rs`.

**Entre tarea y tarea se mira si toca dibujar.** Una web deja a veces cientos de tareas cortas pendientes: respuestas de la red, temporizadores, guiones que se van
llamando. Hechas todas de una vez, no se ve nada hasta que acaba la última. La página trabaja por turnos (`Shift`, en `crates/web/src/frames/shift.rs`): cuando llega la hora
del fotograma deja lo que falte, dibuja y sigue por donde iba.

- **Dibujar no se come el tiempo de trabajar.** Entre un dibujo y el siguiente trabaja, como poco, cuatro veces lo que cuesta dibujar.
- **Nadie espera siempre.** De cada clase de cosa pendiente se hace al menos una en cada turno, y si no da tiempo a todos los marcos, el siguiente turno empieza por el que se quedó
  sin el suyo.
- **Una pestaña que no se ve lo hace todo de una vez:** se la atiende de tarde en tarde, y a trozos tardaría mucho más en cargar.
- **Una sola tarea larga no se puede partir.** Para eso están desplazarse y las animaciones, que no esperan a la página.

**Lo que se está mirando no se mueve cuando cambia lo de arriba** (CSS Scroll Anchoring 1). Antes de recolocar se elige en cada caja con barra desplazada algo de lo que se ve, su
ancla, y después se desplaza la caja lo que ella se haya movido (`crates/web/src/core/anchor.rs`; elegirla, en `crates/layout/src/query/anchor.rs`). La posición nueva y el
dibujo nuevo llegan juntos a la ventana, así que no se ve ningún paso intermedio. Está hecho como en Chromium también en lo que la norma deja abierto: a qué se renuncia, cuándo
se olvida un ancla y cuándo se cuenta con `scroll`. Hay una diferencia: con una caja con barra dentro de otra, Chromium las ajusta en el orden en que están en su memoria, que cambia
de una vez a otra, y a veces se pasa; Faro va siempre de dentro afuera. Si no hay nada desplazado, no se busca nada.

**Lo que se ancla a otra cosa se coloca al final** (CSS Anchor Positioning 1, `crates/layout/src/anchored.rs`). Un menú dice a qué botón se ancla, y dónde está el botón no se sabe
hasta que está todo puesto: la maquetación deja esas cajas para una última pasada, que solo existe si hay alguna. Lo que hay que saber de cada una se guarda aparte, así que a las demás
cajas no les cuesta memoria. Al recolocar una parte de la página se vuelven a colocar todas las ancladas, que son pocas.

Lo que mueve al ancla sin recolocar nada, como desplazar la caja en la que está, se nota al preparar el siguiente fotograma (`crates/web/src/core/moored.rs`): ahí se colocan otra vez, se
apunta qué alternativa de `position-try-fallbacks` ha valido y se decide si se esconden. La ventana no espera a eso. En el rollo, lo anclado va en unas coordenadas que se mueven con todo lo que
mueve a su ancla y a la caja no, y cuando la página se entera lo deja donde ya estaba. Si entre el ancla y la caja hay algo girado o agrandado, o la caja va en columnas o en perspectiva, no
basta con trasladarla: entonces la página vuelve a dibujar en cada movimiento.

**Lo inclinado se dibuja de frente y luego se inclina.** El lienzo solo sabe de transformaciones en las que las paralelas siguen siéndolo. Lo que va en perspectiva se ve por
una lente (`Lens`, en `crates/paint/src/list.rs`): lo que lleva dentro se escribe en sus propias coordenadas, se dibuja aparte en una lámina y se pone deformado, averiguando de cada
píxel de qué sitio de la lámina viene (`crates/gfx/src/projection.rs`). La lámina se prepara una vez, antes de repartir las franjas, y si lo de dentro no cambia vale para el
siguiente dibujo: a una tarjeta que gira solo hay que volver a ponerla. Lo que queda detrás de quien mira se corta antes de hacer las cuentas.

- **Con `preserve-3d` no manda el orden del documento,** sino la profundidad (`crates/paint/src/depth.rs`). Cada plano separa lo que tiene delante de lo que tiene detrás, y parte en
  dos lo que lo atraviesa. Con más de 400 planos, o más de 2.000 trozos, se ordenan por la profundidad de su centro y no se parten.
- **Se pulsa lo que se ve delante:** la búsqueda bajo el ratón baja por las mismas matrices (`crates/layout/src/query/descent.rs`), y `crates/paint/tests/profundidad.rs` comprueba
  punto por punto que coincide con lo dibujado.
- **Si no converge, no hay lente.** Una página sin perspectiva no nota nada de esto.

**Los anuncios se paran antes de pedirlos.** `faro-http` no sabe qué es un anuncio: se le da un portero (`Gate`, en `crates/http/src/gate.rs`) y le pregunta por cada petición, antes
de ponerla en la cola y otra vez en cada redirección. La que no pasa ni sale ni gasta un hilo. Quien contesta es `crates/filter`, con una lista propia de tres clases: anuncios,
medidores, que siguen a una persona de una web a otra, y rutas de empresas que hacen más cosas.

- **Solo lo de otros.** Lo que pide una página a su propio sitio pasa siempre, y abrir una página, también. Los avisos de consentimiento no se tocan: sin ellos muchas webs no siguen.
- **La lista no cuesta nada.** Es texto ordenado dentro del programa y se busca por mitades en él: no se lee al arrancar ni se copia a la memoria.
- **Cinco guiones tienen un suplente** (`crates/filter/src/substitutes`) que hace lo que el de verdad cuando no hay ningún anuncio que poner. Sin ellos hay webs que se quedan esperando.
- **La página ve un fallo de la red,** el mismo que vería en otro navegador con bloqueador: `error` en un guion, `Failed to fetch`, 1006 en un WebSocket. Las imágenes y los marcos parados
  no ocupan sitio, y un `EventSource` no vuelve a intentarlo.

**El hueco de un anuncio se reconoce, no se busca en una lista** (`crates/web/src/core/hollows.rs`). Lo reserva cada web con sus propios nombres. Es un hueco lo que da una pista (una
palabra de anuncio, entera, en su `id`, sus clases, sus `data-*` o su `aria-label`) y no enseña nada más que un rótulo como «Publicidad». Se quita entero: el elemento más alto que
siga estando vacío, sin llegar a uno que tenga algo que ver ni llevarse por delante otro vacío que no hable de anuncios, porque puede ser el sitio de algo que aún no ha llegado.

- **Solo si falta algo.** Mientras a un documento no se le pare nada, no se mira ni un elemento. Después se miran los nuevos y los que cambian, como mucho dos veces por segundo.
- **La página no se entera por sus observadores.** Es un estado del elemento (`ElementState::COLLAPSED`) que lo deja sin caja al final de la cascada: no cambia ningún atributo ni hay
  pseudoclase que lo nombre. `getComputedStyle` sí dice `none`.
- **Si se llena, vuelve.**
- **Un rótulo solo no es un hueco.** Puede ser el que dice que lo de al lado es de pago, y ese tiene que verse siempre, o un enlace del pie. Hace falta el sitio del anuncio: un elemento
  vacío con su pista, o que sobre sitio alrededor del rótulo. Y un rótulo es lo que no dice nada más: «Crear anuncio» no lo es.
- **Donde los anuncios son lo que se viene a ver no se quita ninguno.** En una web de segunda mano todo se llama `ad`, y lo que está vacío es que aún no ha llegado. Se sabe porque hay más
  con algo que enseñar que huecos. Tampoco se quita nada mientras la página entera está en blanco. Un nombre como `with-ad` o `no-ads` dice que el anuncio es otro, y no cuenta.
- **Una medida sola no basta.** `card-300x250` puede ser una tarjeta que se llena al acercarse, y escondida no se llenaría nunca: hace falta también una palabra, como `banner`.

**El tiempo y la red entran por parámetro.** Los protocolos son máquinas de estados sin sockets, y las animaciones reciben el
instante. Todo se puede probar sin esperar y sin conexión.

**La entrada es hostil.** HTML, CSS, JavaScript, imágenes, fuentes, certificados y respuestas HTTP vienen de cualquiera. Ningún
analizador puede entrar en pánico, colgarse ni reservar memoria sin límite, le llegue lo que le llegue:
- Las longitudes que declara un archivo se comprueban contra los datos que hay antes de reservar nada.
- La recursión tiene tope: el árbol HTML se aplana a partir de 512 niveles, como en Blink. La página se ejecuta en un hilo con
  256 MB de pila, de modo que recorrer el DOM de forma recursiva es seguro.
- Las sumas y productos con números ajenos usan aritmética comprobada o saturada.

**Se sigue la norma, no la intuición.** HTML, CSS, ECMAScript, Unicode y las RFC dicen qué hacer en los casos raros. El código cita
la sección cuando el porqué no es evidente. Cuando los navegadores se apartan de la norma, mandan los navegadores.

## Convenciones

- **Idioma:** identificadores en inglés; documentación, comentarios, mensajes de error y nombres de pruebas en español. Los
  mensajes que JavaScript puede leer (`TypeError: x is not a function`) van en inglés, con el texto de V8 si es razonable.
- **Comentarios:** explican por qué, no qué. Nada de comentarios que repitan el código ni que cuenten la historia del cambio.
- **API:** todo lo público lleva documentación. El `//!` de `lib.rs` presenta la crate, muestra un ejemplo que compila y dice qué
  no soporta. Lo que no se usa fuera es `pub(crate)`.
- **Errores:** tipos propios con `Display` y `std::error::Error`. Nada de `unwrap()` en código que toque entrada externa;
  `expect("por qué no puede pasar")` solo para invariantes de verdad.
- **`unsafe`:** prohibido en todas las crates menos `window` y `codec`, que hablan con macOS, y `native` y `js/src/vm/native`, que escriben y
  ejecutan código máquina. Cada bloque dice en un `// SAFETY:` por qué es correcto.
- **Tamaño:** módulos de 200 a 900 líneas. Si uno crece más, casi siempre son dos.
- **Tablas generadas:** las escribe un guion de `herramientas/` a partir de datos locales (Python, Perl, Node), y el archivo dice
  cuál. Nada se descarga.
- **Calidad:** `cargo fmt`, `cargo clippy --all-targets` y `cargo doc` sin un solo aviso.

## Pruebas

Cada pieza se compara con algo que **no comparte código con ella**. Que un programa coincida consigo mismo no demuestra nada.

| Qué | Contra qué |
|---|---|
| HTML, estilos calculados, geometría, canvas | Chromium, con `herramientas/oraculo.mjs` |
| JavaScript y expresiones regulares | Node: `node archivo.js` |
| Compresión, criptografía, URL, HTTP | `zlib`, `crypto`, `URL` y los servidores de Node y Python; `openssl` |
| Imágenes | `sips` y `ffmpeg` de macOS |
| Unicode | `Intl.Segmenter` y `\p{…}` de Node, `unicodedata` de Python |
| Todo lo que analiza entrada ajena | Entradas aleatorias y truncadas: ni pánicos ni cuelgues |

- Los datos de referencia se generan una vez y **se guardan en el repositorio** (`crates/<x>/tests/datos/`), con el guion que los
  genera. `cargo test` no necesita Node, ni Chromium, ni red.
- Las pruebas de propiedades usan `faro_base::rng::check`, que dice la semilla que falla. `faro-base` puede ser dependencia de
  desarrollo de cualquier crate.
- Una prueba dice **qué** debe cumplirse y, si falla, enseña la entrada, lo esperado y lo obtenido.
- La suite de una crate tarda menos de 20 segundos. Lo que necesite más va a un ejemplo o a un binario aparte.
- Una diferencia conocida con el oráculo se anota en una lista explícita con su motivo. Nunca se borra el caso ni se ajusta lo
  esperado para que pase.

Los bancos de casos comunes (maquetación, pintado, SVG, la página y JavaScript), su formato y cómo se regeneran están en
[PRUEBAS.md](PRUEBAS.md).

## Contratos entre crates

La API exacta está en el código. Esto es lo que cada crate promete a las que dependen de ella.

### `js-syntax` → `js`
`ast.rs` es fijo. `parse_script(fuente, opciones)` y `parse_module(fuente)` devuelven un `Program` o un `SyntaxError` con mensaje,
línea y columna. Las opciones cubren `eval` (directo, estricto, dentro de una función, con `super` o `new.target` permitidos).

### `js` → `web`
`Context` es un ámbito global con su montículo, su cola de microtareas y su biblioteca estándar. `Value` se clona sin coste y se puede
guardar en cualquier estructura de Rust. Para el anfitrión: evaluar guiones y módulos, llamar y construir, leer y definir
propiedades, crear funciones nativas (`fn(&mut Context, this, args) -> Result<Value, Value>` y cierres), crear clases nativas con
prototipo y datos propios de Rust dentro del objeto, objetos exóticos (acceso por índice y por nombre), un hueco para el estado
del anfitrión, un cargador de módulos y un interruptor para cortar guiones que no terminan.

### `dom` → `html`, `style`, `layout`, `web`
`Document` es la arena. `NodeId` es `Copy`. Recorrer es barato (padre, hermanos y primer hijo son campos). Mutar pasa siempre por
métodos que mantienen índices y anotan qué ha cambiado, para invalidar estilos y avisar a `MutationObserver`. De un atributo `style` que
escribe un guion guarda también lo ya entendido (`Document::set_style`), sin saber qué es: `style` lo recoge tal cual, con todas sus cifras y sin leer el texto otra vez,
y se olvida en cuanto el texto es otro.

### `css` → `style`, `layout`, `paint`, `svg`, `web`
`ComputedStyle` tiene un campo con tipo por cada propiedad que alguien usa: los porcentajes y `calc()` siguen ahí, pero `em`, `rem`,
`vw` y las variables ya no. Los selectores se comparan con cualquier cosa que implemente su trait `Element`, y por eso `css` no
conoce el DOM. Toda propiedad se puede serializar como lo hace `getComputedStyle`.

### `unicode` → `layout`
Los nombres y las firmas son fijos: `layout` ya está escrito con ellos. Las posiciones son bytes del texto.

```rust
/// Dónde se puede cortar la línea, en orden. `options` dice qué variantes de CSS valen en cada tramo; fuera de ellos, las normales.
pub fn line_breaks(text: &str, options: &[(Range<usize>, LineBreakOptions)]) -> Vec<LineBreak>;
pub struct LineBreak { pub at: usize, pub mandatory: bool }
pub struct LineBreakOptions { pub word_break: WordBreak, pub strictness: Strictness }  // Default, Copy
pub enum WordBreak { Normal, BreakAll, KeepAll }          // `word-break`
pub enum Strictness { Loose, Normal, Strict, Anywhere }   // `line-break`

/// Un nivel por byte. Cada `\n` acaba un párrafo; con `Auto`, cada uno elige su sentido.
pub fn bidi_levels(text: &str, base: BaseDirection) -> Vec<u8>;
pub enum BaseDirection { LeftToRight, RightToLeft, Auto }
/// En qué orden se ven, de izquierda a derecha, unos tramos con estos niveles (regla L2).
pub fn visual_order(levels: &[u8]) -> Vec<usize>;

/// Final del grafema que empieza en `at`, y principio del que acaba en `at`.
pub fn next_grapheme(text: &str, at: usize) -> usize;
pub fn previous_grapheme(text: &str, at: usize) -> usize;
```

### `font` → `layout`, `paint`, `svg`, `web`
`FontContext` conoce las fuentes del sistema y las de `@font-face`. `Font` da métricas, contornos como `Path` y, si las tiene, imágenes
de color para los emoji. Es `Send + Sync`. Los nombres de aquí abajo también son fijos.

```rust
/// Lo que CSS pide para un texto. Es la clave de las cachés: barata de clonar y de comparar.
pub struct FontRequest {
    pub families: Arc<[Family]>,               // enum Family { Named(Arc<str>), Generic(GenericFamily) }
    pub size: f32,                             // píxeles por em
    pub weight: f32,                           // de 1 a 1000
    pub stretch: f32,                          // en tanto por ciento: 100 es la normal
    pub slope: Slope,                          // enum Slope { Normal, Italic, Oblique(f32 en grados) }
    pub features: Arc<[Feature]>,              // `font-feature-settings` y lo que resulte de `font-variant-*`
    pub variations: Arc<[(Tag, f32)]>,         // `font-variation-settings`
    pub caps: Caps,                            // enum Caps { Normal, Small, AllSmall, Petite, AllPetite, Unicase, Titling }
    pub language: Option<Arc<str>>,
    pub synthesis: Synthesis,                  // struct Synthesis { weight: bool, style: bool, small_caps: bool }
}
pub enum GenericFamily { Serif, SansSerif, Monospace, Cursive, Fantasy, SystemUi, Math }
impl FontContext {
    /// Las fuentes del equipo, que se leen a medida que hacen falta.
    pub fn system() -> FontContext;
    /// Sin ninguna, para pruebas que no dependan del equipo: solo están las que se añadan como si fueran de `@font-face`.
    pub fn empty() -> FontContext;
    /// La primera fuente disponible de la lista: la que da la altura de la línea y las unidades `ex` y `ch`.
    pub fn primary(&self, request: &FontRequest) -> Arc<Font>;
    /// Compone `text[range]`, que va todo en un sentido. El resto de `text` es contexto. Divide por escritura y busca otra fuente
    /// para lo que le falte a la primera. Los tramos y sus glifos van de izquierda a derecha.
    pub fn shape(&self, request: &FontRequest, text: &str, range: Range<usize>, direction: Direction) -> Vec<ShapedRun>;
}
pub struct ShapedRun { pub font: Arc<Font>, pub glyphs: Vec<Glyph> }
impl Font { pub fn metrics(&self) -> &FontMetrics }
/// En píxeles y hacia arriba, redondeadas donde lo hace Chromium.
pub struct FontMetrics {
    pub ascent: f32, pub descent: f32, pub line_gap: f32,
    pub x_height: f32, pub cap_height: f32, pub average_width: f32,
    pub zero_width: f32, pub ideograph_width: f32,        // avance de `0` y de `水`: las unidades `ch` e `ic`
    pub underline_position: f32, pub underline_thickness: f32,
    pub strikeout_position: f32, pub strikeout_thickness: f32,
}
```

Lo que hace Chromium en macOS y la maquetación da por hecho (está comprobado con él y lo prueban las páginas de `crates/layout/tests/paginas`):

- `ascent`, `descent` y `line_gap` se redondean cada uno por su lado; la altura de línea `normal` es su suma.
- A Times, Helvetica y Courier se les suma `floor((ascent + descent) · 0,15 + 0,5)` al `ascent`, ya redondeado: así las trata WebKit desde que se
  medían con las fuentes de Windows.
- `x_height` es la altura del dibujo de la `x`, no el campo `sxHeight` de la fuente.
- El tamaño se trunca a centésimas de píxel antes de medir nada. Los avances no se redondean.

Si `caps` no es `Normal` y la fuente no tiene esas versalitas, se fingen con mayúsculas más pequeñas, salvo que `synthesis` lo prohíba.
`Glyph::cluster` es siempre el byte de `text` en el que empieza su grupo de letras. `letter-spacing` y `word-spacing` los suma `layout`.

### `svg` → `web`
`compile` convierte un `<svg>` en un `Drawing`, que ya no depende del documento. Además de dibujarse, contesta qué pieza hay en un punto (`hit`) y dónde
está cada una (`bounds`): de ahí salen los clics sobre un mapa o un gráfico, `getBoundingClientRect`, `getBBox` y `getScreenCTM`. Para la maquetación un
`<svg>` es una sola caja, así que `web` (`src/core/drawings.rs`) junta las dos respuestas. `Figure` mide y recorre una figura suelta, aunque no esté en la
página. Los atributos vistos como objetos (`transform.baseVal`, `points`…) están escritos en JavaScript, en `src/js/prelude/svg.js`.

Un `<use>` puede copiar de otro archivo (`<use href="iconos.svg#lupa">`). El archivo es un `File`: otro documento con sus estilos, que recorre otro constructor y gasta del mismo tope. De ahí no sale
ningún número de nodo, porque hacia fuera todo es el `<use>`. Hacia dentro pasa lo que se hereda, y si nombra algo de la página, como `fill: url(#degradado)`, se vuelve a ella a buscarlo.
En `web`, `src/core/sprites.rs` los pide y los guarda, y `Sprite` (`src/vector.rs`) es cada uno ya leído. No se ejecuta nada suyo ni puede pedir nada. Sus reglas ven lo copiado suelto, sin lo que lo rodeaba,
así que de cada elemento usado se guarda una copia aparte si el archivo trae alguna hoja de estilos. Cada archivo sabe qué dibujos se hicieron sin él: al llegar se rehacen esos, sin recolocar nada.

### `gfx` → `paint`, `svg`, `web`
`Canvas` dibuja sobre una `Surface` con transformación, recorte, opacidad, mezcla y filtros. No sabe de texto: recibe trazados y
máscaras.

### `layout` → `paint`, `web`
Un árbol de cajas con su posición, su estilo y sus líneas de texto ya compuestas, y funciones para lo que pregunta JavaScript
(`getBoundingClientRect`, `offsetTop`) y el ratón (qué hay en este punto).

### `style` ↔ `web`: lo que se mueve
El motor de animaciones y transiciones está en `web` (`src/animation/`) y `style` no sabe de relojes: al recalcular un elemento pregunta
a un `Mover` qué hay que imponerle. Cada elemento guarda tres estilos, casi siempre el mismo: el que se ve, el de partida de los
fotogramas y el quieto, que es el que comparan las transiciones. El paso del tiempo (`note_time`) solo recalcula lo animado y a quien
herede algo distinto, y no empieza transiciones.

**Lo que mueve otro.** Al escribir un rollo para una ventana (`Options::moves_alone`), las animaciones que solo cambian `transform`, `translate`, `rotate`, `scale` u `opacity`
van en él (`src/animation/score.rs`), y la página deja de calcularlas: solo se despierta cuando toca un suceso, y vuelve a escribir si un guion las cambia
(`Animations::is_outdated`). Se quedan en la página las de un elemento que anima algo más, las que van en un marco, en un contexto 3D o con un filtro o un cristal por dentro o
por fuera, las que van hacia atrás y las de `<html>` o de dentro de un `<svg>`. También las que están justo en el valor de reposo, como opacidad 1, hasta el fotograma siguiente.

- **La hora entre fotogramas** (`src/core/shared.rs`). Lo que sabe la página de dónde están se queda atrás. La primera vez que una tarea pregunta, el reloj se adelanta al refresco
  siguiente, y de ahí no pasa mientras dure: es lo que hace Chromium. Así, una transición que da la vuelta a medias sale de donde se está viendo.
- `crates/web/tests/solas.rs` compara las dos maneras de dibujarlas, y los programas de `tests/programas` se pasan también con la ventana moviéndolas.

**Las imágenes** (`src/images.rs`). De cada una se guarda el archivo y lo que se sabe sin leerlo (`faro_image::foresee`): con eso basta para `load`, para `naturalWidth` y para
colocarla. Los píxeles son una caché. Se leen al ir a dibujarlos, y de los que no usa nadie se conservan 64 MB, los últimos usados. En una pestaña escondida, ninguno.

- **En otro hilo** (`Options::reads_apart`, `src/reading.rs`). Lo que falta no sale en ese dibujo, y al llegar se hace otro. Solo puede faltar lo que entra desplazándose, que
  da tiempo a leerlo con el margen del rollo, y lo que ya faltaba. Lo que aparece de golpe a la vista, lo pequeño y lo que pide un lienzo se leen en el momento.
- **Las que ya no nombra nadie** se olvidan enteras (`Core::forget_images`), menos los últimos 16 MB. Solo se mira cuando ha llegado bastante desde la última vez. Un
  elemento quitado que la página conserva sigue nombrando la suya. Si una propiedad nueva admite imágenes, hay que añadirla a `ComputedStyle::images`.
- **Las `blob:`** solo las pueden dar los guiones. La de un elemento se mira en la microtarea siguiente, y la de un estilo, al calcularlo: como en Chromium, si la página libera
  la dirección antes, no se ve (`src/core/pictures.rs`).
- `crates/web/tests/imagenes.rs` compara las dos maneras de leerlas, y `crates/image/tests/anticipar.rs` comprueba que lo que se promete sin leerlas se cumple.

### `faro`: el programa
Cada pestaña es un hilo con su `Page` (`src/tab.rs`), y la ventana solo habla con ellas por mensajes. La interfaz es otra página, escrita en HTML y
JavaScript (`src/interface`): todo lo que le llega de una web pasa por ahí como dato y nunca como orden.

- **La barra dice de quién es lo que se ve.** Solo las direcciones http y https se acortan al servidor; las demás salen enteras. Una web no puede llevar la
  pestaña a un `data:`.
- **Lo que molesta necesita un gesto de la persona** (`src/tab/permits.rs`): cada clic da para una ventana nueva y una descarga. Lo demás se bloquea y se avisa.
- **El perfil** (`src/profile`) son archivos de texto que se cambian enteros: se escribe uno nuevo y ocupa el sitio del anterior. Si uno está dañado se salva lo legible y
  se guarda una copia `.dañado`. Dos ventanas con el mismo perfil juntan sus cambios, por turnos, con `cerrojo`. En `sesion` están las pestañas
  abiertas, para que la página de inicio ofrezca recuperarlas tras un cierre brusco. Las apunta solo la primera ventana, que es la que tiene cogido `en-uso`.

**Una pestaña son dos hilos y una mesa.** La página deja en la mesa (`src/tab/desk.rs`) lo que escribe y por dónde va cada caja; la ventana, los empujones de la rueda, con un
número cada uno; y el pintor (`src/tab/painter.rs`) coge lo último de los dos, lo dibuja y se lo da a la ventana. Nadie espera a nadie: si la página está ocupada, el
pintor sigue con lo que había, y si es el pintor el que no da abasto, los dibujos de en medio no se hacen.

- **Quién manda en dónde está cada caja** (`src/tab/course.rs`). La ventana mueve lo suyo al momento y se lo cuenta a la página, que contesta por dónde va y qué
  empujones ha atendido ya. Los que falten se vuelven a sumar encima. Así un guion puede mover la página en mitad de un gesto sin que nada salte atrás.
- **Si la web escucha la rueda y puede pararla,** la ventana le pregunta antes de mover nada, y todo el gesto espera a lo que diga.
- **Una muesca de la rueda se reparte en varios refrescos.** La ventana apunta a dónde hay que llegar y el pintor da un paso en cada uno (`Inside::step_rides`), con las cuentas de
  Chromium (`crates/web/src/ramp.rs`). Lo cuenta con el cerrojo echado: así a la página le llegan los pasos en el mismo orden que sus números, los dé quien los dé. Lo que
  no puede mover la ventana, como un marco o una lista, lo lleva la página con las mismas cuentas, y también lo que se pide con el teclado. Si la web contesta llevándose la caja a
  otro sitio, los pasos que falten sobran (`Desk::halt`).
- **Lo que se mueve solo se dibuja en cada refresco** mientras haya algo así a la vista, a la hora del último refresco. El pintor pregunta al rollo cuándo vuelve a cambiar algo
  (`Desk::stir`): si ya está en marcha, en el siguiente; si le falta para empezar, a su hora; y si no se ve, nunca. Con la pestaña detrás o la ventana tapada, tampoco.
- **El margen** es de 4.000 píxeles, o de 1.000 si la página no para de cambiar, porque entonces hay que volver a escribirlo cada vez.

**Se dibuja en la misma memoria que enseña la pantalla.** El lienzo de una pestaña (`crates/window/src/pane.rs`) son franjas de 128 filas, y cada una es una
`IOSurface`: la tarjeta gráfica la lee tal cual, sin copiarla ni convertir los colores antes. Nunca se escribe en una que se esté viendo: se coge otra, y la de
antes queda libre cuando el sistema la suelta. La página, la interfaz, la barra de desplazamiento y el cursor de escribir son capas distintas
(`crates/window/src/scene.rs`), y de juntarlas se encarga el sistema. La ventana no toca ni un píxel, y no hay otra copia de lo que se ve.

**Un dibujo por refresco, y primero lo que se mueve.** La pantalla avisa cada vez que se refresca (`Pulse`), sea a 60 o a 120 veces por segundo, y con cada aviso el pintor
tiene permiso para un dibujo (`src/tab/pace.rs`). Lo que haya que dibujar lo gasta en el momento, sin esperar al aviso siguiente. Al deslizar los dedos, en cada
refresco llega un paso, y si la página cambiara algo un poco antes le quitaría el sitio. Por eso lo de la página espera al paso, y van juntos, o hasta que falte lo
justo para llegar a la misma imagen (`Inside::hold`). Si nadie dibuja, a los tres refrescos se deja de escuchar, y con todo quieto no se despierta nadie. Si
pasa una décima sin ningún aviso, se dibuja sin él.

**Una ventana que no se ve no trabaja** (`Event::Covered`): tapada del todo, minimizada, en otro escritorio o con la pantalla bloqueada o apagada. Sus pestañas hacen
como si estuvieran detrás —ni fotogramas ni dibujos, y `document.hidden` es verdadero—, pero sin soltar el último dibujo, para que al destaparla salga en el acto. En un ensayo
no se hace caso del sistema: lo dicen `tapa` y `destapa`.

**Los hilos de lo que se ve van por delante** (`put_thread_first`): el pintor, los que le ayudan, el que oye a la pantalla y la página de la pestaña que se está mirando.
Si no, con el equipo ocupado compiten de igual a igual con cualquier programa, y al desplazar había parones de hasta 60 ms.

**Solo se repinta lo que cambia.** Una página que parece quieta casi nunca lo está: hay un punto que late o un cursor que parpadea. El pintor compara la
lista de dibujo nueva con la que ya tiene su lienzo (`DisplayList::update_since`), copia lo que se ha movido y redibuja el resto de lo que cambia
(`Rasterizer::draw_tiles`). Las franjas en las que no cambia nada ni se tocan. `crates/web/tests/a_trozos.rs` comprueba que el resultado es el mismo que dibujándolo
todo.

**A pantalla completa manda la persona** (`src/shell/fullscreen.rs`). La página pide (`Report::FullScreen`), la ventana se agranda y solo entonces se le da su nuevo tamaño y
se le dice que sí (`Command::Fill`), en ese orden. Mientras tanto no hay barra (`Browser::top`), y se dice de quién es lo que se ve: el aviso es de la interfaz, y la web no lo
puede tapar ni quitar.

- **Escape sale siempre** y la página no se entera de la tecla. También se sale al cambiar de pestaña, al ir a otra página y antes de cualquier diálogo; los del sistema esperan a que
  la ventana haya vuelto (`Browser::outside`).
- **Si la ventana ya ocupaba la pantalla,** porque lo había querido la persona, al salir la página se queda así, con su barra.
- **Encima del vídeo no queda nada.** Cuando se va el aviso, la capa de la interfaz está vacía y se quita de la escena. El vídeo va suelto, como en la ventana.
- **El sistema tarda casi un segundo en cada cambio** y mientras tanto no atiende otro: `crates/window/src/full.rs` recuerda lo último que se ha querido.

**Las pestañas que nadie mira se duermen** (`src/shell/naps.rs`, `src/tab/naps.rs`). A los cinco minutos sueltan la página y su hilo termina; si hay más de
tres despiertas sin mirar, las que sobran esperan 30 segundos, y si al equipo le falta memoria, cinco. Queda un `Nap`: el historial, por dónde iba la página, lo que
guardó con `pushState` y en `sessionStorage`, y la ampliación. Al volver, la página sale de la caché aunque sea vieja.

- **No se duerme lo que haría perder algo** (`crates/web/src/rest.rs`): lo que suena, lo que está cargando, un formulario con algo escrito sin mandar, la
  respuesta a un `POST`, una página que avisa con `beforeunload` y la que ha cambiado de título mientras no se veía, porque quiere contar algo. Con el
  botón derecho se puede decir que un sitio no se duerma nunca.
- **Cada pestaña tiene su memoria** (`crates/window/src/macos/memory.rs`). Con el asignador del sistema, lo de todas se mezcla en las mismas páginas de memoria
  y al soltar once de doce se quedaban ocupados 480 MB de huecos. El de Faro da a cada pestaña sus hojas y las devuelve en cuanto se vacían. Además es más
  rápido: crear objetos y elementos gasta un 17 % menos de procesador.
- **Lo que va a morir pronto, en hojas aparte** (`faro_base::lifespan`). Los árboles de los programas se sueltan en cuanto se compilan. Mezclados con los objetos
  dejaban huecos en todas las hojas: casi 90 MB en YouTube recién cargado. Ahora sus hojas se quedan vacías y se devuelven. Un solo nombre que sobreviva al árbol
  sujeta una hoja entera, así que lo que se queda se copia fuera (`Heap::lasting_name`). `crates/js/tests/arboles.rs` comprueba que no queda nada.
- **Se llenan primero las hojas más llenas,** para que las que casi no tienen nada acaben de vaciarse. Solo se mira al cambiar de hoja, así que reservar y soltar
  cuesta lo mismo.

### `web` → `faro`
`Page` recibe sucesos (teclado, ratón, tamaño, paso del tiempo) y contesta cuándo quiere que la vuelvan a llamar y qué hay que pintar.
No sabe si está en una ventana o generando un PNG. Quien la aloja le dice si se ve (`set_hidden`) y si la persona prefiere menos
movimiento (`set_reduced_motion`).

La pantalla completa se pide y se contesta: `take_full_screen` dice lo que quiere la página, y `set_full_screen`, lo que ha pasado, después de darle su nuevo tamaño con `resize`.
Lo que no sea contestar que sí vale como un no, y se puede quitar sin que lo pida. Dentro, cada documento lleva su pila (`src/js/prelude/fullscreen.js`), y quien los reúne es el
árbol de marcos (`src/frames/stage.rs`): entra el `<iframe>` en todos los de fuera, y se sale de todos a la vez. Quien no sepa ponerla no dice nada, y `fullscreenEnabled` es falso.
