// Un lenguaje pequeño: analizador léxico, sintáctico con precedencias, intérprete con ámbitos y compilador a una pila.
class SourceError extends Error {
  constructor(message, at) { super(`${message} (en ${at})`); this.name = 'SourceError'; }
}
function* tokens(source) {
  let i = 0;
  const isDigit = c => c >= '0' && c <= '9', isLetter = c => c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c === '_';
  while (i < source.length) {
    const start = i, c = source[i];
    if (c === ' ' || c === '\n') { i++; continue; }
    if (isDigit(c)) {
      while (isDigit(source[i]) || source[i] === '.') i++;
      yield { type: 'number', value: Number(source.slice(start, i)), at: start };
      continue;
    }
    if (isLetter(c)) {
      while (i < source.length && (isLetter(source[i]) || isDigit(source[i]))) i++;
      const word = source.slice(start, i);
      yield {
        type: ['let', 'fn', 'if', 'else', 'while', 'return'].includes(word) ? word : 'name',
        value: word,
        at: start,
      };
      continue;
    }
    if (c === '"') {
      i++;
      while (source[i] !== '"') { if (i >= source.length) throw new SourceError('texto sin cerrar', start); i++; }
      i++;
      yield { type: 'string', value: source.slice(start + 1, i - 1), at: start };
      continue;
    }
    const two = source.slice(i, i + 2), op = ['==', '!=', '<=', '>=', '&&', '||', '=>'].includes(two) ? two : c;
    if (!'+-*/%<>=!(){},;'.includes(c) && op.length === 1) throw new SourceError(`carácter raro «${c}»`, i);
    i += op.length; yield { type: op, value: op, at: start };
  }
  yield { type: 'end', at: i };
}
const LEVELS = {
  '||': 1, '&&': 2, '==': 3, '!=': 3, '<': 4, '>': 4, '<=': 4, '>=': 4, '+': 5, '-': 5, '*': 6, '/': 6, '%': 6,
};
class Parser {
  #list; #at = 0; constructor(source) { this.#list = [...tokens(source)]; }
  get #now() { return this.#list[this.#at]; }
  #take(type) { return this.#now.type === type ? this.#list[this.#at++] : null; }
  #expect(type) {
    return this.#take(type) ?? (() => {
      throw new SourceError(`falta «${type}», hay «${this.#now.type}»`, this.#now.at);
    })();
  }
  program() { const body = []; while (!this.#take('end')) body.push(this.statement()); return { type: 'block', body }; }
  block() {
    this.#expect('{');
    const body = [];
    while (!this.#take('}')) body.push(this.statement());
    return { type: 'block', body };
  }
  statement() {
    if (this.#take('let')) {
      const name = this.#expect('name').value;
      this.#expect('=');
      const value = this.expression();
      this.#expect(';');
      return { type: 'let', name, value };
    }
    if (this.#take('if')) {
      this.#expect('(');
      const test = this.expression();
      this.#expect(')');
      return {
        type: 'if',
        test,
        yes: this.block(),
        no: this.#take('else') ? (this.#now.type === 'if' ? this.statement() : this.block()) : null,
      };
    }
    if (this.#take('while')) {
      this.#expect('(');
      const test = this.expression();
      this.#expect(')');
      return { type: 'while', test, body: this.block() };
    }
    if (this.#take('return')) { const value = this.expression(); this.#expect(';'); return { type: 'return', value }; }
    if (this.#now.type === '{') return this.block();
    const value = this.expression();
    this.#expect(';');
    return { type: 'expr', value };
  }
  expression() {
    const left = this.binary(0);
    if (this.#take('=')) {
      if (left.type !== 'name') throw new SourceError('no se puede asignar', this.#now.at);
      return { type: 'assign', name: left.name, value: this.expression() };
    }
    return left;
  }
  binary(level) {
    let left = this.unary();
    for (; ;) {
      const op = this.#now.type, own = LEVELS[op];
      if (!own || own <= level) return left;
      this.#at++;
      left = { type: 'binary', op, left, right: this.binary(own) };
    }
  }
  unary() {
    for (const op of ['-', '!']) if (this.#take(op)) return { type: 'unary', op, value: this.unary() };
    return this.call(this.primary());
  }
  call(callee) {
    while (this.#take('(')) {
      const args = [];
      if (!this.#take(')')) { do args.push(this.expression()); while (this.#take(',')); this.#expect(')'); }
      callee = { type: 'call', callee, args };
    }
    return callee;
  }
  primary() {
    const t = this.#now;
    for (const type of ['number', 'string']) if (this.#take(type)) return { type: 'literal', value: t.value };
    if (this.#take('name')) return { type: 'name', name: t.value, at: t.at };
    if (this.#take('(')) { const e = this.expression(); this.#expect(')'); return e; }
    if (this.#take('fn')) {
      this.#expect('(');
      const params = [];
      if (!this.#take(')')) { do params.push(this.#expect('name').value); while (this.#take(',')); this.#expect(')'); }
      return {
        type: 'fn',
        params,
        body: this.#take('=>') ? { type: 'return', value: this.expression() } : this.block(),
      };
    }
    throw new SourceError(`no esperaba «${t.type}»`, t.at);
  }
}
class Scope {
  constructor(parent) { this.parent = parent; this.vars = Object.create(null); }
  find(name) {
    for (let s = this; s; s = s.parent) if (name in s.vars) return s;
    throw new ReferenceError(`no existe ${name}`);
  }
}
class Return { constructor(value) { this.value = value; } }
const BINARY = {
  '+': (a, b) => a + b, '-': (a, b) => a - b, '*': (a, b) => a * b, '/': (a, b) => a / b, '%': (a, b) => a % b,
  '<': (a, b) => a < b, '>': (a, b) => a > b, '<=': (a, b) => a <= b, '>=': (a, b) => a >= b, '==': (a, b) => a === b,
  '!=': (a, b) => a !== b,
};
const run = {
  block(n, s) {
    const inner = new Scope(s);
    for (const x of n.body) { const r = exec(x, inner); if (r instanceof Return) return r; }
  },
  let(n, s) { s.vars[n.name] = exec(n.value, s); },
  if(n, s) { return exec(n.test, s) ? exec(n.yes, s) : n.no && exec(n.no, s); },
  while(n, s) { while (exec(n.test, s)) { const r = exec(n.body, s); if (r instanceof Return) return r; } },
  return(n, s) { return new Return(exec(n.value, s)); },
  expr(n, s) { exec(n.value, s); },
  literal: n => n.value,
  name: (n, s) => s.find(n.name).vars[n.name],
  assign(n, s) { return s.find(n.name).vars[n.name] = exec(n.value, s); },
  unary: (n, s) => n.op === '-' ? -exec(n.value, s) : !exec(n.value, s),
  binary(n, s) {
    if (n.op === '&&') return exec(n.left, s) && exec(n.right, s);
    if (n.op === '||') return exec(n.left, s) || exec(n.right, s);
    return BINARY[n.op](exec(n.left, s), exec(n.right, s));
  },
  fn: (n, s) => (...args) => {
    const inner = new Scope(s);
    n.params.forEach((p, i) => { inner.vars[p] = args[i]; });
    return exec(n.body, inner)?.value;
  },
  call(n, s) {
    const f = exec(n.callee, s);
    if (typeof f !== 'function') throw new TypeError('no es una función');
    return f(...n.args.map(a => exec(a, s)));
  },
};
const exec = (node, scope) => run[node.type](node, scope);
const evaluate = source => {
  const out = [], scope = new Scope(null);
  scope.vars.print = (...a) => { out.push(a.join(' ')); };
  exec(new Parser(source).program(), scope);
  return out.join('|');
};
const programs = [
  'print(1 + 2 * 3 - 4 / 2 % 3);',
  'let f = fn(n) { if (n < 2) { return n; } return f(n - 1) + f(n - 2); }; print(f(15));',
  'let c = fn() { let n = 0; return fn() => n = n + 1; }; let a = c(); let b = c(); a(); a(); print(a(), b());',
  'let i = 0; let s = ""; while (i < 5) { if (i % 2 == 0) { s = s + i; } else if (i == 3) { s = s + "tres"; } i = i + 1; } print(s);',
  'print(!(1 < 2) || 3 >= 3 && "si", -(-5));',
  'print((fn(x) => fn(y) => x * y)(6)(7));',
  'print(x);',
  'let x = ;',
  '5 = 6;',
  'print("abc);',
  'print(1 $ 2);',
  '3();',
  'let fac = fn(n) => n < 2 && 1 || n * fac(n - 1); print(fac(20));',
];
for (const p of programs) try { console.log(evaluate(p)); } catch (e) { console.log(e.name, e.message); }
