// Compone textos en Chromium con las fuentes del equipo y apunta qué fuentes usa y dónde cae cada letra.
//
//   node herramientas/fuentes_textos.mjs > crates/font/tests/datos/chromium-textos.json
//
// Cada fila es `[grupo, estilo, idioma, sentido, texto, fuentes, anchura, cortes, avances]`:
//
//   estilo      objeto con lo que no sea 16px normal: f (familias), s (tamaño), w (peso), i (font-style), st (anchura), c (font-variant-caps),
//               ff (font-feature-settings), fv (font-variation-settings), y (font-synthesis)
//   fuentes     [[nombre PostScript, glifos], …]
//   anchura     del texto entero, en 1/64 de píxel
//   cortes      dónde acaba cada grafema, en unidades de UTF-16; 0 si cada una es un grafema
//   avances     cuánto hay del borde izquierdo de un grafema al del siguiente, en 1/64 de píxel, empezando por el borde del texto
import { abrir, imprimir } from './fuentes_chromium.mjs';

const casos = [];
const caso = (grupo, estilo, texto, idioma = '', sentido = 'ltr') => casos.push([grupo, estilo, idioma, sentido, texto]);

const GENERICAS = ['serif', 'sans-serif', 'monospace', 'cursive', 'fantasy', 'system-ui', 'math'];
const FAMILIAS = [
  'American Typewriter', 'Andale Mono', 'Apple Chancery', 'Arial', 'Arial Black', 'Arial Narrow', 'Arial Rounded MT Bold', 'Arial Unicode MS', 'Avenir',
  'Avenir Next', 'Avenir Next Condensed', 'Baskerville', 'Big Caslon', 'Bodoni 72', 'Bradley Hand', 'Brush Script MT', 'Chalkboard', 'Chalkduster', 'Charter',
  'Cochin', 'Comic Sans MS', 'Copperplate', 'Courier', 'Courier New', 'Didot', 'DIN Alternate', 'DIN Condensed', 'Futura', 'Galvji', 'Geneva', 'Georgia', 'Gill Sans',
  'Helvetica', 'Helvetica Neue', 'Herculanum', 'Hoefler Text', 'Impact', 'Iowan Old Style', 'Kefa', 'Lucida Grande', 'Luminari', 'Marker Felt', 'Menlo',
  'Microsoft Sans Serif', 'Monaco', 'Noteworthy', 'Optima', 'Palatino', 'Papyrus', 'Phosphate', 'PT Mono', 'PT Sans', 'PT Serif', 'Rockwell', 'Savoye LET', 'SignPainter',
  'Skia', 'Snell Roundhand', 'STIX Two Text', 'Tahoma', 'Times', 'Times New Roman', 'Trattatello', 'Trebuchet MS', 'Verdana', 'Zapfino', 'Hiragino Sans', 'PingFang SC',
];
const LATINO = 'AVATAR To. We’re «difficult» office, flying fjord: 1/2 – Ñandú ŁÓDŹ ẞ 0123';

for (const f of [...GENERICAS, ...FAMILIAS]) {
  caso('latino', { f }, LATINO);
  caso('estilos', { f, w: 700 }, 'Hamburgefonstiv');
  caso('estilos', { f, i: 'italic' }, 'Hamburgefonstiv');
}
for (const f of ['Arial', 'Georgia', 'Times', 'Helvetica Neue', 'system-ui', 'Avenir Next', 'Menlo', 'Skia', 'STIX Two Text'])
  for (const w of [100, 200, 300, 400, 500, 600, 800, 900]) caso('pesos', { f, w }, 'Tipografía AV 012');
for (const s of [9, 10, 11, 12, 13, 13.3333, 14, 15, 17, 18, 19, 20, 21, 22, 24, 28, 32, 40, 57, 64, 80, 96, 128])
  for (const f of ['system-ui', 'Helvetica Neue', 'Skia']) caso('tamaños', { f, s }, 'Tipografía AV 012');
for (const st of [50, 75, 87.5, 100, 112.5, 125, 150])
  for (const f of ['system-ui', 'Helvetica Neue', 'Arial', 'Futura', 'Avenir Next']) caso('anchuras', { f, st }, 'Tipografía AV 012');
for (const w of [250, 450, 650]) for (const i of ['italic', 'normal']) caso('pesos', { f: 'system-ui', w, i }, 'Tipografía AV 012');

// Artículo primero de la Declaración Universal de los Derechos Humanos, o su comienzo.
const IDIOMAS = {
  es: 'Todos los seres humanos nacen libres e iguales en dignidad y derechos.',
  vi: 'Tất cả mọi người sinh ra đều được tự do và bình đẳng về nhân phẩm và quyền lợi.',
  pl: 'Wszyscy ludzie rodzą się wolni i równi pod względem swej godności i swych praw.',
  tr: 'Bütün insanlar hür, haysiyet ve haklar bakımından eşit doğarlar. fi ffi',
  ro: 'Toate ființele umane se nasc libere și egale în demnitate și în drepturi.',
  el: 'Όλοι οι άνθρωποι γεννιούνται ελεύθεροι και ίσοι στην αξιοπρέπεια και τα δικαιώματα.',
  ru: 'Все люди рождаются свободными и равными в своем достоинстве и правах.',
  sr: 'Сва људска бића рађају се слободна и једнака у достојанству и правима.',
  hy: 'Բոլոր մարդիկ ծնվում են ազատ ու հավասար իրենց արժանապատվությամբ և իրավունքներով:',
  ka: 'ყველა ადამიანი იბადება თავისუფალი და თანასწორი თავისი ღირსებითა და უფლებებით.',
  he: 'כל בני האדם נולדו בני חורין ושווים בערכם ובזכויותיהם.',
  'he-x-niqqud': 'בְּרֵאשִׁית בָּרָא אֱלֹהִים אֵת הַשָּׁמַיִם וְאֵת הָאָרֶץ׃',
  ar: 'يولد جميع الناس أحرارًا متساوين في الكرامة والحقوق.',
  'ar-x-harakat': 'بِسْمِ ٱللَّهِ ٱلرَّحْمَٰنِ ٱلرَّحِيمِ',
  fa: 'تمام افراد بشر آزاد به دنیا می‌آیند و از لحاظ حیثیت و حقوق با هم برابرند. ۱۲۳',
  ur: 'تمام انسان آزاد اور حقوق و عزت کے اعتبار سے برابر پیدا ہوئے ہیں۔',
  yi: 'יעדער מענטש װערט געבױרן פֿרײַ און גלײַך אין כּבֿוד און רעכט.',
  syc: 'ܟܠ ܒܪܢܫܐ ܒܪܝܠܗ ܚܐܪܐ ܘܒܪܒܪ',
  dv: 'ހުރިހާ އިންސާނުން ވެސް އުފަންވަނީ',
  nqo: 'ߡߐ߱ ߓߍ߯ ߡߊߡߝߊ߲ߞߊ߫ ߓߊߏߣߊ߫',
  th: 'มนุษย์ทั้งหลายเกิดมามีอิสระและเสมอภาคกันในเกียรติศักดิ์และสิทธิ น้ำ ที่',
  lo: 'ມະນຸດທຸກຄົນເກີດມາມີສິດເສລີພາບແລະສະເໝີພາບກັນ ນ້ຳ',
  hi: 'सभी मनुष्यों को गौरव और अधिकारों के मामले में जन्मजात स्वतन्त्रता और समानता प्राप्त है।',
  mr: 'सर्व मानवी व्यक्ति जन्मतःच स्वतंत्र आहेत व त्यांना समान प्रतिष्ठा व समान अधिकार आहेत.',
  sa: 'धर्मक्षेत्रे कुरुक्षेत्रे समवेता युयुत्सवः। र्क्षि ङ्क्ष्व',
  bn: 'সমস্ত মানুষ স্বাধীনভাবে সমান মর্যাদা এবং অধিকার নিয়ে জন্মগ্রহণ করে। র্ক্ষ্য কো কৌ',
  pa: 'ਸਾਰਾ ਮਨੁੱਖੀ ਪਰਿਵਾਰ ਆਪਣੀ ਮਹਿਮਾ, ਸ਼ਾਨ ਅਤੇ ਹੱਕਾਂ ਦੇ ਪੱਖੋਂ ਜਨਮ ਤੋਂ ਹੀ ਆਜ਼ਾਦ ਹੈ।',
  gu: 'પ્રતિષ્ઠા અને અધિકારોની દૃષ્ટિએ સર્વ માનવો જન્મથી સ્વતંત્ર અને સમાન હોય છે.',
  or: 'ସମସ୍ତ ମନୁଷ୍ୟ ଜନ୍ମକାଳରୁ ସ୍ୱାଧୀନ। ସେମାନଙ୍କର ମର୍ଯ୍ୟାଦା ଓ ଅଧିକାର ସମାନ।',
  ta: 'மனிதப் பிறிவியினர் சகலரும் சுதந்திரமாகவே பிறக்கின்றனர்; கொ கோ கௌ ஸ்ரீ க்ஷ',
  te: 'ప్రతిపత్తిస్వత్వముల విషయమున మానవులెల్లరును జన్మతః స్వతంత్రులును సమానులును నగుదురు.',
  kn: 'ಎಲ್ಲಾ ಮಾನವರೂ ಸ್ವತಂತ್ರರಾಗಿಯೇ ಜನಿಸಿದ್ದಾರೆ. ಹಾಗೂ ಘನತೆ ಮತ್ತು ಹಕ್ಕುಗಳಲ್ಲಿ ಸಮಾನರಾಗಿದ್ದಾರೆ.',
  ml: 'മനുഷ്യരെല്ലാവരും തുല്യാവകാശങ്ങളോടും അന്തസ്സോടും സ്വാതന്ത്ര്യത്തോടുംകൂടി ജനിച്ചിട്ടുള്ളവരാണ്. ക്രൊ',
  si: 'සියලු මනුෂ්‍යයෝ නිදහස්ව උපත ලබා ඇත. ගරුත්වයෙන් හා අයිතිවාසිකම්වලින් සමාන වෙති. ශ්‍රී',
  km: 'មនុស្សទាំងអស់ កើតមកមានសេរីភាព និងសមភាព ក្នុងផ្នែកសេចក្ដីថ្លៃថ្នូរនិងសិទ្ធិ។',
  my: 'လူတိုင်းသည် တူညီ လွတ်လပ်သော ဂုဏ်သိက္ခါဖြင့် လည်းကောင်း၊ တူညီလွတ်လပ်သော အခွင့်အရေးများဖြင့် မွေးဖွားလာသူများ ဖြစ်သည်။',
  bo: 'འགྲོ་བ་མིའི་རིགས་རྒྱུད་ཡོངས་ལ་སྐྱེས་ཙམ་ཉིད་ནས་ཆེ་མཐོངས་དང༌། ཐོབ་ཐངགི་རང་དབང་འདྲ་མཉམ་དུ་ཡོད་ལ།',
  am: 'የሰው፡ልጅ፡ሁሉ፡ሲወለድ፡ነጻና፡በክብርና፡በመብትም፡እኩልነት፡ያለው፡ነው።',
  chr: 'ᏂᎦᏓ ᎠᏂᏴᏫ ᏂᎨᎫᏓᎸᎾ ᎠᎴ ᎤᏂᏠᏱ ᎤᎾᏕᎿ',
  iu: 'ᐃᓅᔪᓕᒫᑦ ᐊᓂᖅᑎᕆᔪᓕᒫᑦ ᐃᓅᓚᐅᖅᐳᑦ ᐃᓱᒪᕐᓱᕐᖢᑎᒃ',
  mn: 'ᠬᠦᠮᠦᠨ ᠪᠦᠷ ᠲᠥᠷᠥᠵᠦ ᠮᠡᠨᠳᠡᠯᠡᠬᠦ',
  ja: 'すべての人間は、生まれながらにして自由であり、かつ、尊厳と権利とについて平等である。',
  'zh-Hans': '人人生而自由，在尊严和权利上一律平等。“骨直角”……——',
  'zh-Hant': '人人生而自由，在尊嚴和權利上一律平等。「骨直角」……——',
  ko: '모든 인간은 태어날 때부터 자유로우며 그 존엄과 권리에 있어 동등하다. 韓國',
};
const DERECHA = new Set(['he', 'ar', 'fa', 'ur', 'yi', 'syc', 'dv', 'nqo']);
for (const [clave, texto] of Object.entries(IDIOMAS)) {
  const idioma = clave.split('-x-')[0];
  const sentido = DERECHA.has(idioma) ? 'rtl' : 'ltr';
  for (const f of ['serif', 'system-ui', 'Arial']) caso('idiomas', { f }, texto, idioma, sentido);
  caso('idiomas', { f: 'sans-serif', w: 700 }, texto, '', sentido);
}
const ARABES = ['Geeza Pro', 'Al Nile', 'Baghdad', 'Damascus', 'DecoType Naskh', 'Noto Nastaliq Urdu', 'Times New Roman', 'Tahoma', 'Arial', 'KufiStandardGK', 'Waseem', 'Farah', 'Muna'];
for (const f of ARABES) for (const k of ['ar', 'ar-x-harakat', 'fa', 'ur']) caso('árabe', { f, s: 24 }, IDIOMAS[k], k.split('-')[0], 'rtl');
for (const f of ['Arial Hebrew', 'Times New Roman', 'Lucida Grande', 'Raanana', 'New Peninim MT', 'Corsiva Hebrew', 'SF Hebrew'])
  for (const k of ['he', 'he-x-niqqud', 'yi']) caso('hebreo', { f, s: 24 }, IDIOMAS[k], k.split('-')[0], 'rtl');
for (const f of ['Hiragino Mincho ProN', 'Hiragino Sans', 'Hiragino Maru Gothic ProN', 'YuGothic', 'Osaka']) caso('cjk', { f }, IDIOMAS.ja + ' ABC, 123', 'ja');
for (const f of ['PingFang SC', 'PingFang TC', 'PingFang HK', 'Songti SC', 'Heiti SC', 'STHeiti', 'Hiragino Sans GB', 'STFangsong', 'Kaiti SC'])
  for (const k of ['zh-Hans', 'zh-Hant']) caso('cjk', { f }, IDIOMAS[k] + ' ABC, 123', k);
for (const f of ['Apple SD Gothic Neo', 'AppleMyungjo', 'AppleGothic', 'Nanum Gothic']) caso('cjk', { f }, IDIOMAS.ko + ' ABC, 123', 'ko');
for (const f of ['Thonburi', 'Sathu', 'Ayuthaya', 'Krungthep', 'Silom', 'Sukhumvit Set', 'Tahoma', 'Noto Sans Thai']) caso('tailandés', { f }, IDIOMAS.th, 'th');
for (const w of [100, 300, 500, 600, 700, 900]) for (const k of ['ja', 'zh-Hans', 'zh-Hant', 'ko', 'ar', 'he', 'th', 'hi'])
  for (const f of ['sans-serif', 'system-ui']) caso('pesos', { f, w }, IDIOMAS[k].slice(0, 12), k, DERECHA.has(k) ? 'rtl' : 'ltr');

const EMOJI = [
  '😀', '😀😃 a 😄', '❤️ ❤ ❤︎', '✌️ ✌ ✌🏽', '👩‍👩‍👧‍👦 👨🏿‍🚀 🧑‍🤝‍🧑', '🇪🇸🇫🇷 🇪', '🏴󠁧󠁢󠁥󠁮󠁧󠁿 🏴‍☠️ 🏳️‍🌈', '1️⃣ #️⃣ *️⃣ 1⃣', '© ® ™ ©️ ™️', '☀ ☀️ ☁ ☎ ☎️ ♥ ♥️ ♠', '▶ ▶️ ◀ ⏩ ⏸ ⏸️', '➡ ➡️ ↔ ↔️ ↩', '⌚⌨ ⌨️',
  '😀︎', 'a😀b👍🏽c', '👍🏽👍🏿👍', '🫠🫨', '⁉️ ‼ ‼️', '㊗ ㊗️ 〰 〰️', '🅰 🅰️ 🆎', '✔ ✔️ ✅ ✖', '🐻‍❄️ ❤️‍🔥 👁️‍🗨️',
];
for (const texto of EMOJI) for (const f of ['Arial', 'system-ui', 'serif']) caso('emoji', { f }, texto);
for (const s of [8, 10, 12, 13, 14, 15, 17, 18, 20, 23, 24, 30, 48, 100]) caso('emoji', { f: 'Arial', s }, '😀a👍🏽');

const RASGOS = [
  ["'liga' 0", 'office fi'], ["'kern' 0", 'AVATAR To'], ["'dlig'", 'Th ct st office'], ["'smcp'", 'Hamburg 123'], ["'c2sc','smcp'", 'Hamburg 123'], ["'tnum'", '0123456789 11'],
  ["'onum'", '0123456789 11'], ["'pnum'", '0123456789 11'], ["'lnum'", '0123456789'], ["'frac'", '1/2 13/16'], ["'sups'", 'x123'], ["'subs'", 'x123'], ["'ss01'", 'agR 169'], ["'ss02' 1, 'cv05' 1", 'agl 169'],
  ["'zero'", '1000'], ["'case'", '(A-B)'], ["'swsh' 1", 'ABC'], ["'salt' 1", 'agy'], ["'calt' 0", 'office 10x10'], ["'ordn'", '1a 2o'], ["'hist'", 'histoSs'], ["'ccmp' 0", 'e\u0301'], ["'aalt' 2", 'abc'],
];
for (const f of ['system-ui', 'Helvetica Neue', 'Hoefler Text', 'Baskerville', 'Avenir Next', 'Palatino', 'STIX Two Text', 'Zapfino', 'Apple Chancery', 'Didot', 'Times New Roman'])
  for (const [ff, texto] of RASGOS) caso('rasgos', { f, ff, s: 20 }, texto);
for (const [ff, texto] of [["'palt'", '「あ」、ア。'], ["'pwid'", 'あア漢ABC'], ["'halt'", '「あ」、'], ["'fwid'", 'ABC123'], ["'hwid'", 'アイウ'], ["'trad'", '国学'], ["'jp78'", '辻芦'], ["'vert'", '「ー」'], ["'ruby'", 'あア']])
  for (const f of ['Hiragino Sans', 'Hiragino Mincho ProN', 'PingFang SC']) caso('rasgos', { f, ff, s: 20 }, texto, 'ja');

for (const c of ['small-caps', 'all-small-caps', 'petite-caps', 'all-petite-caps', 'unicase', 'titling-caps'])
  for (const f of ['Arial', 'Times', 'Hoefler Text', 'Didot', 'Helvetica Neue', 'system-ui', 'Baskerville', 'STIX Two Text', 'Skia'])
    for (const s of [16, 21]) caso('versalitas', { f, c, s }, 'Año 2ß fi e\u0301 ŉ Ω');
caso('versalitas', { f: 'Arial', c: 'small-caps' }, 'ıiİ', 'tr');
caso('versalitas', { f: 'Arial', c: 'small-caps', y: 'weight style' }, 'Año 2ß');
caso('versalitas', { f: 'Arial', c: 'small-caps' }, 'שלום abc', 'he', 'rtl');
caso('versalitas', { f: 'Arial', c: 'small-caps' }, 'Жук ж漢a');

for (const fv of ["'wght' 650", "'wght' 1000,'wdth' 50", "'opsz' 17", "'opsz' 96", "'slnt' -10", "'GRAD' 400"]) caso('ejes', { f: 'system-ui', fv, s: 40 }, 'Tipografía');
for (const fv of ["'wght' 3", "'wdth' 0.7", "'wght' 1.7,'wdth' 1.2"]) caso('ejes', { f: 'Skia', fv, s: 40 }, 'Tipografía');

const RAROS = [
  'a\u00a0b', 'a\u00adb', 'a\u200bb', 'a\u200cb', 'a\u200db', 'a\u2060b', 'a\ufeffb', 'a\u200eb', 'a\u200fb', 'a\u202ab\u202c', 'a\u2028b', 'a\u2003b\u2009c\u200ad', 'a\u3000b', 'a\u180eb', 'a\u034fb', 'a\ufffcb', 'a\ufffdb', 'a\u0001b\u007fc\u0085d',
  'e\u0301 a\u030a n\u0303 o\u0302\u0301', 'x\u0301 q\u0308 \u0301', 'Z\u0300\u0301\u0302\u0303', 'ộ ọ\u0302 ő', '\u25cc\u0301', 'a\u20ddb', 'A\u20e0', 'f\u200ci', 'f\u200di', '\u2010 \u2011 \u2012 \u2013 \u2014 \u2015 \u2212', '… ‥ ․', '½ ⅓ ⅕ 1⁄2', '← → ↑ ↓ ⇒ ⟶', '∑ ∫ √ ∞ ≠ ≤',
  '■ □ ▲ ● ○ ◆ ★ ☆', '─│┌┐└┘├┤', '█▓▒░', 'ﬁ ﬂ ﬀ', '\ue000 \uf8ff', '\u{1d400}\u{1d49c} \u{1d7d8}', '\u{20000} \u{2a6d6}', 'ǅ ĳ ŉ', 'ⅷ Ⅻ', '① ⑳ ⓐ', '㎏ ㍿ ㋿', '₿ € ₽ ₹ ₺', '\u0378 \u{e0001}', 'ʻokina ʼ', 'ᵃ ᵇ ₐ', '𓀀 𒀀 𐎀 𐌰',
];
for (const texto of RAROS) for (const f of ['Arial', 'serif', 'system-ui', 'Menlo']) caso('raros', { f }, texto);
for (const f of ['serif', 'sans-serif', 'system-ui']) for (const l of ['ja', 'zh-Hans', 'zh-Hant', 'zh-HK', 'ko', 'es', '']) caso('unificados', { f }, '骨直角逸今写底', l);

// Letras y signos juntados al azar en las escrituras que van por sílabas: signos sueltos, repetidos o en un orden imposible. Solo los que tiene la
// fuente: cuando le falta un signo, buscamos otra que tenga la sílaba entera, y Chromium se queda con la primera y dibuja un cuadro. Tampoco está
// U+200C, porque ahí quien parte el texto es la maquetación de Chromium y no quien lo compone: en un `<canvas>` no lo hace.
const SILABAS = {
  'Kohinoor Devanagari': '900-97f', 'Devanagari Sangam MN': '900-97f', 'Kohinoor Bangla': '980-9fb', 'Mukta Mahee': 'a01-a75', 'Kohinoor Gujarati': 'a81-af1',
  'Noto Sans Oriya': 'b01-b4d b56-b77', 'Tamil Sangam MN': 'b82-bfa', 'Kohinoor Telugu': 'c05-c3b c3d-c5a c60-c6f', 'Noto Sans Kannada': 'c85-cd6 ce0-cf2',
  'Malayalam Sangam MN': 'd05-d3a d3d-d4e d60-d6f d7a-d7f', 'Sinhala Sangam MN': 'd82-ddf df2-df4', 'Khmer Sangam MN': '1780-17e9', 'Khmer MN': '1780-17e9',
  'Noto Sans Myanmar': '1000-109f', 'Noto Serif Myanmar': '1000-109f', 'Kailasa': 'f40-f8b f90-fbc', 'Noto Sans Javanese': 'a980-a9df',
  'Noto Serif Balinese': '1b00-1b4b 1b50-1b7c', 'Noto Sans Mongolian': '1820-18aa', 'Noto Sans Cham': 'aa00-aa5f', 'Noto Sans Lepcha': '1c00-1c4f',
};
let semilla = 1;
const azar = (n) => { semilla = (Math.imul(semilla, 1103515245) + 12345) >>> 0; return Math.floor(semilla / 2 ** 32 * n); };
for (const [f, tramos] of Object.entries(SILABAS)) {
  const todos = tramos.split(' ').flatMap((tramo) => {
    const [primero, ultimo] = tramo.split('-').map((x) => parseInt(x, 16));
    return Array.from({ length: ultimo - primero + 1 }, (_, i) => String.fromCodePoint(primero + i)).filter((c) => /\p{Assigned}/u.test(c));
  });
  const letras = todos.filter((c) => /\p{Lo}/u.test(c)), signos = todos.filter((c) => /\p{M}/u.test(c));
  for (let i = 0; i < 12; i++) {
    const uno = () => { const x = azar(100); return x < 45 ? letras[azar(letras.length)] : x < 92 ? signos[azar(signos.length)] : x < 96 ? '\u200d' : todos[azar(todos.length)]; };
    // El último no tiene más que signos, y el penúltimo, uno solo.
    const largo = i === 10 ? 1 : 2 + azar(6);
    caso('sílabas', { f, s: 40 }, Array.from({ length: largo }, i >= 10 ? () => signos[azar(signos.length)] : uno).join(''));
  }
}

const propiedades = { f: 'font-family', s: 'font-size', w: 'font-weight', i: 'font-style', st: 'font-stretch', c: 'font-variant-caps', ff: 'font-feature-settings', fv: 'font-variation-settings', y: 'font-synthesis' };
const unidades = { s: 'px', st: '%' };
const estilo = (e) => Object.entries({ s: 16, ...e }).map(([k, v]) => `${propiedades[k]}:${k === 'f' && !GENERICAS.includes(v) ? `'${v}'` : v}${unidades[k] ?? ''}`).join(';');
const escapar = (t) => t.replace(/[^ -~]|[&<>"]/gu, (c) => `&#${c.codePointAt(0)};`);

/** Mide cada elemento de la página. */
function medir() {
  const grafemas = new Intl.Segmenter('en', { granularity: 'grapheme' });
  const entero = (v) => Math.round(v * 64);
  return [...document.querySelectorAll('body > div')].map((e) => {
    const nodo = e.firstChild, borde = e.getBoundingClientRect();
    const cortes = [], avances = [], r = document.createRange();
    let anterior = 0;
    for (const { index, segment } of grafemas.segment(nodo.data)) {
      r.setStart(nodo, index); r.setEnd(nodo, index + segment.length);
      const izquierda = entero(r.getBoundingClientRect().left - borde.left);
      cortes.push(index + segment.length); avances.push(izquierda - anterior);
      anterior = izquierda;
    }
    return [entero(borde.width), cortes.length === nodo.data.length ? 0 : cortes, avances];
  });
}

const { pagina, escribir, evaluar, cerrar } = await abrir();
try {
  // Los caracteres de control no se pueden escribir en el HTML: se ponen desde el guion.
  await escribir('<style>div{position:absolute;white-space:pre;top:0;left:0}</style><body>' + casos.map(([, e, idioma, sentido]) => `<div style="${escapar(estilo(e))}" lang="${idioma}" dir="${sentido}">.</div>`).join(''));
  await evaluar('(textos) => { [...document.querySelectorAll("body > div")].forEach((e, i) => { e.firstChild.data = textos[i]; }); }', casos.map((c) => c[4]));
  const medidas = await evaluar(medir);
  const { root } = await pagina('DOM.getDocument', { depth: -1 });
  const { nodeIds } = await pagina('DOM.querySelectorAll', { nodeId: root.nodeId, selector: 'body > div' });
  const usadas = await Promise.all(nodeIds.map((nodeId) => pagina('CSS.getPlatformFontsForNode', { nodeId })));
  imprimir(casos.map((c, i) => [...c, usadas[i].fonts.map((f) => [f.postScriptName, f.glyphCount]), ...medidas[i]]));
} finally { await cerrar(); }
