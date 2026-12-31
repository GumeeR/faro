#!/usr/bin/env python3
"""Escribe crates/dom/src/names.rs: los nombres corrientes de HTML, SVG y MathML como constantes.

    python3 herramientas/dom_nombres.py

Un nombre que esté aquí se compara y se copia como un entero; los demás funcionan igual, pero guardan su texto. Para añadir uno
basta con ponerlo en su lista: si ya estaba en otra, no se repite. La constante se llama como el texto, en mayúsculas y con un guion
bajo donde había un guion o empezaba una mayúscula (`http-equiv` es HTTP_EQUIV y `viewBox`, VIEW_BOX).
"""
import pathlib
import re

HTML = """
a abbr acronym address applet area article aside audio b base basefont bdi bdo bgsound big blink blockquote body br button
canvas caption center cite code col colgroup command content data datalist dd del details dfn dialog dir div dl dt em embed
fencedframe fieldset figcaption figure font footer form frame frameset h1 h2 h3 h4 h5 h6 head header hgroup hr html i iframe
image img input ins isindex kbd keygen label layer legend li link listing main map mark marquee math menu menuitem meta meter
multicol nav nextid nobr noembed noframes noscript object ol optgroup option output p param picture plaintext portal pre
progress q rb rbc rp rt rtc ruby s samp script search section select selectedcontent shadow slot small source spacer span
strike strong style sub summary sup svg table tbody td template textarea tfoot th thead time title tr track tt u ul var video
wbr xmp
"""

ATRIBUTOS_HTML = """
abbr accept accept-charset accesskey action align alink allow allowfullscreen alt archive as async autocapitalize autocomplete
autocorrect autofocus autoplay axis background behavior bgcolor blocking border bordercolor bottommargin cellpadding
cellspacing char charoff charset checked cite class classid clear closedby code codebase codetype color cols colspan command
commandfor compact content contenteditable controls controlslist coords crossorigin csp data datetime declare decoding default
defer dir direction dirname disabled disablepictureinpicture disableremoteplayback download draggable elementtiming enctype
enterkeyhint event exportparts face fetchpriority for form formaction formenctype formmethod formnovalidate formtarget frame
frameborder headers height hidden high href hreflang hspace http-equiv id imagesizes imagesrcset inert inputmode integrity is
ismap itemid itemprop itemref itemscope itemtype kind label lang language leftmargin link list loading longdesc loop low
lowsrc marginheight marginwidth max maxlength media method min minlength multiple muted name nohref nomodule nonce noresize
noshade novalidate nowrap object open optimum part pattern ping placeholder playsinline popover popovertarget
popovertargetaction poster preload profile prompt property readonly referrerpolicy rel required results rev reversed
rightmargin role rows rowspan rules sandbox scheme scope scrollamount scrolldelay scrolling selected shadowrootclonable
shadowrootdelegatesfocus shadowrootmode shadowrootserializable shadowrootslotassignment shape size sizes slot span spellcheck
src srcdoc srclang srcset standby start step style summary tabindex target text title topmargin translate truespeed type
usemap valign value valuetype version vlink vspace width wrap writingsuggestions
"""

ARIA = """
aria-activedescendant aria-atomic aria-autocomplete aria-busy aria-checked aria-colcount aria-colindex aria-colspan
aria-controls aria-current aria-describedby aria-description aria-details aria-disabled aria-errormessage aria-expanded
aria-haspopup aria-hidden aria-invalid aria-keyshortcuts aria-label aria-labelledby aria-level aria-live aria-modal
aria-multiline aria-multiselectable aria-orientation aria-owns aria-placeholder aria-posinset aria-pressed aria-readonly
aria-relevant aria-required aria-roledescription aria-rowcount aria-rowindex aria-rowspan aria-selected aria-setsize aria-sort
aria-valuemax aria-valuemin aria-valuenow aria-valuetext
"""

MANEJADORES = """
onabort onafterprint onanimationcancel onanimationend onanimationiteration onanimationstart onauxclick onbeforeinput
onbeforematch onbeforeprint onbeforetoggle onbeforeunload onblur oncancel oncanplay oncanplaythrough onchange onclick onclose
oncommand oncontextmenu oncopy oncuechange oncut ondblclick ondrag ondragend ondragenter ondragleave ondragover ondragstart
ondrop ondurationchange onemptied onended onerror onfocus onfocusin onfocusout onformdata ongotpointercapture onhashchange
oninput oninvalid onkeydown onkeypress onkeyup onlanguagechange onload onloadeddata onloadedmetadata onloadstart
onlostpointercapture onmessage onmessageerror onmousedown onmouseenter onmouseleave onmousemove onmouseout onmouseover
onmouseup onmousewheel onoffline ononline onpagehide onpageshow onpaste onpause onplay onplaying onpointercancel onpointerdown
onpointerenter onpointerleave onpointermove onpointerout onpointerover onpointerup onpopstate onprogress onratechange
onrejectionhandled onreset onresize onscroll onscrollend onsearch onsecuritypolicyviolation onseeked onseeking onselect
onselectionchange onselectstart onslotchange onstalled onstorage onsubmit onsuspend ontimeupdate ontoggle ontouchcancel
ontouchend ontouchmove ontouchstart ontransitioncancel ontransitionend ontransitionrun ontransitionstart onunhandledrejection
onunload onvolumechange onwaiting onwheel
"""

SVG = """
a altGlyph altGlyphDef altGlyphItem animate animateColor animateMotion animateTransform circle clipPath defs desc discard
ellipse feBlend feColorMatrix feComponentTransfer feComposite feConvolveMatrix feDiffuseLighting feDisplacementMap
feDistantLight feDropShadow feFlood feFuncA feFuncB feFuncG feFuncR feGaussianBlur feImage feMerge feMergeNode feMorphology
feOffset fePointLight feSpecularLighting feSpotLight feTile feTurbulence filter foreignObject g glyph glyphRef image line
linearGradient marker mask metadata mpath path pattern polygon polyline radialGradient rect script set stop style svg switch
symbol text textPath title tspan use view
"""

ATRIBUTOS_SVG = """
accumulate additive alignment-baseline amplitude attributeName attributeType azimuth baseFrequency baseProfile baseline-shift
begin bias by calcMode clip clip-path clip-rule clipPathUnits color color-interpolation color-interpolation-filters cursor cx
cy d diffuseConstant display divisor dominant-baseline dur dx dy edgeMode elevation end exponent fill fill-opacity fill-rule
filter filterUnits flood-color flood-opacity font-family font-size font-size-adjust font-stretch font-style font-variant
font-weight fr from fx fy glyph-orientation-horizontal glyph-orientation-vertical gradientTransform gradientUnits href
image-rendering in in2 intercept k k1 k2 k3 k4 kernelMatrix kernelUnitLength kerning keyPoints keySplines keyTimes
lengthAdjust letter-spacing lighting-color limitingConeAngle marker-end marker-mid marker-start markerHeight markerUnits
markerWidth mask mask-type maskContentUnits maskUnits mode numOctaves offset opacity operator order orient origin overflow
paint-order path pathLength patternContentUnits patternTransform patternUnits pointer-events points pointsAtX pointsAtY
pointsAtZ preserveAlpha preserveAspectRatio primitiveUnits r radius refX refY repeatCount repeatDur requiredExtensions
requiredFeatures restart result rotate rx ry scale seed shape-rendering side spacing specularConstant specularExponent
spreadMethod startOffset stdDeviation stitchTiles stop-color stop-opacity stroke stroke-dasharray stroke-dashoffset
stroke-linecap stroke-linejoin stroke-miterlimit stroke-opacity stroke-width surfaceScale systemLanguage tableValues targetX
targetY text-anchor text-decoration text-rendering textLength to transform transform-origin unicode-bidi values vector-effect
version viewBox viewTarget visibility word-spacing writing-mode x x1 x2 xChannelSelector xlink xml xmlns y y1 y2
yChannelSelector z zoomAndPan
"""

MATHML = """
annotation annotation-xml maction maligngroup malignmark math menclose merror mfenced mfrac mglyph mi mlabeledtr
mmultiscripts mn mo mover mpadded mphantom mprescripts mroot mrow ms mspace msqrt mstyle msub msubsup msup mtable mtd mtext
mtr munder munderover none semantics
"""

ATRIBUTOS_MATHML = """
accent accentunder columnalign columnlines columnspacing columnspan definitionURL denomalign depth displaystyle encoding fence
linethickness lquote lspace mathbackground mathcolor mathsize mathvariant maxsize minsize movablelimits notation numalign
rowalign rowlines rowspacing rquote rspace scriptlevel separator separators stretchy subscriptshift superscriptshift symmetric
voffset
"""


# El elemento `clipPath` y el atributo `clip-path` darían la misma constante.
EXCEPCIONES = {"clipPath": "CLIP_PATH_ELEMENT"}


def constante(nombre: str) -> str:
    if nombre in EXCEPCIONES:
        return EXCEPCIONES[nombre]
    partido = re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", nombre)
    return partido.replace("-", "_").upper()


def main() -> None:
    listas = (HTML, ATRIBUTOS_HTML, ARIA, MANEJADORES, SVG, ATRIBUTOS_SVG, MATHML, ATRIBUTOS_MATHML)
    nombres = sorted({n for lista in listas for n in lista.split()})
    constantes = [constante(n) for n in nombres]
    repetidas = {c for c in constantes if constantes.count(c) > 1}
    assert not repetidas, f"dos nombres con la misma constante: {repetidas}"
    lineas = [
        "//! Los nombres corrientes de HTML, SVG y MathML, como constantes.",
        "//!",
        "//! Sirven en patrones: `match name { names::TD | names::TH => …, _ => … }` compara enteros.",
        "//!",
        "//! Archivo generado por `herramientas/dom_nombres.py`. No se edita a mano.",
        "",
        "use crate::name::known_names;",
        "",
        "known_names! {",
        *(f'    {c} = "{n}",' for c, n in zip(constantes, nombres)),
        "}",
    ]
    destino = pathlib.Path(__file__).parent.parent / "crates/dom/src/names.rs"
    destino.write_text("\n".join(lineas) + "\n", encoding="utf-8")
    print(f"{len(nombres)} nombres en {destino}")


if __name__ == "__main__":
    main()
