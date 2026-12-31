prueba('en objetos literales y accesos', () => {
  const o = { class: 1, function: 2, null: 3, true: 4, if: 5, new: 6, typeof: 7, var: 8, default: 9 };
  log(o.class + o.function + o.null + o.true + o.if + o.new + o.typeof + o.var + o.default, o?.class, o ?. new);
});
prueba('en clases: métodos, campos y estáticos', () => {
  class K { delete() { return 'delete'; } static in() { return 'in'; } return = 'return'; #while = 'while'; peek() { return this.#while; } }
  log(new K().delete(), K.in(), new K().return, new K().peek());
});
prueba('no como forma abreviada', () => {
  for (const s of ['({ class })', '({ if })', '({ let })', '({ yield })', '({ await })', '({ this })', '({ static })', '({ enum })', '({ eval })'])
    log(s, lanza(() => typeof eval('var yield_, let_; ' + (s.includes('let') ? 'var let; ' : '') + (/static|yield|await/.test(s) ? `var ${/\w+/.exec(s)[0]}; ` : '') + s)));
});
prueba('desestructurar con otro nombre', () => {
  const { default: d, for: f = 'por defecto' } = { default: 'valor' };
  log(d, f);
});
