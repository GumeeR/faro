// `replace` y compañía con un `exec` que se inventa los resultados: la posición que da puede estar fuera del texto o ir hacia atrás.
function conExec(...respuestas) {
  const re = /x/g;
  re.exec = () => respuestas.shift() ?? null;
  return re;
}
const hallado = (texto, index) => Object.assign([texto], { index });

for (const [nombre, indices] of [
  ['fuera del texto', [1e9]],
  ['dos veces fuera', [1e9, 1e9 + 1]],
  ['fuera y luego dentro', [1e9, 2]],
  ['hacia atrás', [4, 1]],
  ['negativa', [-5]],
  ['ni un número', [NaN, 'dos', undefined]],
  ['infinita', [Infinity, -Infinity]],
  ['justo al final', [6, 6]],
]) {
  console.log(nombre, JSON.stringify('abcdef'.replace(conExec(...indices.map((i) => hallado('bc', i))), '[$&|$`|$\']')));
}

const larga = 'z'.repeat(20);
console.log('más larga que el texto', JSON.stringify('abcdef'.replace(conExec(hallado(larga, 3), hallado('f', 5)), '<$&>')));
console.log('vacía', JSON.stringify('abc'.replace(conExec(hallado('', 0), hallado('', 0), hallado('', 1)), '-')));
console.log('con una función', JSON.stringify('abcdef'.replace(conExec(hallado('bc', 1e9)), (...a) => JSON.stringify(a))));
