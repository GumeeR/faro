// `ToPrimitive`: el orden de `valueOf` y `toString`, `Symbol.toPrimitive` y sus errores.
const log = []; const both = { valueOf() { log.push('v'); return {}; }, toString() { log.push('s'); return {}; } };
for (const f of [
  () => +both, () => `${both}`, () => both + '', () => both == 1, () => both < 1, () => ({})[both],
  () => new Date_(both), () => String(both), () => Number(both), () => BigInt(both), () => both * 1,
  () => Symbol(both), () => [][both], () => 'x'.concat(both), () => Math.max(both), () => isNaN(both),
  () => parseInt(both),
]) try { f(); console.log('ok'); } catch (e) { console.log(e.name, e.message, log.splice(0).join('')); }
for (const [name, value] of Object.entries({
  número: 5, texto: '7', nulo: null, indefinido: undefined, booleano: true, enorme: 10n,
})) {
  const o = { [Symbol.toPrimitive](h) { return h === 'number' ? value : h; } };
  let n;
  try { n = +o; } catch (e) { n = e.message; }
  console.log(name, n, `${o}`, o + '!', o == 'default');
}
for (const bad of [1, {}, 'a', null, undefined]) try {
  console.log(`${{ [Symbol.toPrimitive]: bad, toString: () => 'ts' }}`);
} catch (e) { console.log(e.name, e.message); }
try { `${{ [Symbol.toPrimitive]: () => ({}) }}`; } catch (e) { console.log(e.message); }
try { `${Object.create(null)}`; } catch (e) { console.log(e.message); }
try { Object.create(null) + 1; } catch (e) { console.log(e.message); }
console.log(
  Symbol.prototype[Symbol.toPrimitive].call(Symbol('a')).toString(),
  String(Object(Symbol('b'))),
  Object(1n) + 1n,
  [Object('a')] + '',
  Object(true) + 1,
);
console.log([
  1, [2, [3, null, undefined, [4]]],
] + '', String({}), String([]), String([[]]), String([[], []]), String(function f() { return 1; }), `${[1, 2]}`, `${null} ${undefined} ${true} ${1.50}`);
