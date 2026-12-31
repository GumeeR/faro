// Comprueba la tabla de Huffman de HPACK de `crates/http/src/h2/huffman.rs` contra la de Node (nghttp2).
//
//   node herramientas/http_huffman.mjs
//
// Lee las longitudes del propio archivo de Rust, deduce los códigos como hace él y los compara con lo que Node manda por un socket: un
// cliente de `http2` envía una cabecera por cada carácter que admite, y aquí se lee la trama a mano. Los controles no se pueden mandar en una
// cabecera; de ellos solo se comprueba que el código entero esté completo.
import { readFileSync } from 'node:fs';
import http2 from 'node:http2';
import net from 'node:net';

const fuente = readFileSync(new URL('../crates/http/src/h2/huffman.rs', import.meta.url), 'utf8');
const LONGITUDES = /const LENGTHS[^=]*= \[([^\]]*)\]/.exec(fuente)[1].match(/\d+/g).map(Number);
if (LONGITUDES.length !== 257) throw new Error(`hay ${LONGITUDES.length} longitudes`);
const codigos = Array(257);
let siguiente = 0n;
for (let bits = 1; bits <= 30; bits++) {
  siguiente <<= 1n;
  for (let s = 0; s < 257; s++) if (LONGITUDES[s] === bits) codigos[s] = (siguiente++).toString(2).padStart(bits, '0');
}
if (siguiente !== 1n << 30n) throw new Error('el código no está completo');

// Cada valor son muchas `a` (cinco bits, para que comprimir compense) y el carácter que interesa.
const probados = [];
for (let c = 32; c < 256; c++) if (c !== 127) probados.push(c);
const servidor = net.createServer((s) => {
  let datos = Buffer.alloc(0), bloque = Buffer.alloc(0);
  s.write(Buffer.from([0, 0, 0, 4, 0, 0, 0, 0, 0]));
  s.on('error', () => {});
  s.on('data', (d) => {
    datos = Buffer.concat([datos, d]);
    let en = 24;
    bloque = Buffer.alloc(0);
    while (en + 9 <= datos.length) {
      const largo = datos.readUIntBE(en, 3), tipo = datos[en + 3], marcas = datos[en + 4];
      if (en + 9 + largo > datos.length) return;
      if (tipo === 1 || tipo === 9) {
        let contenido = datos.subarray(en + 9, en + 9 + largo);
        if (tipo === 1 && marcas & 0x20) contenido = contenido.subarray(5);
        bloque = Buffer.concat([bloque, contenido]);
        if (marcas & 4) { terminar(bloque); return; }
      }
      en += 9 + largo;
    }
  });
});
function terminar(bloque) {
  // Los bits de cada texto comprimido que empiece por el relleno.
  const bits = [...bloque].map((b) => b.toString(2).padStart(8, '0')).join('');
  let mal = 0;
  for (const c of probados) {
    const esperado = codigos[97].repeat(12) + codigos[c] + codigos[97].repeat(12);
    let visto = false;
    for (let i = bits.indexOf(esperado); i >= 0; i = bits.indexOf(esperado, i + 1)) if (i % 8 === 0) visto = true;
    if (!visto) { mal++; console.error(`el carácter ${c} no se codifica como dice Node`); }
  }
  console.log(`${probados.length - mal} de ${probados.length} códigos iguales`);
  process.exit(mal ? 1 : 0);
}
servidor.listen(0, '127.0.0.1', () => {
  const cliente = http2.connect(`http://127.0.0.1:${servidor.address().port}`, { maxDeflateDynamicTableSize: 0 });
  cliente.on('error', () => {});
  const cabeceras = { ':path': '/' };
  for (const c of probados) cabeceras[`x-${c}`] = 'a'.repeat(12) + String.fromCharCode(c) + 'a'.repeat(12);
  cliente.request(cabeceras).on('error', () => {});
});
