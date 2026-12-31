// En un ciclo, quien se evalúa primero ve las funciones y los `var` del otro, pero no lo demás.
import { b } from './a.mjs';
for (const line of b.seen) console.log(line);
console.log(b.now());
