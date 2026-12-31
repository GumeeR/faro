#!/usr/bin/env node
// Compara el árbol que construye `faro-html` con el de Chromium en páginas aleatorias, y el HTML y el XML en que lo vuelve a convertir. Reduce
// cada diferencia a lo mínimo.
//
//   node herramientas/html_azar.mjs [--casos 2000] [--semilla 1] [--piezas 14] [--fallos 10] [--solo documento|fragmento|guiones] [--tema select|huecos|hondo]
//
// Un caso es una lista de piezas (etiquetas, textos, comentarios, trozos rotos) que salen de una gramática pensada para romper cosas: anidar mal,
// cerrar lo que no toca, meter tablas en formularios y SVG en tablas. Una tercera parte se analiza como `innerHTML` de un elemento cualquiera
// y otra con los guiones activados. Los casos que valga la pena conservar se copian a crates/html/tests/datos/arbol/.
import { spawnSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { arbolesDeChromium, cuelgaChromium } from './html_oraculo.mjs';

const opciones = { casos: 2000, semilla: 1, piezas: 14, fallos: 10, solo: '', tema: '' };
for (let i = 2; i < process.argv.length; i += 2) opciones[process.argv[i].slice(2)] = Number(process.argv[i + 1]) || process.argv[i + 1];

const RAIZ = join(dirname(fileURLToPath(import.meta.url)), '..');

/** Lo mismo que `arbolesDeChromium`, con Faro. */
function arbolesDeFaro(casos) {
  const r = spawnSync('cargo', ['run', '-q', '-p', 'faro-html', '--example', 'arbol', '--', '--lote'], { cwd: RAIZ, input: JSON.stringify(casos), maxBuffer: 1 << 30 });
  if (r.status !== 0) throw new Error(r.stderr.toString().slice(-3000));
  return JSON.parse(r.stdout.toString());
}

// ------------------------------------------------------------------ gramática
function azar(semilla) {
  let s = semilla >>> 0;
  const f = () => { s = (s + 0x6d2b79f5) >>> 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t ^= t + Math.imul(t ^ (t >>> 7), 61 | t); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  for (let i = 0; i < 5; i++) f();
  return { hasta: (n) => Math.floor(f() * n), uno: (l) => l[Math.floor(f() * l.length)], si: (p) => f() < p };
}
const lista = (s) => s.trim().split(/\s+/);
const GRUPOS = [
  [6, lista('p div span li ul ol dl dt dd h1 h2 section address article pre blockquote center menu details summary dialog search')],
  [6, lista('b i a font nobr em u strong code s small tt big strike')],
  [6, lista('table tr td th tbody thead tfoot caption colgroup col')],
  [3, lista('select option optgroup input button textarea form label fieldset legend keygen datalist output selectedcontent hr')],
  [3, lista('svg math foreignObject desc title mi mo mn ms mtext annotation-xml mglyph malignmark g path rect mrow semantics')],
  [2, lista('html head body frameset frame noframes title base link meta style script noscript template')],
  [2, lista('br hr img image embed area wbr param source track input')],
  [2, lista('object applet marquee iframe noembed xmp plaintext listing ruby rb rt rtc rp x-y foo isindex command basefont bgsound')],
];
const TODOS = GRUPOS.flatMap(([peso, nombres]) => Array.from({ length: peso * 20 }, (_, i) => nombres[i % nombres.length]));
const ATRIBUTOS = ['a=1', 'class="x y"', "id='k'", 'b', 'type=hidden', 'type=text', 'encoding="text/html"', 'encoding=application/xhtml+xml', 'color=red', 'size=2', 'face', 'xlink:href="#q"', 'xml:lang=es', 'xmlns="http://www.w3.org/2000/svg"', 'xmlns:xlink=x', 'viewBox="0 0 1 1"',
  'definitionURL=u', 'preserveaspectratio=none', 'a=2', 'A=3', 'href="?a&copy=1&amp;b&notit;"', '"', "'", '=x', '/', 'a/b', 'x"y', 'selected', 'multiple', 'disabled', 'form=f', 'shadowrootmode=open', 'for=x', 'slot=s', 'title="&lt;>"', 'value=a&nbsp;b', 'a=\0', 'ñ=ñ', 'on<x=1'];
const TEXTOS = ['x', 'yy', ' ', '\n', '\n\n', '  z ', '\t', 'a b', '&amp;', '&nbsp;', '&#32;', '&#10;', '&#0;', '&notin;', '&notit;', '&copy', '&#x41;', '\0', 'ñ', '😀', '\r\n', '\r', '&#13;', '&', '&#', '&#x', '&#xZ', 'a\0b', ' \0 '];
const RAREZAS = ['<!--c-->', '<!---->', '<!-->', '<!--->', '<!--a--!>', '<!-- x -- y -->', '<!x>', '<!>', '</>', '</ x>', '<?pi dato?>', '<?a>', '<?xml v?>', '<![CDATA[q]]>', '<![CDATA[a]]b]]>', '<!DOCTYPE html>', '<!DOCTYPE>', '<', '<<', '</', '<3', '< p>', '<p<b>', '</p/>', '</b x=1>', '<!-- <p> -->', '<![CDATA[ ]]>',
  '<script>a<!--b<script>c</script>d--></script>', '<script>1<2</script>', '<style>a<b></style>', '<title>t<b>&amp;</title>', '<textarea>\n\nq</textarea>', '<pre>\n\nw', '<a href=1>', '<b><p></b>', '<table><td>', '</table>', '<svg><title>', '<math><mi>', '</select>', '<svg/>', '<math/>', '<br/>', '<p/>', '<path/>', '<script/>'];

/** `nombres`: las etiquetas de este caso. Con pocas, chocan más entre sí. */
function pieza(r, abiertas, nombres) {
  const caso = r.hasta(100);
  if (caso < 48) {
    const nombre = r.uno(nombres);
    abiertas.push(nombre);
    let t = '<' + (r.si(0.04) ? nombre.toUpperCase() : nombre);
    while (r.si(0.25)) t += ' ' + r.uno(ATRIBUTOS);
    return t + (r.si(0.06) ? '/>' : r.si(0.01) ? '' : '>');
  }
  if (caso < 72) {
    const nombre = abiertas.length && r.si(0.75) ? r.si(0.5) ? abiertas.pop() : r.uno(abiertas) : r.uno(nombres);
    return '</' + nombre + (r.si(0.03) ? ' a=1' : '') + '>';
  }
  return caso < 90 ? r.uno(TEXTOS) : r.uno(RAREZAS);
}

/** Vocabularios para lo que en una mezcla de todo casi nunca coincide. Cada uno: probabilidad de sacar una pieza de aquí, y las piezas. */
const TEMAS = {
  select: [0.8, ['<select>', '<select>', '<select multiple>', '<select size=3>', '<selectedcontent>', '<selectedcontent>', '<selectedcontent>v</selectedcontent>', '</selectedcontent>', '<option>', '<option>', '<option selected>', '<option disabled>', '<option>uno</option>', '<option selected>dos</option>', '</option>', '<optgroup>', '<optgroup disabled>', '</optgroup>', '<button>', '</button>',
    '<datalist>', '<hr>', '<input>', '</select>', '</select>', 'x', 'y', '<b>', '</b>', '<div>', '</div>', '<p>', '<template>', '</template>', '<table><tr><td>', '</table>']],
  huecos: [0.85, ['<?marker name="x"?>', '<?marker name="x"?>', '<?marker name="y"?>', '<?start name="x"?>', '<?start name="y"?>', '<?start?>', '<?end?>', '<?end?>', '<?end name="x"?>', '<template for=x>', '<template for=x>', '<template for=y>', '<template>', '</template>', '</template>', '<template for=x>n</template>', '<template for=y>m</template>', '<div>', '</div>', '<div>', '</div>', 'a', 'b', '<b>', '</b>',
    '<p>', '</p>', '<table>', '<tr>', '<td>', '</table>', '<svg>', '<desc>', '</svg>', '<body>', '<li>', '<!--c-->']],
  hondo: [0.7, ['<div>'.repeat(300), '<div>'.repeat(480), '<b><p>'.repeat(130), '<span>'.repeat(510), '</div>'.repeat(200), '</span>'.repeat(250), '<table><tr><td>'.repeat(90), '<svg>' + '<g>'.repeat(505), '<ul><li>'.repeat(200), '</table>', '</b>', '</p>', '<b>', '<i>', '<p>', 'x', 'y', '<table>', '<tr>', '<td>', '</svg>', '<a>', '<br>', '<!--c-->', '<template>', '<select><option>', '<button>', '<form>', '</form>']],
};

const CONTEXTOS = lista('div p td tr table tbody colgroup caption select option optgroup template html head body frameset title textarea script style noscript button form a b li ul span object')
  .concat(['svg svg', 'svg g', 'svg foreignObject', 'svg desc', 'svg title', 'math math', 'math mi', 'math annotation-xml', 'svg style', 'math mrow', 'svg p', 'math p']);

function caso(semilla) {
  const r = azar(semilla), abiertas = [], piezas = [];
  const cuantas = 1 + r.hasta(opciones.piezas);
  const tipo = opciones.solo || r.uno(['documento', 'fragmento', 'guiones']);
  if (tipo !== 'fragmento' && r.si(0.3)) piezas.push('<!DOCTYPE html>');
  const nombres = r.si(0.5) ? TODOS : Array.from({ length: 2 + r.hasta(8) }, () => r.uno(TODOS));
  const [peso, propias] = TEMAS[opciones.tema] ?? [0, []];
  for (let i = 0; i < cuantas; i++) piezas.push(r.si(peso) ? r.uno(propias) : pieza(r, abiertas, nombres));
  return { piezas, scripting: tipo === 'guiones', ...(tipo === 'fragmento' ? { context: r.uno(CONTEXTOS) } : {}) };
}

const loCuelga = (c) => cuelgaChromium(c.piezas.join(''));

/** Errores conocidos de Chromium que no se imitan. */
const seSalta = (c) => {
  const t = c.piezas.join('');
  // DOMParser tiene una vía rápida para lo sencillo que no hace lo mismo que el analizador de las páginas: conserva `&#32;` al principio del
  // documento, y en un atributo toma `&copy=1` por una referencia.
  if (!c.context && !c.scripting && /^[\s\0]*&(#0*(9|10|12|13|32)(?!\d)|#x0*(9|a|c|d|20)(?![\da-f])|Tab;|NewLine;)/i.test(t)) return true;
  if (!c.scripting && /&(copy=|notit;)/.test(t)) return true;
  // `title.innerHTML = '</\0'`: el U+0000 se vuelve U+FFFD solo por venir detrás de `</`.
  return /^(title|textarea)$/.test(c.context) && /<\/[a-z]*\0/i.test(t);
};
const datos = (c) => ({ data: c.piezas.join(''), scripting: c.scripting, ...(c.context ? { context: c.context } : {}) });

// ------------------------------------------------------------------ comparación
async function comparar(casos) {
  const [bien, mio] = [await arbolesDeChromium(casos.map(datos)), arbolesDeFaro(casos.map(datos))];
  return casos.map((c, i) => {
    // Lo primero que no coincida: el árbol, el HTML o el XML.
    const k = Math.max(0, bien[i].findIndex((t, k) => t !== mio[i][k]));
    return { igual: bien[i][k] === mio[i][k] || seSalta(c), bien: bien[i][k], mio: mio[i][k] };
  });
}

/** Quita piezas mientras siga habiendo diferencia. */
async function reducir(c) {
  for (;;) {
    const intentos = [];
    for (const ancho of [Math.ceil(c.piezas.length / 2), 3, 2, 1]) {
      for (let i = 0; i + ancho <= c.piezas.length; i++) if (ancho < c.piezas.length) intentos.push({ ...c, piezas: c.piezas.toSpliced(i, ancho) });
    }
    c.piezas.forEach((p, i) => { const sin = p.replace(/^(<[^\s>]+)\s[^>]*>$/, '$1>'); if (sin !== p) intentos.push({ ...c, piezas: c.piezas.with(i, sin) }); });
    const seguros = intentos.filter((c) => !loCuelga(c));
    const siguiente = (await comparar(seguros)).findIndex((x) => !x.igual);
    if (siguiente < 0) return c;
    c = seguros[siguiente];
  }
}

/** Lo que se enseña de una diferencia: los dos árboles, o si son largos solo la parte en la que se separan. */
function mostrar({ bien, mio }) {
  const [a, b] = [bien.split('\n'), mio.split('\n')];
  if (a.length + b.length < 80) return `--- Chromium\n${bien}\n--- Faro\n${mio}`;
  const i = a.findIndex((l, j) => l !== b[j]), corto = (l) => l.slice(Math.max(0, i - 3), i + 6).map((x) => x.replace(/^\| ( *)/, (_, e) => `|${e.length / 2}| `)).join('\n');
  return `--- Chromium, desde la línea ${i - 2} de ${a.length}\n${corto(a)}\n--- Faro\n${corto(b)}`;
}
/** Un caso como se lee mejor: las piezas repetidas, contadas. */
function resumir(texto) { return texto.replace(/((?:<\/?[a-z]+>){1,3}?)\1{9,}/g, (todo, pieza) => `[${pieza} x ${todo.length / pieza.length}]`); }

const inicio = Date.now(), vistos = new Set();
let fallan = 0;
for (let i = 0; i < opciones.casos; i += 1000) {
  const casos = Array.from({ length: Math.min(1000, opciones.casos - i) }, (_, j) => caso(opciones.semilla * 1_000_003 + i + j)).filter((c) => !loCuelga(c));
  const r = await comparar(casos);
  for (let j = 0; j < casos.length; j++) {
    if (r[j].igual) continue;
    fallan++;
    if (vistos.size >= opciones.fallos) continue;
    const minimo = await reducir(casos[j]), clave = JSON.stringify(datos(minimo));
    if (vistos.has(clave)) continue;
    vistos.add(clave);
    const [f] = await comparar([minimo]);
    console.log(`\n#### ${resumir(clave)}\n${mostrar(f)}`);
  }
}
console.log(`\n${opciones.casos - fallan} de ${opciones.casos} iguales (${((1 - fallan / opciones.casos) * 100).toFixed(3)} %) en ${((Date.now() - inicio) / 1000).toFixed(1)} s`);
if (fallan) process.exitCode = 1;
