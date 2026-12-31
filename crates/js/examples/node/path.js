// `path`, solo para rutas de Unix.
function normalizeParts(path, isAbsolute) {
  const parts = [];
  for (const part of path.split('/')) {
    if (part === '' || part === '.') continue;
    if (part !== '..') parts.push(part);
    else if (parts.length > 0 && parts.at(-1) !== '..') parts.pop();
    else if (!isAbsolute) parts.push('..');
  }
  return parts.join('/');
}

const path = {
  sep: '/',
  delimiter: ':',
  isAbsolute: text => text.startsWith('/'),
  normalize(text) {
    const isAbsolute = text.startsWith('/');
    const body = normalizeParts(text, isAbsolute);
    const tail = body !== '' && text.endsWith('/') ? '/' : '';
    return (isAbsolute ? '/' : '') + body + tail || '.';
  },
  join: (...parts) => path.normalize(parts.filter(part => part !== '').join('/') || '.'),
  resolve(...parts) {
    let result = '';
    for (const part of [process.cwd(), ...parts]) result = part.startsWith('/') ? part : `${result}/${part}`;
    return '/' + normalizeParts(result, true);
  },
  basename(text, suffix = '') {
    const name = text.replaceAll('//', '/').split('/').filter(part => part !== '').at(-1) ?? '';
    return suffix !== '' && name !== suffix && name.endsWith(suffix) ? name.slice(0, -suffix.length) : name;
  },
  dirname(text) {
    const end = text.slice(0, -1).lastIndexOf('/');
    if (end > 0) return text.slice(0, end);
    return text.startsWith('/') ? '/' : '.';
  },
  extname(text) {
    const name = path.basename(text);
    const dot = name.lastIndexOf('.');
    return dot > 0 ? name.slice(dot) : '';
  },
  parse(text) {
    const [base, ext] = [path.basename(text), path.extname(text)];
    const root = text.startsWith('/') ? '/' : '';
    const dir = path.dirname(text);
    return { root, dir: dir === '.' && !text.startsWith('.') ? root : dir, base, ext, name: base.slice(0, base.length - ext.length) };
  },
  relative(from, to) {
    const [a, b] = [from, to].map(text => path.resolve(text).split('/').filter(part => part !== ''));
    let same = 0;
    while (same < a.length && a[same] === b[same]) same++;
    return [...a.slice(same).map(() => '..'), ...b.slice(same)].join('/');
  },
};
path.posix = path;
module.exports = path;
