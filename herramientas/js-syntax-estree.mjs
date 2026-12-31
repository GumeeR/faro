// El árbol de acorn, volcado con el mismo formato que `crates/js-syntax/tests/analizador/estree.rs`.
//
// Recorre cualquier nodo sin conocer su tipo: solo se nombran los que se tratan aparte. Así, si acorn dice algo que
// nuestro árbol no tiene, la comparación falla en vez de callárselo.
//
// Los datos de cada función (modo estricto y lo que usa) no están en ESTree: se calculan aquí, recorriendo el árbol, y
// por tanto comprueban los que el analizador de Rust calcula sobre la marcha.
import { createRequire } from 'node:module';

// Node lleva acorn dentro; hace falta `--expose-internals`.
const acorn = createRequire(import.meta.url)('internal/deps/acorn/acorn/dist/acorn');

/** Analiza con acorn. Lanza una excepción si no acepta el programa. */
export function analizar(objetivo, fuente) {
  return acorn.parse(fuente, { ecmaVersion: 2025, sourceType: objetivo === 'm' ? 'module' : 'script', allowHashBang: true });
}

const SIN_POSICION = new Set(['AssignmentPattern', 'CatchClause', 'ExportSpecifier', 'ImportAttribute',
  'ImportDefaultSpecifier', 'ImportNamespaceSpecifier', 'ImportSpecifier', 'MethodDefinition', 'PrivateIdentifier',
  'Program', 'Property', 'PropertyDefinition', 'RestElement', 'SpreadElement', 'SwitchCase', 'TemplateElement',
  'VariableDeclarator']);
const OMITIDAS = new Set(['type', 'start', 'end', 'raw', 'directive', 'sourceType', 'tail']);
const BLANCOS = /(?:\s|\/\/.*|\/\*[^]*?\*\/)*/y;
const clavesDe = new Map();

/** Vuelca el árbol de un programa. */
export function volcar(programa, objetivo, fuente) {
  const contexto = { hechos: {}, estricto: objetivo !== 's' || tieneUseStrict(programa.body), arriba: { await: false } };
  const cuerpo = lista(programa.body, contexto);
  return `{"type":"Program","body":${cuerpo},"faro":${hechos(contexto)},"topLevelAwait":${contexto.arriba.await}}`;

  function nodo(n, c, conPosicion = true) {
    switch (n.type) {
      case 'Identifier':
        if (n.name === 'arguments') c.hechos.arguments = true;
        return `${abrir(n, conPosicion)},"name":${JSON.stringify(n.name)}}`;
      case 'ThisExpression': c.hechos.this = true; break;
      case 'Super': c.hechos.this = c.hechos.super = true; return '{"type":"Super"}';
      case 'WithStatement': c.hechos.with = true; break;
      case 'MetaProperty':
        if (n.meta.name === 'new') c.hechos['new.target'] = true;
        return `{"type":"${n.meta.name}.${n.property.name}","start":${n.start},"end":${n.end}}`;
      case 'CallExpression':
        if (n.callee.type === 'Identifier' && n.callee.name === 'eval' && !n.optional) c.hechos.eval = true;
        break;
      case 'AwaitExpression': if (c.arriba) c.arriba.await = true; break;
      case 'ForOfStatement': if (c.arriba && n.await) c.arriba.await = true;
      // Sigue: también es un bucle con declaración.
      case 'ForInStatement': case 'ForStatement':
        return general(n, c, conPosicion, { left: sinSitio, init: sinSitio });
      case 'Literal': return literal(n, conPosicion);
      case 'TemplateElement':
        return `{"type":"TemplateElement","cooked":${JSON.stringify(n.value.cooked)},"raw":${JSON.stringify(n.value.raw)}}`;
      case 'TaggedTemplateExpression': return general(n, c, conPosicion, { quasi: (q) => nodo(q, c, false) });
      case 'TryStatement': return general(n, c, conPosicion, { block: sinSitio, finalizer: sinSitio });
      case 'CatchClause': return general(n, c, conPosicion, { body: sinSitio });
      case 'LabeledStatement': case 'BreakStatement': case 'ContinueStatement':
        return general(n, c, conPosicion, { label: etiqueta });
      case 'MemberExpression': return general(n, c, conPosicion, n.computed ? {} : { property: clave });
      case 'Property': return propiedad(n, c);
      case 'ObjectPattern': return general(n, c, conPosicion, { properties: propiedadesDePatron });
      case 'ImportSpecifier': case 'ImportDefaultSpecifier': case 'ImportNamespaceSpecifier':
      case 'ExportSpecifier': case 'ImportAttribute':
        return general(n, c, conPosicion, { local: nombre, imported: nombre, exported: nombre, key: nombre, value: nombre });
      case 'ImportDeclaration': case 'ExportNamedDeclaration': return general(n, c, conPosicion, { source: nombre });
      case 'ExportAllDeclaration': return general(n, c, conPosicion, { source: nombre, exported: nombre });
      case 'FunctionDeclaration': case 'FunctionExpression': case 'ArrowFunctionExpression':
        return funcion(n, c, n.start, n.end);
      case 'ClassDeclaration': case 'ClassExpression': return clase(n, c);
    }
    return general(n, c, conPosicion, {});
  }

  function general(n, c, conPosicion, especiales) {
    let salida = abrir(n, conPosicion);
    let claves = clavesDe.get(n.type);
    if (!claves) {
      claves = Object.keys(n).filter((k) => !OMITIDAS.has(k)).sort();
      clavesDe.set(n.type, claves);
    }
    for (const k of claves) {
      const v = n[k];
      if (v === undefined) throw new Error(`${n.type} sin ${k}`);
      salida += `,"${k}":` + (v !== null && especiales[k] ? especiales[k](v, c) : valor(v, c));
    }
    return salida + '}';
  }

  function valor(v, c) {
    if (Array.isArray(v)) return lista(v, c);
    return v !== null && typeof v === 'object' ? nodo(v, c) : JSON.stringify(v);
  }
  function lista(items, c) { return '[' + items.map((n) => (n ? nodo(n, c) : 'null')).join(',') + ']'; }
  function abrir(n, conPosicion) {
    return conPosicion && !SIN_POSICION.has(n.type) ? `{"type":"${n.type}","start":${n.start},"end":${n.end}` : `{"type":"${n.type}"`;
  }
  // Bloques y declaraciones que en nuestro árbol son una lista, sin posición.
  function sinSitio(n, c) { return nodo(n, c, n.type !== 'BlockStatement' && n.type !== 'VariableDeclaration'); }
  function etiqueta(n) { return `{"type":"Identifier","name":${JSON.stringify(n.name)}}`; }
  function nombre(n) { return JSON.stringify(n.type === 'Identifier' ? n.name : n.value); }

  // El nombre de una propiedad no es una variable, aunque sea `arguments`.
  function clave(n, c) {
    if (n.type === 'Literal') return literal(n, false);
    if (n.type === 'PrivateIdentifier') return nodo(n, c);
    return etiqueta(n);
  }

  function literal(n, conPosicion) {
    const cabeza = abrir(n, conPosicion);
    if (n.regex) return `${cabeza},"flags":${JSON.stringify(n.regex.flags)},"pattern":${JSON.stringify(n.regex.pattern)}}`;
    if (n.bigint !== undefined) return `${cabeza},"bigint":"${BigInt(n.bigint)}"}`;
    return `${cabeza},"value":${typeof n.value === 'number' ? numero(n.value) : JSON.stringify(n.value)}}`;
  }

  function propiedad(n, c) {
    const llave = n.computed ? nodo(n.key, c) : clave(n.key, c);
    // El texto de un método, el que da `toString()`, incluye su nombre.
    const v = n.method || n.kind !== 'init' ? funcion(n.value, c, n.start, n.end) : nodo(n.value, c);
    return `{"type":"Property","computed":${n.computed},"key":${llave},"kind":"${n.kind}","method":${n.method},"shorthand":${n.shorthand},"value":${v}}`;
  }

  function propiedadesDePatron(propiedades, c) {
    return '[' + propiedades.map((n) => {
      if (n.type !== 'Property') return nodo(n, c);
      const llave = n.computed ? nodo(n.key, c) : clave(n.key, c);
      return `{"type":"Property","computed":${n.computed},"key":${llave},"kind":"init","method":false,"value":${nodo(n.value, c)}}`;
    }).join(',') + ']';
  }

  function funcion(n, c, inicio, fin) {
    const propio = { hechos: {}, estricto: c.estricto || (n.body.type === 'BlockStatement' && tieneUseStrict(n.body.body)) };
    if (n.id) nodo(n.id, c);
    const params = lista(n.params, propio), cuerpo = sinSitio(n.body, propio);
    incluir(c, propio, n.type === 'ArrowFunctionExpression');
    return `{"type":"${n.type}","start":${inicio},"end":${fin},"async":${n.async},"body":${cuerpo},"expression":${n.expression},` +
      `"faro":${hechos(propio)},"generator":${n.generator},"id":${n.id ? etiqueta(n.id) : null},"params":${params}}`;
  }

  function clase(n, fuera) {
    const c = { __proto__: fuera, estricto: true };
    const madre = n.superClass ? nodo(n.superClass, c) : 'null';
    const miembros = [...n.body.body];
    // Nuestro árbol guarda el constructor aparte.
    const i = miembros.findIndex((m) => m.kind === 'constructor');
    if (i > 0) miembros.unshift(...miembros.splice(i, 1));
    const cuerpo = miembros.map((m) => miembro(m, c)).join(',');
    return `${abrir(n, true)},"body":[${cuerpo}],"id":${n.id ? etiqueta(n.id) : null},"superClass":${madre}}`;
  }

  function miembro(m, c) {
    const propio = { hechos: {}, estricto: true };
    if (m.type === 'StaticBlock') {
      const cuerpo = lista(m.body, propio);
      incluir(c, propio, false);
      return `${abrir(m, true)},"body":${cuerpo},"faro":${hechos(propio)}}`;
    }
    // Nuestro árbol no guarda si el constructor se escribió `constructor` o `"constructor"`.
    const llave = m.kind === 'constructor' ? '{"type":"Identifier","name":"constructor"}'
      : m.computed ? nodo(m.key, c) : clave(m.key, c);
    if (m.type === 'PropertyDefinition') {
      const v = m.value ? nodo(m.value, propio) : 'null';
      incluir(c, propio, false);
      return `{"type":"PropertyDefinition","computed":${m.computed},"key":${llave},"faro":${m.value ? hechos(propio) : null},"static":${m.static},"value":${v}}`;
    }
    let inicio = m.start;
    if (m.static) {
      BLANCOS.lastIndex = inicio + 'static'.length;
      BLANCOS.test(fuente);
      inicio = BLANCOS.lastIndex;
    }
    const v = funcion(m.value, c, inicio, m.end);
    return `{"type":"MethodDefinition","computed":${m.computed},"key":${llave},"kind":"${m.kind}","static":${m.static},"value":${v}}`;
  }
}

const tieneUseStrict = (cuerpo) => cuerpo.some((s) => s.directive === 'use strict');

function incluir(c, dentro, esFlecha) {
  if (dentro.hechos.eval || dentro.hechos['eval-dentro']) c.hechos['eval-dentro'] = true;
  if (!esFlecha) return;
  for (const k of ['this', 'arguments', 'super', 'new.target', 'eval', 'with']) if (dentro.hechos[k]) c.hechos[k] = true;
}

function hechos(c) {
  const nombres = c.estricto ? ['estricto'] : [];
  for (const k of ['this', 'arguments', 'super', 'new.target', 'eval', 'eval-dentro', 'with']) if (c.hechos[k]) nombres.push(k);
  return `"${nombres.join(' ')}"`;
}

const vista = new DataView(new ArrayBuffer(8));
function numero(v) {
  if (Number.isInteger(v) && v < 9e15) return String(v);
  vista.setFloat64(0, v);
  return `"${vista.getBigUint64(0).toString(16).padStart(16, '0')}"`;
}
