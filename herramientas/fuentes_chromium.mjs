// Qué fuente del equipo usa Chromium para cada texto, preguntándoselo por el protocolo de depuración (`CSS.getPlatformFontsForNode`).
//
//   node herramientas/fuentes_chromium.mjs casos.json > respuestas.json
//
// Cada caso es `[estilo, texto]` o `[estilo, texto, idioma]`, y su respuesta, `[[nombre PostScript, glifos], …]`. Usa el navegador del oráculo,
// que se arranca solo con cualquier orden de `oraculo.mjs`, y no abre ningún otro.
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const ESTADO = process.env.ORACULO_ESTADO ?? join(tmpdir(), 'faro-oraculo.json');

/** Las familias visibles, según el propio sistema. */
export function familias() {
  const guion = 'ObjC.import("AppKit"); ObjC.deepUnwrap($.NSFontManager.sharedFontManager.availableFontFamilies).join("\\n")';
  return execFileSync('osascript', ['-l', 'JavaScript', '-e', guion], { encoding: 'utf8' }).trim().split('\n');
}

/** Una página en blanco del navegador del oráculo, y cómo escribir en ella y enviarle órdenes. */
export async function abrir() {
  execFileSync(process.execPath, [new URL('./oraculo.mjs', import.meta.url).pathname.replace(/%20/g, ' '), 'evaluar', '-', '1'], { input: '<p>' });
  const { navegador } = JSON.parse(readFileSync(ESTADO, 'utf8'));
  const orden = execFileSync('ps', ['-o', 'args=', '-ww', '-p', String(navegador)], { encoding: 'utf8' });
  const perfil = /--user-data-dir=(\S+)/.exec(orden)[1];
  const [puerto, camino] = readFileSync(join(perfil, 'DevToolsActivePort'), 'utf8').split('\n');
  const ws = new WebSocket(`ws://127.0.0.1:${puerto}${camino}`);
  await new Promise((ok, ko) => { ws.onopen = ok; ws.onerror = () => ko(new Error('el navegador del oráculo no contesta')); });
  let numero = 0;
  const esperan = new Map();
  ws.onmessage = (m) => { const d = JSON.parse(m.data); const p = esperan.get(d.id); if (!p) return; esperan.delete(d.id); d.error ? p.ko(new Error(d.error.message)) : p.ok(d.result); };
  const enviar = (method, params = {}, sessionId) => new Promise((ok, ko) => { esperan.set(++numero, { ok, ko }); ws.send(JSON.stringify({ id: numero, method, params, sessionId })); });
  const { targetId } = await enviar('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await enviar('Target.attachToTarget', { targetId, flatten: true });
  const pagina = (method, params) => enviar(method, params, sessionId);
  for (const parte of ['DOM', 'CSS', 'Page']) await pagina(parte + '.enable');
  const { frameTree } = await pagina('Page.getFrameTree');
  /** Cambia el contenido de la página y espera a que cargue sus fuentes. */
  const escribir = async (html) => {
    await pagina('Page.setDocumentContent', { frameId: frameTree.frame.id, html: '<!DOCTYPE html><meta charset=utf-8>' + html });
    await evaluar('() => document.fonts.ready.then(() => document.body.offsetHeight)');
  };
  /** Ejecuta en la página una función, que puede devolver una promesa, con unos datos. */
  const evaluar = async (funcion, ...datos) => {
    const expression = `(${funcion})(${datos.map((d) => JSON.stringify(d)).join()})`;
    const r = await pagina('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  };
  await escribir('');
  return { pagina, escribir, evaluar, cerrar: async () => { await enviar('Target.closeTarget', { targetId }); ws.close(); } };
}

const escapar = (t) => t.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);

/** Imprime una lista en JSON con un elemento por línea. */
export const imprimir = (lista) => console.log('[\n' + lista.map((e) => JSON.stringify(e)).join(',\n') + '\n]');

/** Las fuentes de cada caso. `cabecera` va en el `<head>`: sirve para declarar fuentes con `@font-face`. */
export async function fuentes(casos, cabecera = '') {
  const { pagina, escribir, cerrar } = await abrir();
  const salida = [];
  try {
    for (let i = 0; i < casos.length; i += 1000) {
      const trozo = casos.slice(i, i + 1000);
      const cuerpo = trozo.map(([estilo, texto, idioma]) => `<div style="${escapar(estilo)}"${idioma ? ` lang="${idioma}"` : ''}>${escapar(texto)}</div>`).join('');
      await escribir(`${cabecera}<body>${cuerpo}`);
      const { root } = await pagina('DOM.getDocument', { depth: -1 });
      const { nodeIds } = await pagina('DOM.querySelectorAll', { nodeId: root.nodeId, selector: 'body > div' });
      const respuestas = await Promise.all(nodeIds.map((nodeId) => pagina('CSS.getPlatformFontsForNode', { nodeId })));
      salida.push(...respuestas.map((r) => r.fonts.map((f) => [f.postScriptName, f.glyphCount])));
    }
  } finally { await cerrar(); }
  return salida;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const casos = JSON.parse(readFileSync(process.argv[2], 'utf8'));
  imprimir((await fuentes(casos)).map((f, i) => [...casos[i], f]));
}
