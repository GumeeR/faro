// Recursión honda, mutua y sin fin.
const depth = n => n === 0 ? 0 : 1 + depth(n - 1);
console.log(depth(5000));
const even = n => n === 0 || odd(n - 1), odd = n => n !== 0 && even(n - 1);
console.log(even(4001), odd(4001));
let count = 0;
function forever() { count++; forever(); }
try { forever(); } catch (e) { console.log(e instanceof RangeError, e.message, count > 5000); }
count = 0;
const viaNative = () => { count++; [1].forEach(viaNative); };
try { viaNative(); } catch (e) { console.log(e instanceof RangeError, e.message, count > 500); }
const loop = {}; loop.toString = () => `${loop}`;
try { String(loop); } catch (e) { console.log(e.name, e.message); }
const getter = { get x() { return this.x; } };
try { getter.x; } catch (e) { console.log(e.name, e.message); }
class K { constructor() { new K(); } }
try { new K(); } catch (e) { console.log(e.name, e.message); }
const proxy = new Proxy({}, { get(t, k, r) { return r[k]; } });
try { proxy.x; } catch (e) { console.log(e.name, e.message); }
let recovered = 0; function deep() { try { deep(); } catch { recovered++; } } deep(); console.log(recovered > 0);
function withFinally() { try { withFinally(); } finally { count = -1; } }
try { withFinally(); } catch (e) { console.log(e.name, count); }
const fib = n => n < 2 ? n : fib(n - 1) + fib(n - 2);
console.log(fib(20));
function ack(m, n) { return m === 0 ? n + 1 : n === 0 ? ack(m - 1, 1) : ack(m - 1, ack(m, n - 1)); }
console.log(ack(2, 9));
const hanoi = (n, a, b, c) => n === 0 ? 0 : hanoi(n - 1, a, c, b) + 1 + hanoi(n - 1, c, b, a);
console.log(hanoi(10, 'a', 'b', 'c'));
console.log(depth(100));
