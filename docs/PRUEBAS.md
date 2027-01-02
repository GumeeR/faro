# Bancos de casos

Además de las pruebas que cada crate tiene en su código, hay bancos de casos pequeños con la respuesta de un navegador o de un motor
de verdad. Los escribe alguien distinto de quien escribe el código que prueban: así, una norma mal entendida no se cuela a la vez en
las dos partes.

| Banco | Un caso es | Lo esperado | Lo contesta |
|---|---|---|---|
| `crates/layout/tests/paginas/` | `tema/caso.html` | `caso.json`: cajas, líneas y qué hay en cada punto | Chromium |
| `crates/layout/tests/azar/` | una página al azar dentro de `tema.json` | la geometría, en el mismo archivo | Chromium |
| `crates/paint/tests/paginas/` | `tema/caso.html` | `caso.png` | Chromium |
| `crates/web/tests/capturas/` | `caso.html`, con lo que necesita la página entera: controles, imágenes `blob:` | `caso.png` | Chromium |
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
- **Rejillas que usan las pistas de otra** (tema `subgrid`). Sale igual todo lo que no lleve porcentajes que dependan del contenido. Tampoco aquí se imita a
  Chromium en lo que parece un error suyo:
  - un `subgrid` que no está en una rejilla: las pistas que se añaden solas no crecen ni hacen caso de `grid-auto-rows`;
  - `last baseline`, y los altos en porcentaje de un alto que aún no se sabe, sobre todo en cajas vacías: las manda a 33.554.432 píxeles;
  - una que solo usa las columnas y comparte línea base con lo de al lado: se coloca bien, pero no se cuenta lo que baja y se sale por debajo de la de fuera;
  - una que solo usa las filas, se ajusta a su contenido y tiene columnas o huecos en porcentaje: se cuentan dos veces;
  - un `row-gap` en porcentaje cuando todas sus filas son fijas: a veces no se cuenta;
  - los nombres heredados si además hay `repeat(auto-fill)`, o si va en sentido contrario: los busca en otra línea;
  - una con más relleno que sitio: la hace más estrecha que su propio relleno.

  Hay páginas con las que se queda colgado: `layout-azar.mjs` las busca y las deja fuera.
- **Cajas ancladas a otra** (tema `anclas`). Sale igual todo, salvo que no se imita a Chromium cuando `flip-start` le da la vuelta a `position-area: self-start center`, que le
  sale algo que no es válido.

Lo que de las anclas depende del tiempo (qué se recuerda de un fotograma a otro, cuándo se sigue a lo que se desplaza) y de los guiones está en `crates/web/tests/programas/anclas`.

## Lo que se salta

Casi todo lo que hace rápido a Faro consiste en no volver a calcular algo. En las compilaciones de prueba se calcula también por el camino largo y se comparan: los estilos compartidos, lo que se recoloca por
partes, lo que se recuerda del dibujo, en qué ámbitos está cada elemento y lo que vigilan los observadores. `crates/web/tests/observadores.rs` desplaza páginas al azar para que esa comparación tenga trabajo.

## Desplazar sin la página

La ventana desplaza un dibujo que la página escribió estando en otro sitio, y tiene que verse lo mismo que si la página lo dibujara ahí. `crates/paint/tests/rollo.rs` lo mira,
píxel a píxel, con páginas al azar y con las que se comparan con Chromium. Solo se admite que algo esté a un píxel cuando el propio dibujo avisa de que no es exacto.

```bash
PAGINAS=500 cargo test -p faro-paint --test rollo          # más páginas al azar
SEMILLA=21 GUARDAR=/tmp/malas cargo test -p faro-paint --test rollo   # una sola, y deja ahí lo que no coincida
```

`crates/web/tests/anclas.rs` hace lo mismo con lo que está anclado a otra cosa, y comprueba además que la página, al enterarse, lo deja donde ya lo había puesto la ventana.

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

## Soltar lo que no se usa

Hay dos maneras de equivocarse, y cada una tiene sus pruebas:

- **Que se quede algo que ya nadie puede usar.** `crates/web/tests/soltar.rs` hace lo mismo muchas veces —quitar un trozo de página con oyentes, observadores, animaciones, marcos…— y
  cuenta los nodos y los objetos que quedan. `crates/js/tests/recolector.rs` lo mira en el motor, y `crates/js/tests/arboles.rs`, que los árboles de un programa no dejen huecos.
- **Que se pierda algo a lo que aún se puede llegar.** Los programas de `crates/web/tests/programas/sueltos` buscan todos los caminos: una lista, un atributo, un rango, una referencia
  débil… Además, los de `tests/programas` se pasan otras dos veces limpiando la memoria a cada paso, y tienen que apuntar lo mismo.

Los mundos de los marcos se copian de uno ya preparado. `crates/js/tests/copias.rs` y `crates/web/tests/copias.rs` recorren a la vez una copia y un mundo preparado como siempre, desde
su objeto global, y comprueban que tienen lo mismo, en el mismo orden y con los mismos enlaces; y las pruebas de `marcos.rs` se pasan dos veces, una con cada clase.

De las imágenes que no se ven se guarda el archivo y no los píxeles. `crates/web/tests/imagenes.rs` comprueba que no se nota, y `crates/image/tests/anticipar.rs`, que lo que se dice de
una imagen sin leerla se cumple después, también con archivos cortados y dañados.

## Iconos de otro archivo

`crates/web/tests/iconos.rs` comprueba qué se pide, que al llegar el archivo salga lo mismo que si ya hubiera estado, y que mil iconos suyos salgan igual que copiados de la propia página. Lo que
contesta Chromium está en `crates/web/tests/programas/svg/otro-archivo.html` (sucesos y medidas) y en `crates/web/tests/capturas/iconos.html` (qué estilos les llegan).

## La persona

`crates/web/tests/foco.rs` recorre con el tabulador una página con componentes unos dentro de otros, y mira a quién le llega el foco al pulsar, al seguir un enlace y al llamar a `focus()`, y cuándo se ve su borde.
`crates/web/tests/copiar.rs` elige trozos de página y comprueba qué texto se copia. Lo que contesta Chromium a lo segundo se sabe sin tocar el portapapeles: al arrastrar lo elegido, lleva consigo el mismo texto.
Lo que dice la selección está en `crates/web/tests/programas/rangos/texto-elegido.html`, y cómo se ve desde dentro de un componente, en `programas/componentes/seleccion-en-sombra.html`.
Lo que se elige en un campo está en `programas/interfaces/elegir-en-un-campo.html` y en `programas/rangos/elegir-en-un-campo.html`; cuándo se pierde el foco, en `programas/interfaces/perder-el-foco.html`; y qué
encuentra cada aviso mientras pasa de un sitio a otro, en `programas/interfaces/pasar-el-foco.html`.

Las líneas que llenan justo su hueco, junto a una imagen o con «…», se prueban de 1/64 en 1/64 de píxel en `crates/layout/tests/justas.rs` y en `programas/pagina/por-un-paso.html`, y el ajuste entre letras de
elementos distintos, en `programas/pagina/letras-de-dos-elementos.html`. Un fallo ahí no se ve en una página corriente: hace falta que una línea caiga en el paso exacto.

## Dibujar a trozos

`crates/web/tests/a_trozos.rs` coge las páginas del pintado, les cambia cosas al azar (siempre las mismas) y comprueba que redibujar solo lo que ha
cambiado deja los mismos píxeles que dibujarlo todo. Hace lo mismo copiando lo que solo se ha movido, y para eso tiene además las páginas de
`crates/web/tests/mover`, que cambian y se desplazan solas, y otras que compone al azar. Con otra semilla salen otras:

```bash
SEMILLA=500 PAGINAS=40 cargo test -p faro-web --test a_trozos -- al_azar --nocapture
```

## Anuncios y rastreadores

`crates/web/tests/bloqueo.rs` comprueba qué ve una página cuando no se la deja pedir algo (lo que contesta Brave en los mismos casos), qué huecos se quitan y cuáles no. Las reglas
de la lista están en `crates/filter/src/tests.rs`; los suplentes, en `crates/filter/tests/suplentes.rs`; y las redirecciones, en `crates/http/tests/red/puerta.rs`.

## Hacer menos y que salga lo mismo

Cada atajo tiene una prueba que lo compara con el camino largo, sobre páginas al azar que van cambiando:

- `crates/style/tests/parecidos.rs`: compartir estilos entre elementos que se parecen.
- `crates/layout/tests/memoria.rs`: recolocar una parte de la página y dejar lo demás como estaba. `SEMILLA=n` cambia lo que se hace en cada página y
  `CADA=1` las prueba todas, que tarda bastante más.
- `crates/layout/tests/anclas.rs`: recolocar y desplazar cuando hay cajas ancladas a otras.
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
