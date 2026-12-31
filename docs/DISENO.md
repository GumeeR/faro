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
| `image` | Decodificar imágenes y codificar PNG | `decode`, `Animation`, `png::encode` |
| `crypto` | Primitivas para TLS y para `crypto.subtle` | hashes, HKDF, PBKDF2, AEAD, X25519, ECDSA, RSA |
| `tls` | Cliente TLS sin E/S y certificados X.509 | `Client`, `RootStore`, `Stream` |
| `url` | URL de WHATWG | `Url`, `Origin`, `Host` |
| `http` | HTTP/1.1, HTTP/2, caché, cookies, esquemas | `Client`, `Request`, `Response` |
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

**El vídeo no pasa por el procesador.** `media` parte el archivo en muestras y el chip las descodifica. Cada `<video>` tiene su hilo
(`crates/web/src/player`), con el sonido como reloj. En la lista de dibujo el fotograma es un `Film`, y `DisplayList::float` lo deja fuera: la página
se dibuja con un hueco y `Window::present` pone la imagen en una capa del sistema por debajo. Un fotograma nuevo no obliga a dibujar nada, salvo lo que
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

**Un guion compartido no recuerda nada de un solo mundo.** El código compilado de un guion sirve para varios documentos. Lo que se guarda en él (formas de
los literales, puestos de las variables, traducciones) lleva el número del mundo (`Realm::id`), nunca su dirección, que otro mundo puede volver a ocupar.

**Un hilo para la página, varios para lo demás.** DOM, estilos, maquetación y JavaScript viven en un hilo. La red va en hilos
aparte y contesta por canales. El rasterizado se reparte por baldosas con hilos de `std::thread::scope`, así que la lista de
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

**Solo se escribe lo que se va a ver.** La lista de dibujo se rehace en cada fotograma, así que lo que cae lejos de la ventana se salta
(`crates/paint/src/painter/sight.rs`), con margen para sombras, contornos y letras que se salen de su línea. De cada caja se sabe hasta dónde llega lo que
lleva dentro, y con eso se salta una rama entera sin recorrerla. Dentro de un filtro se escribe todo, porque un filtro puede traer a la vista algo de
fuera. La ventana se entrega a macOS en superficies compartidas (`IOSurface`): el compositor las lee tal cual, sin convertir los colores de la tira entera
cada vez que late un punto.

**Lo que solo se ha movido se copia.** Al desplazar una página, al llegar un mensaje o al abrirse un apartado, casi todo lo que hay que dibujar está ya en el
lienzo, unas filas más arriba o más abajo. Se emparejan los elementos de la lista de dibujo de antes y los de la nueva, y cada pareja vota cuánto se ha
movido, con más peso cuanto más ocupa. La zona que gana se copia a su sitio nuevo (`Surface::slide`) y se dibuja solo lo que asoma y lo que no se ha movido
con lo demás, como una cabecera fija. Da igual quién lo haya movido: no hay que saber si ha sido la rueda o un guion. Está en `crates/paint/src/motion.rs`.
Solo se mueven filas enteras, así que el desplazamiento se dibuja en píxeles enteros de la pantalla (`ScrollOffsets::on_pixels`), aunque se guarde el exacto.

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
métodos que mantienen índices y anotan qué ha cambiado, para invalidar estilos y avisar a `MutationObserver`.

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

### `faro`: el programa
Cada pestaña es un hilo con su `Page` (`src/tab.rs`), y la ventana solo habla con ellas por mensajes. La interfaz es otra página, escrita en HTML y
JavaScript (`src/interface`): todo lo que le llega de una web pasa por ahí como dato y nunca como orden.

- **La barra dice de quién es lo que se ve.** Solo las direcciones http y https se acortan al servidor; las demás salen enteras. Una web no puede llevar la
  pestaña a un `data:`.
- **Lo que molesta necesita un gesto de la persona** (`src/tab/permits.rs`): cada clic da para una ventana nueva y una descarga. Lo demás se bloquea y se avisa.
- **El perfil** (`src/profile`) son archivos de texto que se cambian enteros: se escribe uno nuevo y ocupa el sitio del anterior. Si uno está dañado se salva lo legible y
  se guarda una copia `.dañado`. Dos ventanas con el mismo perfil juntan sus cambios, por turnos, con `cerrojo`. En `sesion` están las pestañas
  abiertas, para que la página de inicio ofrezca recuperarlas tras un cierre brusco. Las apunta solo la primera ventana, que es la que tiene cogido `en-uso`.

**Solo se repinta lo que cambia.** Una página que parece quieta casi nunca lo está: hay un punto que late o un cursor que parpadea. La pestaña compara la
lista de dibujo nueva con la que ya tiene su lienzo (`DisplayList::update_since`), copia lo que se ha movido, redibuja el resto de lo que cambia
(`Rasterizer::draw_parts`) y dice a la ventana qué filas son. La ventana está partida en franjas, y solo entrega a macOS las que tocan: cada fila se junta en
ese momento, con la interfaz encima de la página, y no hay otra copia de la ventana. `crates/web/tests/a_trozos.rs` comprueba que el resultado es el mismo que
dibujándolo todo.

**Las pestañas que nadie mira se duermen** (`src/shell/naps.rs`, `src/tab/naps.rs`). A los cinco minutos sueltan la página y su hilo termina; si hay más de
tres despiertas sin mirar, las que sobran esperan 30 segundos, y si al equipo le falta memoria, cinco. Queda un `Nap`: el historial, por dónde iba la página, lo que
guardó con `pushState` y en `sessionStorage`, y la ampliación. Al volver, la página sale de la caché aunque sea vieja.

- **No se duerme lo que haría perder algo** (`crates/web/src/rest.rs`): lo que suena, lo que está cargando, un formulario con algo escrito sin mandar, la
  respuesta a un `POST`, una página que avisa con `beforeunload` y la que ha cambiado de título mientras no se veía, porque quiere contar algo. Con el
  botón derecho se puede decir que un sitio no se duerma nunca.
- **Cada pestaña tiene su memoria** (`crates/window/src/macos/memory.rs`). Con el asignador del sistema, lo de todas se mezcla en las mismas páginas de memoria
  y al soltar once de doce se quedaban ocupados 480 MB de huecos. El de Faro da a cada pestaña sus hojas y las devuelve en cuanto se vacían. Además es más
  rápido: crear objetos y elementos gasta un 17 % menos de procesador.

### `web` → `faro`
`Page` recibe sucesos (teclado, ratón, tamaño, paso del tiempo) y contesta cuándo quiere que la vuelvan a llamar y qué hay que pintar.
No sabe si está en una ventana o generando un PNG. Quien la aloja le dice si se ve (`set_hidden`) y si la persona prefiere menos
movimiento (`set_reduced_motion`).
