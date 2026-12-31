// zona: Australia/Lord_Howe
// Una hora antes y después de cada cambio de hora de varios años, y las horas locales que no existen o se repiten.
const ver = (d) => `${d.toISOString()} ${d.toString()} ${d.getTimezoneOffset()} ${d.getHours()}`;
const HORA = 3600e3;
let anterior = new Date(Date.UTC(1890, 0)).getTimezoneOffset(), cambios = 0;
for (let t = Date.UTC(1890, 0); t < Date.UTC(2045, 0); t += 12 * HORA) {
  const ahora = new Date(t).getTimezoneOffset();
  if (ahora === anterior) continue;
  // El instante exacto, a la mitad.
  let [a, b] = [t - 12 * HORA, t];
  while (b - a > 1) { const m = Math.floor((a + b) / 2); if (new Date(m).getTimezoneOffset() === anterior) a = m; else b = m; }
  if (++cambios % 7 === 1 || t > Date.UTC(2023, 0) && t < Date.UTC(2026, 0) || t > Date.UTC(2036, 0) && t < Date.UTC(2039, 0)) {
    console.log(ver(new Date(b - 1)));
    console.log(ver(new Date(b)));
    const l = new Date(b);
    for (let h = -3; h <= 3; h++) {
      const x = new Date(l.getFullYear(), l.getMonth(), l.getDate(), l.getHours() + h, 30);
      console.log('  ', h, ver(x), Date.parse(`${l.getFullYear()}-${String(l.getMonth() + 1).padStart(2, 0)}-${String(l.getDate()).padStart(2, 0)}T0${Math.abs(h)}:30`));
    }
    const s = new Date(b - 1); s.setMinutes(s.getMinutes() + 30); console.log('  ', ver(s)); s.setHours(s.getHours()); console.log('  ', ver(s));
    s.setDate(s.getDate() + 1); console.log('  ', ver(s)); s.setMilliseconds(5); console.log('  ', ver(s));
  }
  anterior = ahora;
}
console.log(cambios);
