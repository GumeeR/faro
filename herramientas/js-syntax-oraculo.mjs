// Lo que comparten los guiones que comparan `js-syntax` con V8: los fragmentos escritos a mano, el veredicto de V8 y lo que
// dice el analizador.
//
// Hay que lanzarlos con `node --expose-internals --experimental-vm-modules --no-warnings`.
import { spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { Session } from 'node:inspector';
import { createRequire } from 'node:module';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const RAIZ = fileURLToPath(new URL('..', import.meta.url));
const ANALIZAR = ['run', '--quiet', '--release', '-p', 'faro-js-syntax', '--example', 'analizar', '--'];

export const DATOS = `${RAIZ}crates/js-syntax/tests/datos/`;

/** Texto de un programa guardado en los datos: ⏎ es un salto de línea y ⟦X⟧ el carácter de código X en hexadecimal. */
export const abrir = (texto) => texto.replace(/⏎/g, '\n')
  .replace(/⟦([0-9a-f]+)⟧/g, (_, hex) => String.fromCodePoint(parseInt(hex, 16)));

/** Los programas de `fragmentos.txt`, como parejas `[objetivos, fuente]`. */
export function fragmentos() {
  return readFileSync(DATOS + 'fragmentos.txt', 'utf8').split('\n')
    .map((linea) => /^([sem]+)\|(.*)$/.exec(linea)).filter(Boolean)
    .map(([, objetivos, fuente]) => [objetivos, abrir(fuente)]);
}

// El inspector dice la línea y la columna exactas; `vm.Script` solo las enseña dibujadas en la traza.
const sesion = new Session();
sesion.connect();
Error.stackTraceLimit = 0;
sesion.post('Runtime.enable', () => {});

// El inspector no analiza módulos. Para ellos, Node guarda en una propiedad oculta del error el dibujo que enseña al
// fallar: «M:línea», la línea del fuente y otra con espacios y ^ debajo de lo que falla.
const { internalBinding } = createRequire(import.meta.url)('internal/test/binding');
const DIBUJO = internalBinding('util').privateSymbols.arrow_message_private_symbol;

/** Veredicto de V8: `null` si acepta el programa, o `{ linea, columna, mensaje }` (desde 1, como los navegadores). */
export function veredictoV8(objetivo, fuente) {
  if (objetivo === 'm') return veredictoModulo(fuente);
  let respuesta;
  // Un guion estricto es como el código de un `eval` directo desde otro que lo es. Con el prefijo, un `#!` ya no estaría al
  // principio: se cambia por un comentario corriente.
  const prefijo = objetivo === 'e' ? '"use strict";\n' : '';
  const expression = prefijo && fuente.startsWith('#!') ? `${prefijo}//${fuente.slice(2)}` : prefijo + fuente;
  sesion.post('Runtime.compileScript', { expression, sourceURL: '', persistScript: false },
    (error, valor) => { if (error) throw new Error(JSON.stringify(error)); respuesta = valor; });
  const detalles = respuesta.exceptionDetails;
  if (!detalles) return null;
  const [mensaje] = detalles.exception.description.split('\n    at ');
  // A veces V8 no sabe dónde está el error, o lo pone en el prefijo: queda como 0:0.
  const linea = detalles.lineNumber + (prefijo ? 0 : 1);
  const seSabe = linea > 0 && detalles.columnNumber >= 0;
  return { linea: seSabe ? linea : 0, columna: seSabe ? detalles.columnNumber + 1 : 0, mensaje: mensaje.replace(/^(\w*Error): /, (_, clase) => (clase === 'SyntaxError' ? '' : clase + ': ')) };
}

function veredictoModulo(fuente) {
  try {
    new vm.SourceTextModule(fuente, { identifier: 'M' });
    return null;
  } catch (error) {
    const [lugar, ...lineas] = error[DIBUJO].split('\n');
    const flechas = lineas.at(-2);
    // Si lo que falla no cabe en la línea, Node no subraya nada y no se sabe dónde está, salvo que sea el final del texto.
    const seSabe = !lugar.endsWith(':0') && (flechas.includes('^') || error.message === 'Unexpected end of input');
    return {
      linea: seSabe ? Number(lugar.slice('M:'.length)) : 0,
      columna: seSabe ? flechas.search(/\^|$/) + 1 : 0,
      mensaje: error.message,
    };
  }
}

/** Veredictos del analizador para una lista de `[objetivo, fuente]`, en el mismo formato. */
export async function veredictosFaro(programas) {
  const lineas = (await filtrar('veredictos', programas)).toString().split('\n');
  return programas.map((_, i) => {
    if (lineas[i] === 'ok') return null;
    if (lineas[i] === undefined || lineas[i] === '') throw new Error(`el analizador se ha caído en el programa ${i}`);
    const [linea, columna, ...mensaje] = lineas[i].split('\t');
    return { linea: +linea, columna: +columna, mensaje: mensaje.join('\t') };
  });
}

/**
 * Árboles en formato ESTree de una lista de programas válidos, como `Buffer`. No se pasan a cadena porque el de un archivo de
 * 9 MB ocupa cientos, y tener dos copias ahoga a un ordenador pequeño.
 */
export async function arbolesFaro(programas) {
  const salida = await filtrar('estree', programas);
  let lugar = 0;
  return programas.map(() => {
    const longitud = salida.readUInt32LE(lugar);
    lugar += 4 + longitud;
    return salida.subarray(lugar - longitud, lugar);
  });
}

/** Pasa unos programas por el ejemplo `analizar`, que Cargo compila si hace falta, y devuelve su salida. */
function filtrar(orden, programas) {
  return new Promise((bien, mal) => {
    const proceso = spawn('cargo', [...ANALIZAR, orden], { cwd: RAIZ, stdio: ['pipe', 'pipe', 'inherit'] });
    const trozos = [];
    proceso.stdout.on('data', (trozo) => trozos.push(trozo));
    proceso.on('error', mal);
    proceso.on('close', (codigo) => {
      if (codigo !== 0) console.error(`analizar ha acabado con ${codigo}`);
      bien(Buffer.concat(trozos));
    });
    proceso.stdin.on('error', () => {});
    proceso.stdin.end(codificar(programas));
  });
}

function codificar(programas) {
  const partes = [];
  for (const [objetivo, fuente] of programas) {
    const texto = Buffer.from(fuente);
    const cabeza = Buffer.alloc(5);
    cabeza.write(objetivo, 0, 'latin1');
    cabeza.writeUInt32LE(texto.length, 1);
    partes.push(cabeza, texto);
  }
  return Buffer.concat(partes);
}
