#!/usr/bin/env python3
"""Genera crates/unicode/tests/datos/bidi-niveles.json: los niveles bidireccionales que da la ICU de macOS a textos al azar.

    python3 herramientas/unicode_bidi.py

Chromium solo enseña el orden en que se ven las letras, que es el mismo con muchos niveles distintos. Aquí están los niveles.
"""
import ctypes
import json
import pathlib
import random
import re

OUT = pathlib.Path(__file__).parent / "../crates/unicode/tests/datos/bidi-niveles.json"
icu = ctypes.CDLL("/usr/lib/libicucore.dylib")
icu.ubidi_open.restype = ctypes.c_void_p
icu.ubidi_getLevels.restype = ctypes.POINTER(ctypes.c_uint8)
icu.ubidi_getLevels.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
icu.ubidi_setPara.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int32, ctypes.c_uint8, ctypes.c_void_p, ctypes.c_void_p]
handle = ctypes.c_void_p(icu.ubidi_open())
BASES = {"ltr": 0, "rtl": 1, "auto": 0xFE}

STRONG = "abאבگدA"
WEAK = "12٣٤+-,.:/%$#\u0300\u0591"
NEUTRAL = " !&()[]{}<>«»\u3008\u2329\u232a\u3009"
EXPLICIT = "\u202a\u202b\u202d\u202e\u202c\u202c\u2066\u2067\u2068\u2069\u2069\u200e\u200f\u061c\u00ad"
SEPARATORS = "\t\n\u2029\x1f"
POOLS = [STRONG + WEAK + NEUTRAL, STRONG + NEUTRAL * 2, STRONG + WEAK + NEUTRAL + EXPLICIT, STRONG + EXPLICIT + "() ",
         STRONG + WEAK + NEUTRAL + EXPLICIT + SEPARATORS]


def levels(text, base):
    error, data = ctypes.c_int(0), text.encode("utf-16-le")
    icu.ubidi_setPara(handle, data, len(text), BASES[base], None, ctypes.byref(error))
    out = icu.ubidi_getLevels(handle, ctypes.byref(error))
    return [out[i] for i in range(len(text))]


random.seed(20261230)
cases = [("".join(random.choices(POOLS[i % len(POOLS)], k=random.randint(1, 22))), base) for base in BASES for i in range(3000)]
# Anidamientos que llegan al máximo y lo pasan.
for opener in ("\u202b", "\u202a\u202b", "\u2067", "\u2066\u2067", "\u202e\u2068"):
    for depth in (30, 61, 62, 63, 64, 70, 130):
        closer = "\u202c" if opener[0] in "\u202a\u202b" else "\u2069"
        cases += [("a" + opener * depth + "bא1 " + closer * n + "cב2", base) for n in (depth // 2, depth, 3 * depth) for base in BASES]
for depth in (40, 62, 63):
    cases += [("א" + "(" * depth + "a" + ")" * depth + "b", base) for base in BASES]


def is_reliable(text, base):
    """Lo que la ICU hace a su manera no sirve de referencia."""
    # Empareja dos veces los corchetes angulares, que tienen dos códigos equivalentes, y no cambia las marcas que siguen a un paréntesis,
    # como pide la nota de la regla N0.
    if "\u3009" in text and "\u232a" in text or re.search("[\\)\\]}>»\u3009\u232a][\u00ad\u200e\u202a-\u202e]*[\u0300\u0591]", text):
        return False
    # Con varios párrafos, decide para todos a la vez si puede ahorrarse los niveles.
    return base != "auto" or not re.search("[\n\u2029\x1f]", text)


cases = [case for case in cases if is_reliable(*case)]
rows = [[text, base, levels(text, base)] for text, base in cases]
OUT.write_text("[\n" + ",\n".join(json.dumps(r, ensure_ascii=False, separators=(",", ":")) for r in rows) + "\n]\n")
