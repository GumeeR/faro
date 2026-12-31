const t=(f)=>{try{return f()}catch(e){return e.name+': '+e.message}};
const TA = Object.getPrototypeOf(Uint8Array);
const det=()=>{const b=new ArrayBuffer(8);const u=new Uint8Array(b);b.transfer();return u};
for (const n of ['at','copyWithin','entries','every','fill','filter','find','findLast','forEach','includes','indexOf','join','keys','lastIndexOf','map','reverse','reduce','reduceRight','set','slice','some','sort','subarray','toReversed','toSorted','toLocaleString','toString','values','with','toHex','toBase64','setFromHex','setFromBase64'])
  console.log(n,'|',t(()=>det()[n](()=>1)),'|',t(()=>Uint8Array.prototype[n].call({})),'|',t(()=>Uint8Array.prototype[n].call([],()=>1)), '|', t(()=>new Uint8Array(2)[n]()));
for (const n of ['buffer','byteLength','byteOffset','length',Symbol.toStringTag]) {const g=Object.getOwnPropertyDescriptor(TA.prototype,n).get; console.log(String(n),t(()=>g.call({})),t(()=>g.call(det())));}
for (const n of ['byteLength','maxByteLength','resizable','detached']) {const g=Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,n).get; console.log(n,t(()=>g.call({})),t(()=>g.call(new SharedArrayBuffer(1))),t(()=>g.call(det().buffer)));}
for (const n of ['byteLength','maxByteLength','growable']) {const g=Object.getOwnPropertyDescriptor(SharedArrayBuffer.prototype,n).get; console.log(n,t(()=>g.call({})),t(()=>g.call(new ArrayBuffer(1))));}
for (const n of ['slice','resize','transfer','transferToFixedLength','sliceToImmutable','transferToImmutable']) if(ArrayBuffer.prototype[n]) console.log(n,t(()=>ArrayBuffer.prototype[n].call({})),t(()=>ArrayBuffer.prototype[n].call(new SharedArrayBuffer(1))),t(()=>det().buffer[n]()),t(()=>new ArrayBuffer(8)[n]()));
for (const n of ['slice','grow']) console.log(n,t(()=>SharedArrayBuffer.prototype[n].call({})),t(()=>new SharedArrayBuffer(8)[n]()),t(()=>new SharedArrayBuffer(8,{maxByteLength:9})[n](4)),t(()=>new SharedArrayBuffer(8,{maxByteLength:9})[n](40)));
