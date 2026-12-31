#!/usr/bin/env python3
"""Escribe crates/html/src/tokenizer/entities.rs: las 2 231 referencias de carácter con nombre de HTML.

    python3 herramientas/html_entidades.py

Salen de `html.entities.html5`, de la biblioteca estándar de Python, que es la tabla de la norma.
"""
import html.entities
import pathlib


def rust(texto: str) -> str:
    """Literal de Rust. Lo que no se ve o se confunde va escapado."""
    return '"' + "".join(c if c.isascii() and c.isprintable() and c not in '"\\' else f"\\u{{{ord(c):x}}}" for c in texto) + '"'


def main() -> None:
    # `&` se busca aparte, así que los nombres van sin él. El orden es el de los bytes, el que usa la búsqueda.
    tabla = sorted(html.entities.html5.items())
    assert len(tabla) == 2231
    lineas = [
        "//! Referencias de carácter con nombre: `amp;` es `&`. Las que valen también sin punto y coma salen dos veces.",
        "//!",
        "//! Archivo generado por `herramientas/html_entidades.py`. No se edita a mano.",
        "",
        "/// Nombre sin el `&` y texto por el que se cambia, por orden de nombre.",
        "#[rustfmt::skip]",
        f"pub(crate) static ENTITIES: [(&str, &str); {len(tabla)}] = [",
    ]
    fila = "   "
    for nombre, texto in tabla:
        celda = f" ({rust(nombre)}, {rust(texto)}),"
        if len(fila) + len(celda) > 120:
            lineas.append(fila)
            fila = "   "
        fila += celda
    lineas += [fila, "];"]
    destino = pathlib.Path(__file__).parent.parent / "crates/html/src/tokenizer/entities.rs"
    destino.parent.mkdir(parents=True, exist_ok=True)
    destino.write_text("\n".join(lineas) + "\n", encoding="utf-8")
    print(f"{len(tabla)} referencias en {destino}; la más larga, de {max(len(n) for n, _ in tabla)} letras")


if __name__ == "__main__":
    main()
