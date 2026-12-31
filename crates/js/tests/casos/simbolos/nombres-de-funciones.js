// Una función guardada en una clave que es un símbolo se llama como su descripción entre corchetes.
const s = Symbol('clave'), empty = Symbol(''), none = Symbol();
const o = {
  [s]: () => { }, [empty]: () => { }, [none]: () => { },
  get [Symbol('g')]() { return 1; }, set [Symbol('h')](v) { }, async *[Symbol('ag')]() { },
  [Symbol.iterator]() { }, [Symbol('c')]: class { }, [Symbol('ya')]: function propio() { },
};
for (const key of Object.getOwnPropertySymbols(o)) {
  const d = Object.getOwnPropertyDescriptor(o, key), f = d.value ?? d.get ?? d.set;
  console.log(String(key), JSON.stringify(f.name));
}
class C { static [s]() { } [s] = () => { }; static get [none]() { return 1; } }
console.log(C[s].name, new C()[s].name, JSON.stringify(Object.getOwnPropertyDescriptor(C, none).get.name));
