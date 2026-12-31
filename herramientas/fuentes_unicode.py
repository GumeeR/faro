#!/usr/bin/env python3
"""Genera crates/font/src/ucd/tables.rs con las propiedades de Unicode que hacen falta para componer texto.

    python3 herramientas/fuentes_unicode.py

Los datos salen de la ICU que trae macOS (/usr/lib/libicucore.dylib), sin descargar nada.
"""
import ctypes
import pathlib

icu = ctypes.CDLL("/usr/lib/libicucore.dylib")
icu.uscript_getShortName.restype = ctypes.c_char_p
icu.u_getBidiPairedBracket.restype = ctypes.c_int32
icu.unorm2_getNFCInstance.restype = ctypes.c_void_p
icu.unorm2_getNFKCInstance.restype = ctypes.c_void_p
icu.unorm2_composePair.argtypes = [ctypes.c_void_p, ctypes.c_int32, ctypes.c_int32]
icu.unorm2_getRawDecomposition.argtypes = [ctypes.c_void_p, ctypes.c_int32, ctypes.c_void_p, ctypes.c_int32, ctypes.c_void_p]
error = ctypes.c_int(0)
nfc = icu.unorm2_getNFCInstance(ctypes.byref(error))
nfkc = icu.unorm2_getNFKCInstance(ctypes.byref(error))

# Números de propiedad de uchar.h.
CATEGORY, COMBINING, EAST_ASIAN_WIDTH, JOINING_GROUP, JOINING_TYPE = 0x1005, 0x1002, 0x1004, 0x1006, 0x1007
DECOMPOSITION_TYPE = 0x1003
EMOJI, EMOJI_PRESENTATION, EMOJI_MODIFIER_BASE, PICTOGRAPHIC = 57, 58, 60, 64
BRACKET_TYPE = 0x1015
# Sin el área de uso privado: Apple da a una parte propiedades suyas, que en otras fuentes no significan nada.
ALL = [c for c in range(0x110000) if not 0xD800 <= c <= 0xF8FF]


def prop(c, p):
    return icu.u_getIntPropertyValue(c, p)


def ranges(value):
    """Tramos (primero, último, valor) de los caracteres cuyo valor no es None."""
    out = []
    for c in ALL:
        v = value(c)
        if v is None:
            continue
        if out and out[-1][1] == c - 1 and out[-1][2] == v:
            out[-1][1] = c
        else:
            out.append([c, c, v])
    return out


def table(name, kind, doc, rows):
    lines, line = [], ""
    for row in rows:
        if len(line) + len(row) + 6 > 118:
            lines.append("    " + line.rstrip())
            line = ""
        line += row + ", "
    lines.append("    " + line.rstrip())
    body = "\n".join(lines)
    return f"/// {doc}\npub(super) static {name}: [{kind}; {len(rows)}] = [\n{body}\n];\n"


h = lambda c: f"0x{c:x}"
spans = lambda rows: [f"({h(a)}, {h(b)}, {v})" for a, b, v in rows]
plain = lambda rows: [f"({h(a)}, {h(b)})" for a, b, _ in rows]

# --- escrituras
COMMON, INHERITED, LATIN, UNKNOWN = 0, 1, 25, 103  # de uscript.h
script = {c: icu.uscript_getScript(c, ctypes.byref(error)) for c in ALL}
buffer = (ctypes.c_int32 * 64)()


def extensions(c):
    """Las escrituras en que se usa un carácter, en el orden en que las prefiere Chromium."""
    n = icu.uscript_getScriptExtensions(c, buffer, 64, ctypes.byref(error))
    # El latín, el último, porque de sus letras no hay duda.
    found = tuple(sorted(buffer[:n], key=lambda s: (s == LATIN, s)))
    own = script[c]
    if found == (own,):
        return None
    if own == INHERITED or own == COMMON and n == 1:
        return (own, *found)
    return found if own == COMMON else (own, *(s for s in found if s != own))


extended = ranges(extensions)
used = sorted({s for s in script.values()} | {s for _, _, v in extended for s in v}, key=lambda s: icu.uscript_getShortName(s))
number = {s: i for i, s in enumerate(used)}
starts = []
for c in range(0x110000):
    s = number[script.get(c, UNKNOWN)]
    if not starts or starts[-1][1] != s:
        starts.append((c, s))

# --- marcas y uniones
MARKS = {6: 0, 7: 1, 8: 2}  # Mn, Me, Mc
GROUPS = {}
icu.u_getPropertyValueName.restype = ctypes.c_char_p
for i in range(icu.u_getIntPropertyMaxValue(JOINING_GROUP) + 1):
    GROUPS[(icu.u_getPropertyValueName(JOINING_GROUP, i, 0) or b"").decode()] = i
TYPES = {b"R": "b'R'", b"D": "b'D'", b"L": "b'L'", b"C": "b'C'", b"T": "b'T'"}


def joining(c):
    group = prop(c, JOINING_GROUP)
    if group == GROUPS["Alaph"]:
        return "b'A'"
    if group == GROUPS["Dalath_Rish"]:
        return "b'H'"
    kind = icu.u_getPropertyValueName(JOINING_TYPE, prop(c, JOINING_TYPE), 0)
    # Casi todas las marcas son transparentes: se deduce de la tabla de marcas y no hace falta apuntarlas.
    if kind == b"T" and prop(c, CATEGORY) in (6, 7):
        return None
    return TYPES.get(kind)


# --- normalización
unichars = (ctypes.c_uint16 * 32)()
decompositions, compositions = [], []
for c in ALL:
    n = icu.unorm2_getRawDecomposition(nfc, c, unichars, 32, ctypes.byref(error))
    if n < 0 or 0xAC00 <= c < 0xD7A4:  # las sílabas coreanas se calculan
        continue
    parts = [ord(x) for x in bytes(unichars)[: n * 2].decode("utf-16-le")]
    a, b = (parts + [0])[:2]
    decompositions.append(f"({h(c)}, {h(a)}, {h(b)})")
    if b and icu.unorm2_composePair(nfc, a, b) == c:
        compositions.append((a, b, c))
compositions.sort()

# --- formas de presentación árabes, que están en Unicode como caracteres aparte
ISOLATED, FINAL, INITIAL, MEDIAL = range(4)
FORMS = {b"Iso": ISOLATED, b"Fin": FINAL, b"Init": INITIAL, b"Med": MEDIAL}


def presentation(c):
    """La forma que es un carácter y las letras de las que sale."""
    form = FORMS.get(icu.u_getPropertyValueName(DECOMPOSITION_TYPE, prop(c, DECOMPOSITION_TYPE), 0))
    n = icu.unorm2_getRawDecomposition(nfkc, c, unichars, 32, ctypes.byref(error))
    return form, list(unichars[: max(n, 0)])


arabic_forms = {}
for c in range(0xFB50, 0xFEFD):
    form, letters = presentation(c)
    if form is not None and len(letters) == 1:
        arabic_forms.setdefault(letters[0], [0, 0, 0, 0])[form] = c
# De los cientos de ligaduras que hay, HarfBuzz usa estas (se ha visto probándolas todas). Las dos últimas son de uso privado.
arabic_ligatures = []
for part in "fd88 fc08 fc0e fc12 fc32 fc3f-fc44 fc4e fc6a fc6d fc6f-fc70 fc73 fc75 fc86 fc8f fc91 fc94 fc9c-fc9f fca1-fca4 fca8 fcaa fcac fcb0 fcc9-fcd3 "\
        "fcd5 fcda-fcdd fd30 fef5-fefc".split():
    first, _, last = part.partition("-")
    for c in range(int(first, 16), int(last or first, 16) + 1):
        form, letters = presentation(c)
        shapes = [MEDIAL] * len(letters)
        if form in (ISOLATED, INITIAL):
            shapes[0] = INITIAL
        if form in (ISOLATED, FINAL):
            shapes[-1] = FINAL
        parts = [arabic_forms[letter][shape] for letter, shape in zip(letters, shapes)]
        arabic_ligatures.append((parts, c))
arabic_ligatures.append(([0xFEDF, 0xFEE0, 0xFEEA], 0xF201))
# La marca de consonante doble y la vocal que lleva encima.
arabic_mark_ligatures = [([0x651, presentation(c)[1][1]], c) for c in (0xFC5E, 0xFC60, 0xFC61, 0xFC62)] + [([0x651, 0x64B], 0xF2EE)]


def delimiter(c):
    kind = {20: 0, 21: 1}.get(prop(c, CATEGORY))  # Ps, Pe
    return None if kind is None else kind + 2 * (prop(c, EAST_ASIAN_WIDTH) in (3, 5))


mirrors = [(c, icu.u_charMirror(c)) for c in ALL if icu.u_charMirror(c) != c]
flag = lambda p: plain(ranges(lambda c: True if icu.u_hasBinaryProperty(c, p) else None))

out = [
    "//! Tablas de Unicode. Generado por `herramientas/fuentes_unicode.py`: no lo edites a mano.\n",
    table("SCRIPT_CODES", "&[u8; 4]", "Códigos ISO 15924 de las escrituras; las demás tablas usan su posición aquí.",
          [f'b"{icu.uscript_getShortName(s).decode()}"' for s in used]),
    table("SCRIPTS", "(u32, u8)", "Dónde empieza cada tramo de caracteres de la misma escritura.",
          [f"({h(c)}, {s})" for c, s in starts]),
    table("SCRIPT_EXTENSIONS", "(u32, u32, &[u8])", "Caracteres que comparten varias escrituras, por orden de preferencia.",
          [f"({h(a)}, {h(b)}, &[{', '.join(str(number[s]) for s in v)}])" for a, b, v in extended]),
    table("MARKS", "(u32, u32, u8)", "Marcas: 0 si no ocupan sitio, 1 si envuelven y 2 si ocupan sitio.",
          spans(ranges(lambda c: MARKS.get(prop(c, CATEGORY))))),
    table("COMBINING_CLASSES", "(u32, u32, u8)", "Clases de combinación distintas de cero.",
          spans(ranges(lambda c: prop(c, COMBINING) or None))),
    table("DIGITS", "(u32, u32)", "Cifras decimales de todas las escrituras.",
          plain(ranges(lambda c: True if prop(c, CATEGORY) == 9 else None))),
    table("JOINING", "(u32, u32, u8)", "Cómo se une cada letra con sus vecinas. `A` y `H` son dos casos propios del siríaco.",
          spans(ranges(joining))),
    table("DECOMPOSITIONS", "(u32, u32, u32)", "Descomposición canónica en dos; el segundo es cero si es uno solo.", decompositions),
    table("COMPOSITIONS", "(u32, u32, u32)", "Pareja y carácter compuesto, por orden de pareja.",
          [f"({h(a)}, {h(b)}, {h(c)})" for a, b, c in compositions]),
    table("ARABIC_FORMS", "(u32, [u32; 4])", "Letras árabes y los caracteres que son sus formas aislada, final, inicial y media, o cero.",
          [f"({h(c)}, [{', '.join(h(x) for x in forms)}])" for c, forms in sorted(arabic_forms.items())]),
    table("ARABIC_LIGATURES", "(&[u32], u32)", "Ligaduras de formas árabes.",
          [f"(&[{', '.join(map(h, parts))}], {h(c)})" for parts, c in arabic_ligatures]),
    table("ARABIC_MARK_LIGATURES", "(&[u32], u32)", "Ligaduras de marcas árabes.",
          [f"(&[{', '.join(map(h, parts))}], {h(c)})" for parts, c in arabic_mark_ligatures]),
    table("MIRRORS", "(u32, u32)", "Signos que se reflejan de derecha a izquierda.", [f"({h(a)}, {h(b)})" for a, b in mirrors]),
    table("BRACKETS", "(u32, u32)", "Signos que se abren y se cierran por parejas.",
          [f"({h(c)}, {h(icu.u_getBidiPairedBracket(c))})" for c in ALL if prop(c, BRACKET_TYPE) == 1]),
    table("DELIMITERS", "(u32, u32, u8)", "Signos que abren (0) y que cierran (1), más 2 si ocupan el ancho de una letra china.",
          spans(ranges(delimiter))),
    table("EMOJI", "(u32, u32)", "Caracteres que pueden ser un emoji.", flag(EMOJI)),
    table("EMOJI_PRESENTATION", "(u32, u32)", "Los que son un emoji en color mientras no se diga otra cosa.", flag(EMOJI_PRESENTATION)),
    table("EMOJI_MODIFIER_BASES", "(u32, u32)", "Los que admiten un tono de piel detrás.", flag(EMOJI_MODIFIER_BASE)),
    table("PICTOGRAPHIC", "(u32, u32)", "Los que se pueden unir en una secuencia, incluidos los reservados para el futuro.", flag(PICTOGRAPHIC)),
]
root = pathlib.Path(__file__).resolve().parent.parent
target = root / "crates/font/src/ucd/tables.rs"
target.parent.mkdir(exist_ok=True)
target.write_text("\n".join(out))
print(target, len(target.read_text()), "bytes")
