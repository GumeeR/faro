#!/usr/bin/env python3
"""Compone con HarfBuzz textos al azar de las escrituras que van por sílabas y de alguna otra complicada, para comparar.

    python3 herramientas/fuentes_silabas_casos.py > crates/font/tests/datos/harfbuzz-silabas.json

Hace falta `hb-shape`. Las letras se combinan sin ton ni son a propósito: lo difícil no son las palabras, sino lo que no lo es. Se usan cuatro
clases de fuente:

- una inventada, con un glifo por carácter y sin reglas, que enseña cómo se parte y se ordena cada sílaba en todas las escrituras;
- otras inventadas, con pocas letras y reglas al azar en las características propias de cada escritura;
- otras como las anteriores a OpenType, donde las formas de las letras árabes y las marcas tailandesas desplazadas son caracteres;
- las del sistema.

Se compone sin `kern`: HarfBuzz 14.4 lee las tablas `kerx` de formato 2 de otra manera que Chromium y que CoreText, que es la nuestra.

Cada fuente es un objeto con estas claves:

    escritura, derecha   código ISO 15924, y si va de derecha a izquierda
    caracteres           [[primero, último], …]: el glifo 1 es el primero, y así seguidos. Solo en las inventadas, que la prueba construye
    glifos, gsub         cuántos glifos tiene en total y su tabla de reglas, en hexadecimal
    archivo, cara, bytes solo en las del sistema. El tamaño del archivo dice si es la misma versión
    casos                [caracteres en hexadecimal, glifos]: de cada glifo, su número, el carácter del que sale y `!` si cortar la línea antes
                         obliga a componer otra vez
"""
import collections
import ctypes
import json
import random
import shutil
import struct
import subprocess
import tempfile

HB_SHAPE = shutil.which("hb-shape") or exit("no encuentro hb-shape")
icu = ctypes.CDLL("/usr/lib/libicucore.dylib")
icu.u_getPropertyValueName.restype = ctypes.c_char_p
icu.uscript_getShortName.restype = ctypes.c_char_p
CATEGORY, SYLLABIC = 0x1005, 0x1017
pack = struct.pack


def value(c, p, long):
    return (icu.u_getPropertyValueName(p, icu.u_getIntPropertyValue(c, p), long) or b"").decode()


def category(c):
    return value(c, CATEGORY, 0)


def syllabic(c):
    return value(c, SYLLABIC, 1)


def script_of(c):
    return icu.uscript_getShortName(icu.uscript_getScript(c, ctypes.byref(ctypes.c_int(0)))).decode()


LETTERS = collections.defaultdict(list)
for c in range(0x80, 0x1F000):
    # HarfBuzz dibuja U+180F, un selector de forma mongol, y nosotros no.
    if category(c) != "Cn" and c != 0x180F:
        LETTERS[script_of(c)].append(c)

INDIC = {
    "Deva": "dev2", "Beng": "beng", "Guru": "gur2", "Gujr": "gjr2", "Orya": "ory2", "Taml": "taml", "Telu": "tel2", "Knda": "knd2", "Mlym": "mlym",
}
# La `r`, que va por libre en casi todas, y las letras birmanas que hacen lo mismo.
RA = {0x930, 0x9B0, 0x9F0, 0xA30, 0xAB0, 0xB30, 0xBB0, 0xC30, 0xCB0, 0xD30, 0x179A, 0x101B, 0x1004, 0x105A}
UNIVERSAL = (
    "Tibt Mong Sinh Buhd Hano Tglg Tagb Limb Tale Bugi Khar Sylo Tfng Bali Nkoo Phag Cham Kali Lepc Rjng Saur Sund Egyp Java Kthi Mtei Lana Tavt "
    "Batk Brah Mand Cakm Plrd Shrd Takr Dupl Gran Khoj Sind Mahj Mani Modi Hmng Phlp Sidd Tirh Ahom Mult Adlm Bhks Marc Newa Gonm Soyo Zanb Dogr "
    "Gong Rohg Maka Medf Sogo Sogd Elym Nand Hmnp Wcho Chrs Diak Yezi Ougr Kawi"
).split()
RIGHT_TO_LEFT = set("Arab Syrc Nkoo Khar Mand Mani Phlp Adlm Rohg Sogo Sogd Elym Chrs Yezi Ougr".split())
COMMON = [0x20, 0x61, 0xA0, 0x300, 0x323, 0x200C, 0x200D, 0x25CC]
SYSTEM = [
    ("Kohinoor.ttc", 0, "Deva"), ("Supplemental/ITFDevanagari.ttc", 0, "Deva"), ("SFIndia.ttc", 1, "Deva"), ("KohinoorBangla.ttc", 0, "Beng"),
    ("KohinoorGujarati.ttc", 0, "Gujr"), ("MuktaMahee.ttc", 0, "Guru"), ("NotoSansOriya.ttc", 0, "Orya"),
    ("Supplemental/Tamil Sangam MN.ttc", 0, "Taml"), ("KohinoorTelugu.ttc", 0, "Telu"), ("NotoSansKannada.ttc", 0, "Knda"),
    ("SFIndia.ttc", 5, "Mlym"), ("NotoSansMyanmar.ttc", 0, "Mymr"), ("NotoSerifMyanmar.ttc", 0, "Mymr"),
    # Con tablas de Apple.
    ("Supplemental/DevanagariMT.ttc", 0, "Deva"), ("Supplemental/Malayalam MN.ttc", 0, "Mlym"), ("Supplemental/Khmer MN.ttc", 0, "Khmr"),
    ("Supplemental/Kailasa.ttc", 0, "Tibt"), ("Supplemental/Sinhala MN.ttc", 0, "Sinh"), ("Supplemental/Myanmar MN.ttc", 0, "Mymr"),
    # Compositor universal.
    ("Supplemental/NotoSansJavanese-Regular.otf", 0, "Java"), ("Supplemental/NotoSerifBalinese-Regular.ttf", 0, "Bali"),
    ("Supplemental/NotoSansMongolian-Regular.ttf", 0, "Mong"), ("Supplemental/NotoSansNKo-Regular.ttf", 0, "Nkoo"),
    ("Supplemental/NotoSansKharoshthi-Regular.ttf", 0, "Khar"), ("Supplemental/NotoSansSharada-Regular.ttf", 0, "Shrd"),
    ("Supplemental/NotoSansTirhuta-Regular.ttf", 0, "Tirh"), ("Supplemental/NotoSansChakma-Regular.ttf", 0, "Cakm"),
    ("Supplemental/NotoSansNewa-Regular.ttf", 0, "Newa"), ("Supplemental/NotoSansMarchen-Regular.ttf", 0, "Marc"),
    ("Supplemental/NotoSerifAhom-Regular.ttf", 0, "Ahom"), ("Supplemental/NotoSansPhagsPa-Regular.ttf", 0, "Phag"),
    ("Supplemental/NotoSansManichaean-Regular.ttf", 0, "Mani"), ("Supplemental/NotoSansCham-Regular.ttf", 0, "Cham"),
    ("Supplemental/NotoSansLepcha-Regular.ttf", 0, "Lepc"), ("Supplemental/NotoSansBatak-Regular.ttf", 0, "Batk"),
    ("Supplemental/NotoSansSyriac-Regular.ttf", 0, "Syrc"),
]
# Las letras que más dan que hacer: las árabes que se ligan, las tailandesas que suben o bajan de la línea y la marca siríaca de abreviatura.
FAVORITES = {
    "Arab": [0x644, 0x644, 0x627, 0x622, 0x623, 0x625, 0x647, 0x645, 0x628, 0x62D, 0x64A],
    "Thai": [0xE1B, 0xE1D, 0xE1F, 0xE0D, 0xE10, 0xE0E, 0xE01],
    "Syrc": [0x70F, 0x710, 0x712, 0x715, 0x718, 0x72A],
}


# --- textos
class Alphabet:
    """Los caracteres de una escritura, por lo que hacen."""

    def __init__(self, chars, rnd, favorites=()):
        self.all = chars
        letters = [c for c in chars if category(c)[0] == "L" and c != 0x61]
        self.consonants = [c for c in letters if syllabic(c) == "Consonant"]
        if len(self.consonants) < 6:
            self.consonants = letters
        self.ra = [c for c in letters if c in RA]
        # Con pocas letras distintas se repiten las combinaciones que tienen regla.
        self.few = favorites or rnd.sample(self.consonants, min(8, len(self.consonants))) + self.ra * 2
        self.marks = [c for c in chars if category(c)[0] == "M" and c not in COMMON] or letters
        self.joiners = [c for c in chars if syllabic(c) in ("Virama", "Invisible_Stacker", "Pure_Killer", "Reordering_Killer")] or self.marks
        self.controls = [c for c in (0x200C, 0x200D) if c in chars] or letters

    def text(self, rnd):
        kinds = [self.few, self.consonants, self.joiners, self.marks, self.controls, self.all]
        return [rnd.choice(rnd.choices(kinds, [37, 8, 20, 25, 5, 5])[0]) for _ in range(rnd.randint(2, 8))]


# --- fuentes inventadas
def group(chars):
    out = []
    for c in chars:
        if out and out[-1][1] == c - 1:
            out[-1][1] = c
        else:
            out.append([c, c])
    return out


def build_font(chars, glyph_count, gsub):
    """La misma que construye la prueba en Rust."""
    groups, glyph = b"", 1
    for first, last in group(chars):
        groups += pack(">3I", first, last, glyph)
        glyph += last - first + 1
    tables = {
        b"cmap": pack(">HHHHI", 0, 1, 3, 10, 12) + pack(">HHIII", 12, 0, 16 + len(groups), 0, len(groups) // 12) + groups,
        b"head": pack(">IIIIHHqqhhhhHHhhh", 0x10000, 0, 0, 0x5F0F3CF5, 3, 1024, 0, 0, 0, 0, 0, 0, 0, 8, 2, 1, 0),
        b"hhea": pack(">Ihhh", 0x10000, 800, -200, 0) + bytes(24) + pack(">H", 1),
        b"hmtx": pack(">Hh", 1000, 0) + bytes(2 * (glyph_count - 1)),
        b"maxp": pack(">IH", 0x10000, glyph_count) + bytes(26),
        b"glyf": bytes(4),
        b"loca": bytes(4 * (glyph_count + 1)),
    }
    if gsub:
        tables[b"GSUB"] = gsub
    head, body, start = pack(">IHHHH", 0x10000, len(tables), 0, 0, 0), b"", 12 + 16 * len(tables)
    for tag, data in sorted(tables.items()):
        head += tag + pack(">3I", 0, start + len(body), len(data))
        body += data + bytes(-len(data) % 4)
    return head + body


def with_offsets(head, parts):
    """Una cabecera, que se escribe sabiendo dónde queda cada parte, y las partes."""
    at, offsets = len(head([0] * len(parts))), []
    for part in parts:
        offsets.append(at)
        at += len(part)
    return head(offsets) + b"".join(parts)


def words(values):
    return b"".join(pack(">H", v) for v in values)


def coverage(glyphs):
    glyphs = sorted(set(glyphs))
    return pack(">HH", 1, len(glyphs)) + words(glyphs)


def single(changes):
    keys = sorted(changes)
    return 1, with_offsets(lambda o: words([2, o[0], len(keys)] + [changes[k] for k in keys]), [coverage(keys)])


def multiple(changes):
    keys = sorted(changes)
    parts = [coverage(keys)] + [words([len(changes[k])] + changes[k]) for k in keys]
    return 2, with_offsets(lambda o: words([1, o[0], len(keys)] + o[1:]), parts)


def ligature(changes):
    sets = collections.defaultdict(list)
    for glyphs, new in changes.items():
        sets[glyphs[0]].append(words([new, len(glyphs), *glyphs[1:]]))
    keys = sorted(sets)
    # Primero las largas.
    parts = [with_offsets(lambda o: words([len(o)] + o), sorted(sets[k], key=len, reverse=True)) for k in keys]
    return 4, with_offsets(lambda o: words([1, o[0], len(keys)] + o[1:]), [coverage(keys)] + parts)


class Rules:
    """Una tabla GSUB con reglas al azar para una escritura."""

    def __init__(self, chars, alphabet, rnd):
        self.glyph = {c: i + 1 for i, c in enumerate(chars)}
        self.next = len(chars) + 1
        self.lookups, self.features, self.rnd = [], collections.defaultdict(list), rnd
        glyphs = lambda cs: [self.glyph[c] for c in cs]
        self.letters, self.marks, self.joiners = glyphs(alphabet.consonants), glyphs(alphabet.marks), glyphs(alphabet.joiners)
        self.ra = glyphs(alphabet.ra) or self.letters[-2:]

    def new(self):
        self.next += 1
        return self.next - 1

    def add(self, tag, lookup):
        self.features[tag].append(len(self.lookups))
        self.lookups.append(lookup)

    def some(self, glyphs, share):
        return [g for g in glyphs if self.rnd.random() < share]

    def join(self, tag, sequences):
        new = {tuple(s): self.new() for s in sequences}
        if new:
            self.add(tag, ligature(new))
        return list(new.values())

    def swap(self, tag, glyphs):
        if glyphs:
            self.add(tag, single({g: self.new() for g in glyphs}))

    def split(self, tag, glyphs):
        if glyphs:
            self.add(tag, multiple({g: [self.new(), self.new()] for g in glyphs}))

    def fill(self, joins_letters):
        rnd, letters, marks, h = self.rnd, self.letters, self.marks, self.joiners[0]
        zwj = self.glyph[0x200D]
        self.join("akhn", [(rnd.choice(letters), h, rnd.choice(letters)) for _ in range(3)])
        self.join("rphf", [(r, h) for r in self.ra] + [(r, h, zwj) for r in self.ra])
        self.join("rkrf", [(c, h, self.ra[0]) for c in self.some(letters, 0.2)])
        self.join("pref", [(h, self.ra[0])] + [(h, c) for c in self.some(letters, 0.1)])
        below = self.join("blwf", [(h, c) for c in self.some(letters, 0.3)])
        self.join("half", [(c, h) for c in self.some(letters, 0.6)])
        self.join("pstf", [(h, c) for c in self.some(letters, 0.3)])
        self.join("vatu", [(c, b) for c in self.some(letters, 0.3) for b in below[:1]])
        self.join("cjct", [(rnd.choice(letters), h, rnd.choice(letters)) for _ in range(6)])
        self.split("ccmp", self.some(marks, 0.1))
        self.swap("init", self.some(marks, 0.3))
        self.swap("pres", self.some(marks, 0.2))
        self.join("abvs", [(rnd.choice(marks), rnd.choice(marks)) for _ in range(4)])
        self.join("psts", [(rnd.choice(letters), rnd.choice(marks)) for _ in range(6)])
        self.join("haln", [(c, h) for c in self.some(letters, 0.3)])
        self.swap("cfar", self.some(letters, 0.3) + below[:1])
        if joins_letters:
            for tag in ("isol", "init", "medi", "fina"):
                self.swap(tag, self.some(letters, 0.6))

    def table(self, tag):
        tags = sorted(self.features)
        records = lambda names: lambda o: words([len(o)]) + b"".join(n.encode() + pack(">H", x) for n, x in zip(names, o))
        scripts = with_offsets(records([tag]), [words([4, 0, 0, 0xFFFF, len(tags), *range(len(tags))])])
        features = with_offsets(records(tags), [words([0, len(self.features[t]), *self.features[t]]) for t in tags])
        lookups = with_offsets(lambda o: words([len(o)] + o), [words([kind, 0, 1, 8]) + data for kind, data in self.lookups])
        starts = [10, 10 + len(scripts), 10 + len(scripts) + len(features)]
        return words([1, 0] + starts) + scripts + features + lookups


# --- HarfBuzz
def shape(path, face, script, texts):
    with tempfile.NamedTemporaryFile("w", suffix=".txt", encoding="utf-8", newline="\n") as lines:
        lines.write("".join("".join(map(chr, text)) + "\n" for text in texts))
        lines.flush()
        out = subprocess.run([
            HB_SHAPE, f"--font-file={path}", f"--face-index={face}", f"--text-file={lines.name}", f"--script={script}",
            f"--direction={'rtl' if script in RIGHT_TO_LEFT else 'ltr'}", "--language=und", "--features=-kern", "--no-glyph-names",
            "--show-flags", "-O", "json",
        ], capture_output=True, text=True, check=True).stdout.splitlines()
    assert len(out) == len(texts), (path, script)
    glyphs = lambda line: " ".join(f"{g['g']}.{g['cl']}{'!' if g.get('fl', 0) & 1 else ''}" for g in json.loads(line))
    return [[" ".join(f"{c:x}" for c in text), glyphs(line)] for text, line in zip(texts, out)]


def invented(chars, glyph_count, gsub, script, texts):
    with tempfile.NamedTemporaryFile(suffix=".ttf") as file:
        file.write(build_font(chars, glyph_count, gsub))
        file.flush()
        return shape(file.name, 0, script, texts)


def plain_fonts():
    for script in [*INDIC, "Khmr", "Mymr", *UNIVERSAL]:
        rnd = random.Random(script)
        chars = sorted(set(LETTERS[script]) | set(COMMON))
        alphabet = Alphabet(chars, rnd)
        texts = [alphabet.text(rnd) for _ in range(14)]
        yield {
            "escritura": script, "derecha": script in RIGHT_TO_LEFT, "caracteres": group(chars), "glifos": len(chars) + 1, "gsub": "",
            "casos": invented(chars, len(chars) + 1, b"", script, texts),
        }


def ruled_fonts():
    tags = {**INDIC, "Khmr": "khmr", "Mymr": "mym2", "Java": "java", "Sinh": "sinh", "Lana": "lana", "Brah": "brah", "Mong": "mong", "Nkoo": "nko "}
    for script, tag in tags.items():
        rnd = random.Random(script + tag)
        # Unas pocas letras y todos los signos.
        letters = [c for c in LETTERS[script] if syllabic(c) == "Consonant" or script in ("Mong", "Nkoo") and category(c) == "Lo"]
        signs = [c for c in LETTERS[script] if category(c)[0] == "M"]
        chars = sorted({*rnd.sample(letters, 9), *(c for c in letters if c in RA), *signs, *COMMON})
        alphabet = Alphabet(chars, rnd)
        rules = Rules(chars, alphabet, rnd)
        rules.fill(joins_letters=script in UNIVERSAL)
        gsub = rules.table(tag)
        texts = [alphabet.text(rnd) for _ in range(50)]
        yield {
            "escritura": script, "derecha": script in RIGHT_TO_LEFT, "caracteres": group(chars), "glifos": rules.next, "gsub": gsub.hex(),
            "casos": invented(chars, rules.next, gsub, script, texts),
        }


def old_fonts():
    arabic = [c for c in LETTERS["Arab"] if 0x600 <= c < 0x700 or 0xFB50 <= c < 0xFF00] + [0xF201, 0xF2EE]
    windows, mac = range(0xF700, 0xF71B), range(0xF884, 0xF89F)
    for script, own in [("Arab", arabic), ("Thai", [*LETTERS["Thai"], *windows]), ("Thai", [*LETTERS["Thai"], *mac])]:
        rnd = random.Random(script + str(len(own)))
        # Entre una lam y un álef, HarfBuzz solo hace caso de U+200D si las reglas son de la fuente.
        chars = sorted({*own, *COMMON} - {0x200D})
        alphabet = Alphabet(chars, rnd, FAVORITES[script])
        texts = [alphabet.text(rnd) for _ in range(60)]
        yield {
            "escritura": script, "derecha": script in RIGHT_TO_LEFT, "caracteres": group(chars), "glifos": len(chars) + 1, "gsub": "",
            "casos": invented(chars, len(chars) + 1, b"", script, texts),
        }


def system_fonts():
    for name, face, script in SYSTEM:
        path = "/System/Library/Fonts/" + name
        data = open(path, "rb").read()
        start = struct.unpack_from(">I", data, 12 + 4 * face)[0] if data[:4] == b"ttcf" else 0
        records = [struct.unpack_from(">4s3I", data, start + 12 + 16 * i) for i in range(struct.unpack_from(">H", data, start + 4)[0])]
        offsets = {tag: at for tag, _, at, _ in records}
        rnd = random.Random(name + script)
        chars = [c for c in LETTERS[script] + COMMON if c in characters(data, offsets[b"cmap"])]
        alphabet = Alphabet(chars, rnd, FAVORITES.get(script, ()))
        texts = [alphabet.text(rnd) for _ in range(24)]
        yield {
            "escritura": script, "derecha": script in RIGHT_TO_LEFT, "archivo": path, "cara": face,
            "bytes": len(data), "casos": shape(path, face, script, texts),
        }


def characters(data, cmap):
    """Los caracteres que tiene una fuente, según sus tablas de formato 4 y 12."""
    found = set()
    for i in range(struct.unpack_from(">H", data, cmap + 2)[0]):
        at = cmap + struct.unpack_from(">I", data, cmap + 8 + 8 * i)[0]
        kind = struct.unpack_from(">H", data, at)[0]
        if kind == 12:
            for j in range(struct.unpack_from(">I", data, at + 12)[0]):
                first, last = struct.unpack_from(">II", data, at + 16 + 12 * j)
                found.update(range(first, last + 1))
        elif kind == 4:
            count = struct.unpack_from(">H", data, at + 6)[0] // 2
            ends = struct.unpack_from(f">{count}H", data, at + 14)
            starts = struct.unpack_from(f">{count}H", data, at + 16 + 2 * count)
            for first, last in zip(starts, ends):
                found.update(range(first, min(last, 0xFFFE) + 1))
    return found


fonts = [*plain_fonts(), *ruled_fonts(), *old_fonts(), *system_fonts()]
print("[\n" + ",\n".join(json.dumps(font, separators=(",", ":")) for font in fonts) + "\n]")
