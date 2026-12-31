// Cadenas que pasarían de la longitud máxima: error, y sin intentar reservarlas.
const t = (name, f) => {
  try {
    const r = f();
    console.log(name, typeof r === 'string' ? r.length : r);
  } catch (e) { console.log(name, '!', e.name, e.message); }
};
t('repeat', () => 'x'.repeat(2 ** 30));
t('repeat -1', () => 'x'.repeat(-1));
t('repeat Infinity', () => 'x'.repeat(Infinity));
t('repeat 2 ** 53', () => 'ab'.repeat(2 ** 53));
t('repeat de vacío', () => ''.repeat(2 ** 28));
t('padStart', () => 'x'.padStart(2 ** 30));
t('padEnd', () => 'x'.padEnd(2 ** 53));
t('padEnd con nada', () => 'x'.padEnd(2 ** 53, ''));
// Duplicar no copia: se llega muy lejos sin gastar memoria. El máximo depende de la que haya.
let doubled = 'x', steps = 0;
try { for (; ;) { doubled += doubled; steps++; } } catch (e) { console.log(steps > 20, doubled.length === 2 ** steps, e.name, e.message); }
t('concat', () => doubled.concat(doubled, doubled));
t('plantilla', () => `${doubled}-${doubled}`);
t('asignación', () => { let s = doubled; s += 'corta'; s += s; });
t('+', () => 'a' + doubled + doubled);
t('join', () => new Array(2 ** 20).join('x'.repeat(1024)));
t('join de cuerdas', () => [doubled, doubled, doubled].join(''));
t('String.raw', () => String.raw({ raw: { length: 3, 0: doubled, 1: doubled, 2: doubled } }));
const long = 'x'.repeat(2 ** 20);
t('cortar', () => {
  let s = long;
  for (let i = 0; i < 100; i++) s = s.slice(1) + 'y';
  return [s.length, s.at(-1), s.charCodeAt(0), s.indexOf('y')].join();
});
t('split y join', () => long.slice(0, 1e5).split('').join('-'));
t('fromCharCode', () => String.fromCharCode(...new Array(1e5).fill(65)));
t('encodeURIComponent', () => encodeURIComponent('é'.repeat(1e5)));
t('escape', () => escape('\u4e00'.repeat(1e5)));
t('mayúsculas', () => 'ß'.repeat(1e5).toUpperCase());
t('buscar', () => [
  long.includes('y'), long.lastIndexOf('x'), long.indexOf('x', 1e6), (long + 'fin').indexOf('fin'),
].join());
