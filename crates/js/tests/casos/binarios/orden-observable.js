const t=(f)=>{try{return f()}catch(e){return e.name+': '+e.message}};
{const l=[];new Uint8Array([5,3,8,1,9,2,7]).sort((a,b)=>{l.push(a+'-'+b);return a-b});console.log(l.join())}
{const l=[];const p=(n,v)=>({valueOf(){l.push(n);return v}});const nt=new Proxy(class{},{get(o,k){l.push('nt.'+String(k));return Reflect.get(o,k)}});
 for(const a of [[p('len',2)],[new ArrayBuffer(8),p('off',0),p('l',1)],[[1]],[new Uint8Array(2)]]) {l.length=0;t(()=>Reflect.construct(Int16Array,a,nt));console.log(l.join())}
 l.length=0;t(()=>Reflect.construct(ArrayBuffer,[p('len',2),{get maxByteLength(){l.push('get max');return p('max',4)}}],nt));console.log(l.join());
 l.length=0;t(()=>Reflect.construct(DataView,[new ArrayBuffer(4),p('off',2),p('l',1)],nt));console.log(l.join());
 l.length=0;t(()=>new DataView(new ArrayBuffer(4)).setInt8(p('off',9),p('v',1)));console.log(l.join());}
