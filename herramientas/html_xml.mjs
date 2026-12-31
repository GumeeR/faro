#!/usr/bin/env node
// Escribe crates/html/tests/datos/xml.json: lo que hace el `DOMParser` de Chromium con XML bien y mal formado.
//
//   node herramientas/html_xml.mjs [--casos 400] [--semilla 1]
//
// Cada fila es `[xml, árbol]`, o `[xml, null]` si no está bien formado.
import { writeFileSync } from 'node:fs';
import { evaluarLista } from './html_oraculo.mjs';

const opciones = { casos: 400, semilla: 1 };
for (let i = 2; i < process.argv.length; i += 2) opciones[process.argv[i].slice(2)] = Number(process.argv[i + 1]);

const SVG = 'http://www.w3.org/2000/svg', D = (dentro) => `<!DOCTYPE a [${dentro}]>`;
const A_MANO = [
  '<a/>', '<a></a>', '<a>x</a>', '<a>x</b>', '<a>', '</a>', '', ' ', 'x', '<a/>x', '<a/> ', ' <a/>', '<a/><b/>', 'x<a/>', '<a/><!--c-->', '<!--c--><a/>', '<?p d?><a/><?q?>', '<a><!--b--></a>', '<a><!--b--c--></a>', '<a><!--b---></a>', '<a><!----></a>', '<a><!--b</a>',
  '<?xml version="1.0"?><a/>', "<?xml version='1.0' encoding='utf-8' standalone='yes'?><a/>", ' <?xml version="1.0"?><a/>', '<a><?xml version="1.0"?></a>', '<?xml?><a/>', '<?xml version="1.0"><a/>', '<?xml version="2.0"?><a/>', '<?xml encoding="utf-8"?><a/>', '<?XML version="1.0"?><a/>', '<?xml-x a?><a/>', '<?xml version="1.0" ?>\n<a/>',
  '<a b="1"/>', "<a b='1'/>", '<a b=1/>', '<a b/>', '<a b="1" b="2"/>', '<a b="1"c="2"/>', '<a b = "1" />', '<a b="<"/>', '<a b=">"/>', '<a b="&lt;&amp;&#65;&#x41;&quot;&apos;&gt;"/>', '<a b="x\ny\tz\r\nw"/>', '<a b="&#10;&#9;"/>', '<a b="1/>', '<a "b"/>', '<a 1="b"/>', '<a b="\0"/>', '<a B="1" b="2"/>', '<a / >', '<a/ >', '< a/>', '<a\n/>', '<a></a >', '<a></ a>', '<a></a b="1">',
  '<a>&lt;&gt;&amp;&quot;&apos;</a>', '<a>&nbsp;</a>', '<a>&x;</a>', '<a>&</a>', '<a>& </a>', '<a>&lt</a>', '<a>&#65;&#x1F600;</a>', '<a>&#0;</a>', '<a>&#1;</a>', '<a>&#xD800;</a>', '<a>&#xFFFE;</a>', '<a>&#x110000;</a>', '<a>&#X41;</a>', '<a>&#;</a>', '<a>&#13;</a>', '<a>\r\n\r</a>', '<a>\u0001</a>', '<a>\ufffe</a>', '<a>\u0085</a>', '<a>]]></a>', '<a>]]</a>', '<a>></a>', '<a>"\'</a>',
  '<a><![CDATA[x<b>&amp;]]></a>', '<a>x<![CDATA[y]]>z</a>', '<a><![CDATA[]]></a>', '<a><![CDATA[]]]]></a>', '<a><![CDATA[x]]</a>', '<a><![cdata[x]]></a>', '<![CDATA[x]]><a/>', '<a/><![CDATA[x]]>',
  '<a><b/><c>x</c></a>', '<a><b></a></b>', '<A></a>', '<a.b-c_d/>', '<é/>', '<_/>', '<1/>', '<-/>', '<a·/>', '<日本/>', '<:a/>', '<a:/>', '<a:b:c/>', '<a\0/>',
  `<svg xmlns="${SVG}"><g/></svg>`, `<s:svg xmlns:s="${SVG}"><s:g/><g/></s:svg>`, `<svg xmlns="${SVG}" xmlns:xlink="http://www.w3.org/1999/xlink"><use xlink:href="#a" href="b"/></svg>`, `<svg xmlns="${SVG}"><use xlink:href="#a"/></svg>`, '<a:b/>', '<a b:c="1"/>', '<a xmlns:b="urn:b" b:c="1"/>', '<a xmlns:b="urn:b" xmlns:c="urn:b" b:x="1" c:x="2"/>', '<a xmlns="urn:a"><b xmlns=""><c/></b><d/></a>', '<a xmlns:b=""/>', '<a xmlns:xml="urn:x"/>', '<a xmlns:xml="http://www.w3.org/XML/1998/namespace"/>', '<a xmlns:xmlns="urn:x"/>', '<a xml:lang="es" xml:space="preserve"/>', '<xml:a/>', '<xmlns:a/>', '<a xmlns="http://www.w3.org/2000/xmlns/"/>', '<b:a xmlns:b="urn:b"></b:a>', '<b:a xmlns:b="urn:b"></a>', '<b:a xmlns:b="urn:b"></c:a>', '<a b:c="1" xmlns:b="urn:b"/>', '<a xmlns:b="urn:1"><c xmlns:b="urn:2" b:d="1"/><c b:d="1"/></a>',
  '<html xmlns="http://www.w3.org/1999/xhtml"><p>a<br/>b</p><P/></html>', '<template xmlns="http://www.w3.org/1999/xhtml"><p>a</p></template>', '<svg/>', '<html/>', '<script xmlns="http://www.w3.org/1999/xhtml">a&lt;b</script>',
  '<!DOCTYPE a><a/>', '<!DOCTYPE b><a/>', '<!DOCTYPE a PUBLIC "p" "s"><a/>', '<!DOCTYPE a SYSTEM "s"><a/>', "<!DOCTYPE a SYSTEM 's'  ><a/>", '<!DOCTYPE a PUBLIC "p"><a/>', '<!doctype a><a/>', '<!DOCTYPE><a/>', '<!DOCTYPE a []><a/>', '<a/><!DOCTYPE a>', '<!DOCTYPE a><!DOCTYPE a><a/>', '<!--c--><!DOCTYPE a><!--d--><a/>', '<a><!DOCTYPE a></a>', '<!DOCTYPE a PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd"><a/>', '<!DOCTYPE svg:svg><a/>',
  D('<!ENTITY x "y">') + '<a b="&x;">&x;</a>', D('<!ENTITY x "&#60;b/>">') + '<a>&x;</a>', D('<!ENTITY x "<b>z</b>">') + '<a>1&x;2</a>', D('<!ENTITY x "<b>">') + '<a>&x;</b></a>', D('<!ENTITY x "</a><a>">') + '<a>&x;</a>', D('<!ENTITY x "&y;"><!ENTITY y "z">') + '<a>&x;</a>', D('<!ENTITY x "&x;">') + '<a>&x;</a>', D('<!ENTITY x "a"><!ENTITY x "b">') + '<a>&x;</a>',
  D('<!ENTITY x SYSTEM "s">') + '<a>1&x;2</a>', D('<!ENTITY x SYSTEM "s">') + '<a b="&x;"/>', D('<!ENTITY x "&#38;#60;">') + '<a>&x;</a>', D('<!ENTITY x "&lt;b>">') + '<a>&x;</a>', D('<!ENTITY x "<">') + '<a>&x;</a>', D('<!ENTITY x "<">') + '<a b="&x;"/>', D('<!ENTITY lt "&#38;#60;">') + '<a>&lt;</a>', D(`<!ENTITY ns "${SVG}">`) + '<svg xmlns="&ns;"><g/></svg>', D('<!ENTITY % p "x">') + '<a/>', D('<!ELEMENT a (b|c)*><!ATTLIST a b CDATA #IMPLIED><!NOTATION n SYSTEM "x"><!-- c --><?p d?>') + '<a/>', D('<!ATTLIST a b CDATA "v">') + '<a/>', D('<!ENTITY x "a\nb">') + '<a b="&x;">&x;</a>', D('<!ENTITY x>') + '<a/>', D('x') + '<a/>', '<!DOCTYPE a [<!ENTITY x "y">', D('<!ENTITY x "]>">') + '<a>&x;</a>', D('<!ELEMENT a (#PCDATA)>\n') + '\n<a/>\n',
  '<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Strict//EN" "http://www.w3.org/TR/xhtml1/DTD/xhtml1-strict.dtd"><html xmlns="http://www.w3.org/1999/xhtml">&nbsp;&eacute;&copy;</html>', '<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.1//EN" "x"><html>&hellip;</html>', '<!DOCTYPE html><html>&nbsp;</html>', '<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Strict//EN" "x"><html b="&nbsp;">&nosuch;</html>',
  '<a><?p?></a>', '<a><?p d?></a>', '<a><?p  d ?></a>', '<a><?p d></a>', '<a><? p?></a>', '<a><?p:q d?></a>', '<a>x<?p?>y</a>', '<a>x<!--c-->y</a>', '\ufeff<a/>', '<a>😀</a>', '<a b="😀"/>', '<a>  \n  <b/>  </a>',
];

let s = opciones.semilla * 15485863 >>> 0;
const azar = () => { s = (s + 0x6d2b79f5) >>> 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t ^= t + Math.imul(t ^ (t >>> 7), 61 | t); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const uno = (l) => l[Math.floor(azar() * l.length)], hasta = (n) => Math.floor(azar() * n);
const NOMBRES = ['a', 'b', 'p:a', 'p:b', 'q:c', 'svg', 'g', 'xml:x'];
const ATRIBUTOS = ['a="1"', "b='2'", 'p:a="3"', 'q:a="4"', 'xml:lang="es"', 'xmlns="urn:1"', 'xmlns=""', 'xmlns:p="urn:p"', 'xmlns:q="urn:p"', 'xmlns:q="urn:q"', `xmlns="${SVG}"`, 'c="&amp;&e;"', 'd="x\n y"', 'b=2', 'a'];
const SUELTOS = ['x', ' ', '\n', '&lt;', '&amp;', '&e;', '&f;', '&g;', '&#65;', '<!--c-->', '<?p d?>', '<![CDATA[<&]]>', '<![CDATA[]]>', ']]>', '&', '<', '>', '&nbsp;', '<!---->', '\r\n', '"'];
const arbol = (hondo) => { const n = uno(NOMBRES), a = Array.from({ length: hasta(4) }, () => ' ' + uno(ATRIBUTOS.slice(0, azar() < 0.1 ? 15 : 13))).join('');
  return azar() < 0.25 ? `<${n}${a}/>` : `<${n}${a}>${Array.from({ length: hondo > 3 ? 0 : hasta(4) }, () => (azar() < 0.5 ? arbol(hondo + 1) : uno(azar() < 0.05 ? SUELTOS : SUELTOS.slice(0, 13)))).join('')}</${azar() < 0.02 ? uno(NOMBRES) : n}>`; };
const pagina = () => `<!DOCTYPE a [<!ENTITY e "1&#50;"><!ENTITY f "<a>&e;</a>"><!ENTITY g "x<b/>">]><r xmlns:p="urn:p" xmlns:q="urn:q">${arbol(0)}</r>`;
const casos = [...A_MANO, ...Array.from({ length: opciones.casos }, pagina)];

const filas = await evaluarLista(`(xml) => { const d = new DOMParser().parseFromString(xml, 'text/xml'); return [xml, d.getElementsByTagName('parsererror').length ? null : volcar(d.childNodes)]; }`, casos);
writeFileSync(new URL('../crates/html/tests/datos/xml.json', import.meta.url), '[\n' + filas.map((f) => JSON.stringify(f)).join(',\n') + '\n]\n');
console.log(`${filas.length} casos, ${filas.filter((f) => f[1] === null).length} mal formados`);
