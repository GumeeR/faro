// Inserción automática de punto y coma.
var a = 1
var b = a
++b
console.log(a, b)
var c = b
/* comentario
con salto */ ++c
console.log(c)
let f = function () { return 'f' }
;[1, 2].forEach(x => console.log(x))
;(() => console.log('paréntesis'))()
const g = () => {
  return
  { a: 1 }
}
console.log(g())
let x = 5, y = x
/ 1 / 1
console.log(y)
do { x-- } while (x > 0) console.log(x)
if (a) ; else console.log('no')
for (var i = 0; i < 1; i++)
  console.log(i)
let s = 'a'
  + 'b'
  + `c`
console.log(s)
for (;;) { break
}
var i
var j = i
i
++
j
console.log(i, j)
const obj = { get
  x() { return 1 }, async
  y() { } }
console.log(Object.keys(obj))
throw_: try { throw new Error('t') } catch (e) { console.log(e.message) } finally { console.log('f') }
class K { a = 1; b
  c() { return 2 }
  static
  d = 3 }
console.log(new K(), K.d, new K().c())
let u = 1; { u = 2 } console.log(u)
var v = { a: 1 }
;{ v.a = 2 }
console.log(v.a); ;;
for (const code of ['return\n1', 'throw\n1', 'a b', '({a:1}{b:2})', 'if (1) else 2', 'var a = 1 var b = 2', 'x\n++\ny', 'let\nz = 1; z', 'for (a\nb\nc) ;', '`a` `b`', 'async\nfunction q() {}', 'yield\n1', '1 2']) { try { console.log(JSON.stringify(code), eval('var x = 1, y = 1, a, b; ' + code)); } catch (e) { console.log(JSON.stringify(code), e.name, e.message); } }
