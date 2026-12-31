// Clases: métodos, herencia y campos.
class Forma { constructor(n) { this.n = n; this.usos = 0; } area() { return 0; } usa(k) { this.usos += k; return this.area() + this.usos; } }
class Cuadro extends Forma { constructor(l) { super('cuadro'); this.l = l; } area() { return this.l * this.l; } }
class Tira extends Forma { constructor(a, b) { super('tira'); this.a = a; this.b = b; } area() { return this.a * this.b; } }
const f = []; for (let i = 0; i < 100; i++) f.push(i % 2 ? new Cuadro(i) : new Tira(i, i + 1)); let s = 0;
for (let r = 0; r < 25_000; r++) for (let i = 0; i < f.length; i++) s = (s + f[i].usa(r & 3)) % 1000003; fin(s);
