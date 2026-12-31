# Rendimiento

Lo que gasta Faro comparado con Brave, que usa el motor de Chrome, y cómo se ha llegado ahí. Los números sirven para saber dónde se gana y dónde se
pierde, no para presumir: son **una sola medida** de cada cosa, en un MacBook Air M3 con 16 GB y con las webs en directo, que cambian de un día a otro.

## Dónde está

**Procesador al abrir una web**, sumando todos los núcleos durante los primeros 16 segundos. No es lo que se espera delante de la pantalla. Está medido con la
versión 0.1.0; después, con las mismas webs grabadas, ha bajado entre un 0 y un 12 %.

| Web | Faro | Brave | Memoria de Faro | Memoria de Brave |
|---|---|---|---|---|
| GitHub (un repositorio) | **2,9 s** | 4,6 s | 388 MB | **357 MB** |
| Twitch (portada) | 14,2 s | 17,0 s | 974 MB | 1.058 MB |
| YouTube (búsqueda) | 9,0 s | **6,9 s** | 749 MB | **527 MB** |
| Wikipedia (un artículo) | 4,1 s | **3,9 s** | 277 MB | **270 MB** |

**Otras situaciones:**

| Qué | Faro | Brave |
|---|---|---|
| Artículo de Wikipedia, quieto | **25 mW** | 34 mW |
| Vídeo de 1080p a 60 fotogramas, % de un núcleo | **13 %** | 22 % |
| Vídeo de 4K a 60 fotogramas, % de un núcleo | **12 %** | 26 % |
| Directo de Twitch a 1080p, % de un núcleo | **47-50 %** | 69-78 % |
| Directo de Twitch a 1080p, memoria | 1.870-1.900 MB | **1.060-1.080 MB** |
| Doce webs abiertas, once sin mirar | **431 MB** (dormidas) | 981 MB |
| Doce webs abiertas y despiertas | 2.068 MB | **981 MB** |

**Al usar la ventana.** Cuánto gasta de un núcleo y, entre paréntesis, cuántas imágenes por segundo consigue. La pantalla da 60. Las webs son copias quietas, sin
sus programas, que se desplazan solas.

| Qué se hace | Faro 0.1.0 | Faro | Brave |
|---|---|---|---|
| Desplazarse por Wikipedia | 75 % (43) | 35 % (60) | 31-47 % (60) |
| Desplazarse por GitHub | 67 % (43) | 32 % (60) | **27-31 %** (60) |
| Desplazarse por YouTube | 105 % (46) | 54 % (60) | **44-48 %** (60) |
| Desplazarse por 4.000 apartados | 87 % (48) | 31 % (60) | 28-47 % (60) |
| Abrir y cerrar un apartado encima de 4.000 | 110 % (19) | **37 %** (60) | 64-92 % (60) |
| Chat al que llegan mensajes | 82 % (50) | 33 % (60) | sin medir |

**Páginas que cambian.** Milisegundos que tarda un guion que cambia algo y mide después, muchas veces seguidas.

| Página | Faro 0.1.0 | Faro | Brave |
|---|---|---|---|
| Lista que crece hasta 1.000 elementos | 1.480 | **51** | 99 |
| Lista que crece hasta 4.000 | no acaba | **546** | 1.562 |
| Chat de 600 mensajes en el que entran 300 | 2.226 | 143 | **85** |
| Abrir en 100 pasos un apartado encima de 4.000 | 5.540 | 145 | **74** |
| Cambiar 400 veces un texto encima de 4.000 apartados | 1.574 | 163 | **72** |

**JavaScript:** los programas de `herramientas/velocidad` tardan de media 110 ms, frente a 23 ms en Node, que lleva el mismo motor que Chrome.

### Lo que hay que saber antes de citar estos números

- **Brave se midió sin ventana**, salvo al usar la ventana, y eso le ahorra trabajo. A cambio, aísla cada web en su proceso, y eso le cuesta memoria; Faro no lo hace.
- **La comparación de la portada de Twitch no es justa.** Cuando se midió, el directo que lleva arriba no arrancaba en Faro, así que hacía menos trabajo.
- **El directo de Twitch** es el mismo en los dos, uno detrás de otro, en silencio y con la ventana a la vista: dos medidas de un minuto en cada uno. No cuenta lo
  que gasta el sistema en juntar las ventanas, que es parecido.
- Una diferencia pequeña, como la de Wikipedia, cabe en el ruido de una sola medida.
- **Las páginas que cambian están hechas para que se note el problema.** Una web normal mejora menos. Y el desplazamiento no se ha medido con un trackpad, sino con
  un guion.

## Cómo se ha llegado

| Cambio | Efecto |
|---|---|
| Redibujar solo el rectángulo que cambia | YouTube quieto, de un 33 % a un 5 % de un núcleo |
| Vídeo en una capa del sistema, sin pasar por el procesador | Vimeo, de un 321 % a un 22 % |
| Pestañas dormidas y un asignador de memoria por pestaña | Doce webs, de 2.068 a 431 MB |
| JavaScript traducido a código máquina | Tres veces más rápido en `herramientas/velocidad` |
| Compartir estilos entre elementos parecidos | YouTube: 422.000 búsquedas de reglas, 1.780 respuestas distintas |
| Recolocar solo el bloque que cambia | Escribir en un campo de una página larga: 25 veces menos |
| No escribir lo que no se ve, y entregar la ventana en `IOSurface` | Wikipedia quieta, de 139 a 25 mW; desplazándola, de 705 a 150 |
| Sumar las letras de los bloques en vez de volver a colocarlos | Lista de mil elementos medidos uno a uno, de 1,48 s a 0,05 |
| Copiar los píxeles que solo se han movido | Desplazar Wikipedia, de un 75 a un 35 % de un núcleo, y de 43 a 60 imágenes por segundo |
| Contar por bloques la columna de cada error de JavaScript | GitHub: 145 millones de vueltas menos al abrirlo |

El porqué de cada uno está en [DISENO.md](DISENO.md#decisiones-que-afectan-a-todos). Las ideas de compartir estilos, de recolocar por partes y de trasladar lo que
se ha movido son propias, pero se apoyan en trabajos anteriores:

- [Spineless Traversal for Layout Invalidation](https://arxiv.org/abs/2411.10659): recolocar solo lo necesario.
- [Cassius](https://digital.lib.washington.edu/researchworks/bitstreams/616f3988-8306-42ce-bc98-ba3abdfc2193/download): los márgenes que se juntan caben en un resumen
  pequeño.
- [Incremental computation via function caching](https://static.aminer.org/pdf/20170130/pdfs/popl/j08yqs3tmadwkqky9zldgxrsfbuo16io.pdf): recordar respuestas y
  aprovecharlas cuando cambia una parte.
- Los editores [Zed](https://docs.rs/zed-sum-tree/0.1.0/src/zed_sum_tree/sum_tree.rs.html) y
  [CodeMirror](https://raw.githubusercontent.com/codemirror/view/main/src/heightmap.ts): resumir tramos de un texto largo para no recorrerlo.
- [El protocolo de VNC](https://www.rfc-editor.org/rfc/rfc6143): mandar qué rectángulos solo se han movido, y no sus píxeles.
- [Processing XML Streams with Deterministic Automata](https://www.cs.ucdavis.edu/~green/papers/icdt03.pdf): autómatas que se construyen según hacen falta.
- [Selectores de CSS como autómatas](https://arxiv.org/pdf/1812.02989).
- [Cómo comparte estilos Stylo](https://docs.rs/crate/stylo/0.18.0/source/sharing/mod.rs), el motor de Firefox.
- [Lazy basic block versioning](https://arxiv.org/pdf/1411.0352): traducir JavaScript por trozos, según los tipos que aparecen.

## Lo que se probó y no se quedó

- **Recordar entre visitas qué JavaScript no se usó**, para no volver a leerlo. Ahorraría como mucho un 10 % en dos de las cuatro webs y obliga a guardar en
  disco un registro de lo visitado.

## Dónde no se gana nada

- Donde hay flotantes, columnas o textos con un límite de líneas no se pueden sumar letras: se vuelve a colocar más, y a veces la página entera.
- Al desplazar de lado se vuelve a dibujar todo: solo se copian los píxeles que suben o bajan.
- El código traducido ocupa sitio: unos 35 MB en YouTube y en Twitch.
