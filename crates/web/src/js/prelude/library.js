// Copias de las partes de la biblioteca que una página suele cambiar, para que la parte de JavaScript no dependa de ella: las colecciones con sus propios
// métodos, y los objetos que solo reúnen funciones. Es lo primero que se ejecuta.
(() => {
  const { ownKeys, defineProperty, getOwnPropertyDescriptor, setPrototypeOf } = Reflect;
  const copy = (from, to, but) => { for (const key of ownKeys(from)) if (key !== but) defineProperty(to, key, getOwnPropertyDescriptor(from, key)); return to; };
  const own = (C) => { const Own = class extends C {}; setPrototypeOf(copy(C.prototype, Own.prototype, 'constructor'), null); return Own; };
  return {
    Object: copy(Object, Object.bind()), Reflect: copy(Reflect, {}), JSON: copy(JSON, {}), Math: copy(Math, {}),
    /** Un array que añade, corta y ordena con métodos que no cambia nadie. No se le da a la página. */
    List: own(Array), Map: own(Map), Set: own(Set), WeakMap: own(WeakMap), WeakSet: own(WeakSet), WeakRef: own(WeakRef),
  };
})()
