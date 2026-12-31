// XPath 1.0: `document.evaluate`. Cada expresión se convierte en una función que recibe el nodo, su puesto y cuántos hay.
const G = globalThis, { expose, mixin, fail } = faro, HTML = 'http://www.w3.org/1999/xhtml';
const AXES = ['ancestor', 'ancestor-or-self', 'attribute', 'child', 'descendant', 'descendant-or-self', 'following', 'following-sibling', 'namespace', 'parent', 'preceding', 'preceding-sibling', 'self'];
const TYPES = ['comment', 'text', 'processing-instruction', 'node'], SIGNS = ['::', '//', '..', '!=', '<=', '>=', '(', ')', '[', ']', '.', '@', ',', '/', '|', '+', '-', '=', '<', '>', '*'];
const SPACES = ' \t\n\r', isDigit = (c) => c >= '0' && c <= '9', isName = (c) => c !== undefined && ((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c === '_' || c > '\u007f'), isMore = (c) => isName(c) || (c !== undefined && (isDigit(c) || c === '-' || c === '.'));
const MAX_DEPTH = 200;

const words = (text) => {
  const out = [];
  for (let i = 0; i < text.length; ) {
    const c = text[i];
    if (SPACES.includes(c)) { i++; continue; }
    if (c === '"' || c === "'") { const end = text.indexOf(c, i + 1); if (end < 0) return null; out.push(['text', text.slice(i + 1, end)]); i = end + 1; continue; }
    if (isDigit(c) || (c === '.' && isDigit(text[i + 1] ?? ''))) { let j = i; while (isDigit(text[j] ?? '')) j++; if (text[j] === '.') { j++; while (isDigit(text[j] ?? '')) j++; } out.push(['number', +text.slice(i, j)]); i = j; continue; }
    if (isName(c)) {
      let j = i; while (isMore(text[j])) j++;
      if (text[j] === ':' && text[j + 1] !== ':') { if (text[j + 1] === '*') j += 2; else { j++; while (isMore(text[j])) j++; } }
      // Detrás de algo que ya es un valor, un nombre es un operador.
      const last = out.at(-1), isAfterValue = last && !(last[0] === 'sign' && !['.', '..', ')', ']', '*'].includes(last[1])) && last[0] !== 'operator', name = text.slice(i, j);
      out.push([isAfterValue && ['and', 'or', 'mod', 'div'].includes(name) ? 'operator' : 'name', name]); i = j; continue;
    }
    const sign = SIGNS.find((s) => text.startsWith(s, i)); if (!sign) return null;
    const last = out.at(-1);
    if (sign === '*' && last && last[0] !== 'operator' && !(last[0] === 'sign' && !['.', '..', ')', ']', '*'].includes(last[1]))) out.push(['operator', '*']); else out.push(['sign', sign]);
    i += sign.length;
  }
  return out;
};

const parentOf = (n) => n.ownerElement ?? n.parentNode;
const stringOf = (n) => (n.nodeType === 2 ? n.value : n.nodeType === 9 ? n.documentElement?.textContent ?? '' : n.textContent);
const text = (v) => (Array.isArray(v) ? (v.length ? stringOf(v[0]) : '') : String(Object.is(v, -0) ? 0 : v));
const number = (v) => { if (typeof v === 'boolean') return +v; if (typeof v === 'number') return v; const t = text(v).trim(); for (const [i, c] of [...t].entries()) if (!isDigit(c) && c !== '.' && !(c === '-' && !i)) return NaN; return t ? Number(t) : NaN; };
const truth = (v) => (Array.isArray(v) ? v.length > 0 : typeof v === 'number' ? v !== 0 && v === v : !!v);
const squash = (t) => { let out = '', gap = false; for (const c of t) if (SPACES.includes(c)) gap = !!out; else { if (gap) out += ' '; gap = false; out += c; } return out; };
/** En orden del documento y sin repetir. */
const sorted = (list) => { const out = [...new Set(list)]; return out.length < 2 ? out : out.sort((a, b) => (a === b ? 0 : a.compareDocumentPosition(b) & 4 ? -1 : 1)); };

const under = function* (n) { for (let c = n.firstChild; c; c = c.nextSibling) { yield c; yield* under(c); } };
const later = (n) => { while (n && !n.nextSibling) n = n.parentNode; return n?.nextSibling ?? null; };
const WALK = {
  * child(n) { for (let c = n.firstChild; c; c = c.nextSibling) yield c; }, * self(n) { yield n; }, * parent(n) { const p = parentOf(n); if (p) yield p; }, * attribute(n) { if (n.nodeType === 1) yield* n.attributes; },
  * descendant(n) { yield* under(n); }, * 'descendant-or-self'(n) { yield n; yield* under(n); },
  * ancestor(n) { for (let p = parentOf(n); p; p = parentOf(p)) yield p; }, * 'ancestor-or-self'(n) { for (let p = n; p; p = parentOf(p)) yield p; },
  * 'following-sibling'(n) { if (n.nodeType !== 2) while ((n = n.nextSibling)) yield n; }, * 'preceding-sibling'(n) { if (n.nodeType !== 2) while ((n = n.previousSibling)) yield n; },
  * following(n) { for (let c = later(n.ownerElement ?? n); c; c = later(c)) { yield c; yield* under(c); } },
  * preceding(n) { for (let at = n.ownerElement ?? n; at; at = at.parentNode) for (let c = at.previousSibling; c; c = c.previousSibling) { yield* [...under(c)].reverse(); yield c; } }, * namespace() {},
};

const compare = (op, a, b) => {
  const is = { '=': (x, y) => x === y, '!=': (x, y) => x !== y, '<': (x, y) => x < y, '>': (x, y) => x > y, '<=': (x, y) => x <= y, '>=': (x, y) => x >= y }[op], isOrder = op !== '=' && op !== '!=';
  const one = (x, y) => (isOrder || typeof x === 'number' || typeof y === 'number' ? is(number(x), number(y)) : is(text(x), text(y)));
  if (Array.isArray(a) && Array.isArray(b)) { const other = b.map(stringOf); return a.some((x) => other.some((y) => one(stringOf(x), y))); }
  if (typeof a === 'boolean' || typeof b === 'boolean') return isOrder ? is(+truth(a), +truth(b)) : is(truth(a), truth(b));
  if (Array.isArray(a)) return a.some((x) => one(stringOf(x), b));
  if (Array.isArray(b)) return b.some((y) => one(a, stringOf(y)));
  return one(a, b);
};

const nodes = (v) => { if (!Array.isArray(v)) throw new TypeError('The expression is not a node-set.'); return v; };
const nameOf = (v, c, part) => { const n = v === undefined ? c.node : nodes(v)[0]; return !n || (n.nodeType !== 1 && n.nodeType !== 2) ? '' : part === 'uri' ? n.namespaceURI ?? '' : part === 'local' ? n.localName : (n.prefix ? n.prefix + ':' : '') + n.localName; };
const cut = (t, from, count) => { const start = Math.round(from), end = count === undefined ? Infinity : start + Math.round(count); return [...t].filter((_, i) => i + 1 >= start && i + 1 < end).join(''); };
/** Cada función, con cuántos argumentos puede llevar. */
const CALLS = {
  last: [0, 0, (c) => c.size], position: [0, 0, (c) => c.at], count: [1, 1, (c, v) => nodes(v).length], id: [1, 1, (c, v) => { const doc = c.node.ownerDocument ?? c.node; return sorted((Array.isArray(v) ? v.map(stringOf).join(' ') : text(v)).split(' ').map((i) => i && doc.getElementById(i)).filter(Boolean)); }],
  'local-name': [0, 1, (c, v) => nameOf(v, c, 'local')], 'namespace-uri': [0, 1, (c, v) => nameOf(v, c, 'uri')], name: [0, 1, (c, v) => nameOf(v, c)],
  string: [0, 1, (c, v) => text(v === undefined ? [c.node] : v)], concat: [2, Infinity, (c, ...all) => all.map(text).join('')], 'starts-with': [2, 2, (c, a, b) => text(a).startsWith(text(b))], contains: [2, 2, (c, a, b) => text(a).includes(text(b))],
  'substring-before': [2, 2, (c, a, b) => { const t = text(a), i = t.indexOf(text(b)); return i < 0 ? '' : t.slice(0, i); }], 'substring-after': [2, 2, (c, a, b) => { const t = text(a), o = text(b), i = t.indexOf(o); return i < 0 ? '' : t.slice(i + o.length); }],
  substring: [2, 3, (c, t, from, count) => cut(text(t), number(from), count === undefined ? undefined : number(count))], 'string-length': [0, 1, (c, v) => [...text(v === undefined ? [c.node] : v)].length], 'normalize-space': [0, 1, (c, v) => squash(text(v === undefined ? [c.node] : v))],
  translate: [3, 3, (c, t, a, b) => { const from = [...text(a)], to = [...text(b)]; return [...text(t)].map((x) => { const i = from.indexOf(x); return i < 0 ? x : to[i] ?? ''; }).join(''); }],
  boolean: [1, 1, (c, v) => truth(v)], not: [1, 1, (c, v) => !truth(v)], true: [0, 0, () => true], false: [0, 0, () => false], lang: [1, 1, (c, v) => { const want = text(v).toLowerCase(), e = c.node.nodeType === 1 ? c.node : parentOf(c.node), own = e?.closest?.('[lang]')?.getAttribute('lang').toLowerCase() ?? ''; return own === want || own.startsWith(want + '-'); }],
  number: [0, 1, (c, v) => number(v === undefined ? [c.node] : v)], sum: [1, 1, (c, v) => nodes(v).reduce((s, n) => s + number(stringOf(n)), 0)], floor: [1, 1, (c, v) => Math.floor(number(v))], ceiling: [1, 1, (c, v) => Math.ceil(number(v))], round: [1, 1, (c, v) => Math.round(number(v))],
};

const compile = (source, resolver) => {
  const wrong = () => fail('SyntaxError', `Failed to execute 'evaluate' on 'Document': The string '${source}' is not a valid XPath expression.`);
  const all = words(source); if (!all) wrong();
  let i = 0, depth = 0;
  const is = (kind, value) => all[i]?.[0] === kind && (value === undefined || all[i][1] === value), sign = (value) => is('sign', value) && !!++i, need = (value) => { if (!sign(value)) wrong(); };
  const space = (prefix) => { const to = resolver && (typeof resolver === 'function' ? resolver(prefix) : resolver.lookupNamespaceURI?.(prefix)); if (!to) fail('NamespaceError', `Failed to execute 'evaluate' on 'Document': The string '${source}' contains unresolvable namespaces.`); return to; };
  const filter = (list, tests) => { for (const test of tests) list = list.filter((node, k) => { const v = test({ node, at: k + 1, size: list.length }); return typeof v === 'number' ? v === k + 1 : truth(v); }); return list; };
  const predicates = () => { const out = []; while (sign('[')) { out.push(expression()); need(']'); } return out; };
  const nodeTest = (axis) => {
    const main = axis === 'attribute' ? 2 : 1;
    if (sign('*')) return (n) => n.nodeType === main;
    if (!is('name')) wrong();
    const name = all[i++][1];
    if (TYPES.includes(name) && sign('(')) { const which = is('text') ? all[i++][1] : null; need(')'); const type = { comment: 8, 'processing-instruction': 7 }[name]; return name === 'node' ? () => true : name === 'text' ? (n) => n.nodeType === 3 || n.nodeType === 4 : (n) => n.nodeType === type && (which === null || n.nodeName === which); }
    const colon = name.indexOf(':');
    if (colon > 0) { const ns = space(name.slice(0, colon)), local = name.slice(colon + 1); return (n) => n.nodeType === main && n.namespaceURI === ns && (local === '*' || n.localName === local); }
    const lower = name.toLowerCase();
    return (n) => n.nodeType === main && (main === 2 ? !n.namespaceURI && n.localName === (n.ownerElement?.namespaceURI === HTML ? lower : name) : n.namespaceURI === HTML && n.ownerDocument.contentType !== 'application/xhtml+xml' ? n.localName === lower : !n.namespaceURI && n.localName === name);
  };
  const step = () => {
    if (sign('.')) return (n) => [n];
    if (sign('..')) return (n) => [...WALK.parent(n)];
    let axis = 'child';
    if (sign('@')) axis = 'attribute'; else if (is('name') && all[i + 1]?.[1] === '::' && all[i + 1][0] === 'sign') { axis = all[i][1]; i += 2; if (!AXES.includes(axis)) wrong(); }
    const test = nodeTest(axis), tests = predicates(), walk = WALK[axis];
    return (n) => { const found = []; for (const x of walk(n)) if (test(x)) found.push(x); return filter(found, tests); };
  };
  const deep = (n) => [...WALK['descendant-or-self'](n)];
  const steps = (first) => { const list = [...first]; if (!list.length || sign('/')) list.push(step()); else if (sign('//')) list.push(deep, step()); for (;;) if (sign('/')) list.push(step()); else if (sign('//')) list.push(deep, step()); else return list; };
  const follow = (from, list) => { for (const s of list) { const out = from.length === 1 ? s(from[0]) : from.flatMap(s); from = from.length === 1 && s !== deep ? out : sorted(out); } return sorted(from); };
  const starts = () => is('name') || ['.', '..', '@', '*'].some((s) => is('sign', s));
  const path = () => {
    const isCall = is('name') && all[i + 1]?.[0] === 'sign' && all[i + 1][1] === '(' && !TYPES.includes(all[i][1]);
    if (isCall || is('text') || is('number') || is('sign', '(')) {
      let value;
      if (is('text') || is('number')) { const own = all[i++][1]; value = () => own; } else if (sign('(')) { value = expression(); need(')'); } else {
        const call = Object.hasOwn(CALLS, all[i][1]) ? CALLS[all[i][1]] : wrong(), args = []; i += 2;
        if (!sign(')')) { do args.push(expression()); while (sign(',')); need(')'); }
        if (args.length < call[0] || args.length > call[1]) wrong();
        value = (c) => call[2](c, ...args.map((a) => a(c)));
      }
      const tests = predicates(), list = is('sign', '/') || is('sign', '//') ? steps([(n) => [n]]) : null;
      return tests.length || list ? (c) => { const own = filter(nodes(value(c)), tests); return list ? follow(own, list) : own; } : value;
    }
    const isDeep = is('sign', '//'), isRooted = sign('/') || sign('//');
    if (isRooted && !isDeep && !starts()) return (c) => [top(c.node)];
    if (!starts()) wrong();
    const list = isDeep ? [deep, ...steps([])] : steps([]);
    return (c) => follow([isRooted ? top(c.node) : c.node], list);
  };
  const top = (n) => { for (let p; (p = parentOf(n)); ) n = p; return n; };
  const union = () => { let left = path(); while (sign('|')) { const a = left, b = path(); left = (c) => sorted([...nodes(a(c)), ...nodes(b(c))]); } return left; };
  const unary = () => { let isNegative = false, any = false; while (sign('-')) { isNegative = !isNegative; any = true; } const v = union(); return any ? (c) => (isNegative ? -number(v(c)) : number(v(c))) : v; };
  const level = (ops, next, apply) => () => { let left = next(); for (;;) { const op = ops.find((o) => is('sign', o) || is('operator', o)); if (!op) return left; i++; const a = left, b = next(); left = (c) => apply(op, a, b, c); } };
  const product = level(['*', 'div', 'mod'], unary, (op, a, b, c) => { const x = number(a(c)), y = number(b(c)); return op === '*' ? x * y : op === 'div' ? x / y : x % y; });
  const sum = level(['+', '-'], product, (op, a, b, c) => (op === '+' ? number(a(c)) + number(b(c)) : number(a(c)) - number(b(c))));
  const order = level(['<=', '>=', '<', '>'], sum, (op, a, b, c) => compare(op, a(c), b(c))), equal = level(['=', '!='], order, (op, a, b, c) => compare(op, a(c), b(c)));
  const both = level(['and'], equal, (op, a, b, c) => truth(a(c)) && truth(b(c))), either = level(['or'], both, (op, a, b, c) => truth(a(c)) || truth(b(c)));
  const expression = () => { if (++depth > MAX_DEPTH) wrong(); const out = either(); depth--; return out; };
  const out = expression(); if (i < all.length) wrong();
  return out;
};

class XPathResult {
  #type; #value; #at = 0;
  constructor(key, type, value) { if (key !== compile) throw new TypeError("Failed to construct 'XPathResult': Illegal constructor"); this.#type = type; this.#value = value; }
  #as(types, name) { if (!types.includes(this.#type)) throw new TypeError(`Failed to read the '${name}' property from 'XPathResult': The result type is not ${name === 'singleNodeValue' ? 'a single node' : 'a ' + name.slice(0, -5)}.`); return this.#value; }
  get resultType() { return this.#type; } get numberValue() { return this.#as([1], 'numberValue'); } get stringValue() { return this.#as([2], 'stringValue'); } get booleanValue() { return this.#as([3], 'booleanValue'); }
  get singleNodeValue() { return this.#as([8, 9], 'singleNodeValue')[0] ?? null; } get invalidIteratorState() { return false; } get snapshotLength() { return this.#as([6, 7], 'snapshotLength').length; }
  iterateNext() { if (this.#type !== 4 && this.#type !== 5) throw new TypeError("Failed to execute 'iterateNext' on 'XPathResult': The result type is not an iterator."); return this.#value[this.#at++] ?? null; }
  snapshotItem(k) { if (this.#type !== 6 && this.#type !== 7) throw new TypeError("Failed to execute 'snapshotItem' on 'XPathResult': The result type is not a snapshot."); return this.#value[k >>> 0] ?? null; }
}
faro.constants(XPathResult, Object.fromEntries(['ANY_TYPE', 'NUMBER_TYPE', 'STRING_TYPE', 'BOOLEAN_TYPE', 'UNORDERED_NODE_ITERATOR_TYPE', 'ORDERED_NODE_ITERATOR_TYPE', 'UNORDERED_NODE_SNAPSHOT_TYPE', 'ORDERED_NODE_SNAPSHOT_TYPE', 'ANY_UNORDERED_NODE_TYPE', 'FIRST_ORDERED_NODE_TYPE'].map((n, k) => [n, k])));
class XPathExpression {
  #run; constructor(key, run) { if (key !== compile) throw new TypeError("Failed to construct 'XPathExpression': Illegal constructor"); this.#run = run; }
  evaluate(node, type = 0) {
    if (!faro.nodeKind(node)) throw new TypeError("Failed to execute 'evaluate' on 'XPathExpression': parameter 1 is not of type 'Node'.");
    const v = this.#run({ node, at: 1, size: 1 }), isList = Array.isArray(v); type &= 0xffff;
    if (!type) type = isList ? 4 : typeof v === 'number' ? 1 : typeof v === 'string' ? 2 : 3;
    if (type > 3 && !isList) throw new TypeError("Failed to execute 'evaluate' on 'Document': The result is not a node set, and therefore cannot be converted to the desired type.");
    if (type > 9) fail('NotSupportedError', "Failed to execute 'evaluate' on 'Document': The result type is not supported.");
    return new XPathResult(compile, type, type === 1 ? number(v) : type === 2 ? text(v) : type === 3 ? truth(v) : v);
  }
}
const methods = {
  createExpression(source, resolver = null) { return new XPathExpression(compile, compile(String(source), resolver)); }, createNSResolver(node) { return node; },
  evaluate(source, node, resolver = null, type = 0) { return this.createExpression(source, resolver).evaluate(node, type); },
};
class XPathEvaluator {}
mixin(XPathEvaluator.prototype, methods); mixin(Document.prototype, methods);
expose(XPathResult, XPathExpression, XPathEvaluator);
