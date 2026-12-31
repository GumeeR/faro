prueba('octales heredados: hasta tres cifras y como mucho 377', () => {
  const codes = (s) => [...s].map((c) => c.charCodeAt(0));
  log(codes('\1'), codes('\12'), codes('\101'), codes('\377'), codes('\400'), codes('\477'), codes('\78'), codes('\08'), codes('\0'), codes('\00'), codes('\0001'));
});
prueba('en modo estricto solo vale \\0 sin cifra detrás', () => {
  for (const s of ['"\\0"', '"\\1"', '"\\01"', '"\\08"', '"\\00"', '"\\8"', '"\\9"', '"\\x00"', '"\\0a"'])
    log(s, lanza(() => Function('"use strict"; return ' + s)()), lanza(() => Function('return ' + s)()));
});
prueba('un octal antes de la directiva también es error', () => {
  log(lanza(() => Function('"\\1"; "use strict"; return 1')()), lanza(() => Function('"\\1"; return 1')()));
});
