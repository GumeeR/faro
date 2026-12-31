// #! solo al principio del todo de un guion. eval analiza un guion; Function, no.
prueba('en eval', () => {
  log(eval('#!/usr/bin/env node\n1'), eval('#! x'), eval('#!\u20282'), (0, eval)('#!a\r3'));
});
prueba('en ningún otro sitio', () => {
  for (const s of [' #!x\n1', '\n#!x\n1', '/**/#!x\n1', '1\n#!x', '# !x', '#\n!1', '"use strict"\n#!x']) log(JSON.stringify(s), lanza(() => eval(s)));
});
prueba('ni en Function', () => {
  log(lanza(() => Function('#!x\nreturn 1')), lanza(() => Function('#!x', '')));
});
