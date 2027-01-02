# Manual de uso

## Abrirlo

```sh
cargo build --release -p faro
target/release/faro                                  # con la página de inicio
target/release/faro https://es.wikipedia.org         # con una página
target/release/faro notas.html https://github.com    # con varias, una por pestaña
```

La primera compilación tarda un par de minutos. El programa es un solo archivo, `target/release/faro`, y se puede copiar a otro sitio.

Lo que se escribe en la barra de direcciones puede ser una dirección, un archivo o algo que buscar. Las búsquedas van a DuckDuckGo.

## La ventana

| Atajo | Hace | Atajo | Hace |
|---|---|---|---|
| ⌘T, ⌘W | Abrir y cerrar pestaña | ⌘F, ⌘G | Buscar en la página, y el siguiente |
| ⇧⌘T | Reabrir la última cerrada | ⌘+, ⌘-, ⌘0 | Ampliar, reducir y tamaño real |
| ⌘L | Ir a la barra de direcciones | ⌘Y, ⌘D | Historial, y poner o quitar el marcador |
| ⌘R | Recargar | ⌥⌘I, ⌥⌘U | Inspector y código fuente |
| ⌘[, ⌘] | Atrás y adelante | ⇧⌘S | Guardar una captura |
| ⌃⌘F | Pantalla completa | Esc | Salir de la que ha puesto una web |

### Pestañas dormidas

Una pestaña que lleva cinco minutos sin mirarse suelta su memoria. Se ve atenuada, y al pulsarla vuelve a abrirse por donde iba. Si hay más de tres
esperando, las que sobran se duermen a los 30 segundos.

No se duermen las que suenan, las que tienen un formulario a medio escribir, la respuesta a un formulario enviado ni las que han cambiado de título. Con
el botón derecho sobre la pestaña se puede pedir que un sitio no se duerma nunca.

### Ventanas y descargas

Cada clic da para una ventana nueva y una descarga. Lo que una página intente abrir por su cuenta se bloquea, y Faro lo avisa.

### Anuncios y rastreadores

Faro no pide los anuncios ni los programas que siguen a la gente de una web a otra, quita los huecos que dejan y dice a las webs que no vendan los datos de quien las visita
(`Sec-GPC`). El escudo de la barra de direcciones cuenta lo que se ha parado en la página. Al pulsarlo se puede dejar de bloquear en ese sitio o en todos; se recuerda, y la
página se recarga.

No quita los anuncios de dentro de los vídeos de YouTube o Twitch, que llegan mezclados con el vídeo, ni los que pone una web desde su propia dirección. Tampoco los avisos de
cookies. Si una web no funciona bien, lo primero es probar a no bloquear en ella.

## Qué guarda, y dónde

El historial, los marcadores, las cookies y lo que guardan las páginas están en `~/Library/Application Support/Faro`. Borrar esa carpeta con Faro
cerrado lo deja como el primer día.

- `--privado` no guarda nada.
- `--perfil <carpeta>` usa otra carpeta, para tener dos perfiles separados o hacer pruebas.

Faro no envía datos de uso a nadie: solo se conecta a lo que piden las páginas que se abren.

## Sin ventana

```sh
faro captura <página> <salida.png>   # una imagen de la página
faro texto   <página>                # lo que se lee en ella
faro dom     <página>                # su HTML después de ejecutar los guiones
faro js      <página> <código>       # ejecuta JavaScript en ella y escribe el resultado
```

| Opción | Qué cambia | Si no se pone |
|---|---|---|
| `--ancho`, `--alto` | Tamaño de la ventana al capturar | 1280 × 800 |
| `--escala` | Píxeles de la imagen por cada píxel de la página | 1 |
| `--espera` | Milisegundos que se esperan después de cargar | 500 |
| `--entera` | Captura la página entera, no solo lo que cabe | — |
| `--oscuro` | Pide a la página sus colores oscuros | — |
| `--con-anuncios` | No bloquea anuncios ni rastreadores | — |

```sh
faro captura https://es.wikipedia.org/wiki/Faro faro.png --entera --escala 2
faro js recursos/paginas/tareas.html 'document.querySelectorAll("li").length'
```

## Si algo no va

- **«Demuestra que no eres un robot».** Algunos sitios lo piden y no dejan pasar. Faro no intenta saltárselo.
- **Un vídeo no arranca.** Si es de pago, casi seguro que lleva un sistema anticopia que Faro no tiene. El resto de lo que falta está en el
  [README](../README.md#6-limitaciones).
- **El historial aparece vacío.** Si un archivo del perfil se daña, Faro salva lo que puede y deja al lado una copia acabada en `.dañado`.
