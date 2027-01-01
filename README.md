# Faro: un navegador web escrito desde cero

## 1. Qué es y qué se aprende

Un navegador con ventana, pestañas, historial y marcadores, **sin una sola dependencia externa**. Todo lo que hay entre una dirección y los
píxeles está en este repositorio: TLS, HTTP/2, HTML, CSS, un motor de JavaScript, fuentes, imágenes, maquetación y dibujo. Son 27 crates y
unas 320.000 líneas de Rust, contando pruebas y tablas de datos.

![Una de las páginas de ejemplo, dibujada por Faro](docs/panel.png)

Abre webs de verdad: Wikipedia, GitHub, MDN, OpenStreetMap, la portada y la búsqueda de YouTube… Lo que **no** hace está en el
[apartado 6](#6-limitaciones), y conviene leerlo antes de probar.

> **No lo uses para iniciar sesión en ningún sitio.** La criptografía y el TLS son didácticos: siguen la norma y se comparan con otras
> implementaciones, pero nadie los ha auditado.

Leyéndolo se puede responder a preguntas como:

- ¿Qué pasa, paso a paso, desde que se pulsa Intro hasta que se ve la página?
- ¿Cómo se decide el tamaño de una caja, y por qué a veces hay que calcularlo dos veces?
- ¿Cómo se ejecuta JavaScript y se libera su memoria sin que se cuele ninguna referencia perdida?
- ¿Cómo se analiza un archivo que ha escrito alguien que quiere hacerte daño?

## 2. Cómo ejecutarlo

Hace falta Rust 1.100 o posterior. La ventana solo existe en macOS (probado con Apple Silicon). No se descarga nada al compilar.
Todo lo que se puede hacer con él está en el [manual de uso](docs/USO.md).

```sh
cargo run --release -p faro                                        # abre el navegador
cargo run --release -p faro -- recursos/paginas/inicio.html        # con las páginas de ejemplo, que no necesitan conexión
```

También funciona sin ventana:

```sh
cargo build --release -p faro
target/release/faro captura https://es.wikipedia.org wiki.png --entera
target/release/faro texto   recursos/paginas/articulo.html
target/release/faro js      recursos/paginas/tareas.html 'document.querySelectorAll("li").length'
target/release/faro --ayuda
```

| Atajo | Hace | Atajo | Hace |
|---|---|---|---|
| ⌘T, ⌘W | Abrir y cerrar pestaña | ⌘F, ⌘G | Buscar en la página, y el siguiente |
| ⇧⌘T | Reabrir la última cerrada | ⌘+, ⌘-, ⌘0 | Ampliar, reducir y tamaño real |
| ⌘L | Ir a la barra de direcciones | ⌘Y, ⌘D | Historial, y poner o quitar el marcador |
| ⌘R | Recargar | ⌥⌘I, ⌥⌘U | Inspector y código fuente |
| ⌘[, ⌘] | Atrás y adelante | ⇧⌘S | Guardar una captura |

Con `--privado` no guarda nada, y con `--perfil <carpeta>` usa otra carpeta para el historial, los marcadores y las cookies.

## 3. Mapa del código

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
```

Cada pieza es una crate de `crates/` que se puede leer, probar y usar por separado. El `//!` de su `lib.rs` la presenta con un ejemplo y
dice qué no hace. [docs/DISENO.md](docs/DISENO.md) explica las decisiones comunes y lo que cada una promete a las demás.

## 4. Por dónde empezar a leer

No está pensado para leerse entero. Según lo que te interese:

1. **El recorrido completo, en pequeño:** `web/src/page.rs` y `web/src/core`, donde una página se carga, se maqueta y se pinta.
2. **Analizadores:** `url` es la más corta; después `html`, y `js-syntax` para un lenguaje entero.
3. **Lenguajes y máquinas virtuales:** `js/src/compiler`, `js/src/vm` y `js/src/gc.rs`.
4. **Algoritmos:** `compress`, `regex` y `unicode`.
5. **Gráficos:** `gfx` (cómo se rellena una curva) y `font` (cómo se compone un texto).
6. **Maquetación:** `layout/src`, empezando por los bloques y las líneas y dejando las tablas y `grid` para el final.

## 5. Cómo se sabe que está bien

Cada pieza se compara con algo que no comparte código con ella: Chromium para lo que se ve y para las API de la página, Node para
JavaScript, y `openssl`, `zlib` y las herramientas de macOS para el resto. Las respuestas están guardadas, así que probar no necesita ni
esos programas ni conexión.

```sh
cargo test --workspace             # 1.789 pruebas y 201 ejemplos de la documentación
herramientas/comprobar.sh          # además, formato, clippy y documentación
herramientas/comprobar.sh css      # solo una crate
```

La primera compilación ocupa varios gigas en `target/`; `cargo clean` los recupera. Las diferencias conocidas con Chromium y con Node
están en archivos `diferencias.txt`, cada una con su motivo, y la prueba falla si dejan de ser ciertas. El detalle está en
[docs/PRUEBAS.md](docs/PRUEBAS.md).

## 6. Limitaciones

**No tiene:**

- Vídeo con sistema anticopia: Netflix, Disney+ y muchos canales de pago lo exigen y Faro no lo tiene. Lo demás se reproduce: MP4 y WebM con H.264,
  HEVC, VP9 o AV1, también por trozos, como lo mandan Vimeo, los directos de Twitch o los reproductores de DASH y HLS. No hay Ogg, MP3 suelto,
  pantalla completa ni ventana flotante, y los subtítulos salen siempre abajo y sin estilos.
- YouTube: se puede recorrer, pero a veces pide iniciar sesión para comprobar que no eres un robot, y entonces no manda el vídeo.
- WebGL, WebAssembly, *service workers*, extensiones ni PDF.
- HTTP/3, ni comprobación de certificados revocados.
- Ventana en Linux o en Windows.

**Hace, pero peor que un navegador de verdad:**

- **Velocidad.** Dibuja con el procesador, no con la tarjeta gráfica. JavaScript se traduce a código máquina de ARM64, pero sin las optimizaciones de un
  motor grande: en los programas de `herramientas/velocidad` tarda de media unas cinco veces más que Node, que lleva el motor de Chrome. En un Mac con
  procesador de Intel se queda en el intérprete.
- **Memoria.** Cada pestaña es un hilo y no un proceso: un fallo del código no se contagia a las demás, pero no hay aislamiento del sistema. Las webs
  más pesadas pasan de 500 MB, y un directo de Twitch llega a 1.900. Las que no se miran se duermen: sueltan la página y al volver se abre como
  estaba. Doce webs reales ocupan unos 1.150 MB despiertas y 320 con once dormidas. Un Brave, que no las duerme tan pronto, ocupa unos 880. Si cargan
  muchos anuncios, que Faro no bloquea, llegan a 2.600. Lo que una web quita de la página no se suelta hasta que se cierra la pestaña: en un chat
  abierto durante horas se nota.
- **Descargas.** No enseñan cuánto falta ni se pueden cancelar, y tienen un tope de 256 MB.
- **Maquetación al cambiar algo.** Se recoloca solo lo que cambia, y lo demás se traslada. No vale donde hay flotantes, columnas o textos con un límite
  de líneas: ahí se vuelve a hacer más, y a veces la página entera.
- **Detalles.** Los campos de fecha y hora se escriben siempre en español. La política de seguridad de contenidos (CSP) solo se aplica a los
  marcos.

Cuánto gasta, comparado con un navegador de verdad, está en [docs/RENDIMIENTO.md](docs/RENDIMIENTO.md), y lo que viene después, en la
[hoja de ruta](docs/HOJA-DE-RUTA.md).

Hay sitios que piden demostrar que no eres un robot antes de entrar. Faro no intenta saltárselo, así que algunos no se abren.

## 7. Ejercicios

De menos a más:

1. Añade una propiedad de CSS sencilla de principio a fin: analizarla en `css`, usarla en `paint` y compararla con Chromium.
2. Haz que una pestaña recuerde su ampliación por sitio.
3. Escribe el decodificador de otro formato de imagen y somételo a entradas truncadas y al azar.
4. Implementa `Temporal`, o los campos de fecha en otro idioma.
5. Al desplazar una página de lado se vuelve a dibujar todo, porque `paint/src/motion.rs` solo mueve filas. Haz que mueva también columnas.
6. Meter un mensaje en una lista de mil obliga a sumar otra vez sus mil letras (`layout/src/block.rs`). Como da igual en qué orden se junten, se pueden
   guardar ya sumadas por grupos: haz que solo se vuelva a sumar el grupo que cambia. Es lo más difícil, y con listas cortas puede no compensar.

## 8. Más documentación

| Documento | Para qué |
|---|---|
| [docs/USO.md](docs/USO.md) | Usarlo: atajos, opciones, dónde guarda las cosas |
| [docs/DISENO.md](docs/DISENO.md) | Entenderlo: las decisiones y lo que cada crate promete a las demás |
| [docs/PRUEBAS.md](docs/PRUEBAS.md) | Los bancos de casos y cómo se regeneran |
| [docs/RENDIMIENTO.md](docs/RENDIMIENTO.md) | Medidas, qué las mejoró y qué no funcionó |
| [docs/HOJA-DE-RUTA.md](docs/HOJA-DE-RUTA.md) | Lo que falta y en qué orden |
| [CHANGELOG.md](CHANGELOG.md) | Qué trae cada versión |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Cómo proponer un cambio |
| [SECURITY.md](SECURITY.md) | Qué protege, qué no, y cómo avisar de un fallo |

## Licencia

[MIT](LICENSE). Dentro van algunos datos de otros proyectos, como las tablas de Unicode, con sus propias licencias: están en
[docs/TERCEROS.md](docs/TERCEROS.md).
