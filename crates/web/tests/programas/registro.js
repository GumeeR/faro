// Registro de los programas de prueba de la página. Corre igual en Chromium y en Faro, así que solo usa JavaScript y el DOM básico.
// Cada programa lo carga con <script src="../registro.js"></script> antes que nada.
(() => {
  const lineas = [];
  let cola = Promise.resolve(), abiertas = 0, avisar = () => {};
  const r3 = (n) => Math.round(n * 1000) / 1000;

  // Texto de un valor. Los mensajes de los errores no se escriben: varían entre versiones. Quien los quiera, que escriba `e.message`.
  const ver = (v, prof = 0, vistos = []) => {
    if (Object.is(v, -0)) return '-0';
    if (typeof v === 'bigint') return v + 'n';
    if (typeof v === 'string') return JSON.stringify(v);
    if (typeof v === 'symbol') return v.toString();
    if (typeof v === 'function') return `[function ${v.name}]`;
    if (v === null || typeof v !== 'object') return String(v);
    if (v === window) return '[window]';
    if (vistos.includes(v)) return '[circular]';
    if (prof > 4) return '…';
    vistos = [...vistos, v];
    const dentro = (x) => ver(x, prof + 1, vistos), tipo = Object.prototype.toString.call(v).slice(8, -1);
    if (v instanceof Element) return `<${v.localName}${v.id ? '#' + v.id : ''}${[...v.classList].map((c) => '.' + c).join('')}>`;
    if (v instanceof Attr) return `@${v.name}=${JSON.stringify(v.value)}`;
    if (v instanceof CharacterData) return `${v.nodeName} ${JSON.stringify(v.data)}`;
    if (v instanceof Node) return v.nodeName;
    if (v instanceof Error || v instanceof DOMException) return v.name;
    if (v instanceof Event) return `${tipo}(${v.type})`;
    if (v instanceof DOMRectReadOnly) return `${tipo}(${[v.x, v.y, v.width, v.height].map(r3).join(', ')})`;
    if (Array.isArray(v)) return `[${Array.from(v, dentro).join(', ')}]`;
    if (v instanceof Map) return `Map(${v.size}) {${[...v].map(([k, x]) => `${dentro(k)} => ${dentro(x)}`).join(', ')}}`;
    if (v instanceof Set) return `Set(${v.size}) {${[...v].map(dentro).join(', ')}}`;
    if (v instanceof Date) return `Date(${v.getTime()})`;
    if (v instanceof RegExp || v instanceof URL) return String(v);
    if (v instanceof Promise) return 'Promise';
    if (ArrayBuffer.isView(v) && !(v instanceof DataView)) return `${tipo} [${Array.from(v, (x) => ver(x)).join(', ')}]`;
    if (typeof v.length === 'number' && typeof v[Symbol.iterator] === 'function') return `${tipo} [${Array.from(v, dentro).join(', ')}]`;
    const claves = Object.keys(v);
    return `${tipo === 'Object' ? '' : tipo + ' '}{${claves.map((k) => `${k}: ${dentro(v[k])}`).join(', ')}}`;
  };

  const log = (...xs) => { lineas.push(xs.map((x) => (typeof x === 'string' ? x : ver(x))).join(' ')); };

  // Un bloque con nombre. Los bloques van en orden, uno detrás de otro, aunque sean asíncronos. Lo que lancen se apunta y no corta el resto.
  const prueba = (nombre, f) => {
    abiertas++;
    cola = cola.then(async () => {
      lineas.push('— ' + nombre);
      try { await f(); } catch (e) { log('lanza', e); }
      abiertas--; avisar();
    });
  };

  // Qué error lanza una función: «TypeError», «NotFoundError»…, o «no lanza» y lo que devuelve.
  const lanza = (f) => { try { return 'no lanza: ' + ver(f()); } catch (e) { return e?.name ?? 'lanza ' + ver(e); } };

  // Mientras no se llame a la función que devuelve, el programa no ha terminado.
  const espera = () => { abiertas++; let hecho = false; return () => { if (!hecho) { hecho = true; abiertas--; avisar(); } }; };

  const texto = () => lineas.join('\n');
  // Termina cuando la página ha cargado y no queda ningún bloque abierto.
  const terminado = () => new Promise((ok) => {
    const mirar = () => { if (!abiertas && document.readyState === 'complete') setTimeout(() => { if (!abiertas) ok(texto()); }, 20); };
    avisar = mirar;
    document.readyState === 'complete' ? mirar() : addEventListener('load', () => setTimeout(mirar));
  });

  Object.assign(globalThis, { ver, log, prueba, lanza, registro: { espera, texto, terminado } });
})();
