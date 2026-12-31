#!/usr/bin/env node
// Páginas hostiles al azar: HTML mal cerrado, CSS con valores disparatados y JavaScript que mueve los nodos mientras se le llama desde dentro.
// Solo se mira que Faro no se rompa, no se cuelgue y no se coma la memoria; lo que se ve lo comparan otras herramientas.
//
//   node herramientas/hostil-azar.mjs                          60 páginas
//   node herramientas/hostil-azar.mjs --semilla 7 --paginas 200
//   node herramientas/hostil-azar.mjs --semilla 7 --ver 12     escribe la página 12 de esa tanda
//   node herramientas/hostil-azar.mjs --semilla 7 --reducir 12 le quita trozos mientras siga fallando, y escribe lo que queda
//
// Hace falta haber compilado antes el ejemplo que las abre: `cargo build -p faro-web --example foto`. Cada una se abre sola, una detrás de otra
// y a través de `herramientas/tope`, que corta la que tarde o gaste de más. Los valores de CSS salen del banco de crates/css.
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const option = (name, value) => { const at = process.argv.indexOf('--' + name); return at < 0 ? value : Number(process.argv[at + 1]); };
const [seed, count, shown, reduced] = [option('semilla', 1), option('paginas', 60), option('ver', -1), option('reducir', -1)];
const [seconds, megabytes] = [option('segundos', 6), option('memoria', 600)];
const program = resolve(root, process.env.CARGO_TARGET_DIR ?? 'target', 'debug/examples/foto');

// ---------------------------------------------------------------------- lo que se mezcla

/** Los valores del banco de cada propiedad. */
const values = {};
const bank = join(root, 'crates/css/tests/casos');
for (const file of readdirSync(bank).filter((name) => /^0\d-.*\.txt$/.test(name)).sort()) {
  let list = null;
  for (const line of readFileSync(join(bank, file), 'utf8').split('\n')) {
    const title = /^\[([a-z-]+)\]$/.exec(line);
    if (title) list = values[title[1]] ??= [];
    else if (line && list && !line.startsWith('#') && !/[<>{}]/.test(line)) list.push(line.split('\t')[0]);
  }
}
const properties = Object.keys(values).filter((name) => values[name].length);

const TAGS = `div p span b i a ul ol li table tbody thead tr td th caption colgroup col form input button select option optgroup textarea fieldset legend
  details summary dialog img video canvas svg g rect path circle use text tspan foreignObject mask clipPath pattern linearGradient stop filter feGaussianBlur
  h1 pre br hr dl dt dd label output progress meter ruby rt template slot section article iframe math mi x-uno x-dos center font marquee nobr wbr`.split(/\s+/);
const NUMBERS = `0 -0 1 -1 0.5 2 3 7 100 -100 1e3 65535 1e6 -1e6 33554431 33554432 -33554432 1e9 1e30 -1e30 1e-30 NaN infinity -infinity`.split(' ');
const UNITS = 'px em rem % vw vh cqw ch lh pt fr deg s'.split(' ');
const SELECTORS = `* div p span b i li td tr table .a .b .c .d #n1 #n5 :nth-child(2n+1) :nth-last-of-type(3n) :has(b) :has(>.a+.b) :not(.a) :is(.a,.b) .a~.b
  .a+* .a>* :empty :first-child :last-of-type :hover :checked ::before ::after ::marker ::first-letter ::first-line ::selection :root body x-uno :host
  ::slotted(*) :nth-child(2_of_.a) ::backdrop`.split(/\s+/).map((s) => s.replaceAll('_', ' '));
const TEXTS = ['hola ', 'x', 'una palabra larguísima', '\u05d0\u05d1\u05d2 ', '\u0633\u0644\u0627\u0645 ', '\u{1f468}\u200d\u{1f469}\u200d\u{1f467}', '\u200b', '\u00ad', '\n\n', '\t',
  '\u0301\u0301', '\u202e', '\u2066', '日本語', '&nbsp;', '1234567890'.repeat(9), 'a-b-c-', '\u2060', '&#0;', '\u{1d11e}', '. . .'];

/** Generador reproducible (mulberry32). */
const generator = (seed) => { let state = seed >>> 0; return () => { state = (state + 0x6d2b79f5) | 0; let t = Math.imul(state ^ (state >>> 15), 1 | state); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; };

/** Una página, en trozos que se pueden quitar por separado. */
function page(seed) {
  const random = generator(seed), below = (n) => Math.floor(random() * n), pick = (list) => list[below(list.length)], chance = (p) => random() < p;
  const number = () => pick(NUMBERS), length = () => {
    const n = number(), unit = pick(UNITS);
    if (/n/i.test(n)) return `calc(${n} * 1${unit})`;
    return chance(0.15) ? `calc(${n}${unit} ${pick(['+', '-'])} ${number().replace(/.*n.*/i, '3')}${pick(UNITS)})` : n + unit;
  };
  // La mitad de las veces se cambia algún número del valor por otro peor.
  const value = (name) => {
    const text = pick(values[name]);
    return chance(0.5) ? text : text.replace(/-?\d+(\.\d+)?(px|em|%|fr|vw)?/g, (own, _, unit) => (chance(0.5) ? own : unit ? length() : number().replace(/.*n.*/i, '9')));
  };
  const FAVORITES = ['display', 'position', 'float', 'width', 'height', 'margin-top', 'padding-left', 'overflow-x', 'grid-template-columns', 'grid-column-start', 'columns',
    'transform', 'filter', 'content', 'white-space-collapse', 'writing-mode', 'direction', 'z-index', 'contain', 'container-type', 'opacity'].filter((name) => values[name]);
  const declaration = () => { const name = pick(chance(0.45) ? FAVORITES : properties); return `${name}:${value(name)}${chance(0.05) ? '!important' : ''}`; };
  const block = () => Array.from({ length: 1 + below(4) }, declaration).join(';');
  const selector = () => { let out = pick(SELECTORS); while (chance(0.25)) out = pick(SELECTORS.filter((s) => !s.includes('::'))) + pick([' ', '>', '+', '~']) + out; return out; };
  const rule = () => {
    const own = `${selector()}{${block()}}`;
    switch (below(16)) {
      case 0: return `@media (min-width:${below(900)}px){${own}}`;
      case 1: return `@container (width>${below(500)}px){${own}}`;
      case 2: return `@supports (display:grid){${own}}`;
      case 3: return `@keyframes k${below(3)}{from{${block()}}${below(100)}%{${block()}}to{${block()}}}`;
      case 4: return `${selector()}{animation:k${below(3)} ${pick(['1s', '0s', '1ms', '1e9s'])} ${pick(['infinite', '0', '1.5', 'steps(3)', 'reverse both'])}}`;
      case 5: return `${selector()}{transition:all ${pick(['0s', '50ms', '1e9s', '-1s'])}}`;
      case 6: return `@layer ${pick(['a', 'b', 'a.b'])}{${own}}`;
      case 7: return `${selector()}{--v${below(3)}:var(--v${below(3)},${length()}) ;width:var(--v${below(3)})}`;
      case 8: return `@scope (${pick(['.a', 'div', ':root'])}) to (.b){${own}}`;
      case 9: return `${selector()}{counter-increment:c ${number()};counter-reset:d}${selector()}::before{content:counters(c,".") counter(d,${pick(['decimal', 'lower-roman', 'hebrew', 'cjk-ideographic', 'nada'])})}`;
      case 10: return `${selector()}{${block()};& ${pick(SELECTORS)}{${block()}}}`;
      default: return own;
    }
  };

  let id = 0;
  const attributes = () => {
    let out = ` id=n${id++}`;
    if (chance(0.7)) out += ` class="${pick('abcd')} ${pick('abcd')}"`;
    if (chance(0.25)) out += ` style="${block().replaceAll('"', "'")}"`;
    if (chance(0.15)) out += ` ${pick(['colspan', 'rowspan', 'span', 'width', 'height', 'size', 'cols', 'rows', 'value', 'max', 'start', 'border', 'cellpadding', 'r', 'cx', 'stdDeviation', 'offset'])}="${number()}"`;
    if (chance(0.1)) out += ` ${pick(['dir=rtl', 'dir=auto', 'hidden', 'contenteditable', 'open', 'draggable', 'lang=ar', 'popover', 'slot=s', 'multiple', 'checked', 'disabled', 'autofocus', 'viewBox="0 0 1e9 1e-9"', 'd="M0 0L1e30 5zA1 1 0 0 1 9 9"', 'mask=url(#n3)', 'filter=url(#n4)', 'href=#n2', 'clip-path=url(#n5)'])}`;
    return out;
  };
  const tree = (depth) => {
    const parts = [];
    for (let i = 1 + below(4); i > 0; i--) {
      if (chance(0.35)) parts.push(pick(TEXTS).repeat(1 + below(4)));
      if (depth > 6 || chance(0.2)) continue;
      const tag = pick(TAGS), close = chance(0.12) ? '' : `</${chance(0.05) ? pick(TAGS) : tag}>`;
      parts.push(`<${tag}${attributes()}>${tree(depth + 1).join('')}${close}`);
    }
    return parts;
  };

  const node = () => pick(['N()', 'N()', 'N()', 'document.body', 'document.documentElement', 'this', 'e.target', 'document.head']);
  const tag = () => pick(TAGS);
  const text = () => JSON.stringify(pick(TEXTS));
  const markup = () => JSON.stringify(chance(0.5) ? `<${tag()}><${tag()} class=${pick('abcd')}>${pick(TEXTS)}` : tree(4).join('')).replaceAll('</script', '<\\/script');
  let calls = 0;
  const step = (depth = 0) => {
    const inner = () => (depth > 1 ? '0' : step(depth + 1));
    const operations = [
      () => `${node()}.append(${node()})`, () => `${node()}.before(${node()},${text()})`, () => `${node()}.remove()`, () => `${node()}.replaceWith(${node()})`,
      () => `${node()}.innerHTML=${markup()}`, () => `${node()}.outerHTML=${markup()}`, () => `${node()}.textContent=${text()}`,
      () => `${node()}.insertAdjacentHTML('${pick(['beforebegin', 'afterbegin', 'beforeend', 'afterend'])}',${markup()})`,
      () => `${node()}.className='${pick('abcd')}'`, () => `${node()}.style.cssText=${JSON.stringify(block())}`, () => `${node()}.classList.toggle('${pick('abcd')}')`,
      () => `${node()}.offsetTop`, () => `${node()}.getBoundingClientRect().width`, () => `getComputedStyle(${node()},'${pick(['', '::before', '::marker'])}').${pick(['width', 'color', 'transform', 'gridTemplateColumns', 'content'])}`,
      () => `document.elementsFromPoint(${below(800)},${below(600)}).length`, () => `${node()}.scrollTop=${number().replace('infinity', 'Infinity')}`, () => `${node()}.scrollIntoView()`,
      () => `${node()}.innerText`, () => `${node()}.innerText=${text()}`, () => `${node()}.focus()`, () => `${node()}.click()`, () => `${node()}.cloneNode(true).querySelectorAll('*').length`,
      () => `${node()}.attachShadow({mode:'open'}).innerHTML='<style>:host{display:'+'${pick(['block', 'grid', 'contents', 'inline'])}'+'}</style><slot></slot>'+${markup()}`,
      () => `new MutationObserver((l,o)=>{if(${++calls}&&C++<50){${inner()}}}).observe(${node()},{childList:true,subtree:true,attributes:true,characterData:true})`,
      () => `new ResizeObserver(()=>{if(C++<50){${inner()}}}).observe(${node()})`, () => `new IntersectionObserver(()=>{if(C++<50){${inner()}}}).observe(${node()})`,
      () => `requestAnimationFrame(function(){${inner()}})`, () => `setTimeout(function(){${inner()}},${below(60)})`, () => `Promise.resolve().then(()=>{${inner()}})`,
      () => `${node()}.addEventListener('${pick(['click', 'focus', 'scroll', 'toggle', 'x', 'animationstart', 'transitionend', 'slotchange'])}',function(e){if(C++<50){${inner()}}},{once:${chance(0.5)}})`,
      () => `${node()}.dispatchEvent(new Event('x',{bubbles:true,composed:true}))`,
      () => `for(const n of document.querySelectorAll('${pick(['*', '.a', 'b', ':has(i)'])}')){if(C++>200)break;${inner()}}`,
      () => `for(const n of document.body.childNodes){if(C++>200)break;${inner()}}`,
      () => `{const r=document.createRange();r.setStart(${node()},0);r.setEndAfter(${node()});r.${pick(['deleteContents()', 'extractContents()', 'surroundContents(document.createElement("b"))', 'insertNode(N())', 'getClientRects().length', 'toString()', 'cloneContents()'])}}`,
      () => `getSelection().selectAllChildren(${node()})`, () => `document.execCommand('${pick(['delete', 'insertText', 'bold', 'selectAll', 'insertParagraph'])}',false,'z')`,
      () => `{const w=document.createTreeWalker(document,${pick(['1', '4', '-1'])},()=>{if(C++<200){${inner()}}return 1});while(w.nextNode()&&C++<300);}`,
      () => `document.styleSheets[0].insertRule(${JSON.stringify(rule())},0)`, () => `document.styleSheets[0].deleteRule(0)`, () => `document.styleSheets[0].cssRules[0].style.setProperty('${pick(properties)}','inherit')`,
      () => `${node()}.${pick(['showModal', 'showPopover', 'close', 'hidePopover', 'requestFullscreen', 'submit', 'reset', 'select', 'normalize', 'blur', 'setPointerCapture'])}(${pick(['', '1'])})`,
      () => `${node()}.setAttribute('${pick(['id', 'class', 'style', 'colspan', 'rowspan', 'type', 'value', 'dir', 'hidden', 'src', 'href', 'viewBox', 'slot', 'open', 'span', 'cols'])}','${pick([...NUMBERS, 'n3', 'a b', 'rtl', 'checkbox', 'range', 'color'])}')`,
      () => `${node()}.animate([{${pick(['width:"9px"', 'transform:"scale(1e30)"', 'opacity:-5'])}},{}],{duration:${pick(['0', '100', '1e30', 'Infinity', '1'])},iterations:${pick(['1', 'Infinity', '0', '0.3'])}}).${pick(['finish()', 'pause()', 'reverse()', 'cancel()', 'currentTime=-1e30', 'play()'])}`,
      () => `document.adoptNode(${node()})`, () => `document.write(${markup()})`, () => `document.title=${text()}`, () => `history.pushState(0,'','#n${below(9)}')`, () => `scrollTo(0,${number().replace('infinity', 'Infinity')})`,
    ];
    return `try{${pick(operations)()}}catch(E){}`;
  };
  const element = (name) => `try{customElements.define('${name}',class extends HTMLElement{static observedAttributes=['class','style','id'];constructor(){super();${chance(0.3) ? `if(C++<50){${step(1)}}` : ''}}`
    + `connectedCallback(){if(C++<50){${step(1)}}}disconnectedCallback(){if(C++<50){${step(1)}}}attributeChangedCallback(){if(C++<50){${step(1)}}}slotchange(){}})}catch(E){}`;

  const rules = Array.from({ length: 3 + below(14) }, rule);
  const body = tree(0).concat(tree(0), tree(1));
  let script = [];
  if (chance(0.75)) script = [element('x-uno'), element('x-dos'), ...Array.from({ length: 2 + below(14) }, () => step())];
  return { doctype: chance(0.8) ? '<!doctype html>' : '', rules, body, script, seed };
}

const write = ({ doctype, rules, body, script, seed }) =>
  `${doctype}<meta charset=utf-8><style>\n${rules.join('\n')}\n</style>${body.join('\n')}\n${script.length ? `<script>let C=0,S=${seed};const e={target:document.body};`
    + `const N=()=>{const l=document.querySelectorAll('*');S=(S*1103515245+12345)>>>0;return l[(S>>>8)%l.length]};\n${script.join('\n')}\n</script>` : ''}`;

// ---------------------------------------------------------------------- abrirlas

const folder = mkdtempSync(join(tmpdir(), 'faro-hostil-'));
/** Lo que ha ido mal al abrir una página, o nada. */
function open(html) {
  const file = join(folder, 'pagina.html'), start = Date.now();
  writeFileSync(file, html);
  const { status, stderr } = spawnSync(join(root, 'herramientas/tope'), [String(seconds), String(megabytes), program, file, join(folder, 'pagina.png'), '800', '600', '1', '300'], { encoding: 'utf8' });
  if (status === 0) return { millis: Date.now() - start };
  const place = /panicked at ([^\n]*)\n?([^\n]*)/.exec(stderr) ?? /TOPE: .* porque (.*)/.exec(stderr);
  return { millis: Date.now() - start, error: place ? place.slice(1).join(' ').trim() : `estado ${status}: ${stderr.slice(0, 200)}` };
}

/** Quita reglas, trozos y pasos mientras siga fallando igual. */
function reduce(whole) {
  const kind = (error) => error?.replace(/\d+ /g, '');
  const expected = kind(open(write(whole)).error);
  if (!expected) return whole;
  for (const key of ['script', 'rules', 'body', 'body']) {
    // La segunda vez, etiqueta a etiqueta.
    if (key === 'body') whole = { ...whole, body: whole.body.flatMap((part, _, all) => (all.length > 12 ? part : part.match(/<[^>]*>|[^<]+/g) ?? [])) };
    for (let size = Math.ceil(whole[key].length / 2); size >= 1; size = size === 1 ? 0 : Math.ceil(size / 2)) {
      for (let at = 0; at < whole[key].length; ) {
        const smaller = { ...whole, [key]: whole[key].toSpliced(at, size) };
        if (kind(open(write(smaller)).error) === expected) whole = smaller; else at += size;
      }
    }
  }
  return whole;
}

const seedOf = (i) => seed * 100003 + i;
if (shown >= 0) console.log(write(page(seedOf(shown))));
else if (reduced >= 0) {
  const least = reduce(page(seedOf(reduced)));
  console.log(write(least));
  console.error(open(write(least)));
} else {
  let failures = 0, slowest = { millis: 0 };
  for (let i = 0; i < count; i++) {
    const { error, millis } = open(write(page(seedOf(i))));
    if (error) { failures++; console.log(`${i}\t${millis} ms\t${error}`); }
    if (millis > slowest.millis) slowest = { millis, i };
  }
  console.log(`semilla ${seed}: ${count - failures} de ${count} bien; la más lenta, la ${slowest.i}, ${slowest.millis} ms`);
}
rmSync(folder, { recursive: true });
