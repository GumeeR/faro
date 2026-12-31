// Genera casos sueltos de `crates/http` contestados por Node.
//
//   node herramientas/http_casos.mjs
//
// `data.json`: direcciones `data:` con el tipo y el contenido (en base64) que da `fetch`, o nulos si falla.
import { writeFileSync } from 'node:fs';

const direcciones = [
  'data:,hola', 'data:,', 'data:', 'data:text/html', 'data:text/html,<b>hola%20mundo</b>', 'data:text/html;charset=utf-8,%C3%B1', 'data:;charset=utf-8,x',
  'data:text/plain;base64,aG9sYQ==', 'data:text/plain;base64,aG9sYQ', 'data:text/plain;base64,aG9s%59Q%3D%3D', 'data:text/plain;base64,aG 9s\nYQ', 'data:text/plain;base64,a',
  'data:text/plain;base64,aG9sYQ=', 'data:text/plain;base64,****', 'data:text/plain; base64,aG9sYQ==', 'data:text/plain;  BASE64 ,aG9sYQ==', 'data:text/plain;base64;x=y,aG9sYQ==',
  'data:base64,aG9sYQ==', 'data:;base64,aG9sYQ==', 'data: ;base64,aG9sYQ==', 'data:text/plain;base 64,aG9sYQ==', 'data:text,x', 'data:text/html;charset="a,b",x', 'data:TEXT/HTML;X=Y,x',
  'data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg"/>#ancla', 'data:,a#b', 'data:,a?b', 'data:,a%23b', 'data:,%zz%4', 'data:,ñ', 'data:/plain,x', 'data:text/plain;a="b;c",x',
  'data:text/plain;charset,x', 'data:text/plain;charset=,x', 'data:,a,b', 'data: text/html ,x', 'data:text/html ;charset=x,y', 'data:;,x', 'data:;x=y;base64,WA', 'data:application/x-a;b=c d,x',
  'data:text/html;base64,', 'data:,%00%ff', 'data:x/x;base64=,WA', 'data:*/*,x', 'data:text/javascript,1%2B1', 'DATA:,x', 'data://a/b,c',
];
const casos = [];
for (const d of direcciones) {
  try { const r = await fetch(d); casos.push([d, r.headers.get('content-type'), Buffer.from(await r.arrayBuffer()).toString('base64')]); }
  catch { casos.push([d, null, null]); }
}
writeFileSync(new URL('../crates/http/tests/datos/data.json', import.meta.url), '[\n' + casos.map((c) => JSON.stringify(c)).join(',\n') + '\n]\n');
console.log(`${casos.length} direcciones data:`);
