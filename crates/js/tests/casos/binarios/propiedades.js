const t=(f)=>{try{return f()}catch(e){return e.name+': '+e.message}};
const TA=Object.getPrototypeOf(Uint8Array);
for (const o of [ArrayBuffer,ArrayBuffer.prototype,SharedArrayBuffer,SharedArrayBuffer.prototype,TA,TA.prototype,Uint8Array,Uint8Array.prototype,Float16Array,Float16Array.prototype,DataView,DataView.prototype,Atomics]) {
  console.log(Reflect.ownKeys(o).map(k=>{const d=Object.getOwnPropertyDescriptor(o,k);const f=(x)=>typeof x==='function'?`${x.name}/${x.length}`:String(typeof x=='object'?'{}':x);return String(k)+'='+(d.get?'get '+d.get.name+(d.set?'+set':''):f(d.value))+(d.writable?'w':'')+(d.enumerable?'e':'')+(d.configurable?'c':'')}).join(' '));
}
console.log(Reflect.ownKeys(globalThis).filter(k=>k!=="Buffer"&&["Array","Buffer","View","Atom"].some(x=>String(k).includes(x))).join());
