# Cómo contribuir

Faro es un proyecto para aprender cómo funciona un navegador. Vale tanto un arreglo como una explicación más clara.

## Antes de empezar

1. Hace falta Rust 1.100 o posterior. La ventana solo existe en macOS; casi todo lo demás se puede compilar y probar por separado.
2. Lee el [mapa del código](README.md#3-mapa-del-código) y las [decisiones comunes](docs/DISENO.md#decisiones-que-afectan-a-todos).
3. Elige algo de los [ejercicios](README.md#7-ejercicios) o de la [hoja de ruta](docs/HOJA-DE-RUTA.md).

## Las reglas

- **Ninguna dependencia externa.** Es la gracia del proyecto.
- **`unsafe`** solo en `window`, `codec`, `native` y `js/src/vm/native`, con un `// SAFETY:` que explique cada bloque.
- **La entrada es hostil.** Nada que venga de fuera puede provocar un pánico, un cuelgue o una reserva sin límite.
- **Identificadores en inglés; documentación, comentarios y nombres de pruebas en español.**
- El resto de las convenciones está en [docs/DISENO.md](docs/DISENO.md#convenciones).

## Probar un cambio

```sh
cargo test -p faro-css            # la crate que has tocado
herramientas/comprobar.sh css     # además, formato, clippy y documentación
herramientas/comprobar.sh         # todo, antes de enviarlo
```

`cargo test` no necesita conexión ni otros programas. Para **regenerar** las respuestas de referencia hacen falta Node y un navegador con motor de
Chromium instalado: está explicado en [docs/PRUEBAS.md](docs/PRUEBAS.md).

Si arreglas un fallo, añade el caso que lo enseña. Si Faro se aparta de Chromium a propósito, apúntalo en el `diferencias.txt` que toque con su motivo:
no se borra el caso ni se cambia lo esperado.

## Si vas a acelerar algo

Un atajo necesita una prueba que lo compare con el camino largo, y una medida con webs de verdad antes y después. Lo que no gana nada se quita.
