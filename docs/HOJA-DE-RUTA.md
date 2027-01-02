# Hoja de ruta

Lo que falta, ordenado por lo que más se notaría al usarlo. No hay fechas.

| # | Qué | Para qué | Dificultad |
|---|---|---|---|
| 1 | Abrir antes las webs | Pide sus programas de uno en uno, no empieza a leerlas hasta tenerlas enteras y descarga también las imágenes que quedan lejos (`loading="lazy"`). Las que llevan muchos programas tardan varios segundos más que en Chrome | Media |
| 2 | Que un directo no dependa de la página | Ya se ven seguidos, pero sus datos pasan por ella: si se ocupa tres segundos, el vídeo puede pararse un instante | Media |
| 3 | Un proceso por web, encerrado por el sistema | Que una web maliciosa no pueda tocar las demás | Muy alta |
| 4 | Menos memoria por web despierta | Con doce webs abiertas ocupa un 30 % más que un Brave. Cada objeto de JavaScript pesa varias veces más que en Chrome | Alta |
| 5 | Un segundo nivel de compilación de JavaScript | Las webs con muchos guiones | Muy alta |
| 6 | Ver y cancelar descargas | Comodidad | Baja |
| 7 | WebAssembly y WebGL | Juegos, mapas en 3D y editores | Muy alta |

**Fuera de los planes:** vídeo con sistema anticopia, que exige una licencia, y saltarse las comprobaciones de los sitios que piden demostrar que no se es un robot.

## Hecho

- **Abrir webs reales:** red, HTML, CSS, JavaScript, fuentes, imágenes, dibujo y ventana.
- **Vídeo y sonido** con el chip, también por trozos y en directo, como los de Twitch.
- **Pestañas dormidas.**
- **JavaScript a código máquina** de ARM64.
- **Hacer menos trabajo:** estilos compartidos, recolocación por partes y dibujo solo de lo visible.
- **Trasladar en vez de recalcular:** al desplazar una página, y en chats y listas que crecen.
- **Desplazarse sin esperar a la página,** aunque esté ocupada, y dibujar en un hilo aparte.
- **Animar sin esperar a la página** lo que solo se transforma o cambia de opacidad, dibujar entre tarea y tarea, y que no salte lo que se está leyendo.
- **Soltar de la memoria lo que una web quita de la página,** y limpiarla cuando no se nota.
- **Seguir el ritmo de la pantalla,** sea de 60 o de 120 Hz, y dibujar en la misma memoria que enseña el sistema.
- **Perspectiva en 3D,** con las caras ordenadas por su profundidad.
- **Bloquear los anuncios y los programas que siguen a la gente,** con una lista propia.
- **Pantalla completa,** para las webs y para la ventana.
- **Que abran bien las webs más usadas.** De 54 comprobadas una a una contra Chromium, todas salvo tres.

El detalle está en el [registro de cambios](../CHANGELOG.md).
