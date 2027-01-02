# Rendimiento

Lo que gasta Faro comparado con Brave, que usa el motor de Chrome, y cómo se ha llegado ahí. Los números sirven para saber dónde se gana y dónde se
pierde, no para presumir: son **una sola medida** de cada cosa, en un MacBook Air M3 con 16 GB y con las webs en directo, que cambian de un día a otro.

## Dónde está

**Procesador al abrir una web**, sumando todos los núcleos durante los primeros 16 segundos. No es lo que se espera delante de la pantalla. Está medido con la
versión 0.1.0. Después ha bajado: con las mismas webs grabadas y contando instrucciones, un 10 % en Twitch, un 15 % en
Wikipedia, un 32 % en GitHub y un 38 % en YouTube.

| Web | Faro | Brave | Memoria de Faro | Memoria de Brave |
|---|---|---|---|---|
| GitHub (un repositorio) | **2,9 s** | 4,6 s | 388 MB | **357 MB** |
| Twitch (portada) | 14,2 s | 17,0 s | 974 MB | 1.058 MB |
| YouTube (búsqueda) | 9,0 s | **6,9 s** | 749 MB | **527 MB** |
| Wikipedia (un artículo) | 4,1 s | **3,9 s** | 277 MB | **270 MB** |

**Otras situaciones:**

| Qué | Faro | Brave |
|---|---|---|
| Artículo de Wikipedia, quieto (*) | 7 mW · **193 MB** | **5 mW** · 219 MB |
| Un repositorio de GitHub, quieto (*) | **0 mW** · **299 MB** | 1 mW · 359 MB |
| YouTube (búsqueda), quieto (*) | 14 mW · 680 MB | **0 mW** · **615 MB** |
| Portada de Twitch, quieta (*) | 160 mW · **915 MB** | **52 mW** · 980 MB |
| Vídeo de 1080p a 60 fotogramas, % de un núcleo | **13 %** | 22 % |
| Vídeo de 4K a 60 fotogramas, % de un núcleo | **12 %** | 26 % |
| Directo de Twitch a 1080p, % de un núcleo | **47-50 %** | 69-78 % |
| Directo de Twitch a 1080p, memoria | 1.870-1.900 MB | **1.060-1.080 MB** |
| Doce webs abiertas, once sin mirar (*) | **320 MB** (dormidas) | 880 MB |
| Doce webs abiertas y despiertas (*) | 1.130-2.610 MB | **880 MB** |

(*) Medido después, el 31 de diciembre de 2026, los dos con ventana y una sola web abierta, salvo las doce a la vez, que en Brave fueron sin ventana. Con varias, Brave reparte lo que tienen
en común y Faro no. Está medido antes de que Faro bloqueara los anuncios: llegaba a 2.610 MB cuando una de ellas
cargaba decenas. Una página sencilla ocupa en Faro 94 MB, donde
antes 184.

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

**Desplazarse con todo en marcha.** Aquí las webs están en directo y con sus programas, y se desplazan con un gesto de sesenta pasos por segundo. Imágenes por segundo, el
parón más largo y la energía que gasta el procesador. «Antes» es cuando desplazarse todavía esperaba a la página y cada imagen se copiaba para enseñarla.

| Página | Antes | Faro | Brave |
|---|---|---|---|
| De prueba, tranquila | 60 · 35 ms · 175 mW | 60 · 20 ms · 35 mW | 60 · **14 mW** |
| De prueba, con algo que no para de moverse | 60 · 18 ms · 249 mW | 60 · 19 ms · 42 mW | 60 · 38 mW |
| De prueba, ocupada a ratos | 37 · 134 ms · 1.686 mW | **60 · 18 ms** · 1.454 mW | 60 · **1.327 mW** |
| De prueba, parada tres segundos | 24 · 3.015 ms · 2.887 mW | **60 · 19 ms** · 2.898 mW | 60 · 3.047 mW |
| Wikipedia (*) | 60 · 26 ms · 377 mW | 60 · 19 ms · 113 mW | 55 · **37 mW** |
| GitHub, hasta el final de la página (*) | 30 ms · 332 mW | 20 ms · 72 mW | **12-37 mW** |
| YouTube (*) | 54 · 87 ms · 4.871 mW | **60 · 19 ms** · 1.718 mW | 59 · **672 mW** |
| Twitch, mientras carga | 3 · 946 ms · 5.009 mW | 47 · 456 ms · 3.880 mW | **57** · **725 mW** |

(*) Medidas otra vez el 1 de enero de 2027, dos o tres veces cada una; la de Brave en Wikipedia, una.

Brave dibuja con la tarjeta gráfica, que no está en esa cuenta, y Faro con el procesador. Contando el equipo entero, bajar por YouTube gasta lo mismo con los dos: 9,0 W, donde Faro gastaba 11,2 el día de
antes. Por Wikipedia son 7,5 W con Faro y 7,2 con Brave, y por GitHub, 7,4 con Faro y entre 7,3 y 8,0 con Brave. En YouTube, el JavaScript de la página necesita en Faro algo más del doble de instrucciones.

**Con la página ocupada.** Una rueda que gira mientras la página trabaja, y una lista a la que le crece lo de arriba mientras se lee. Imágenes por segundo y el parón más largo.

| Qué pasa | Antes | Faro | Brave |
|---|---|---|---|
| La página trabaja 800 ms de cada segundo | 13 · 818 ms | **60 · 17 ms** | 60 · 18 ms |
| Tiene cientos de tareas cortas pendientes | 0 · 4.000 ms | **60 · 17 ms** | 60 · 17 ms |
| Unas tarjetas que laten, puestas justo antes de ocuparse | 17 | **53** | 54 |
| Lo mismo que lo primero, pero cambia el color y no la postura | 16 · 808 ms | 16 · 808 ms | 14 · 803 ms |
| Se baja por una lista que carga más, con un vídeo en marcha | 60 · 67 ms | 60 · 46 ms | **60 · 39 ms** |
| Crece lo de arriba durante cuatro segundos | 10 saltos, de hasta 78 píxeles | **ninguno** | ninguno |

Lo que se ve responde a la rueda entre 1 y 12 milésimas de segundo después, según en qué momento del refresco de la pantalla llegue, y lo mismo con la página parada.

**Páginas que cambian.** Milisegundos que tarda un guion que cambia algo y mide después, muchas veces seguidas.

| Página | Faro 0.1.0 | Faro | Brave |
|---|---|---|---|
| Lista que crece hasta 1.000 elementos | 1.480 | **51** | 99 |
| Lista que crece hasta 4.000 | no acaba | **546** | 1.562 |
| Chat de 600 mensajes en el que entran 300 | 2.226 | 143 | **85** |
| Abrir en 100 pasos un apartado encima de 4.000 | 5.540 | 145 | **74** |
| Cambiar 400 veces un texto encima de 4.000 apartados | 1.574 | 163 | **72** |

**JavaScript:** los programas de `herramientas/velocidad` tardan de media 64 ms, frente a 15 ms en Node, que lleva el mismo motor que Chrome.

### Lo que hay que saber antes de citar estos números

- **Brave se midió sin ventana**, salvo al usar la ventana y en lo que lleva (*), y eso le ahorra trabajo. A cambio, aísla cada web en su proceso, y eso le cuesta memoria; Faro no lo hace.
- **La comparación de la portada de Twitch no es justa.** Cuando se midió, el directo que lleva arriba no arrancaba en Faro, así que hacía menos trabajo.
- **El directo de Twitch** es el mismo en los dos, uno detrás de otro, en silencio y con la ventana a la vista: dos medidas de un minuto en cada uno. No cuenta lo
  que gasta el sistema en juntar las ventanas, que es parecido.
- Una diferencia pequeña, como la de Wikipedia al abrirla, cabe en el ruido de una sola medida.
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
| Desplazar en otro hilo un dibujo con margen, sin preguntar a la página | Una página parada tres segundos, de quedarse quieta a 60 imágenes por segundo; YouTube, de 40 a 61 |
| No escribir otra vez lo que solo se ha desplazado, ni lo que se mueve donde no se ve | Desplazar GitHub, de 356 a 152 mW |
| Dibujar en la memoria que enseña la pantalla, y una vez por refresco | Desplazar una página tranquila, de 138 a 35 mW, y 60 MB menos; GitHub, de 156 a 63 |
| No despertar a la página por un observador si no ha cambiado nada | GitHub quieto, de 4 a 0 mW |
| Animar fuera de la página lo que solo se transforma o cambia de opacidad | Una rueda de carga con la página ocupada, de 13 a 60 imágenes por segundo; Wikipedia quieta, de 23 a 7 mW |
| Mirar si toca dibujar entre tarea y tarea | Una rueda con cientos de tareas cortas detrás, de parada a 60 imágenes por segundo |
| Poner los árboles de los programas en hojas de memoria aparte | Twitch recién cargado, 140 MB menos; yendo y viniendo por él, 110 |
| Guardar los elementos de un objeto de JavaScript donde los demás guardan sus datos | De 224 a 160 octetos por objeto. YouTube tras diez búsquedas, 115 MB menos |
| Que al cambiar un prototipo solo se olvide lo que depende de él | Un método heredado, después de definir doce clases, de 23,5 a 9,5 ns. Abrir YouTube, un 3 % menos de instrucciones |
| Copiar el mundo de un marco en vez de volver a prepararlo | Abrir un marco vacío, de 80 a 14 millones de instrucciones y de 4,9 a 0,9 ms. Cada uno ocupa 1,8 MB en vez de 2,6. Una portada con muchos anuncios de un mismo origen, un 44 % menos de instrucciones |
| No calcular en cada elemento estilos que solo puede enseñar un diálogo o un campo de archivo | Abrir Wikipedia, un 11 % menos de instrucciones; GitHub, un 5; YouTube, un 4,5 |
| Leer los píxeles de las imágenes al ir a dibujarlas, y soltarlos | Doscientas fotos de 1600×1000, de 1.389 a 302 MB |
| No dibujar en una ventana que no se ve | Con la pantalla bloqueada, de 15-17 a 0 mW |
| Contar por bloques la columna de cada error de JavaScript | GitHub: 145 millones de vueltas menos al abrirlo |
| No pedir los anuncios ni los programas que siguen a la gente, ni dejar sus huecos | La portada de doce periódicos, un 59 % menos de instrucciones y un 45 % menos de memoria. BBC Mundo, de 177 a 26 miles de millones y de 749 a 200 MB |
| Llamar desde código máquina a lo que va por `call`, `apply`, `get` y `set`, y no crear listas de argumentos que solo se pasan | Entre tres y siete veces menos por llamada. Abrir YouTube, un 5 % menos de instrucciones |
| Recordar en qué ámbitos está cada elemento, y volver a calcular solo lo que puede cambiar | Abrir Notion, de 128 a 31 miles de millones de instrucciones |
| No recorrer la página en cada `customElements.define`, y recordar dónde se escribe con una clave calculada | Abrir YouTube, de 28,8 a 24,4 miles de millones de instrucciones; Airbnb, de 33,0 a 27,6; GitHub, de 10,1 a 8,7 |
| Medir solo lo vigilado que puede haber cambiado | Bajar por YouTube, un 48 % menos de instrucciones; por GitHub, un 34; por Airbnb, un 63 |
| No repasar todas las cajas por un trozo de dibujo que gira, y calcular un degradado solo donde se ve | La portada de Steam, quieta, de 922 a 243 ms de procesador por segundo |
| Un solo juego de reglas para todos los componentes que llevan las mismas hojas | Mil componentes, de 855 a 112 MB y de 31,9 a 2,3 miles de millones de instrucciones |
| Recordar qué significan los últimos selectores y estilos que escriben los guiones, y no dar rodeos para llegar a la página | `querySelector`, `matches` y `closest`, entre tres y cinco veces menos. Con el anterior, abrir GitHub, un 7 % menos de instrucciones; Airbnb, un 5; YouTube, un 4 |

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
- Una web que atiende ella misma la rueda sigue siendo la que decide, y hay que esperarla. Pasa en YouTube, y no en Wikipedia, GitHub ni Twitch.
- Con la página quieta y algo pequeño que no para de moverse, Faro gasta más que Brave: 12 mW frente a 2 con una rueda de carga. Ya no pasa por la página, pero la dibuja el procesador.
- Una animación que cambia otra cosa, como el color o el tamaño, sigue esperando a la página. En Brave también.
- Lo que se anima más abajo de lo que se ve gasta como si se viera. En Brave también.
- Abrir Notion ocupa un 10 % más de memoria que antes en su momento más alto. Al acabar ocupa lo mismo.
- Abrir GitHub gasta un 5 % más que antes: algo se anima mientras carga, y ahora se dibuja 60 veces por segundo donde antes se quedaba parado.
- Una tarjeta con sombra que gira en 3D sin parar gasta un 15 % más que cuando se dibujaba aplastada, sin perspectiva. Una sencilla, un tercio menos.
- Al desplazar de lado se vuelve a dibujar todo: solo se copian los píxeles que suben o bajan.
- El código traducido ocupa sitio: unos 35 MB en YouTube y en Twitch.
