// Estructuras muy anidadas y que se contienen a sí mismas: el tiempo no crece con el cuadrado de la profundidad.
let a = [];
for (let i = 0; i < 3000; i++) a = [a];
console.log(JSON.stringify(a).length, String(a).length);
let o = {};
for (let i = 0; i < 3000; i++) o = { o };
console.log(JSON.stringify(o).length);
const c = [1];
c.push(c);
console.log(String(c), JSON.stringify([1, 2]));
let deep = c;
for (let i = 0; i < 100; i++) deep = [deep];
try { JSON.stringify(deep); } catch (e) { console.log(e.message); }
console.log(String(deep));
let last = { x: 1 };
let head = last;
for (let i = 0; i < 50; i++) head = { next: head, i };
last.head = head;
try { JSON.stringify(head); } catch (e) { console.log(e.message); }
try { JSON.stringify({}, () => [1]); } catch (e) { console.log(e.name, e.message); }
let n = 0;
try { JSON.stringify({}, () => ({ n: n++ })); } catch (e) { console.log(e.name, e.message, n > 500); }
let t = { toJSON() { return { t }; } };
try { JSON.stringify(t); } catch (e) { console.log(e.name, e.message); }
