#!/usr/bin/env python3
"""Genera recursos/fuentes/faro-cuadros.ttf, la fuente de las pruebas de maquetación y pintado.

Cada carácter es un rectángulo de medidas exactas, al estilo de Ahem. Así la geometría no depende de las fuentes del equipo ni del
suavizado, y un fallo de maquetación no se confunde con uno de tipografía. Un em son 1000 unidades: sube 800 y baja 200.

    a, 0, ñ, א, 一…  cuadrado de 1 em              i l t f r . , : ; ! ' | ( ) [ ]  medio em de ancho
    m w M W @ %      em y medio de ancho            espacio, U+00A0 y U+3000         1 em, sin dibujo
    x                de la base a la altura de la x (500)
    p                de la base hacia abajo          É   de la base hacia arriba
    - y U+2010       medio em, una raya              …   1 em, una franja junto a la base
    U+0300 a U+036F  marcas de anchura cero sobre la letra anterior
"""
import struct
from pathlib import Path

EM, UP, DOWN = 1000, 800, 200
# (avance, rectángulo o None)
GLYPHS = [
    (1000, (0, -DOWN, 1000, UP)),    # 0 .notdef
    (1000, None),                    # 1 espacio
    (1000, (0, -DOWN, 1000, UP)),    # 2 cuadrado
    (500, (0, -DOWN, 500, UP)),      # 3 estrecho
    (1500, (0, -DOWN, 1500, UP)),    # 4 ancho
    (1000, (0, 0, 1000, 500)),       # 5 altura de la x
    (1000, (0, -DOWN, 1000, 0)),     # 6 bajo la línea de base
    (1000, (0, 0, 1000, UP)),        # 7 sobre la línea de base
    (500, (50, 200, 450, 300)),      # 8 guion
    (1000, (0, 0, 1000, 100)),       # 9 puntos suspensivos
    (0, (-600, 850, -400, 950)),     # 10 marca
]
SPACE, BOX, NARROW, WIDE, XH, BELOW, ABOVE, HYPHEN, DOTS, MARK = range(1, 11)


def characters():
    m = {}
    for a, b in [(0x21, 0x7E), (0xA1, 0x17F), (0x391, 0x3C9), (0x400, 0x45F), (0x5D0, 0x5EA), (0x621, 0x64A), (0x2013, 0x2022),
                 (0x3001, 0x3011), (0x3041, 0x3096), (0x30A1, 0x30FC), (0x4E00, 0x4EFF), (0xAC00, 0xAC7F), (0xFF01, 0xFF5E)]:
        for c in range(a, b + 1):
            m[c] = BOX
    del m[0xAD]  # el guion discrecional no tiene dibujo propio: lo pone quien parte la línea
    m.update({c: MARK for c in range(0x300, 0x370)})
    m.update({ord(c): NARROW for c in "iltfr.,:;!'|()[]"})
    m.update({ord(c): WIDE for c in 'mwMW@%'})
    m.update({0x20: SPACE, 0xA0: SPACE, 0x3000: SPACE, ord('x'): XH, ord('p'): BELOW, ord('É'): ABOVE, 0x2D: HYPHEN, 0x2010: HYPHEN, 0x2026: DOTS})
    return dict(sorted(m.items()))


def segments(chars):
    """Tramos de caracteres consecutivos."""
    out = []
    for c in chars:
        if out and out[-1][1] == c - 1:
            out[-1][1] = c
        else:
            out.append([c, c])
    return out


def cmap(m):
    groups = [(c, c, g) for c, g in m.items()]
    f12 = struct.pack('>HHIII', 12, 0, 16 + 12 * len(groups), 0, len(groups)) + b''.join(struct.pack('>III', *g) for g in groups)
    segs = segments(m) + [[0xFFFF, 0xFFFF]]
    n = len(segs)
    offsets, glyphs = [], []
    for i, (a, b) in enumerate(segs):
        if a == 0xFFFF:
            offsets.append(0)
            continue
        offsets.append(2 * (n - i) + 2 * len(glyphs))
        glyphs += [m[c] for c in range(a, b + 1)]
    power = 1 << (n.bit_length() - 1)
    body = struct.pack('>HHHH', 2 * n, 2 * power, power.bit_length() - 1, 2 * (n - power))
    body += struct.pack(f'>{n}H', *(b for _, b in segs)) + b'\0\0' + struct.pack(f'>{n}H', *(a for a, _ in segs))
    body += struct.pack(f'>{n}H', *([0] * (n - 1) + [1])) + struct.pack(f'>{n}H', *offsets) + struct.pack(f'>{len(glyphs)}H', *glyphs)
    f4 = struct.pack('>HHH', 4, 6 + len(body), 0) + body
    first = 4 + 8 * 2
    return struct.pack('>HH', 0, 2) + struct.pack('>HHI', 3, 1, first) + struct.pack('>HHI', 3, 10, first + len(f4)) + f4 + f12


def glyf():
    data, loca = b'', [0]
    for _, r in GLYPHS:
        if r:
            x0, y0, x1, y1 = r
            data += struct.pack('>hhhhh', 1, x0, y0, x1, y1) + struct.pack('>HH', 3, 0) + bytes([1] * 4)
            data += struct.pack('>hhhh', x0, 0, x1 - x0, 0) + struct.pack('>hhhh', y0, y1 - y0, 0, y0 - y1)
        data += b'\0' * (-len(data) % 4)
        loca.append(len(data))
    return data, struct.pack(f'>{len(loca)}H', *(v // 2 for v in loca))


def names():
    texts = {1: 'Faro Cuadros', 2: 'Regular', 3: 'faro-cuadros-1', 4: 'Faro Cuadros', 5: 'Version 1.0', 6: 'FaroCuadros-Regular'}
    records, strings = b'', b''
    for key, text in texts.items():
        raw = text.encode('utf-16-be')
        records += struct.pack('>HHHHHH', 3, 1, 0x409, key, len(raw), len(strings))
        strings += raw
    return struct.pack('>HHH', 0, len(texts), 6 + len(records)) + records + strings


def build():
    m = characters()
    glyphs, loca = glyf()
    n = len(GLYPHS)
    os2 = struct.pack('>HhHHH', 4, 1000, 400, 5, 0) + struct.pack('>10h', 650, 600, 0, 75, 650, 600, 0, 350, 50, 300) + struct.pack('>h', 0)
    os2 += bytes(10) + struct.pack('>4I', 1, 0, 0, 0) + b'FARO' + struct.pack('>HHH', 0xC0, min(m), min(max(m), 0xFFFF))
    os2 += struct.pack('>hhhHH', UP, -DOWN, 0, UP, DOWN) + struct.pack('>II', 1, 0) + struct.pack('>hhHHH', 500, 700, 0, 32, 1)
    tables = {
        b'OS/2': os2,
        b'cmap': cmap(m),
        b'glyf': glyphs,
        b'head': struct.pack('>IIIIHHqqhhhhHHhhh', 0x10000, 0x10000, 0, 0x5F0F3CF5, 3, EM, 0, 0, -600, -DOWN, 1500, 950, 0, 8, 2, 0, 0),
        b'hhea': struct.pack('>IhhhHhhhhhhhhhhhH', 0x10000, UP, -DOWN, 0, 1500, -600, 0, 1500, 1, 0, 0, 0, 0, 0, 0, 0, n),
        b'hmtx': b''.join(struct.pack('>Hh', adv, r[0] if r else 0) for adv, r in GLYPHS),
        b'loca': loca,
        b'maxp': struct.pack('>IHHHHHHHHHHHHHH', 0x10000, n, 4, 1, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0),
        b'name': names(),
        b'post': struct.pack('>IIhhIIIII', 0x30000, 0, -100, 50, 0, 0, 0, 0, 0),
    }

    def checksum(b):
        b += b'\0' * (-len(b) % 4)
        return sum(struct.unpack(f'>{len(b) // 4}I', b)) & 0xFFFFFFFF

    count = len(tables)
    power = 1 << (count.bit_length() - 1)
    header = struct.pack('>IHHHH', 0x10000, count, 16 * power, power.bit_length() - 1, 16 * (count - power))
    offset, directory, body = 12 + 16 * count, b'', b''
    for tag, data in tables.items():
        directory += tag + struct.pack('>III', checksum(data), offset + len(body), len(data))
        if tag == b'head':
            head_at = offset + len(body)
        body += data + b'\0' * (-len(data) % 4)
    font = bytearray(header + directory + body)
    struct.pack_into('>I', font, head_at + 8, (0xB1B0AFBA - checksum(bytes(font))) & 0xFFFFFFFF)
    return bytes(font)


if __name__ == '__main__':
    path = Path(__file__).resolve().parent.parent / 'recursos/fuentes/faro-cuadros.ttf'
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(build())
    print(f'{path.name}: {path.stat().st_size} bytes, {len(characters())} caracteres')
