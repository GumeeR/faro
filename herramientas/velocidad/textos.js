// Textos: recorrer, cortar y juntar.
const letras = 'el faro alumbra la costa y la niebla se va '; let texto = ''; for (let i = 0; i < 3000; i++) texto += letras + i; let h = 0;
for (let r = 0; r < 12; r++) for (let i = 0; i < texto.length; i++) h = (h * 31 + texto.charCodeAt(i)) | 0;
const cuenta = {}; for (let r = 0; r < 12; r++) for (const p of texto.split(' ')) cuenta[p] = (cuenta[p] ?? 0) + 1; fin(h + Object.keys(cuenta).length + texto.replace(/a(.)/g, '$1a').length);
