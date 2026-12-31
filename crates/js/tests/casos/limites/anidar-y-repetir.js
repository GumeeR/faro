// Código generado con miles de piezas: ni el analizador ni el compilador se quedan sin pila ni sin registros.
const attempt = (name, source) => {
  try { console.log(name, (0, eval)(source)); } catch (e) { console.log(name, e.name); }
};
const times = (n, f) => Array.from({ length: n }, (_, i) => f(i));
attempt('lógica', times(3000, () => 'false').join('||') + '||7');
attempt('else if', 'var r;' + times(1500, i => `if(${i}===1499)r=${i};else `).join('') + 'r=-1;r');
attempt(
  'variables capturadas',
  '(function(){' + times(500, i => `let v${i}=${i};`).join('') + 'return ()=>v0+v499})()()',
);
attempt('sentencias', 'var n=0;' + 'n++;'.repeat(20000) + 'n');
attempt('funciones', times(2000, i => `function f${i}(){return ${i}}`).join('') + 'f1999()');
attempt('clases con métodos', `new (class{${times(1000, i => `m${i}(){return ${i}}`).join('')}})().m999()`);
attempt('plantilla', '`' + times(2000, i => '${' + (i % 10) + '}').join('') + '`.length');
attempt('desestructurar', `var {${times(1000, i => 'd' + i).join()}}={d999:'último'};d999`);
attempt('cadena de asignaciones', times(500, i => `globalThis.g${i}=`).join('') + '3;g0+g499');
attempt('números distintos', '[' + times(3000, i => i + 0.5).join() + '].reduce((a,b)=>a+b)');
attempt('textos distintos', '[' + times(3000, i => `"t${i}"`).join() + '].join("").length');
attempt('bloques', '{'.repeat(300) + 'let x=5;' + '}'.repeat(300) + 'x=1');
attempt('unarios', '-+'.repeat(500) + '4');
attempt('bucles', 'var s=0;' + times(12, i => `for(var i${i}=0;i${i}<2;i${i}++)`).join('') + 's++;s');
// Con mucha más profundidad el analizador se rinde, pero con un error que se puede capturar.
for (const [open, middle, close] of [
  ['(', '1', ')'], ['[', '', ']'], ['{', '', '}'], ['-', '1', ''], ['!', '1', ''], ['()=>', '1', ''],
  ['if(1)', ';', ''], ['a:', ';', ''], ['x?', '1', ':1'], ['`${', '1', '}`'], ['({a:', '1', '})'],
  ['(function(){', '', '})'], ['new ', 'x', ''], ['typeof ', '1', ''], ['for(;;)', ';', ''],
]) {
  let outcome = 'bien';
  try { new Function(open.repeat(200000) + middle + close.repeat(200000)); } catch (e) {
    outcome = e instanceof RangeError || e instanceof SyntaxError ? 'error normal' : e.name;
  }
  if (outcome !== 'bien' && outcome !== 'error normal') console.log(open, outcome);
}
console.log('sigue en pie');
