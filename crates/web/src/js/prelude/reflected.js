// Los atributos antiguos que las páginas todavía leen y escriben, y que no hacen más que eso: una tabla, y cómo es cada clase de atributo.
const G = globalThis, { text, flag, link } = faro.reflect;

/** Como `text`, pero `null` deja el atributo vacío. */
const blank = (name) => ({ get() { return this.getAttribute(name) ?? ''; }, set(v) { this.setAttribute(name, v === null ? '' : v); } });
const parsed = (e, name) => parseInt(e.getAttribute(name), 10);
/** Un entero sin signo: lo que no cabe o no es un número vale lo que `other`. */
const count = (name, other = 0) => ({
  get() { const n = parsed(this, name); return n >= 0 && n <= 2147483647 ? n : other; },
  set(v) { const n = v >>> 0; this.setAttribute(name, String(n <= 2147483647 ? n : other)); },
});
const long = (name) => ({ get() { return parsed(this, name) || 0; }, set(v) { this.setAttribute(name, String(v | 0)); } });
const KINDS = { text, blank, flag, link, count };

/** Por cada interfaz (`HTML…Element`), las propiedades de cada clase. El atributo se llama como la propiedad en minúsculas, o como diga `=`. */
const SECTION = 'ch=char chOff=charoff';
const OLD = {
  Anchor: { text: 'coords charset rev shape' },
  Area: { flag: 'noHref' },
  Body: { blank: 'link vLink aLink bgColor text' },
  BR: { text: 'clear' },
  TableCol: { text: `align ${SECTION} vAlign` },
  TableSection: { text: `${SECTION} vAlign` },
  TableRow: { text: SECTION },
  TableCell: { text: `axis height ${SECTION}`, flag: 'noWrap', blank: 'bgColor' },
  DList: { flag: 'compact' },
  Menu: { flag: 'compact' },
  OList: { flag: 'compact' },
  UList: { flag: 'compact', text: 'type' },
  Embed: { text: 'align name' },
  Frame: { text: 'name scrolling frameBorder', link: 'src longDesc', flag: 'noResize', blank: 'marginHeight marginWidth' },
  FrameSet: { text: 'cols rows' },
  HR: { text: 'color size width', flag: 'noShade' },
  Html: { text: 'version' },
  Image: { link: 'lowsrc longDesc', text: 'align', count: 'hspace vspace', blank: 'border' },
  Legend: { text: 'align' },
  Marquee: { text: 'behavior bgColor direction height width', count: 'hspace vspace', flag: 'trueSpeed' },
  Meta: { text: 'scheme' },
  Object: { text: 'useMap align archive code standby codeType', flag: 'declare', count: 'hspace vspace', link: 'codeBase', blank: 'border' },
  Param: { text: 'type valueType' },
  Script: { text: 'event htmlFor=for' },
};

// Las que no tenían nada propio.
for (const name of ['Frame', 'FrameSet', 'Marquee']) faro.html(`HTML${name}Element`, {});
for (const [element, kinds] of Object.entries(OLD)) {
  const members = {};
  for (const [kind, list] of Object.entries(kinds)) {
    for (const entry of list.split(' ')) {
      const [name, attribute = name.toLowerCase()] = entry.split('=');
      members[name] = KINDS[kind](attribute);
    }
  }
  faro.properties(G[`HTML${element}Element`].prototype, members);
}
faro.properties(HTMLPreElement.prototype, { width: long('width') });
faro.properties(HTMLMarqueeElement.prototype, {
  scrollAmount: count('scrollamount', 6), scrollDelay: count('scrolldelay', 85),
  // -1 es sin fin, y es lo que vale cualquier cosa que no sea una cuenta.
  loop: {
    get() { const n = parsed(this, 'loop'); return n > 0 ? n : -1; },
    set(v) {
      const n = v | 0;
      if (n <= 0 && n !== -1) faro.fail('IndexSizeError', `Failed to set the 'loop' property on 'HTMLMarqueeElement': The provided value (${n}) is neither positive nor -1.`);
      this.setAttribute('loop', String(n));
    },
  },
});
faro.handlers(HTMLFrameSetElement.prototype, faro.windowEvents, true);

const relLists = new WeakMap();
const enctype = Object.getOwnPropertyDescriptor(HTMLFormElement.prototype, 'enctype');
faro.properties(HTMLFormElement.prototype, {
  encoding: enctype, rel: text('rel'),
  relList: {
    get() { return relLists.get(this) ?? relLists.set(this, faro.tokens(this, 'rel', 'noopener noreferrer opener')).get(this); },
    set(v) { this.setAttribute('rel', v); },
  },
});

// Los colores del documento son atributos de su `<body>`.
const colour = (attribute) => ({
  get() { return this.body?.getAttribute(attribute) ?? ''; },
  set(v) { this.body?.setAttribute(attribute, v === null ? '' : v); },
});
const isXml = (document) => document.contentType !== 'text/html';
faro.properties(Document.prototype, {
  fgColor: colour('text'), linkColor: colour('link'), vlinkColor: colour('vlink'), alinkColor: colour('alink'), bgColor: colour('bgcolor'),
  xmlEncoding: { get() { return null; } }, xmlVersion: { get() { return isXml(this) ? '1.0' : null; } }, xmlStandalone: { get() { return false; } },
});
