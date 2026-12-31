#!/usr/bin/env python3
"""Genera las fuentes que necesita `crates/font` y que no salen de ningún otro sitio.

    python3 herramientas/fuentes_prueba.py                          escribe las del proyecto
    python3 herramientas/fuentes_prueba.py salida.ttf clave=valor…  una variante de la primera, para hacerle preguntas a Chromium

`crates/font/tests/datos/faro-test.ttf` («Faro Test») es del estilo de Ahem: cada carácter, un cuadrado de un em exacto. Un em son 1000
unidades: sube 800 y baja 200. Las excepciones son pocas y distintas entre sí, para que una anchura equivocada se note:

    0–9               600 de ancho           i j l . , : ; ' !   500
    m w M W           1500                   espacio y U+00A0    1000, sin dibujo
    x                 de la base a 500       H                   de la base a 700
    U+0300 a U+036F   marcas de anchura cero sobre la letra anterior
    A seguida de V    200 menos, por `kern`

`crates/font/tests/datos/faro-variable.ttf` («Faro Variable») sirve para saber qué valor tiene cada eje: cada uno cambia el avance de una letra,
que por defecto mide un em. Los ejes y sus letras están en `AXES`.

`crates/font/tests/datos/faro-capas.ttf` y `faro-imagenes.ttf` tienen glifos en color, hechos con capas (`COLR`) y con imágenes (`sbix`).

`crates/font/tests/datos/faro-signos.ttf` tiene signos de puntuación chinos que ocupan medio cuadrado y se pueden estrechar con `halt`;
`faro-signos-chws.ttf` tiene además `chws`, que lo hace sola.

`crates/font/src/last-resort.ttf` solo tiene el cuadro de «carácter desconocido» y el espacio. Se usa cuando no hay ninguna otra fuente.
"""
import struct
import sys
import zlib
from pathlib import Path

EM, UP, DOWN = 1000, 800, 200


def box(advance, *corners):
    """Un glifo rectangular: avance y (izquierda, abajo, derecha, arriba)."""
    return advance, [corners] if corners else []


FULL = box(EM, 0, -DOWN, EM, UP)
SPACE = box(EM)


def test_characters():
    glyphs = {}
    blocks = [(0x21, 0x7E), (0xA1, 0x24F), (0x370, 0x3FF), (0x400, 0x4FF), (0x5D0, 0x5EA), (0x621, 0x64A), (0x2010, 0x2027), (0x2030, 0x205E),
              (0x3001, 0x303F), (0x3041, 0x3096), (0x30A1, 0x30FC), (0x4E00, 0x51FF), (0x6C00, 0x6CFF), (0xAC00, 0xACFF), (0xFF01, 0xFF5E)]
    for first, last in blocks:
        glyphs.update({c: FULL for c in range(first, last + 1) if c != 0xAD})
    glyphs.update({ord(c): box(600, 0, -DOWN, 600, UP) for c in '0123456789'})
    glyphs.update({ord(c): box(500, 0, -DOWN, 500, UP) for c in "ijl.,:;'!"})
    glyphs.update({ord(c): box(1500, 0, -DOWN, 1500, UP) for c in 'mwMW'})
    glyphs.update({c: box(0, -600, 850, -400, 950) for c in range(0x300, 0x370)})
    glyphs.update({0x20: SPACE, 0xA0: SPACE, 0x3000: SPACE, ord('x'): box(EM, 0, 0, EM, 500), ord('H'): box(EM, 0, 0, EM, 700)})
    return glyphs


def cmap(characters):
    """Formato 4 para el plano básico, que es todo lo que hay."""
    segments = []
    for c in sorted(characters):
        if segments and segments[-1][1] == c - 1:
            segments[-1][1] = c
        else:
            segments.append([c, c])
    segments.append([0xFFFF, 0xFFFF])
    count, offsets, ids = len(segments), [], []
    for i, (first, last) in enumerate(segments[:-1]):
        offsets.append(2 * (count - i) + 2 * len(ids))
        ids += [characters[c] for c in range(first, last + 1)]
    offsets.append(0)
    power = 1 << (count.bit_length() - 1)
    body = struct.pack('>4H', 2 * count, 2 * power, power.bit_length() - 1, 2 * (count - power))
    body += struct.pack(f'>{count}H', *(last for _, last in segments)) + b'\0\0' + struct.pack(f'>{count}H', *(first for first, _ in segments))
    body += struct.pack(f'>{count}H', *[0] * (count - 1), 1) + struct.pack(f'>{count}H', *offsets) + struct.pack(f'>{len(ids)}H', *ids)
    return struct.pack('>HHHHI', 0, 1, 3, 1, 12) + struct.pack('>HHH', 4, 6 + len(body), 0) + body


def outlines(glyphs):
    data, offsets = b'', [0]
    for _, boxes in glyphs:
        if boxes:
            x0, y0, x1, y1 = min(b[0] for b in boxes), min(b[1] for b in boxes), max(b[2] for b in boxes), max(b[3] for b in boxes)
            data += struct.pack('>5h', len(boxes), x0, y0, x1, y1) + struct.pack(f'>{len(boxes)}H', *(4 * i + 3 for i in range(len(boxes)))) + b'\0\0'
            data += bytes([1] * 4 * len(boxes))
            # Cada caja sube por la izquierda; las de dentro, que son huecos, van al revés.
            points = [p for i, (a, b, c, d) in enumerate(boxes) for p in ([(a, b), (a, d), (c, d), (c, b)] if i == 0 else [(a, b), (c, b), (c, d), (a, d)])]
            for axis in (0, 1):
                previous = 0
                for p in points:
                    data += struct.pack('>h', p[axis] - previous)
                    previous = p[axis]
        data += b'\0' * (-len(data) % 4)
        offsets.append(len(data))
    return data, struct.pack(f'>{len(offsets)}I', *offsets)


def names(family, others):
    texts = {1: family, 2: 'Regular', 3: family + ' 1.0', 4: family, 5: 'Version 1.0', 6: family.replace(' ', '') + '-Regular', **others}
    records, strings = b'', b''
    for key, text in texts.items():
        raw = text.encode('utf-16-be')
        records += struct.pack('>6H', 3, 1, 0x409, key, len(raw), len(strings))
        strings += raw
    return struct.pack('>3H', 0, len(texts), 6 + len(records)) + records + strings


def kern(pairs):
    count = len(pairs)
    power = 1 << (count.bit_length() - 1)
    body = struct.pack('>4H', count, 6 * power, power.bit_length() - 1, 6 * (count - power))
    body += b''.join(struct.pack('>HHh', *pair) for pair in sorted(pairs))
    return struct.pack('>HH', 0, 1) + struct.pack('>3H', 0, 6 + len(body), 1) + body


# Etiqueta, mínimo, valor por defecto y máximo; la letra a la que afecta y cuántas unidades crece por cada una del eje.
AXES = [
    ('wght', 1, 400, 1000, 'a', 1),
    ('wdth', 50, 100, 200, 'b', 5),
    ('slnt', -30, -5, 10, 'c', 20),
    ('opsz', 8, 14, 100, 'd', 10),
    ('FARO', 0, 50, 100, 'e', 10),
]


def variations(ids, glyph_count):
    """`fvar`, `HVAR` y un `gvar` que no mueve ningún punto, sin el que la fuente no cuenta como variable."""
    count = len(AXES)
    fixed = lambda v: round(v * 65536)
    fvar = struct.pack('>8H', 1, 0, 16, 2, count, 20, 0, 4 + 4 * count)
    fvar += b''.join(tag.encode() + struct.pack('>3i2H', fixed(low), fixed(default), fixed(high), 0, 256 + i)
                     for i, (tag, low, default, high, _, _) in enumerate(AXES))
    # Dos regiones por eje: la de los valores menores que el de por defecto y la de los mayores.
    regions, deltas = b'', [[0] * (2 * count) for _ in range(glyph_count)]
    for i, (_, low, default, high, letter, step) in enumerate(AXES):
        for side, (region, value) in enumerate([((-1, -1, 0), low), ((0, 1, 1), high)]):
            regions += b''.join(struct.pack('>3h', *(v * 16384 for v in (region if j == i else (0, 0, 0)))) for j in range(count))
            deltas[ids[ord(letter)]][2 * i + side] = (value - default) * step
    regions = struct.pack('>2H', count, 2 * count) + regions
    data = struct.pack('>3H', glyph_count, 2 * count, 2 * count) + struct.pack(f'>{2 * count}H', *range(2 * count))
    data += b''.join(struct.pack(f'>{2 * count}h', *row) for row in deltas)
    store = struct.pack('>HIHI', 1, 12, 1, 12 + len(regions)) + regions + data
    gvar = struct.pack('>4HI2HI', 1, 0, count, 0, 20 + 4 * (glyph_count + 1), glyph_count, 1, 20 + 4 * (glyph_count + 1)) + bytes(4 * (glyph_count + 1))
    return {b'fvar': fvar, b'HVAR': struct.pack('>2H4I', 1, 0, 20, 0, 0, 0) + store, b'gvar': gvar}


def variable_font():
    letters = {ord(letter): box(EM, 0, 0, EM, 100 * (i + 1)) for i, (*_, letter, _) in enumerate(AXES)}
    return build('Faro Variable', {0x20: SPACE, **letters}, others={256 + i: axis[0] for i, axis in enumerate(AXES)}, more=variations)


RED, GREEN, HALF_BLUE = (255, 0, 0, 255), (0, 128, 0, 255), (0, 0, 255, 128)


def layers(ids, glyph_count):
    """`COLR` y `CPAL`. La A son un cuadrado rojo, encima otro más pequeño del color del texto y encima una franja azul que deja ver lo de debajo. La B,
    un cuadrado verde y otro de un color que no existe."""
    square, small, stripe = (ids[ord(c)] for c in 'abc')
    glyphs = {'A': [(square, 0), (small, 0xFFFF), (stripe, 2)], 'B': [(square, 1), (small, 9)]}
    base, drawings = b'', []
    for letter, parts in glyphs.items():
        base += struct.pack('>3H', ids[ord(letter)], len(drawings), len(parts))
        drawings += parts
    colr = struct.pack('>2H2IH', 0, len(glyphs), 14, 14 + len(base), len(drawings)) + base + b''.join(struct.pack('>2H', *part) for part in drawings)
    colors = [RED, GREEN, HALF_BLUE]
    cpal = struct.pack('>4HIH', 0, len(colors), 1, len(colors), 14, 0) + b''.join(bytes([b, g, r, a]) for r, g, b, a in colors)
    return {b'COLR': colr, b'CPAL': cpal}


def layered_font():
    characters = {'a': box(EM, 0, -DOWN, EM, UP), 'b': box(EM, 200, 0, 800, 600), 'c': box(EM, 0, 200, EM, 400), 'A': box(EM, 0, 0, EM, 10), 'B': box(EM, 0, 0, EM, 20)}
    return build('Faro Capas', {0x20: SPACE, **{ord(c): glyph for c, glyph in characters.items()}}, more=layers)


def png(width, height, color):
    chunk = lambda tag, data: struct.pack('>I', len(data)) + tag + data + struct.pack('>I', zlib.crc32(tag + data))
    rows = (b'\0' + bytes(color) * width) * height
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>2I5B', width, height, 8, 6, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(rows, 9)) + chunk(b'IEND', b'')


def images(ids, glyph_count):
    """`sbix` con dos tamaños: el de 20 píxeles es rojo, y el de 40, verde. La A está en los dos; la B es la misma que la A; la C solo está en el
    pequeño; la D es más ancha que alta y no empieza en el origen."""
    picture = lambda x, y, *what: struct.pack('>2h', x, y) + b'png ' + png(*what)
    strikes = {
        20: {'A': picture(0, 0, 20, 20, RED), 'B': struct.pack('>2h', 0, 0) + b'dupe' + struct.pack('>H', ids[ord('A')]),
             'C': picture(0, 0, 10, 15, RED), 'D': picture(3, 2, 14, 6, RED)},
        40: {'A': picture(0, 0, 40, 40, GREEN), 'B': struct.pack('>2h', 0, 0) + b'dupe' + struct.pack('>H', ids[ord('A')]),
             'D': picture(6, 4, 28, 12, GREEN)},
    }
    tables = []
    for size, glyphs in strikes.items():
        by_id = {ids[ord(letter)]: data for letter, data in glyphs.items()}
        offsets, data = [4 + 4 * (glyph_count + 1)], b''
        for glyph in range(glyph_count):
            data += by_id.get(glyph, b'')
            offsets.append(offsets[0] + len(data))
        tables.append(struct.pack('>2H', size, 72) + struct.pack(f'>{len(offsets)}I', *offsets) + data)
    start = 8 + 4 * len(tables)
    places = [start + sum(map(len, tables[:i])) for i in range(len(tables))]
    return {b'sbix': struct.pack('>2HI', 1, 1, len(tables)) + struct.pack(f'>{len(places)}I', *places) + b''.join(tables)}


def picture_font():
    # El contorno no se ve, pero la imagen se coloca respecto a la esquina de su caja. No puede salirse de ella: Chromium la recorta.
    letters = {ord(letter): box(EM, *corners) for letter, corners in
               {'A': (0, -DOWN, EM, EM), 'B': (0, 0, EM, EM), 'C': (0, -DOWN, EM, UP), 'D': (100, 50, EM, UP)}.items()}
    return build('Faro Imagenes', {0x20: SPACE, **letters}, more=images)


OPENING, CLOSING, MIDDLE = '「（“', '」）”、。', '・：'


def spacing(features):
    """`GPOS` con `halt`, que deja en medio em los signos chinos, y tal vez `chws`, que quita 300 unidades al que cierra si detrás va uno que abre."""
    def more(ids, glyph_count):
        glyphs = lambda characters: sorted(ids[ord(c)] for c in characters)
        coverage = lambda list_: struct.pack(f'>{2 + len(list_)}H', 1, len(list_), *list_)
        # Cuánto se mueve y cuánto pierde de anchura.
        moves = {**dict.fromkeys(glyphs(OPENING), (-500, -500)), **dict.fromkeys(glyphs(CLOSING), (0, -500)), **dict.fromkeys(glyphs(MIDDLE), (-250, -500))}
        halt = struct.pack('>4H', 2, 8 + 4 * len(moves), 5, len(moves)) + b''.join(struct.pack('>2h', *moves[g]) for g in sorted(moves)) + coverage(sorted(moves))
        seconds = struct.pack('>H', len(OPENING)) + b''.join(struct.pack('>Hh', g, -300) for g in glyphs(OPENING))
        header = 10 + 2 * len(CLOSING)
        chws = struct.pack('>5H', 1, header + len(seconds), 4, 0, len(CLOSING)) + struct.pack(f'>{len(CLOSING)}H', *[header] * len(CLOSING))
        chws += seconds + coverage(glyphs(CLOSING))
        kinds = {'halt': (1, halt), 'chws': (2, chws)}
        rules = [struct.pack('>4H', kinds[f][0], 0, 1, 8) + kinds[f][1] for f in features]
        starts = [2 + 2 * len(rules) + sum(map(len, rules[:i])) for i in range(len(rules))]
        rules = struct.pack(f'>{1 + len(rules)}H', len(rules), *starts) + b''.join(rules)
        count = len(features)
        names = struct.pack('>H', count) + b''.join(f.encode() + struct.pack('>H', 2 + 6 * count + 6 * i) for i, f in enumerate(features))
        names += b''.join(struct.pack('>3H', 0, 1, i) for i in range(count))
        scripts = struct.pack('>H4sH2H', 1, b'DFLT', 8, 4, 0) + struct.pack(f'>{3 + count}H', 0, 0xFFFF, count, *range(count))
        start = 10 + len(scripts)
        return {b'GPOS': struct.pack('>5H', 1, 0, 10, start, start + len(names)) + scripts + names + rules}
    return more


def punctuation_font(family, features):
    where = {OPENING: (500, 0, 900, 800), CLOSING: (100, 0, 500, 800), MIDDLE: (300, 100, 700, 700), '漢字': (0, -DOWN, EM, UP), 'a': (0, 0, EM, 500)}
    # Cada carácter necesita un glifo distinto, y para eso basta con que cambie un poco su altura.
    characters = [(c, box_) for list_, box_ in where.items() for c in list_]
    glyphs = {ord(c): box(EM, x0, y0, x1, y1 - i) for i, (c, (x0, y0, x1, y1)) in enumerate(characters)}
    return build(family, {0x20: SPACE, 0x3000: SPACE, **glyphs}, more=spacing(features))


def build(family, characters, pairs=(), notdef=FULL, others={}, more=lambda ids, glyph_count: {}, **options):
    """Una fuente TrueType. `others` son más textos para `name`, y `more`, más tablas. `options` cambia las medidas: hhea, typo y win son tres, tres
    y dos números separados por comas."""
    three = lambda key, default: [int(v) for v in options.get(key, default).split(',')]
    hhea, typo, win = three('hhea', f'{UP},{-DOWN},0'), three('typo', f'{UP},{-DOWN},0'), three('win', f'{UP},{DOWN}')
    glyphs, ids = [notdef], {}
    for c, glyph in sorted(characters.items()):
        # El número cero es para lo que no está, aunque el dibujo sea el mismo.
        if glyph not in glyphs[1:]:
            glyphs.append(glyph)
        ids[c] = glyphs.index(glyph, 1)
    # Las letras con ajuste necesitan un glifo solo para ellas.
    for c in sorted({c for pair in pairs for c in pair[:2]}):
        ids[ord(c)] = len(glyphs)
        glyphs.append(characters[ord(c)])
    boxes = [b for _, list_ in glyphs for b in list_]
    bounds = [min(b[0] for b in boxes), min(b[1] for b in boxes), max(b[2] for b in boxes), max(b[3] for b in boxes)]
    glyf, loca = outlines(glyphs)
    selection = 0x40 | (0x80 if options.get('use_typo') else 0)
    os2 = struct.pack('>HhHHH', 4, EM, int(options.get('weight', 400)), 5, 0)
    os2 += struct.pack('>10h', 650, 600, 0, 75, 650, 600, 0, 350, 50, 300) + struct.pack('>H', int(options.get('class', 0)) << 8)
    os2 += bytes(10) + struct.pack('>4I', 1, 0, 0, 0) + b'FARO' + struct.pack('>3H', selection, min(ids), max(ids))
    os2 += struct.pack('>3h', *typo) + struct.pack('>2H', *win) + struct.pack('>II', 1, 0) + struct.pack('>hhHHH', 500, 700, 0, 32, 1)
    tables = {
        b'OS/2': os2,
        b'cmap': cmap(ids),
        b'glyf': glyf,
        b'head': struct.pack('>IIIIHHqqhhhhHHhhh', 0x10000, 0x10000, 0, 0x5F0F3CF5, 3, EM, 0, 0, *bounds, 0, 8, 2, 1, 0),
        b'hhea': struct.pack('>IhhhH', 0x10000, *hhea, 1500) + struct.pack('>11h', 0, 0, EM, 1, 0, 0, 0, 0, 0, 0, 0) + struct.pack('>H', len(glyphs)),
        b'hmtx': b''.join(struct.pack('>Hh', advance, boxes[0][0] if boxes else 0) for advance, boxes in glyphs),
        b'loca': loca,
        b'maxp': struct.pack('>I14H', 0x10000, len(glyphs), 8, 2, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0),
        b'name': names(family, others),
        b'post': struct.pack('>IIhhIIIII', 0x30000, 0, -100, 50, 0, 0, 0, 0, 0),
    }
    tables.update(more(ids, len(glyphs)))
    if pairs:
        tables[b'kern'] = kern([(ids[ord(a)], ids[ord(b)], value) for a, b, value in pairs])
    return sfnt(dict(sorted(tables.items())))


def sfnt(tables):
    def checksum(data):
        data += b'\0' * (-len(data) % 4)
        return sum(struct.unpack(f'>{len(data) // 4}I', data)) & 0xFFFFFFFF

    count = len(tables)
    power = 1 << (count.bit_length() - 1)
    directory = struct.pack('>IHHHH', 0x10000, count, 16 * power, power.bit_length() - 1, 16 * (count - power))
    start, body, head = 12 + 16 * count, b'', 0
    for tag, data in tables.items():
        if tag == b'head':
            head = start + len(body)
        directory += tag + struct.pack('>3I', checksum(data), start + len(body), len(data))
        body += data + b'\0' * (-len(data) % 4)
    font = bytearray(directory + body)
    struct.pack_into('>I', font, head + 8, 0xB1B0AFBA - checksum(bytes(font)) & 0xFFFFFFFF)
    return bytes(font)


def test_font(**options):
    return build('Faro Test', test_characters(), [('A', 'V', -200)], **options)


def main():
    if len(sys.argv) > 1:
        Path(sys.argv[1]).write_bytes(test_font(**dict(option.split('=') for option in sys.argv[2:])))
        return
    root = Path(__file__).resolve().parent.parent / 'crates/font'
    frame = (600, [(50, 0, 550, 700), (100, 50, 500, 650)])
    files = {
        'tests/datos/faro-test.ttf': test_font(),
        'tests/datos/faro-variable.ttf': variable_font(),
        'tests/datos/faro-signos.ttf': punctuation_font('Faro Signos', ['halt']),
        'tests/datos/faro-signos-chws.ttf': punctuation_font('Faro Signos Chws', ['chws', 'halt']),
        'tests/datos/faro-capas.ttf': layered_font(),
        'tests/datos/faro-imagenes.ttf': picture_font(),
        'src/last-resort.ttf': build('Faro Last Resort', {0x20: box(250)}, notdef=frame),
    }
    for name, data in files.items():
        (root / name).write_bytes(data)
        print(name, len(data), 'bytes')


if __name__ == '__main__':
    main()
