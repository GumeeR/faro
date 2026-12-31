// Usar una `let`, `const` o clase antes de su declaración es un error, aunque haya otra igual fuera.
const attempt = (name, fn) => {
  try { console.log(name, fn()); } catch (e) { console.log(name, e.name + ':', e.message); }
};
let x = 'fuera';
attempt('leer', () => { const r = x; let y = 1; return r + y; });
attempt('tapada', () => { x; let x = 1; });
attempt('typeof', () => { typeof x; let x = 1; });
attempt('asignar', () => { x = 5; let x = 1; });
attempt('const', () => { c; const c = 1; });
attempt('clase', () => { new C(); class C { } });
attempt('sí misma', () => { let z = z + 1; });
attempt('extends', () => { class D extends D { } });
attempt('clave', () => { class E { [E.name] = 1; } });
attempt('campo estático', () => { class F { static self = F.name; } return F.self; });
attempt('por función', () => { const read = () => late; const r = read(); let late = 1; return r; });
attempt('ya iniciada', () => { const read = () => late; let late = 1; return read(); });
attempt('parámetro', () => ((a = b, b = 1) => a)());
attempt('parámetro al revés', () => ((a = 1, b = a + 1) => a + b)());
attempt('parámetro consigo', () => ((a = a) => a)());
attempt('for', () => { for (let i = i; i < 1; i++); });
attempt('for of', () => { for (const x of [x]); });
attempt('switch', () => { switch (1) { case 0: let s = 1; case 1: return s; } });
attempt('compuesta', () => { x += 1; let x; });
attempt('incremento', () => { x++; let x; });
attempt('desestructurar', () => { const { p = q, q } = {}; });
attempt('sin valor', () => { let u; return u; });
attempt('bucle', () => {
  let r = '';
  for (let i = 0; i < 3; i++) { let fresh; r += typeof fresh; fresh = i; }
  return r;
});
attempt('catch', () => { try { throw 1; } catch (e) { return e2; } let e2; });
attempt('const dos veces', () => { const k = 1; k = 2; });
attempt('const en for', () => { for (const i = 0; i < 2; i++); });
attempt('const con ??=', () => { const k = 1; k ??= 2; return k; });
attempt('const con ||=', () => { const k = 0; k ||= 2; return k; });
