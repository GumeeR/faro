#!/usr/bin/env python3
"""Vuelca en JSON lo que sabe de Unicode la ICU de macOS y Node no enseña: cortes, bidi, anchuras y plegados.

    python3 herramientas/unicode_icu.py > datos.json

Lo usa `unicode_tablas.mjs`; no hace falta ejecutarlo a mano. No descarga nada: la biblioteca es /usr/lib/libicucore.dylib.
"""
import ctypes
import json
import sys

icu = ctypes.CDLL("/usr/lib/libicucore.dylib")
icu.u_getPropertyValueName.restype = ctypes.c_char_p
icu.u_getPropertyValueName.argtypes = [ctypes.c_int, ctypes.c_int32, ctypes.c_int]
icu.u_getBinaryPropertySet.restype = ctypes.c_void_p

ENUMS = {
    "gc": 0x1005, "bc": 0x1000, "ccc": 0x1002, "ea": 0x1004, "lb": 0x1008, "gcb": 0x1012, "wb": 0x1014, "bpt": 0x1015,
    "incb": 0x101A, "jt": 0x1007,
}
SCRIPT = 0x100A
# Apple da propiedades suyas a una parte del área de uso privado, que en otros sitios no significan nada: a toda se le pone lo que
# valga el plano 16, que también es privado y no lo toca nadie.
PRIVATE = range(0xE000, 0xF900)
LAST = 0x110000


def value_name(prop, value, choice):
    return (icu.u_getPropertyValueName(prop, value, choice) or b"").decode()


def runs(function, default):
    """Tramos [primero, último, valor] que cubren todos los códigos."""
    out = []
    for c in range(LAST):
        value = default if c in PRIVATE else function(c)
        if out and out[-1][2] == value:
            out[-1][1] = c
        else:
            out.append([c, c, value])
    return out


def enum_property(prop):
    # `ccc` se queda con el número; las demás, con el nombre corto. ICU 78 aún no da nombre a los valores de InCB.
    if prop == ENUMS["ccc"]:
        return runs(lambda c: icu.u_getIntPropertyValue(c, prop), 0)
    if prop == ENUMS["incb"]:
        names = ["None", "Consonant", "Extend", "Linker"]
    else:
        count = icu.u_getIntPropertyMaxValue(prop) + 1
        names = [value_name(prop, i, 0) or value_name(prop, i, 1) for i in range(count)]
    return runs(lambda c: names[icu.u_getIntPropertyValue(c, prop)], names[icu.u_getIntPropertyValue(0x100000, prop)])


def mapping(function):
    """Pares [código, imagen] de los que cambian."""
    return [[c, m] for c in range(LAST) if c not in PRIVATE and (m := function(c)) != c]


def full_mapping(convert):
    """Como `mapping`, con las transformaciones que dan varios caracteres. `convert(destino, origen, longitud, error)` llama a la ICU."""
    out, source, target = [], ctypes.create_string_buffer(4), ctypes.create_string_buffer(32)
    for c in range(LAST):
        if c in PRIVATE or 0xD800 <= c < 0xE000:
            continue
        units = chr(c).encode("utf-16-le")
        source.raw = units.ljust(4, b"\0")
        length = convert(target, source, len(units) // 2, ctypes.byref(ctypes.c_int(0)))
        text = target.raw[: 2 * length].decode("utf-16-le")
        if text != chr(c):
            out.append([c, [ord(x) for x in text]])
    return out


def sequences(prop):
    """Las cadenas de una propiedad de cadenas de emoji."""
    error = ctypes.c_int(0)
    get_set = icu.u_getBinaryPropertySet
    handle = ctypes.c_void_p(get_set(prop, ctypes.byref(error)))
    out, buffer = [], ctypes.create_string_buffer(128)
    for i in range(icu.uset_getItemCount(handle)):
        first, last = ctypes.c_int32(), ctypes.c_int32()
        length = icu.uset_getItem(handle, i, ctypes.byref(first), ctypes.byref(last), buffer, 64, ctypes.byref(error))
        if length >= 2:
            out.append([ord(x) for x in buffer.raw[: 2 * length].decode("utf-16-le")])
    return out


scripts = []
for value in range(icu.u_getIntPropertyMaxValue(SCRIPT) + 1):
    scripts.append([value_name(SCRIPT, value, k) for k in range(3)])

json.dump({
    "enums": {name: enum_property(prop) for name, prop in ENUMS.items()},
    "scripts": scripts,
    "upper": mapping(icu.u_toupper), "lower": mapping(icu.u_tolower), "title": mapping(icu.u_totitle),
    "fold": mapping(lambda c: icu.u_foldCase(c, 0)), 
    "fullFold": full_mapping(lambda to, source, length, error: icu.u_strFoldCase(to, 16, source, length, 0, error)),
    "fullTitle": full_mapping(lambda to, source, length, error: icu.u_strToTitle(to, 16, source, length, None, b"", error)),
    "mirror": mapping(icu.u_charMirror), "bracket": mapping(icu.u_getBidiPairedBracket),
    "sequences": sequences(71),
}, sys.stdout, separators=(",", ":"))
