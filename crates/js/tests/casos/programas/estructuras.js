// Montículo, árbol de búsqueda equilibrado, trie, conjuntos disjuntos, caché LRU y lista enlazada, comparados con lo que da un array.
let seed = 42; const random = n => (seed = Math.imul(seed, 1103515245) + 12345 >>> 0) % n;
class Heap {
  #a = [];
  #less;
  constructor(less = (a, b) => a < b) { this.#less = less; }
  get size() { return this.#a.length; }
  push(x) {
    const a = this.#a;
    let i = a.push(x) - 1;
    while (i > 0) { const p = i - 1 >> 1; if (!this.#less(a[i], a[p])) break; [a[i], a[p]] = [a[p], a[i]]; i = p; }
  }
  pop() {
    const a = this.#a, top = a[0], last = a.pop();
    if (a.length) {
      a[0] = last;
      for (let i = 0; ;) {
        let m = i;
        for (const c of [2 * i + 1, 2 * i + 2]) if (c < a.length && this.#less(a[c], a[m])) m = c;
        if (m === i) break;
        [a[i], a[m]] = [a[m], a[i]];
        i = m;
      }
    }
    return top;
  }
  *drain() { while (this.size) yield this.pop(); }
}
const list = Array.from({ length: 2000 }, () => random(10000)), heap = new Heap();
list.forEach(x => heap.push(x));
console.log([...heap.drain()].join() === list.toSorted((a, b) => a - b).join());
class Tree {
  #root = null;
  static #height = n => n?.height ?? 0;
  static #fix(n) { n.height = 1 + Math.max(Tree.#height(n.left), Tree.#height(n.right)); return n; }
  static #rotate(n, from, to) { const up = n[from]; n[from] = up[to]; up[to] = Tree.#fix(n); return Tree.#fix(up); }
  static #balance(n) {
    Tree.#fix(n);
    const d = Tree.#height(n.left) - Tree.#height(n.right);
    if (d > 1) {
      if (Tree.#height(n.left.left) < Tree.#height(n.left.right)) n.left = Tree.#rotate(n.left, 'right', 'left');
      return Tree.#rotate(n, 'left', 'right');
    }
    if (d < -1) {
      if (Tree.#height(n.right.right) < Tree.#height(n.right.left)) n.right = Tree.#rotate(n.right, 'left', 'right');
      return Tree.#rotate(n, 'right', 'left');
    }
    return n;
  }
  add(key) {
    const put = n => {
      if (!n) return { key, height: 1, left: null, right: null };
      if (key < n.key) n.left = put(n.left); else if (key > n.key) n.right = put(n.right);
      return Tree.#balance(n);
    };
    this.#root = put(this.#root);
    return this;
  }
  get height() { return Tree.#height(this.#root); }
  *[Symbol.iterator]() {
    function* walk(n) { if (n) { yield* walk(n.left); yield n.key; yield* walk(n.right); } }
    yield* walk(this.#root);
  }
}
const tree = new Tree();
list.forEach(x => tree.add(x));
console.log([...tree].join() === [...new Set(list)].sort((a, b) => a - b).join(), tree.height <= 14);
const ordered = new Tree();
for (let i = 0; i < 1000; i++) ordered.add(i);
console.log(ordered.height);
class Trie {
  root = {};
  add(word) { let n = this.root; for (const c of word) n = n[c] ??= {}; n.end = true; return this; }
  *words(prefix = '') {
    let n = this.root;
    for (const c of prefix) if (!(n = n[c])) return;
    function* walk(n, so) {
      if (n.end) yield so;
      for (const c of Object.keys(n).filter(k => k !== 'end').sort()) yield* walk(n[c], so + c);
    }
    yield* walk(n, prefix);
  }
}
const trie = new Trie();
'casa caso casar cama camino perro pera ñu ñoño'.split(' ').forEach(w => trie.add(w));
console.log(
  [...trie.words('ca')].join(), [...trie.words('per')].join(), [...trie.words('x')].length, [...trie.words()].length,
);
const union = n => {
  const parent = Array.from({ length: n }, (_, i) => i), find = x => parent[x] === x ? x : parent[x] = find(parent[x]);
  return { find, join(a, b) { parent[find(a)] = find(b); }, groups: () => new Set(parent.map((_, i) => find(i))).size };
};
const u = union(1000);
for (let i = 0; i < 900; i++) u.join(random(1000), random(1000));
console.log(u.groups());
class Lru {
  #map = new Map();
  constructor(max) { this.max = max; }
  get(k) {
    if (!this.#map.has(k)) return undefined;
    const v = this.#map.get(k);
    this.#map.delete(k);
    this.#map.set(k, v);
    return v;
  }
  set(k, v) {
    this.#map.delete(k);
    this.#map.set(k, v);
    if (this.#map.size > this.max) this.#map.delete(this.#map.keys().next().value);
    return this;
  }
  toString() { return [...this.#map].map(([k, v]) => k + v).join(); }
}
const lru = new Lru(3);
lru.set('a', 1).set('b', 2).set('c', 3);
lru.get('a');
lru.set('d', 4);
console.log(String(lru), lru.get('b'));
class Linked {
  head = null;
  size = 0;
  static from(items) {
    const l = new Linked();
    let last = null;
    for (const value of items) {
      const node = { value, next: null };
      if (last) last.next = node; else l.head = node;
      last = node;
      l.size++;
    }
    return l;
  }
  *[Symbol.iterator]() { for (let n = this.head; n; n = n.next) yield n.value; }
  reverse() {
    let before = null, n = this.head;
    while (n) [n.next, before, n] = [before, n, n.next];
    this.head = before;
    return this;
  }
  sort() {
    const merge = (a, b) => {
      const start = { next: null };
      let at = start;
      while (a && b) {
        if (a.value <= b.value) { at.next = a; a = a.next; } else { at.next = b; b = b.next; }
        at = at.next;
      }
      at.next = a ?? b;
      return start.next;
    };
    const sort = n => {
      if (!n?.next) return n;
      let slow = n, fast = n.next;
      while (fast?.next) { slow = slow.next; fast = fast.next.next; }
      const right = slow.next;
      slow.next = null;
      return merge(sort(n), sort(right));
    };
    this.head = sort(this.head);
    return this;
  }
}
const linked = Linked.from(list.slice(0, 300));
console.log(
  [...linked.reverse()].join() === list.slice(0, 300).reverse().join(),
  [...linked.sort()].join() === list.slice(0, 300).sort((a, b) => a - b).join(),
  linked.size,
);
const graph = new Map();
for (let i = 0; i < 300; i++) graph.set(i, []);
for (let i = 0; i < 1500; i++) {
  const a = random(300), b = random(300), w = 1 + random(50);
  graph.get(a).push([b, w]);
  graph.get(b).push([a, w]);
}
const dijkstra = from => {
  const dist = new Array(300).fill(Infinity), queue = new Heap((a, b) => a[0] < b[0]);
  dist[from] = 0;
  queue.push([0, from]);
  while (queue.size) {
    const [d, n] = queue.pop();
    if (d > dist[n]) continue;
    for (const [m, w] of graph.get(n)) if (d + w < dist[m]) queue.push([dist[m] = d + w, m]);
  }
  return dist;
};
const floyd = () => {
  const d = Array.from({ length: 300 }, (_, i) => {
    const row = new Array(300).fill(Infinity);
    row[i] = 0;
    for (const [m, w] of graph.get(i)) row[m] = Math.min(row[m], w);
    return row;
  });
  for (let k = 0; k < 300; k++) for (let i = 0; i < 40; i++) for (let j = 0; j < 300; j++) if (d[i][k] + d[k][j] < d[i][j]) d[i][j] = d[i][k] + d[k][j];
  return d;
};
const first = dijkstra(0);
console.log(first.slice(0, 20).join(), first.reduce((a, b) => a + b), floyd()[0].every((x, i) => x >= first[i]));
