// El parámetro de un catch es un patrón como los demás.
const t = (name, f) => {
  try { console.log(name, f()); } catch (e) { console.log(name, '!', `${e.name}: ${e.message}`); }
};
t('tdz', () => { try { throw {}; } catch ({ a = b, b }) { return a; } });
t('ok', () => { try { throw { b: 1 }; } catch ({ b, a = b }) { return a; } });
t('closure', () => { try { throw { x: 1 }; } catch ({ x, f = () => x }) { x = 2; return f(); } });
t('hoist', () => { try { throw [1]; } catch ([f]) { { function f() { } } } return typeof f; });
t('hoist simple', () => { try { throw 1; } catch (f) { { function f() { } } } return typeof f; });
t('var', () => { try { throw 1; } catch (e) { var e = 5; } return e; });
t('var for', () => { try { throw 1; } catch (e) { for (var e of [2]); return e; } });
t('eval var', () => { try { throw 1; } catch (e) { eval('var e = 3'); return e; } });
t('eval let', () => { try { throw 1; } catch (e) { return eval('let e = 3; e') + e; } });
