// Pregunta a CoreText, que es quien dibuja el texto en un Mac, por las fuentes del sistema: qué glifo es cada carácter, cuánto avanza, qué
// dibujo tiene y cómo queda un texto compuesto.
//
//     swiftc -O herramientas/fuentes_coretext.swift -o /tmp/coretext && /tmp/coretext > crates/font/tests/datos/coretext.json
//
// Todo va en unidades de la fuente: se pide a un tamaño igual a su em. Cada fuente es un objeto con estas claves:
//
//     archivo, cara, bytes   el tamaño del archivo dice si es la misma versión
//     nombre, ejes           su nombre PostScript, y los valores que se dan a los ejes de las variables
//     caracteres             [[carácter, glifo, avance], …]
//     glifos                 [[glifo, izquierda, abajo, derecha, arriba, área], …]: la caja es la del trazo y el área, la suma de las de sus
//                            contornos sin signo. CoreText le da la vuelta a alguno cuando cree que el diseñador se ha equivocado, y no se ve. Los
//                            que no tienen dibujo solo llevan el número
//     textos                 [[texto, escritura, [[glifo, x, y], …], ancho], …], con los glifos de izquierda a derecha

import CoreText
import Foundation

let folder = "/System/Library/Fonts/"
let pingFang = "/System/Library/PrivateFrameworks/FontServices.framework/Resources/Reserved/PingFangUI.ttc"

let latin = ["AVATAR To. We, fi ffi", "Línea “única”: 1/2 · ¿año?", "e\u{301}a\u{323}\u{302}o\u{308}"].map { ($0, "Latn") }
let greek = [("Ἀθῆναι, ΑΥΤΟ", "Grek"), ("Съешь ещё ТАУ", "Cyrl")]
let arabic = [("السلام عليكم", "Arab"), ("بِسْمِ اللَّهِ", "Arab"), ("لإلى الأمام", "Arab")]
let hebrew = [("שלום עולם", "Hebr"), ("בְּרֵאשִׁית", "Hebr")]
let hindi = [("हिन्दी क्षत्रिय", "Deva"), ("र्कि प्र ट्ठ", "Deva")]

let fonts: [(file: String, face: Int, axes: [(String, Double)], texts: [(String, String)])] = [
    ("Times.ttc", 0, [], latin + greek), ("Times.ttc", 1, [], latin), ("Helvetica.ttc", 0, [], latin + greek), ("Helvetica.ttc", 1, [], latin),
    ("Courier.ttc", 0, [], latin), ("Menlo.ttc", 0, [], latin + greek), ("HelveticaNeue.ttc", 0, [], latin), ("Monaco.ttf", 0, [], latin),
    ("Geneva.ttf", 0, [], latin), ("LucidaGrande.ttc", 0, [], latin + greek), ("Avenir Next.ttc", 0, [], latin), ("Palatino.ttc", 0, [], latin),
    ("Optima.ttc", 0, [], latin), ("Supplemental/Arial.ttf", 0, [], latin + greek), ("Supplemental/Georgia.ttf", 0, [], latin),
    ("Supplemental/Verdana.ttf", 0, [], latin), ("Supplemental/Times New Roman.ttf", 0, [], latin + greek),
    ("Supplemental/Trebuchet MS.ttf", 0, [], latin), ("Supplemental/Courier New.ttf", 0, [], latin), ("Supplemental/Impact.ttf", 0, [], latin),
    ("Supplemental/Futura.ttc", 0, [], latin), ("Supplemental/Baskerville.ttc", 0, [], latin), ("Supplemental/Didot.ttc", 0, [], latin),
    ("Supplemental/Hoefler Text.ttc", 0, [], latin), ("Supplemental/Zapfino.ttf", 0, [], latin), ("Supplemental/Papyrus.ttc", 0, [], latin),
    ("Supplemental/STIXTwoText.ttf", 0, [("wght", 550)], latin + greek),
    // Variables.
    ("SFNS.ttf", 0, [("opsz", 17), ("wght", 400)], latin + greek), ("SFNS.ttf", 0, [("opsz", 28), ("wght", 700), ("wdth", 100)], latin),
    ("SFNS.ttf", 0, [("opsz", 21.5), ("wght", 333), ("wdth", 70), ("GRAD", 450)], latin), ("SFNSItalic.ttf", 0, [("opsz", 17), ("wght", 510)], latin),
    ("SFNSMono.ttf", 0, [("wght", 600)], latin), ("NewYork.ttf", 0, [("opsz", 40), ("wght", 850)], latin), ("SFCompact.ttf", 0, [("opsz", 20), ("wght", 222)], latin),
    ("Supplemental/Skia.ttf", 0, [("wght", 1.6), ("wdth", 0.8)], latin),
    // Otras escrituras.
    ("SFArabic.ttf", 0, [("opsz", 17), ("wght", 650)], arabic), ("GeezaPro.ttc", 0, [], arabic), ("Supplemental/Baghdad.ttc", 0, [], arabic),
    ("Supplemental/Arial.ttf", 0, [], arabic + hebrew), ("SFHebrew.ttf", 0, [("opsz", 17), ("wght", 300)], hebrew), ("ArialHB.ttc", 0, [], hebrew),
    ("Kohinoor.ttc", 0, [], hindi), ("Supplemental/DevanagariMT.ttc", 0, [], hindi), ("ThonburiUI.ttc", 0, [("wght", 400)], [("น้ำที่นี่ปู่", "Thai")]),
    ("Hiragino Sans GB.ttc", 0, [], [("你好，世界。", "Hani")]), ("ヒラギノ角ゴシック W3.ttc", 0, [], [("こんにちは、世界。", "Hira")]),
    ("AppleSDGothicNeo.ttc", 0, [], [("안녕하세요, 세계", "Hang")]), (pingFang, 0, [("wght", 455)], []),
]

/// La caja de un trazo y la suma de las áreas de sus contornos. El área es la integral de `x dy - y dx` partida por dos, que en las curvas de
/// Bézier tiene una fórmula exacta. No cuentan los contornos sin
/// área, que algunas fuentes usan de ancla o dejan olvidados.
func measure(_ path: CGPath) -> (CGRect, Double) {
    var contour = CGMutablePath(), points = 0, area = 0.0, first = CGPoint.zero, last = CGPoint.zero
    var box = CGRect.null, total = 0.0
    func cross(_ a: CGPoint, _ b: CGPoint) -> Double { Double(a.x * b.y - a.y * b.x) }
    path.applyWithBlock { element in
        let p = element.pointee.points
        points += 1
        switch element.pointee.type {
        case .moveToPoint:
            contour = CGMutablePath()
            contour.move(to: p[0])
            (first, last, points, area) = (p[0], p[0], 1, 0)
        case .addLineToPoint:
            contour.addLine(to: p[0])
            area += cross(last, p[0]) / 2
            last = p[0]
        case .addQuadCurveToPoint:
            contour.addQuadCurve(to: p[1], control: p[0])
            area += (2 * cross(last, p[0]) + 2 * cross(p[0], p[1]) + cross(last, p[1])) / 6
            last = p[1]
        case .addCurveToPoint:
            contour.addCurve(to: p[2], control1: p[0], control2: p[1])
            area += (6 * cross(last, p[0]) + 3 * cross(last, p[1]) + cross(last, p[2]) + 3 * cross(p[0], p[1]) + 3 * cross(p[0], p[2])
                + 6 * cross(p[1], p[2])) / 20
            last = p[2]
        case .closeSubpath:
            total += abs(area + cross(last, first) / 2)
            // El principio, un trazo, la vuelta y el cierre.
            if points > 4 || abs(area) > 0 { box = box.union(contour.boundingBoxOfPath) }
            last = first
        @unknown default:
            fatalError("elemento desconocido")
        }
    }
    return (box, total)
}

func rounded(_ value: CGFloat, _ digits: Double = 100) -> Double {
    let value = (Double(value) * digits).rounded() / digits
    return value == 0 ? 0 : value
}

func tag(_ name: String) -> UInt32 {
    name.utf8.reduce(0) { $0 << 8 | UInt32($1) }
}

func open(_ path: String, _ face: Int, _ axes: [(String, Double)]) -> CTFont? {
    let url = URL(fileURLWithPath: path) as CFURL
    guard let list = CTFontManagerCreateFontDescriptorsFromURL(url) as? [CTFontDescriptor], face < list.count else { return nil }
    var descriptor = list[face]
    if !axes.isEmpty {
        let values = Dictionary(uniqueKeysWithValues: axes.map { (NSNumber(value: tag($0.0)), NSNumber(value: $0.1)) })
        descriptor = CTFontDescriptorCreateCopyWithAttributes(descriptor, [kCTFontVariationAttribute: values] as CFDictionary)
    }
    let em = CTFontGetUnitsPerEm(CTFontCreateWithFontDescriptor(descriptor, 10, nil))
    return CTFontCreateWithFontDescriptor(descriptor, CGFloat(em), nil)
}

/// Unos cuantos glifos repartidos por toda la fuente.
func glyphs(_ font: CTFont) -> [[Double]] {
    let count = CTFontGetGlyphCount(font), samples = min(count, 48)
    return (0..<samples).map { i in
        let glyph = CGGlyph(i * (count - 1) / max(samples - 1, 1))
        let (box, area) = CTFontCreatePathForGlyph(font, glyph, nil).map(measure) ?? (.null, 0)
        return [Double(glyph)] + (box.isNull ? [] : [box.minX, box.minY, box.maxX, box.maxY].map { rounded($0) } + [rounded(CGFloat(area), 1)])
    }
}

func characters(_ font: CTFont) -> [[Double]] {
    let ranges: [ClosedRange<UInt32>] = [0x20...0x7e, 0xa0...0xff, 0x370...0x3ff, 0x410...0x44f, 0x5d0...0x5ea, 0x620...0x64a, 0x905...0x939]
    let singles: [UInt32] = [0x2010, 0x2013, 0x2019, 0x2026, 0x20ac, 0x2122, 0xfb01, 0x3042, 0x4e00, 0xac00, 0x1d400, 0x1f600, 0x20000]
    return (ranges.flatMap { Array($0) }.enumerated().filter { $0.offset % 7 == 0 }.map(\.element) + singles).map { code in
        let units = Array(String(Character(Unicode.Scalar(code)!)).utf16)
        var found = [CGGlyph](repeating: 0, count: units.count)
        CTFontGetGlyphsForCharacters(font, units, &found, units.count)
        return [Double(code), Double(found[0]), rounded(CTFontGetAdvancesForGlyphs(font, .horizontal, found, nil, 1))]
    }
}

/// Un texto compuesto, o nada si ha hecho falta otra fuente.
func line(_ text: String, _ script: String, _ font: CTFont) -> [Any]? {
    let line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [NSAttributedString.Key(kCTFontAttributeName as String): font]))
    var placed: [[Double]] = []
    for run in CTLineGetGlyphRuns(line) as! [CTRun] {
        let attributes = CTRunGetAttributes(run) as NSDictionary
        let own = attributes[kCTFontAttributeName as String] as! CTFont
        guard CTFontCopyPostScriptName(own) == CTFontCopyPostScriptName(font) else { return nil }
        let count = CTRunGetGlyphCount(run)
        var glyphs = [CGGlyph](repeating: 0, count: count), positions = [CGPoint](repeating: .zero, count: count)
        CTRunGetGlyphs(run, CFRange(location: 0, length: 0), &glyphs)
        CTRunGetPositions(run, CFRange(location: 0, length: 0), &positions)
        placed += zip(glyphs, positions).map { [Double($0), rounded($1.x), rounded($1.y)] }
    }
    return [text, script, placed, rounded(CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)))]
}

var output: [String] = []
for (file, face, axes, texts) in fonts {
    let path = file.hasPrefix("/") ? file : folder + file
    guard let font = open(path, face, axes), let size = try? FileManager.default.attributesOfItem(atPath: path)[.size] as? Int else {
        FileHandle.standardError.write("no está \(path)\n".data(using: .utf8)!)
        continue
    }
    let entry: [String: Any] = [
        "archivo": path, "cara": face, "bytes": size, "nombre": CTFontCopyPostScriptName(font), "ejes": axes.map { [$0.0, $0.1] as [Any] },
        "caracteres": characters(font), "glifos": glyphs(font), "textos": texts.compactMap { line($0.0, $0.1, font) },
    ]
    let data = try! JSONSerialization.data(withJSONObject: entry, options: [.sortedKeys, .withoutEscapingSlashes])
    output.append(String(data: data, encoding: .utf8)!)
}
print("[\n" + output.joined(separator: ",\n") + "\n]")
