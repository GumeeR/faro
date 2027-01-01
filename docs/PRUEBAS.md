# Bancos de casos

Además de las pruebas que cada crate tiene en su código, hay bancos de casos pequeños con la respuesta de un navegador o de un motor
de verdad. Los escribe alguien distinto de quien escribe el código que prueban: así, una norma mal entendida no se cuela a la vez en
las dos partes.

| Banco | Un caso es | Lo esperado | Lo contesta |
|---|---|---|---|
| `crates/layout/tests/paginas/` | `tema/caso.html` | `caso.json`: cajas, líneas y qué hay en cada punto | Chromium |
| `crates/layout/tests/azar/` | una página al azar dentro de `tema.json` | la geometría, en el mismo archivo | Chromium |
| `crates/paint/tests/paginas/` | `tema/caso.html` | `caso.png` | Chromium |
| `crates/web/tests/capturas/` | `caso.html`, con controles que necesitan la página entera | `caso.png` | Chromium |
| `crates/svg/tests/casos/` | `tema/caso.svg` | `caso.png` | Chromium |
| `crates/web/tests/programas/` | `tema/caso.html` con guiones | `caso.txt`: lo que apunta con `log` | Chromium |
| `crates/web/tests/video/` | `caso.html`, que reproduce vídeos de verdad | `caso.txt`: lo que apunta con `log` | Chromium |
| `crates/media/tests/datos/` | un vídeo de cada formato | `caso.txt`: cada muestra, con su hora y su tamaño | ffprobe |
| `crates/js/tests/conformidad/` | `tema/caso.js` | `caso.txt`: lo que escribe con `print` | Node |

`cargo test` solo lee estos archivos: no necesita ni Chromium, ni Node, ni red.

## Reglas para escribir un caso

- **Prueba una cosa**, y el nombre dice cuál: `margen-negativo-colapsa-con-padre.html`, no `caso12.html`. Dentro, un comentario de una
  línea si la intención no salta a la vista.
- **No depende del equipo**: el texto usa la fuente de pruebas (abajo), no hay red, ni fecha del día, ni azar.
- **No depende de lo que no prueba.** Un caso de `flex` no usa `grid`, ni posiciones absolutas, ni guiones.
- Lo esperado lo escribe el oráculo, nunca una persona. Si Chromium contesta algo que parece un error suyo, el caso se queda y se
  anota el motivo en el propio archivo.

## La fuente de pruebas

`recursos/fuentes/faro-cuadros.ttf` dibuja cada carácter como un rectángulo de medidas exactas, así que la geometría se puede calcular
a mano. La cabecera de `herramientas/fuente-cuadros.py`, que la genera, dice cuánto mide cada uno. Se declara así, con la ruta relativa
que toque, y sin negrita ni cursiva sintéticas:

```html
<style>
@font-face { font-family: Cuadros; src: url(../../../../../recursos/fuentes/faro-cuadros.ttf); font-weight: 1 1000 }
body { margin: 0; font: 20px/1 Cuadros; font-synthesis: none }
</style>
```

## Tamaño de la ventana

800×600 a escala 1. Un caso pide otra con un comentario al principio: `<!-- ventana 320x240@2 -->` (ancho, alto y escala).

## Geometría (`.json`)

Medidas en píxeles de CSS, redondeadas a milésimas, respecto a la ventana y sin desplazar nada.

```jsonc
{
  "ancho": 800, "alto": 600,          // la ventana
  "scrollW": 800, "scrollH": 940,     // documentElement.scrollWidth y scrollHeight
  "cajas": [{                         // body y sus descendientes, en orden del documento, menos script, style, link, meta, title, template y base
    "ruta": "html:1>body:2>div:1",    // nombre y posición entre los elementos hermanos, desde la raíz
    "id": "a",                        // si lo tiene
    "x": 0, "y": 0, "w": 800, "h": 20,// getBoundingClientRect
    "rects": [[0, 0, 60, 20]],        // getClientRects, solo si no hay exactamente uno (vacío: no genera cajas)
    "off": [0, 0, 800, 20],           // offsetLeft, offsetTop, offsetWidth, offsetHeight (solo elementos de HTML)
    "padre": "html:1>body:2",         // offsetParent, si no es nulo
    "cli": [0, 0, 800, 20],           // clientLeft, clientTop, clientWidth, clientHeight
    "scr": [800, 20]                  // scrollWidth y scrollHeight, si `overflow-x` no es `visible`
  }],
  "textos": [{                        // nodos de texto con alguna caja
    "ruta": "html:1>body:2>div:1", "n": 0, // su elemento, y qué hijo es (contando todos los nodos)
    "rects": [[0, 0, 60, 20]]         // un rectángulo por cada tramo, línea a línea
  }],
  "puntos": {                         // elementFromPoint en una rejilla de nx × ny puntos, por filas
    "x0": 5, "dx": 45, "nx": 9, "y0": 5, "dy": 33, "ny": 9,
    "caja": [1, 1, 0, -1]             // índice en `cajas`; -1 si es <html> o no hay nada
  }
}
```

## Páginas al azar (`tests/azar/tema.json`)

Las páginas escritas a mano prueban lo que a alguien se le ha ocurrido. `herramientas/layout-azar.mjs` prueba lo demás: compone páginas
cortas al azar con las propiedades de un tema (flotantes, tablas, `flex`, columnas…), pregunta por ellas a Chromium y las compara.

```bash
node herramientas/layout-azar.mjs buscar  tablas 7 200    # semilla 7, 200 páginas: enseña las que fallan, reducidas a lo mínimo
node herramientas/layout-azar.mjs guardar tablas 2027 130 # las escribe en el banco
node herramientas/layout-azar.mjs ver '<div style="float:left">a</div>b'
```

Se comparan todos los rectángulos, `offset*`, `client*`, `scroll*` y el elemento que hay en cada punto de una rejilla. Basta un
sesentaicuatroavo de píxel de diferencia para que una página cuente como distinta. Las que fallan están en `tests/azar/diferencias.txt`;
`ACTUALIZA_AZAR=1 cargo test -p faro-layout --test azar` reescribe la lista.

Lo que se sabe de ellas:

- **De derecha a izquierda** (tema `sentidos`, y las listas con `direction: rtl`): dependen de que la crate `unicode` reparta bien los
  niveles de cada carácter.
- **Columnas**: Faro reparte una tira continua en trozos y Chromium va llenando columna a columna. Cuando un bloque de altura fija se corta
  entre dos de sus líneas, o hay hijos de altura cero que siguen en paralelo, lo que viene detrás puede quedar unos píxeles más arriba.
- **Rarezas de Chromium que no se imitan**, casi todas en cajas vacías: `<wbr>` junto a un espacio que se conserva, `justify-self: baseline`
  en rejillas, bordes juntados de tablas con filas de distinto largo, cajas vacías con márgenes negativos dentro de una caja en línea, y
  contenedores más estrechos que sus flotantes.

## Desplazar sin la página

La ventana desplaza un dibujo que la página escribió estando en otro sitio, y tiene que verse lo mismo que si la página lo dibujara ahí. `crates/paint/tests/rollo.rs` lo mira,
píxel a píxel, con páginas al azar y con las que se comparan con Chromium. Solo se admite que algo esté a un píxel cuando el propio dibujo avisa de que no es exacto.

```bash
PAGINAS=500 cargo test -p faro-paint --test rollo          # más páginas al azar
SEMILLA=21 GUARDAR=/tmp/malas cargo test -p faro-paint --test rollo   # una sola, y deja ahí lo que no coincida
```

`crates/web/tests/rueda.rs` da los mismos empujones de rueda por los dos caminos, el de la ventana y el de la página, y los compara entre sí y con lo que hace Chromium. También
mira a quién se le cuenta cada paso de un gesto, por dónde va una muesca en cada fotograma y cuándo se avisa de que se ha acabado (`scrollend`).

`crates/web/tests/solas.rs` hace lo mismo con lo que se anima: a muchas horas distintas, el dibujo que mueve la ventana tiene que ser igual, píxel a píxel, que el que haría la página
entonces. Con `GUARDAR=carpeta` deja ahí lo que no coincida. Los programas de `tests/programas` se pasan además dos veces, con la página moviendo las animaciones y con la ventana.
`crates/web/tests/turnos.rs` comprueba que se dibuja entre tarea y tarea, y que ninguna se queda sin hacer.

Con el navegador entero, `faro --ensayo guion.txt` hace lo que diga un guion, como una persona. Con `desliza x y dy ms` (unos dedos), `muesca x y líneas` (una rueda que va a
saltos) y `apunta archivo` se sabe a qué hora se enseña cada imagen y por dónde va la página en ella. Las órdenes están en `crates/faro/src/rehearsal.rs`.

## Páginas hostiles

`herramientas/hostil-azar.mjs` mezcla HTML, CSS y JavaScript con números disparatados, y abre cada página con el ejemplo `foto` bajo
`herramientas/tope`, que corta la que se pasa de tiempo o de memoria. No compara nada: solo mira que ninguna falle, ni tarde, ni gaste demasiada memoria. Con la misma semilla salen siempre las mismas.

```bash
cargo build -j1 -p faro-web --example foto
node herramientas/hostil-azar.mjs --semilla 7 --paginas 300
node herramientas/hostil-azar.mjs --semilla 7 --ver 41        # enseña la página 41
node herramientas/hostil-azar.mjs --semilla 7 --reducir 41    # y la deja en lo mínimo que sigue fallando
```

Lo que ha ido saliendo se ha quedado en `crates/layout/tests/hostiles.rs`, `crates/paint/tests/filtros_hostiles.rs` y
`crates/css/tests/robustez/exceso.rs`. Las páginas sin `<!DOCTYPE html>` tienen las suyas en `crates/layout/tests/antiguas.rs`.

## Programas de la página (`.txt`)

Cada página carga antes que nada `<script src="../registro.js"></script>`, que da:

- `log(...valores)` escribe una línea. `ver(valor)` devuelve el texto de un valor.
- `prueba('nombre', función)` es un bloque: apunta su nombre, ejecuta la función (puede ser asíncrona) y, si lanza, apunta el error.
- `lanza(función)` dice qué error lanza: `NotFoundError`, `TypeError`, o `no lanza`.
- `const fin = registro.espera()` mantiene abierto el programa hasta que se llame a `fin()`.

El resultado se compara bloque a bloque, así que muchos bloques pequeños dicen más que uno grande.

## Dibujar a trozos

`crates/web/tests/a_trozos.rs` coge las páginas del pintado, les cambia cosas al azar (siempre las mismas) y comprueba que redibujar solo lo que ha
cambiado deja los mismos píxeles que dibujarlo todo. Hace lo mismo copiando lo que solo se ha movido, y para eso tiene además las páginas de
`crates/web/tests/mover`, que cambian y se desplazan solas, y otras que compone al azar. Con otra semilla salen otras:

```bash
SEMILLA=500 PAGINAS=40 cargo test -p faro-web --test a_trozos -- al_azar --nocapture
```

## Hacer menos y que salga lo mismo

Cada atajo tiene una prueba que lo compara con el camino largo, sobre páginas al azar que van cambiando:

- `crates/style/tests/parecidos.rs`: compartir estilos entre elementos que se parecen.
- `crates/layout/tests/memoria.rs`: recolocar una parte de la página y dejar lo demás como estaba. `SEMILLA=n` cambia lo que se hace en cada página y
  `CADA=1` las prueba todas, que tarda bastante más.
- `crates/paint/tests/paginas.rs`: no escribir lo que no se ve. Las páginas de `tests/asoman` tienen cosas que se dibujan lejos de su sitio.

Además, con las comprobaciones de `debug_assert` puestas, cualquier prueba de `web` compara cada estilo compartido y cada recolocación parcial con
los de verdad.

## Conformidad de JavaScript (`.txt`)

`ayuda.js` se ejecuta antes que cada programa y da `log`, `ver`, `prueba` y `lanza`, iguales que los de la página pero hechos solo con el
lenguaje. El motor que lo aloje pone `print(cadena)`, y vacía la cola de microtareas al terminar el guion. Los programas son guiones en el
ámbito global, no módulos; una carpeta con `principal.mjs` es un caso de módulos. La zona horaria es `America/Bogota`.

## El traductor a código máquina

`crates/js/tests/diferencial.rs` escribe programas al azar y comprueba que dan lo mismo en el intérprete que traducidos en tres momentos distintos, y que dejan
los mismos objetos vivos. `mutantes.rs` hace algo parecido con los casos del banco, estropeados. Al cambiar algo de `vm/native` conviene pasar muchos más de los
que pasa `cargo test`, y otros:

```bash
PROGRAMAS=2000 SAL=77 cargo test -p faro-js --test diferencial
MUTANTES=20000 SAL=77 cargo test -p faro-js --test mutantes
SEMILLA=30 SAL=77 VER=1 cargo test -p faro-js --test diferencial    # repetir uno que ha fallado y verlo
```

Y todo el banco con otra dosis de traducción: `FARO_NATIVE=0 cargo test -p faro-js` y `FARO_NATIVE=60 cargo test -p faro-js`.

## Páginas grabadas

`cargo run --release -p faro-web --example foto` guarda lo que pide una página en la carpeta de `GRABACION` la primera vez, y las siguientes la abre desde ahí:
sin red y siempre igual. Sirve para medir un cambio con webs de verdad sin que el ruido lo tape.

## Volver a generar lo esperado

El navegador de referencia arranca solo con la primera orden y se cierra a los dos minutos sin uso.

```bash
node herramientas/oraculo.mjs dorar geometria crates/layout/tests/paginas
node herramientas/layout-azar.mjs guardar bloques 2027 130    # y así cada tema
node herramientas/oraculo.mjs dorar captura   crates/paint/tests/paginas
node herramientas/oraculo.mjs dorar captura   crates/svg/tests/casos
node herramientas/oraculo.mjs dorar registro  crates/web/tests/programas
node herramientas/oraculo.mjs dorar registro  crates/web/tests/video
node herramientas/js-conformidad.mjs
```

## Diferencias conocidas

Cada banco tiene un `diferencias.txt` con los casos que Faro no cumple todavía o no va a cumplir: una línea por caso, su ruta y el
motivo. La prueba falla si un caso de la lista empieza a cumplirse, para que la lista no envejezca, y si uno que no está deja de hacerlo.
