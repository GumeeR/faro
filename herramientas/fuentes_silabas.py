#!/usr/bin/env python3
"""Genera crates/font/src/shape/scripts/tables.rs: a qué clase pertenece cada signo en las escrituras que se componen por sílabas.

    python3 herramientas/fuentes_silabas.py

Las propiedades salen de la ICU que trae macOS (/usr/lib/libicucore.dylib), sin descargar nada. Las excepciones no están en Unicode: son las
que las normas de Microsoft añaden a sus datos, y aquí se han deducido probando cada carácter con HarfBuzz, que las sigue. La prueba
`crates/font/tests/silabas.rs` comprueba, con textos al azar, que las sílabas salen iguales.
"""
import ctypes
import pathlib

icu = ctypes.CDLL("/usr/lib/libicucore.dylib")
icu.u_getPropertyValueName.restype = ctypes.c_char_p

# Números de propiedad de uchar.h.
CATEGORY, JOINING_TYPE, POSITION, SYLLABIC, BLOCK, IGNORABLE = 0x1005, 0x1007, 0x1016, 0x1017, 0x1001, 5


def value(c, p, long=1):
    return (icu.u_getPropertyValueName(p, icu.u_getIntPropertyValue(c, p), long) or b"").decode()


def spans(text):
    """Los números de una lista como `905 93a-93c`."""
    for part in text.split():
        first, _, last = part.partition("-")
        yield from range(int(first, 16), int(last or first, 16) + 1)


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


def ranges(classify):
    """Tramos (primero, último, valor) de los caracteres cuya clase no es None."""
    out = []
    for c in range(0xE0200):
        if 0xD800 <= c <= 0xF8FF or 0x30000 <= c < 0xE0000:
            continue
        v = classify(c)
        if v is None:
            continue
        if out and out[-1][1] == c - 1 and out[-1][2] == v:
            out[-1][1] = c
        else:
            out.append([c, c, v])
    return out


# --- escrituras índicas, jemer y birmano
INDIC_BLOCKS = {
    "Basic_Latin", "Latin_1_Supplement", "Devanagari", "Bengali", "Gurmukhi", "Gujarati", "Oriya", "Tamil", "Telugu", "Kannada", "Malayalam",
    "Myanmar", "Khmer", "Vedic_Extensions", "General_Punctuation", "Superscripts_And_Subscripts", "Devanagari_Extended",
    "Myanmar_Extended_A", "Myanmar_Extended_B", "Myanmar_Extended_C",
}
INDIC_CLASSES = {
    "Avagraha": "Symbol", "Bindu": "SM", "Brahmi_Joining_Number": "Placeholder", "Cantillation_Mark": "A", "Consonant": "C",
    "Consonant_Dead": "C", "Consonant_Final": "CM", "Consonant_Head_Letter": "C", "Consonant_Initial_Postfixed": "C",
    "Consonant_Killer": "M", "Consonant_Medial": "CM", "Consonant_Placeholder": "Placeholder", "Consonant_Preceding_Repha": "Repha",
    "Consonant_Subjoined": "CM", "Consonant_Succeeding_Repha": "CM", "Consonant_With_Stacker": "CS", "Gemination_Mark": "SM",
    "Invisible_Stacker": "H", "Joiner": "ZWJ", "Non_Joiner": "ZWNJ", "Nukta": "N", "Number": "Placeholder", "Number_Joiner": "Placeholder",
    "Pure_Killer": "M", "Register_Shifter": "RS", "Syllable_Modifier": "SM", "Tone_Mark": "N", "Virama": "H", "Visarga": "SM",
    "Vowel": "V", "Vowel_Dependent": "M", "Vowel_Independent": "V",
}
INDIC_EXCEPTIONS = {c: name for name, text in {
    # La `r`, que puede acabar siendo un signo sobre otra letra.
    "Ra": "930 9b0 9f0 a30 ab0 b30 bb0 c30 cb0 d30 179a 1004 101b 105a",
    "C": "a72-a73 104e",
    "N": "afb b55 1133b-1133c",
    "M": "a51",
    "MPst": "a40",
    "SM": "953-954 11301-11303 1038 1087-108d 108f 109a-109c",
    # Cifras pequeñas con que se transcribe el sánscrito en tamil.
    "SMPst": "b2-b3 2074 2082-2084",
    "A": "1ce2-1ce8 1ced 1032 1036",
    "Symbol": "a8f2-a8f7 1ce9-1cec 1cee-1cf1",
    "Placeholder": "9fc c80 d04 2015 2022 25fb-25fe 17d9 104a",
    "Circle": "25cc",
    "VS": "fe00-fe0f",
    "Robatic": "17c9-17ca 17cc", "Xgroup": "17c6 17cb 17cd-17d1", "Ygroup": "17c7-17c8 17d3 17dd",
    "As": "103a", "MH": "103e", "ML": "1060", "MR": "103c", "MW": "103d 1082", "MY": "103b 105e-105f", "PT": "1063-1064 1069-106d aa7b",
}.items() for c in spans(text)}
CONSONANTS = {"C", "CS", "Ra", "CM", "V", "Placeholder", "Circle"}

# De qué lado de la letra se dibuja la última parte de un signo.
SIDES = {
    "Left": "left", "Top": "top", "Bottom": "bottom", "Right": "right", "Bottom_And_Right": "right", "Left_And_Right": "right",
    "Top_And_Bottom": "bottom", "Top_And_Bottom_And_Left": "bottom", "Top_And_Bottom_And_Right": "right", "Top_And_Left": "top",
    "Top_And_Left_And_Right": "right", "Top_And_Right": "right",
}
# Detrás de qué va cada vocal según el lado en que se dibuja.
VOWEL_PLACES = {
    "Devanagari": {},
    "Bengali": {"right": "AfterPost"},
    "Gurmukhi": {"right": "AfterPost", "top": "AfterPost", "bottom": "AfterPost"},
    "Gujarati": {"right": "AfterPost", "bottom": "AfterPost"},
    "Oriya": {"right": "AfterPost", "top": "AfterMain"},
    "Tamil": {"right": "AfterPost", "bottom": "AfterPost"},
    "Telugu": {"right": "BeforeBelow", "top": "BeforeBelow", "bottom": "BeforeBelow"},
    "Kannada": {"right": "BeforeBelow", "top": "BeforeBelow", "bottom": "BeforeBelow"},
    "Malayalam": {"right": "AfterPost", "bottom": "AfterPost"},
}
LATE_VOWELS = set(spans("c43-c7f cc3-cd6"))


def indic(c):
    block = value(c, BLOCK)
    found = INDIC_EXCEPTIONS.get(c)
    if found is None:
        if block not in INDIC_BLOCKS and c != 0x25CC:
            return None
        found = INDIC_CLASSES.get(value(c, SYLLABIC))
    if found is None:
        return None
    side = SIDES.get(value(c, POSITION))
    place = "End"
    if found in CONSONANTS:
        place = "Base"
    elif found in ("M", "MPst"):
        if block.startswith(("Khmer", "Myanmar")):
            found = {"left": "VPre", "top": "VAbv", "bottom": "VBlw", "right": "VPst"}[side]
        elif c == 0xA51:
            place = "Below"
        elif side == "left":
            place = "LeftVowel"
        elif side == "right" and c in LATE_VOWELS:
            place = "AfterBelow"
        else:
            place = VOWEL_PLACES.get(block, {}).get(side, "AfterBelow")
    elif found in ("SM", "SMPst", "A", "Symbol"):
        place = "BeforeBelow" if c == 0xB01 else "Modifier"
    return f"C::{found}, P::{place}"


# --- compositor universal
UNIVERSAL_EXCEPTIONS = {c: name for name, text in {
    # Letras y cifras de escrituras sobre las que Unicode no dice cómo se forman las sílabas.
    "B": "f00-f01 f04-f06 1800 1880-1884 2d30-2d67 2d6f 10570-1057a 1057c-1058a 1058c-10592 10594-10595 10597-105a1 105a3-105b1 105b3-105b9 "
         "105bb-105bc 10ac6 10acb-10acc 10ae2-10ae3 10d30-10d39 10d4a-10d65 10d6f-10d85 10e80-10ea9 10eb0-10eb1 10f45 111da 16ac0-16ac9 "
         "16b00-16b2f 16f00-16f4a 16fe4 18b00-18cd5 18cff 1bc00-1bc6a 1bc70-1bc7c 1bc80-1bc88 1bc90-1bc99 1e100-1e12c 1e137-1e13d "
         "1e140-1e149 1e14e-1e14f 1e290-1e2ad 1e2c0-1e2eb 1e2f0-1e2f9 1e4d0-1e4eb 1e4f0-1e4f9 1e5d0-1e5ed 1e5f0-1e5fa 1e94b 1e950-1e959",
    # Signos de esas mismas escrituras y otros que se colocan en un lado distinto del que dice Unicode.
    "CMAbv": "1885-1886 10d27 11134 1e944-1e94a",
    "CMBlw": "f71 859-85b 18a9 10a38 10ae5-10ae6 10f82-10f85 113cf 16f4f 1bc9d-1bc9e",
    "VAbv": "f74 1a18 aab4 1112a-1112b 11131-11132 10d69-10d6d 10eab-10eac 1e4ec-1e4ef",
    "VBlw": "f72 f7a-f7d f80 aab0 aab2-aab3 aab7-aab8 aabe 11127-11129 1112d 11130 16f51-16f87 1e5ee-1e5ef",
    "VPst": "10a0c",
    "VMAbv": "7eb-7f3 7fd f86-f87 17cf 193a 1a7b-1a7c 1cf8-1cf9 aa29 10d24-10d26 11302-11303 113ce 114c1 16b30-16b36 1e130-1e136 1e2ae "
             "1e2ec-1e2ef",
    "VMBlw": "1a7f 10a0d 10f46-10f50 16f8f-16f92",
    "MAbv": "aa35",
    "MPst": "a9be 11942",
    "SUB": "11a3b-11a3e",
    "H": "2d7f",
    "HVM": "dca",
    "Sk": "1a60",
    "SMAbv": "1b6b-1b73",
    # Los jeroglíficos se agrupan en cuadros con signos propios, y en las transcripciones se rodean de corchetes.
    "G": "13000-1342f 1343c-1343f 13441-13446 13460-143fa",
    "J": "13430-13436 13439-1343b",
    "SB": "5b 7b 27e6 27e8 2e22 2e24 13437",
    "SE": "5d 7d 27e7 27e9 2e23 2e25 13438",
    "HR": "13440",
    "HM": "13447-13455",
    None: "f7f 2015 2022 25fb-25fe",
}.items() for c in spans(text)}
# Los signos védicos se comportan como acentos, y algunos adornos tibetanos, como vocales.
SYLLABIC_EXCEPTIONS = {c: name for name, text in {
    "Cantillation_Mark": "1ce2-1ce8", "Vowel_Dependent": "f18-f19 f3e-f3f", "Tone_Mark": "1ced",
}.items() for c in spans(text)}
VISIBLE_IGNORABLES = {0x115F, 0x1160, 0x3164, 0xFFA0, 0x1BCA0, 0x1BCA1, 0x1BCA2, 0x1BCA3}
ABOVE, BELOW, AFTER, BEFORE = "Abv", "Blw", "Pst", "Pre"
# Lo que se dibuja a los dos lados empieza por el izquierdo.
UNIVERSAL_SIDES = {
    "Top": ABOVE, "Bottom": BELOW, "Right": AFTER, "Left": BEFORE, "Overstruck": BELOW, "Bottom_And_Left": BELOW, "Bottom_And_Right": BELOW,
    "Top_And_Bottom": ABOVE, "Top_And_Bottom_And_Right": ABOVE, "Top_And_Right": ABOVE, "Top_And_Bottom_And_Left": BEFORE,
    "Top_And_Left": BEFORE, "Top_And_Left_And_Right": BEFORE, "Left_And_Right": BEFORE, "Visual_Order_Left": BEFORE,
}


def universal(c):
    if c in UNIVERSAL_EXCEPTIONS:
        return UNIVERSAL_EXCEPTIONS[c]
    kind, category = SYLLABIC_EXCEPTIONS.get(c) or value(c, SYLLABIC), value(c, CATEGORY, 0)
    if value(c, BLOCK) in ("Thai", "Lao", "Samaritan"):
        return None
    is_ignorable = icu.u_hasBinaryProperty(c, IGNORABLE)
    side = UNIVERSAL_SIDES.get(value(c, POSITION), "")
    if c == 0x25CC or kind in ("Number", "Consonant", "Consonant_Head_Letter", "Tone_Letter", "Vowel_Independent"):
        return "B"
    if kind == "Joiner" or is_ignorable and category in ("Mc", "Me", "Mn"):
        return "CGJ"
    if value(c, JOINING_TYPE, 0) in ("C", "D", "L", "R"):
        return "B"
    if category == "Lo" and kind in (
        "Avagraha", "Bindu", "Consonant_Final", "Consonant_Medial", "Consonant_Subjoined", "Vowel", "Vowel_Dependent",
    ):
        return "B"
    simple = {
        "Consonant_Placeholder": "GB", "Brahmi_Joining_Number": "N", "Number_Joiner": "HN", "Consonant_Subjoined": "SUB",
        "Consonant_With_Stacker": "CS", "Consonant_Preceding_Repha": "R", "Consonant_Prefixed": "R", "Virama": "H", "Invisible_Stacker": "IS",
        "Reordering_Killer": "RK", "Non_Joiner": "ZWNJ",
    }
    sided = {
        "Consonant_Final": "F", "Consonant_Succeeding_Repha": "F", "Syllable_Modifier": "FM", "Consonant_Medial": "M",
        "Consonant_Initial_Postfixed": "M", "Nukta": "CM", "Gemination_Mark": "CM", "Consonant_Killer": "CM", "Pure_Killer": "V", "Vowel": "V",
        "Vowel_Dependent": "V", "Tone_Mark": "VM", "Cantillation_Mark": "VM", "Register_Shifter": "VM", "Visarga": "VM", "Bindu": "VM",
    }
    if kind in simple:
        return simple[kind]
    if kind in sided:
        return sided[kind] + (side or AFTER)
    if is_ignorable and c not in VISIBLE_IGNORABLES and kind == "Other":
        return "WJ"
    return None


root = pathlib.Path(__file__).resolve().parent.parent
target = root / "crates/font/src/shape/scripts/tables.rs"
h = lambda c: f"0x{c:x}"
target.write_text("\n".join([
    "//! Clases de los signos en las escrituras que se componen por sílabas. Generado por `herramientas/fuentes_silabas.py`:\n//! no lo edites a mano.\n",
    "use super::syllables::{Class as C, Place as P};\nuse super::universal::Class as U;\n",
    table("INDIC", "(u32, u32, C, P)", "Escrituras índicas, jemer y birmano: primer y último carácter de cada tramo, su clase y su sitio.",
          [f"({h(a)}, {h(b)}, {v})" for a, b, v in ranges(indic)]),
    table("UNIVERSAL", "(u32, u32, U)", "Compositor universal: primer y último carácter de cada tramo y su clase. Los que faltan son de clase `O`.",
          [f"({h(a)}, {h(b)}, U::{v})" for a, b, v in ranges(universal)]),
]))
print(target, len(target.read_text()), "bytes")
