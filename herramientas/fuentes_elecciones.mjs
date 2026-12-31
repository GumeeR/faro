// Qué fuente elige Chromium en macOS para cada familia, peso, inclinación, anchura e idioma, y con cuál sustituye la que no tiene un carácter.
//
//   node herramientas/fuentes_elecciones.mjs > crates/font/tests/datos/chromium-elecciones.json
//
// La salida es `{"fuentes": [nombres PostScript], "casos": [[familias, idioma, anchura, texto, respuestas], …]}`. Cada respuesta es un número de la
// lista de nombres, y hay una por estilo: los pesos de 100 a 900 con la letra recta y luego otra vez con la cursiva. Si es un solo número, vale para
// el peso 400 recto. Cuando en un texto se usan varias fuentes, su nombre es la lista separada por comas.
import { familias, fuentes } from './fuentes_chromium.mjs';

const ESTILOS = ['normal', 'italic'].flatMap((s) => [1, 2, 3, 4, 5, 6, 7, 8, 9].map((p) => `${s} ${p}00`));
const casos = [];
const caso = (familia, texto = 'A', { idioma = '', anchura = 100, estilos = ['normal 400'] } = {}) => casos.push({ familia, texto, idioma, anchura, estilos });

// Todas las familias del equipo, con todos los pesos.
for (const f of familias()) caso(`'${f}'`, /ornaments|symbol/i.test(f) ? '1' : 'A', { estilos: ESTILOS });

// Nombres que se ven en las webs, estén o no instalados. La segunda familia delata los que Chromium no reconoce.
const NOMBRES = `AvenirNext-Heavy|Avenir Next Heavy|HelveticaNeue-Light|Helvetica Neue Light|Helvetica Light|Arial Bold|Arial-BoldMT|ヒラギノ角ゴ ProN W3|ヒラギノ角ゴ ProN
ヒラギノ角ゴ Pro W3|Hiragino Kaku Gothic ProN|Hiragino Kaku Gothic Pro|ヒラギノ明朝 ProN W3|ヒラギノ明朝 ProN|MS PGothic|ＭＳ Ｐゴシック|メイリオ|Meiryo|苹方-简|PingFangSC-Regular
宋体-简|华文细黑|STXihei|STHeiti|STHeitiSC-Light|黑体-简|Microsoft YaHei|SimSun|SimHei|NSimSun|FangSong|KaiTi|MingLiU|PMingLiU|Apple SD 산돌고딕 Neo|Times|Times Roman|Times-Roman
times new roman|TIMES|Courier|CourierNewPSMT|Courier Std|Segoe UI|Roboto|Consolas|Calibri|Cambria|Candara|SF Mono|SF Pro|SF Pro Text|SF Pro Display|San Francisco|.SF NS|.SFNS-Regular
SFNS|New York|Palatino Linotype|Book Antiqua|Century Gothic|Garamond|Comic Sans|Lucida Sans Unicode|Lucida Console|Lucida Sans|Trebuchet|MS Sans Serif|MS Serif|Helv|Tms Rmn|Zapf Dingbats
ITC Zapf Dingbats|HelveticaNeue-CondensedBold|Helvetica Neue Condensed Bold|AppleColorEmoji|Apple Gothic|Apple Myungjo|LiHei Pro|LiSong Pro|Apple LiGothic|Batang|Gulim|Dotum
Malgun Gothic|Kefa|STIX|STIXGeneral|Osaka-Mono|BiauKai|Hei|Kai|Helvetica CY|Geneva CY|Times CY|Yu Gothic|Yu Mincho|STSong|STKaiti|STFangsong|NanumGothic|Nanum Gothic|Webdings
Wingdings|Bitstream Vera Sans|DejaVu Sans|Liberation Sans|Liberation Serif|Nimbus Sans|FreeSans|Ubuntu|Noto Sans|Noto Serif|Noto Sans CJK JP|Noto Color Emoji|Segoe UI Emoji|Segoe UI Symbol
LastResort|.LastResort|Skia Regular|Arial MT|ArialMT|Arial-ItalicMT|Times New Roman PS|TimesNewRomanPS-BoldItalicMT|HiraginoSans-W3|Kailasa|AvenirNext-Medium|AvenirNext-UltraLightItalic
Monospace|Sans|Serif|Sans Serif`.split(/[|\n]/);
for (const n of NOMBRES) caso(`'${n}', Papyrus`, 'A', { estilos: ESTILOS });

// Cómo se escriben los nombres especiales: con comillas dejan de serlo, salvo alguno.
for (const n of ['BlinkMacSystemFont', 'blinkmacsystemfont', 'system-ui', 'SYSTEM-UI', '-apple-system', 'ui-sans-serif', 'ui-monospace', 'serif', 'sans-serif', 'monospace', 'math', 'cursive', 'emoji'])
  for (const comilla of ['', "'"]) caso(`${comilla}${n}${comilla}, Papyrus`, 'A', { estilos: ESTILOS });

// Familias genéricas y fuente por defecto según el idioma.
const GENERICAS = ['serif', 'sans-serif', 'monospace', 'cursive', 'fantasy', 'system-ui', 'math', 'NoExiste'];
for (const f of GENERICAS) caso(f, 'A', { estilos: ESTILOS });
const IDIOMAS = `es ja ja-JP JA ja-Latn ja-Hira ja-Kana ja-Hani en-JP zh zh-CN zh-TW zh-HK zh-MO zh-SG zh-Hans zh-Hant zh-Hans-HK zh-hant-TW zh-TW-Hans zh_TW zh-Latn zh-Hani zh-Bopo
  yue nan cmn-Hans wuu gan hak cdo ii ug bo ko ko-KR ko-Hani ko-Hang ar fa ur ps sd he yi th ru uk bg sr el hi mr ne sa kok bho mai hi-Latn und-Deva bn as pa gu or ta te kn ml si km my lo am ka hy
  mn vi vi-Hani dv und-Hans und-Hant und-Hani und-Hira und-Kana und-Hang und-Kore und-Jpan und-Arab und-Hebr und-Cyrl und-Grek und-Thai und-Zyyy und-TW en-Hans x-ja art-lojban`.split(/\s+/);
for (const idioma of IDIOMAS) for (const f of GENERICAS.filter((g) => g !== 'system-ui' && g !== 'math')) caso(f, 'A', { idioma });
for (const idioma of ['ja', 'zh-Hans', 'zh-Hant', 'zh-HK', 'ko', 'mr', '']) for (const texto of ['骨', 'क', 'あ', '한']) for (const f of ['serif', 'system-ui']) caso(f, texto, { idioma });

// Anchuras.
for (const f of ['Helvetica Neue', 'Avenir Next Condensed', 'American Typewriter', 'Futura', 'Gill Sans', 'Skia', 'PT Sans', 'Mukta Mahee', 'Optima', 'Charter', 'system-ui'])
  for (const anchura of [50, 62.5, 75, 87.5, 112.5, 150]) caso(f.includes('-') ? f : `'${f}'`, 'A', { anchura, estilos: ESTILOS });

// Sustitución de lo que falta, por escritura y por peso.
const ESCRITURAS = '漢あ한אعकকਕકଓகకಕകකกກកကཀአაաᎠᐁᠠܐހߊꀀⴰ─→✂☃★𝐀𓀀ẞ₿';
for (const f of ['Arial', 'Times', 'Menlo', 'system-ui', "'Apple Chancery'", "'Hiragino Mincho ProN'"]) for (const c of ESCRITURAS) caso(f, c, { estilos: ESTILOS });

// Emoji: en color, en blanco y negro y los que dudan.
const EMOJI = `⌚ ❤ ❤️ ❤︎ ⌚︎ ⌚️ 1️⃣ 1⃣ 1️ © ©️ ™ ™️ 👍🏽 👨‍👩‍👧 🇪🇸 🇪 🏴󠁧󠁢󠁥󠁮󠁧󠁿 😀︎ 😀 ☀ ☀️ ↔ ↔️ ⭐ ♠ ♠️ 🀄 A️ ☎ ✝ ✔ ℹ Ⓜ ☝ ⛹ ✌ ✍ 🏋 🏴 🏳 ❤‍🔥 🏽 🇪🇸🇪 0️⃣ ⁉ ‼ 〰 〽 ▪ ◾ ⬛ 🅿 🆎 🈁 🌡 ☹ ☺ ⚧ 🏳‍🌈
  😀⃠ A⃠ ☎⃠ 👨‍ ♀ ⚕ 🧑‍⚕ ® #️ *️⃣ 👁‍🗨`.split(/\s+/);
for (const texto of EMOJI) for (const f of ['Arial', 'Menlo', 'system-ui', 'serif', "'Apple Color Emoji'", "'Apple Symbols'"]) caso(f, texto);

const preguntas = casos.flatMap(({ familia, texto, idioma, anchura, estilos }) =>
  estilos.map((e) => [`font:${e} 16px ${familia}${anchura === 100 ? '' : `;font-stretch:${anchura}%`}`, texto, idioma]));
const respuestas = await fuentes(preguntas);
const nombres = new Map();
const numero = (usadas) => {
  const nombre = usadas.map(([n]) => n).sort().join();
  if (!nombres.has(nombre)) nombres.set(nombre, nombres.size);
  return nombres.get(nombre);
};
const filas = casos.map(({ familia, texto, idioma, anchura, estilos }) =>
  JSON.stringify([familia, idioma, anchura, texto, respuestas.splice(0, estilos.length).map(numero)]));
console.log(`{"fuentes":${JSON.stringify([...nombres.keys()])},\n"casos":[\n${filas.join(',\n')}\n]}`);
