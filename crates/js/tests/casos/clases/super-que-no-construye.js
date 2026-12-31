// Extender algo que no es un constructor.
class A extends null {}
;
try { new A() } catch(e) { console.log(e.message) }
try { new (class extends null {})() } catch(e) { console.log(e.message) }
class C extends Object { }
;
Object.setPrototypeOf(C, Math);
try { new C } catch(e) { console.log(e.message) }
class D extends Object { }
;
Object.setPrototypeOf(D, ()=>{});
try { new D } catch(e) { console.log(e.message) }
class E extends Object { constructor() { super(1) } }
;
Object.setPrototypeOf(E, null);
try { new E } catch(e) { console.log(e.message) }
class F extends Object { constructor() { super(1) } }
;
Object.setPrototypeOf(F, {});
try { new F } catch(e) { console.log(e.message) }
