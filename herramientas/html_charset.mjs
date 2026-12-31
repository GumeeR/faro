#!/usr/bin/env node
// Escribe crates/html/tests/datos/charset.json: qué codificación elige Chromium para una página según sus bytes y la cabecera Content-Type.
//
//   node herramientas/html_charset.mjs
//
// Cada fila es `[bytes en hexadecimal, charset de la cabecera o null, document.characterSet]`. Las páginas se cargan de verdad
// en un `<iframe>`, desde un servidor que este guion abre mientras tanto en el propio equipo.
import { writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { evaluar } from './html_oraculo.mjs';

const relleno = (n) => 'x'.repeat(n);
const M = '<meta charset=koi8-r>';
const CASOS = [
  '', M, '<meta charset=" KOI8-R ">', "<meta charset='koi8-r'>", '<META CHARSET=KOI8-R>', '<meta charset>' + M, '<meta charset="">' + M, '<meta charset=nada>' + M,
  '<meta charset=koi8-r', '<meta charset=koi8-r ', '<meta/charset=koi8-r/>', '<meta a=b charset=koi8-r>', '<metacharset=koi8-r>' + '<meta charset=big5>',
  '<meta http-equiv=content-type content="text/html; charset=koi8-r">', '<meta content="text/html; charset=koi8-r" http-equiv=Content-Type>', '<meta content="text/html; charset=koi8-r">',
  '<meta http-equiv=refresh content="text/html; charset=koi8-r">', '<meta http-equiv=content-type content="charset = \'koi8-r\'">', '<meta http-equiv=content-type content="charset=koi8-r;x">',
  '<meta http-equiv=content-type content="charset=\'koi8-r">', '<meta http-equiv=content-type content="charsetx charset=koi8-r">', '<meta http-equiv=content-type content="x" charset=koi8-r>',
  '<meta charset=big5 http-equiv=content-type content="charset=koi8-r">', '<meta http-equiv=content-type content="charset=koi8-r" charset=big5>',
  '<meta charset=utf-16>', '<meta charset=utf-16be>', '<meta charset=utf-16le>', '<meta charset=x-user-defined>', '<meta charset=iso-2022-kr>', '<meta charset=hz-gb-2312>', '<meta charset=replacement>', '<meta charset=utf-7>', '<meta charset=latin1>', '<meta charset=gb2312>', '<meta charset=ks_c_5601-1987>',
  '<!--' + M + '-->', '<!--' + M + '-->' + '<meta charset=big5>', '<!-->' + M, '<script>' + M + '</script>', '<style>' + M + '</style>', '<title>' + M + '</title>', '<textarea>' + M + '</textarea>', '<noscript>' + M + '</noscript>', '<template>' + M + '</template>', '<xmp>' + M + '</xmp>', '<iframe>' + M + '</iframe>',
  '<p>' + M, '<body>' + M, '<p title="' + M + '">', '</p' + M, '<a>' + M, '</html>' + M, '<svg>' + M, '<?x ' + M, '<!x ' + M, '<!DOCTYPE html>' + M, '<html><head><title>a</title>' + M, '<x' + M,
  '<title>' + relleno(1100) + '</title>' + M, '<body>' + relleno(1100) + M, relleno(1100) + M, '<!--' + relleno(1100) + '-->' + M, '<script>' + relleno(3000) + '</script>' + M, '<p>' + relleno(1000) + M, '<p>' + relleno(1015) + M, '<p>' + relleno(1025) + M,
  '<head>' + '<link>'.repeat(400) + M, '<head></head>' + '<link>'.repeat(400) + M, '<div></div>' + '<link>'.repeat(400) + M, '<html><head>' + '<meta name=a>'.repeat(200) + M, '<head>' + '<template></template>'.repeat(80) + M, '<head>' + '<noscript></noscript>'.repeat(80) + M, '<head>' + '<object></object>'.repeat(80) + M,
  '\ufeff' + M, '\ufeff', 'é' + M, 'ñandú', M + M.replace('koi8-r', 'big5'), '<html lang=ru>' + M, '\0' + M, '<\0meta charset=koi8-r>', '<meta\0 charset=koi8-r>',
].map((t) => [...Buffer.from(t, 'utf8')]);
CASOS.push([0xfe, 0xff, 0, 0x3c], [0xff, 0xfe, 0x3c, 0], [0xff, 0xfe, 0, 0, 0x3c], [0x3c, 0, 0x3f, 0, 0x78, 0], [0, 0x3c, 0, 0x3f, 0, 0x78], [0xef, 0xbb], [0xef, 0xbb, 0xbf], [0xfe], [0xff, 0xfe], [0xdd, 0x73, 0x66, 0x73, 0x3c]);
CASOS.push(...['<?xml version="1.0" encoding="koi8-r"?>', '<?xml encoding=\'koi8-r\'?>x', ' <?xml version="1.0" encoding="koi8-r"?>', '<?xml version="1.0" encoding=koi8-r?>', '<?xml version="1.0" encoding="koi8-r"', '<?xml version="1.0" encoding="koi8-r"?>' + '<meta charset=big5>', '<?xml version="1.0" encoding="utf-16"?>', '<?XML version="1.0" encoding="koi8-r"?>', '<?xml version="1.0"?>' + M].map((t) => [...Buffer.from(t)]));

const filas = CASOS.flatMap((bytes, i) => [null, ...(i % 6 === 0 ? ['koi8-u', 'no-existe'] : [])].map((http) => [bytes, http]));
const servidor = createServer((peticion, respuesta) => {
  const [bytes, http] = filas[Number(peticion.url.slice(1))] ?? [[], null];
  respuesta.writeHead(200, { 'Content-Type': 'text/html' + (http ? ';charset=' + http : '') });
  respuesta.end(Buffer.from(bytes));
});
await new Promise((ok) => servidor.listen(0, '127.0.0.1', ok));
const elegidas = await evaluar(`(async () => { const r = [];
  for (let i = 0; i < ${filas.length}; i++) r.push(await new Promise((ok) => {
    const marco = document.createElement('iframe');
    marco.onload = () => { const c = marco.contentDocument.characterSet; marco.remove(); ok(c); };
    marco.src = '/' + i;
    document.body.append(marco);
  }));
  return r; })()`, `http://127.0.0.1:${servidor.address().port}/pagina`);
servidor.close();
writeFileSync(new URL('../crates/html/tests/datos/charset.json', import.meta.url), '[\n' + filas.map(([bytes, http], i) => JSON.stringify([Buffer.from(bytes).toString('hex'), http, elegidas[i]])).join(',\n') + '\n]\n');
console.log(`${filas.length} páginas`);
