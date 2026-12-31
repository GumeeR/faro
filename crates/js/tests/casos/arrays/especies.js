// Symbol.species y constructor: qué clase tiene el resultado de cada método.
class Mine extends Array {
  constructor(...args) { super(...args); Mine.calls.push(args.map(String).join()); }
  static calls = [];
}
const calls = () => Mine.calls.splice(0).join(' | ');
const list = Mine.from([3, 1, 2]);
console.log(list, calls());
for (const [name, ...args] of [
  ['map', x => x], ['filter', x => x > 1], ['slice', 1], ['splice', 0, 1], ['concat', [9]], ['flat'], ['flatMap', x => [x]],
  ['toSorted'], ['toReversed'], ['toSpliced', 0, 1], ['with', 0, 5], ['reverse'], ['sort'], ['fill', 0], ['copyWithin', 0, 1],
]) {
  const copy = Mine.from([3, 1, 2]);
  calls();
  const result = copy[name](...args);
  console.log(name, result instanceof Mine, result === copy, result.length, 'llamadas:', calls());
}
const attempt = (name, species) => {
  const array = [1, 2, 3];
  array.constructor = { [Symbol.species]: species };
  try {
    const result = array.map(x => x + 1);
    console.log(name, result, Array.isArray(result));
  } catch (e) { console.log(name, e.name + ':', e.message); }
};
attempt('undefined', undefined);
attempt('null', null);
attempt('Object', Object);
attempt('flecha', () => []);
attempt('número', 5);
attempt('otro objeto', function (length) { return { length, propio: true }; });
attempt('congelado', function () { return Object.freeze([]); });
attempt('de sobra', function () { return [9, 9, 9, 9, 9]; });
for (const constructor of [undefined, null, 5, 'x', {}, Object]) {
  const array = [1, 2];
  array.constructor = constructor;
  try { console.log(typeof constructor, array.concat([3])); } catch (e) {
    console.log(typeof constructor, e.name + ':', e.message);
  }
}
class NoSpecies extends Array { static get [Symbol.species]() { return undefined; } }
console.log(new NoSpecies(1, 2).map(x => x).constructor.name, new NoSpecies(1, 2).slice().constructor.name);

// of y from usan `this` como constructor.
console.log(Array.of.call(Mine, 1, 2), calls());
console.log(Array.from.call(function Thing(n) { this.given = n; }, [1, 2]));
console.log(Array.from.call(function Thing(n) { this.given = n; }, { length: 2, 0: 'a' }));
console.log(Array.of.call(Math.max, 1), Array.from.call({}, [1]), Array.of.call(undefined, 7));

// Symbol.isConcatSpreadable
const like = { length: 2, 0: 'a', 1: 'b', [Symbol.isConcatSpreadable]: true };
const closed = Object.assign([1, 2], { [Symbol.isConcatSpreadable]: false });
console.log([0].concat(like, closed, { length: 1, 0: 'no' }, [[3]], 'xy', null));
console.log([].concat({ length: 3, 1: 'x', [Symbol.isConcatSpreadable]: 1 }), [].concat(new Proxy([1, , 2], {})));
console.log(Array.prototype.concat.call(1, 2), Array.prototype.concat.call('ab', ['c']));
