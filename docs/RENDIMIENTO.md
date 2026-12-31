# Rendimiento

Lo que gasta Faro comparado con Brave, que usa el motor de Chrome, y cómo se ha llegado ahí. Los números sirven para saber dónde se gana y dónde se
pierde, no para presumir: son **una sola medida** de cada cosa, en un MacBook Air M3 con 16 GB y con las webs en directo, que cambian de un día a otro.

## Dónde está

**Procesador al abrir una web**, sumando todos los núcleos durante los primeros 16 segundos. No es lo que se espera delante de la pantalla.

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
| El mismo, desplazándolo sin parar | 150 mW | sin medir |
| Vídeo de 1080p a 60 fotogramas, % de un núcleo | **13 %** | 22 % |
| Vídeo de 4K a 60 fotogramas, % de un núcleo | **12 %** | 26 % |
| Doce webs abiertas, once sin mirar | **431 MB** (dormidas) | 981 MB |
| Doce webs abiertas y despiertas | 2.068 MB | **981 MB** |

**JavaScript:** los programas de `herramientas/velocidad` tardan de media 110 ms, frente a 23 ms en Node, que lleva el mismo motor que Chrome.

### Lo que hay que saber antes de citar estos números

- **Brave se midió sin ventana**, lo que le ahorra trabajo. A cambio, aísla cada web en su proceso, y eso le cuesta memoria; Faro no lo hace.
- **La comparación de Twitch no es justa.** Cuando se probó, el directo no arrancaba en Faro, así que hace menos trabajo.
- Una diferencia pequeña, como la de Wikipedia, cabe en el ruido de una sola medida.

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

El porqué de cada uno está en [DISENO.md](DISENO.md#decisiones-que-afectan-a-todos). Las ideas de compartir estilos y de recolocar por partes son
propias, pero se apoyan en trabajos anteriores:

- [Spineless Traversal for Layout Invalidation](https://arxiv.org/abs/2411.10659): recolocar solo lo necesario.
- [Processing XML Streams with Deterministic Automata](https://www.cs.ucdavis.edu/~green/papers/icdt03.pdf): autómatas que se construyen según hacen falta.
- [Selectores de CSS como autómatas](https://arxiv.org/pdf/1812.02989).
- [Cómo comparte estilos Stylo](https://docs.rs/crate/stylo/0.18.0/source/sharing/mod.rs), el motor de Firefox.
- [Lazy basic block versioning](https://arxiv.org/pdf/1411.0352): traducir JavaScript por trozos, según los tipos que aparecen.

## Lo que se probó y no se quedó

- **Recordar entre visitas qué JavaScript no se usó**, para no volver a leerlo. Ahorraría como mucho un 10 % en dos de las cuatro webs y obliga a guardar en
  disco un registro de lo visitado.

## Dónde no se gana nada

- Cuando el bloque que cambia mueve a los de alrededor, como en una lista que crece, se recoloca la página entera.
- El código traducido ocupa sitio: unos 35 MB en YouTube y en Twitch.
