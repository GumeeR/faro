// Se ejecuta antes de cada programa de conformidad, en Node y en Faro. Solo usa el lenguaje: quien aloja el motor pone `print(cadena)`.
globalThis.print ??= (s) => process.stdout.write(s + '\n');

// Texto de un valor. No depende de `console.log`, que cada motor formatea a su manera.
globalThis.ver = (v, prof = 0, vistos = []) => {
  if (Object.is(v, -0)) return '-0';
  if (typeof v === 'bigint') return v + 'n';
  if (typeof v === 'string') return JSON.stringify(v);
  if (typeof v === 'symbol') return v.toString();
  if (typeof v === 'function') return `[${/^class\b/.test(Function.prototype.toString.call(v)) ? 'class' : 'function'} ${v.name}]`;
  if (v === null || typeof v !== 'object') return String(v);
  if (vistos.includes(v)) return '[circular]';
  if (prof > 5) return '…';
  vistos = [...vistos, v];
  const dentro = (x) => ver(x, prof + 1, vistos), clase = v.constructor?.name ?? 'null';
  if (Array.isArray(v)) {
    const partes = [];
    for (let i = 0; i < v.length; i++) partes.push(i in v ? dentro(v[i]) : '<hueco>');
    return `${clase === 'Array' ? '' : clase + ' '}[${partes.join(', ')}]`;
  }
  if (v instanceof Error) return `${v.name}: ${v.message}`;
  if (v instanceof Map) return `Map(${v.size}) {${[...v].map(([k, x]) => `${dentro(k)} => ${dentro(x)}`).join(', ')}}`;
  if (v instanceof Set) return `Set(${v.size}) {${[...v].map(dentro).join(', ')}}`;
  if (v instanceof RegExp) return String(v);
  if (v instanceof Date) return `Date(${v.getTime()})`;
  if (v instanceof Promise) return 'Promise';
  if (ArrayBuffer.isView(v) && !(v instanceof DataView)) return `${clase} [${Array.prototype.map.call(v, (x) => ver(x)).join(', ')}]`;
  const claves = Reflect.ownKeys(v).filter((k) => Object.getOwnPropertyDescriptor(v, k).enumerable);
  const cuerpo = claves.map((k) => {
    const d = Object.getOwnPropertyDescriptor(v, k), nombre = typeof k === 'symbol' ? `[${k.toString()}]` : k;
    return `${nombre}: ${'value' in d ? dentro(d.value) : d.set ? (d.get ? '<get/set>' : '<set>') : '<get>'}`;
  }).join(', ');
  return `${clase === 'Object' ? '' : clase + ' '}{${cuerpo}}`;
};

// Escribe una línea: las cadenas tal cual y lo demás con `ver`.
globalThis.log = (...xs) => print(xs.map((x) => (typeof x === 'string' ? x : ver(x))).join(' '));

// Un bloque con nombre. Lo que lance se apunta y no corta el programa. Con una función asíncrona devuelve la promesa.
globalThis.prueba = (nombre, f) => {
  print('— ' + nombre);
  const mal = (e) => log('lanza', e);
  try { const r = f(); return r instanceof Promise ? r.catch(mal) : r; } catch (e) { mal(e); }
};

// Qué error lanza una función: «TypeError», o «no lanza» y lo que devuelve.
globalThis.lanza = (f) => { try { return 'no lanza: ' + ver(f()); } catch (e) { return e instanceof Error ? e.name : 'lanza ' + ver(e); } };
