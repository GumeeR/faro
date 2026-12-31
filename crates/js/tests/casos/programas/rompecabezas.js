// Reinas, sudoku, juego de la vida, laberinto, torres de Hanói y mochila.
const queens = n => {
  let count = 0, first;
  const go = (row, cols, d1, d2, so) => {
    if (row === n) { count++; first ??= so; return; }
    for (let free = ~(cols | d1 | d2) & (1 << n) - 1; free; free &= free - 1) {
      const bit = free & -free;
      go(row + 1, cols | bit, (d1 | bit) << 1, (d2 | bit) >> 1, [...so, Math.log2(bit)]);
    }
  };
  go(0, 0, 0, 0, []);
  return [count, first.join()];
};
console.log(...queens(6), ...queens(8));
const sudoku = text => {
  const g = [...text].map(Number), free = i => {
    const used = new Set(), r = Math.floor(i / 9), c = i % 9;
    for (let k = 0; k < 9; k++) {
      used.add(g[r * 9 + k]);
      used.add(g[k * 9 + c]);
      used.add(g[(Math.floor(r / 3) * 3 + Math.floor(k / 3)) * 9 + Math.floor(c / 3) * 3 + k % 3]);
    }
    return [1, 2, 3, 4, 5, 6, 7, 8, 9].filter(n => !used.has(n));
  };
  const solve = () => {
    let best = null, options;
    for (let i = 0; i < 81; i++) if (!g[i]) {
      const o = free(i);
      if (!options || o.length < options.length) [best, options] = [i, o];
    }
    if (best === null) return true;
    for (const n of options) { g[best] = n; if (solve()) return true; }
    g[best] = 0;
    return false;
  };
  return solve() && g.join('');
};
console.log(sudoku('530070000600195000098000060800060003400803001700020006060000280000419005000080079'));
console.log(sudoku('000000907000420180000705026100904000050000040000507009920108000034059000507000000'));
const life = (cells, steps) => {
  let live = new Set(cells.map(([x, y]) => `${x},${y}`));
  while (steps--) {
    const around = new Map();
    for (const cell of live) {
      const [x, y] = cell.split(',').map(Number);
      for (let dx = -1; dx < 2; dx++) for (let dy = -1; dy < 2; dy++) if (dx || dy) {
        const k = `${x + dx},${y + dy}`;
        around.set(k, (around.get(k) ?? 0) + 1);
      }
    }
    live = new Set([...around].filter(([k, n]) => n === 3 || n === 2 && live.has(k)).map(([k]) => k));
  }
  return [...live].sort().join(' ');
};
console.log(life([[1, 0], [2, 1], [0, 2], [1, 2], [2, 2]], 20));
console.log(life([[0, 0], [1, 0], [2, 0]], 3));
const maze = ['#########', '#S..#...#', '#.#.#.#.#', '#.#...#.#', '#.#####.#', '#......E#', '#########'];
{
  const at = c => { const y = maze.findIndex(r => r.includes(c)); return [maze[y].indexOf(c), y]; };
  const from = new Map([[String(at('S')), null]]), queue = [at('S')];
  while (queue.length) {
    const [x, y] = queue.shift();
    if (maze[y][x] === 'E') {
      const path = new Set();
      for (let k = `${x},${y}`; k; k = from.get(k)) path.add(k);
      console.log(
        maze.map((r, y) => [...r].map((c, x) => c === '.' && path.has(`${x},${y}`) ? '*' : c).join('')).join('\n'),
        path.size,
      );
      break;
    }
    for (const [dx, dy] of [[1, 0], [0, 1], [-1, 0], [0, -1]]) {
      const k = `${x + dx},${y + dy}`;
      if (maze[y + dy][x + dx] !== '#' && !from.has(k)) { from.set(k, `${x},${y}`); queue.push([x + dx, y + dy]); }
    }
  }
}
const hanoi = (n, a = 'A', b = 'B', c = 'C') => n ? [...hanoi(n - 1, a, c, b), a + c, ...hanoi(n - 1, b, a, c)] : [];
console.log(hanoi(4).join(' '), hanoi(12).length);
const knapsack = (max, items) => {
  const best = Array.from({ length: max + 1 }, () => ({ v: 0, names: [] }));
  for (const [name, w, v] of items) for (let i = max; i >= w; i--) if (best[i - w].v + v > best[i].v) best[i] = {
    v: best[i - w].v + v,
    names: [...best[i - w].names, name],
  };
  return best[max];
};
console.log(knapsack(50, [['a', 10, 60], ['b', 20, 100], ['c', 30, 120], ['d', 5, 30], ['e', 15, 75]]));
const permutations = a => a.length < 2 ? [a] : a.flatMap((x, i) => permutations(a.toSpliced(i, 1)).map(p => [x, ...p]));
console.log(permutations([1, 2, 3]).join('|'), new Set(permutations([...'abcde']).map(p => p.join(''))).size);
const collatz = n => { let s = 0; while (n > 1) { n = n % 2 ? 3 * n + 1 : n / 2; s++; } return s; };
console.log(
  Array.from({ length: 3000 }, (_, i) => collatz(i + 1)).reduce(
    (best, s, i) => s > best[1] ? [i + 1, s] : best,
    [0, 0],
  ),
);
const change = (total, coins) => {
  const ways = [1, ...new Array(total).fill(0)];
  for (const c of coins) for (let i = c; i <= total; i++) ways[i] += ways[i - c];
  return ways[total];
};
console.log(change(1000, [1, 2, 5, 10, 20, 50, 100, 200, 500]));
const primes = n => {
  const composite = new Array(n + 1).fill(false), out = [];
  for (let i = 2; i <= n; i++) if (!composite[i]) {
    out.push(i);
    for (let j = i * i; j <= n; j += i) composite[j] = true;
  }
  return out;
};
const p = primes(100000);
console.log(p.length, p.at(-1), p.reduce((a, b) => a + b));
const spiral = n => {
  const m = Array.from({ length: n }, () => new Array(n));
  let x = 0, y = 0, dx = 1, dy = 0;
  for (let i = 1; i <= n * n; i++) {
    m[y][x] = i;
    if (m[y + dy]?.[x + dx] !== undefined || !(x + dx in (m[y + dy] ?? {})) && (x + dx < 0 || x + dx >= n || y + dy < 0 || y + dy >= n)) [dx, dy] = [-dy, dx];
    x += dx;
    y += dy;
  }
  return m.map(r => r.map(v => String(v).padStart(3)).join('')).join('\n');
};
console.log(spiral(5));
