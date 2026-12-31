#!/usr/bin/env python3
"""Escribe crates/image/src/webp/vp8/tables.rs: las probabilidades y los pasos de cuantización de VP8 (RFC 6386).

    python3 herramientas/webp_tablas.py

Son unos tres mil números que la norma da sin fórmula. Aquí no se descarga nada: se buscan en la libwebp instalada en el equipo, reconociendo cada
tabla por cómo empieza, y se comprueba que solo aparece una vez y que lo que la rodea cuadra.
"""
import os, struct, subprocess

LIBRARY = os.path.realpath('/opt/homebrew/lib/libwebp.dylib')
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'crates', 'image', 'src', 'webp', 'vp8', 'tables.rs')
data = open(LIBRARY, 'rb').read()


def find(start, size):
    """Todas las copias de la tabla (el codificador y el decodificador llevan la suya) tienen que ser iguales."""
    found, at = set(), data.find(start)
    while at >= 0:
        found.add(data[at:at + size])
        at = data.find(start, at + 1)
    assert len(found) == 1, (start[:12], len(found))
    return found.pop()


def nested(values, shape):
    if len(shape) == 1:
        return '[' + ', '.join(map(str, values)) + ']'
    step = len(values) // shape[0]
    return '[' + ', '.join(nested(values[i * step:(i + 1) * step], shape[1:]) for i in range(shape[0])) + ']'


coefficients = find(bytes([128] * 33 + [253, 136, 254, 255, 228, 219]), 4 * 8 * 3 * 11)
updates = find(bytes([255] * 33 + [176, 246, 255]), 4 * 8 * 3 * 11)
modes = find(bytes([231, 120, 48, 89, 115, 113, 120, 152, 112]), 10 * 10 * 9)
dc = find(bytes([4, 5, 6, 7, 8, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 17]), 128)
ac = struct.unpack('<128H', find(struct.pack('<20H', *range(4, 24)), 256))
assert dc[-1] == 157 and ac[-1] == 284 and list(ac) == sorted(ac)

text = f'''//! Tablas de VP8 (RFC 6386). Las escribe `herramientas/webp_tablas.py`.

/// Con qué probabilidad cambia cada una de las probabilidades de los coeficientes (sección 13.4).
pub(super) static COEFFICIENT_UPDATES: [[[[u8; 11]; 3]; 8]; 4] = {nested(updates, (4, 8, 3, 11))};

/// Las probabilidades de los coeficientes si no cambian (sección 13.5): por tipo de bloque, banda y contexto.
pub(super) static COEFFICIENTS: [[[[u8; 11]; 3]; 8]; 4] = {nested(coefficients, (4, 8, 3, 11))};

/// Las de cada forma de predecir un bloque de 4×4, según las del bloque de arriba y el de la izquierda (sección 11.5).
pub(super) static BLOCK_MODES: [[[u8; 9]; 10]; 10] = {nested(modes, (10, 10, 9))};

/// Paso de cuantización de los coeficientes continuos (sección 14.1).
pub(super) static DC_STEPS: [u8; 128] = {nested(dc, (128,))};

/// Y el de los alternos.
pub(super) static AC_STEPS: [u16; 128] = {nested(ac, (128,))};
'''
os.makedirs(os.path.dirname(OUT), exist_ok=True)
open(OUT, 'w').write(text)
subprocess.run(['rustfmt', '--edition', '2024', '--config-path', os.path.join(os.path.dirname(OUT), '..', '..', '..', '..', '..'), OUT], check=True)
print('tables.rs escrito desde', LIBRARY)
