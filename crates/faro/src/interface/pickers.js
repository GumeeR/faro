// Lo que abre un campo de la página para elegir: el calendario, las horas, los colores y las sugerencias.
// Los valores de las fechas son números, como en `valueAsNumber`: milisegundos desde 1970, o meses en un campo de meses.
const DAY = 864e5, HOUR = 36e5, MINUTE = 6e4;
const MONTHS = ['enero', 'febrero', 'marzo', 'abril', 'mayo', 'junio', 'julio', 'agosto', 'septiembre', 'octubre', 'noviembre', 'diciembre'];
const picker = $('picker');
/** Lo que está abierto: { value, first, draw, key }. */
let picking = null;

/** Coloca un panel debajo de un campo o, si no cabe, encima. */
const settle = (panel, x, y, h) => {
  panel.hidden = false;
  const width = panel.offsetWidth, height = panel.offsetHeight, isAbove = y + h + 2 + height > innerHeight - 6 && y - height - 2 > 6;
  panel.style.left = Math.max(4, Math.min(x, innerWidth - width - 6)) + 'px';
  panel.style.top = (isAbove ? y - height - 2 : Math.max(6, Math.min(y + h + 2, innerHeight - height - 6))) + 'px';
};
const openPicker = (what, x, y, h) => {
  closeMenu(); hideOffers();
  if (picking) closePicker();
  picking = what; picking.opened = performance.now(); picker.className = 'panel ' + what.name; picker.hidden = false;
  picking.draw();
  settle(picker, x, y, h);
  ask('modal', 1);
};
/** Enseña en la página lo que se lleva elegido, sin cerrar. */
const tryOut = (value) => { picking.value = value; ask('pick', value ?? '', 0); picking.draw(); };
/** Cierra y se queda con lo elegido. Con `isUndone`, vuelve a lo que había. */
const closePicker = (isUndone) => {
  if (!picking) return;
  const { value, first } = picking;
  picking = null; picker.hidden = true;
  ask('pick', (isUndone ? first : value) ?? '', 1); ask('modal', 0);
};
const finish = (value) => { picking.value = value; closePicker(); };
document.addEventListener('mousedown', (event) => {
  // El clic que lo abre llega antes que él: solo cierran los de después.
  if (picking && !picker.contains(event.target)) { closePicker(); event.stopPropagation(); event.preventDefault(); }
}, true);
document.addEventListener('keydown', (event) => {
  if (!picking) return;
  if (event.key === 'Escape') closePicker(true); else if (event.key === 'Enter') closePicker(); else if (!picking.key(event)) return;
  event.preventDefault(); event.stopPropagation();
}, true);

// ---------------------------------------------------------------------- fechas

const dayOf = (n) => Math.floor(n / DAY) * DAY, monthOf = (n) => { const d = new Date(n); return (d.getUTCFullYear() - 1970) * 12 + d.getUTCMonth(); };
const monthStart = (m) => { const d = new Date(0); d.setUTCFullYear(1970 + Math.floor(m / 12), ((m % 12) + 12) % 12, 1); return d.getTime(); };
/** El lunes de la semana de un día. */
const mondayOf = (n) => { const day = dayOf(n); return day - ((new Date(day).getUTCDay() + 6) % 7) * DAY; };
/** El número de la semana ISO que empieza ese lunes. */
const weekOf = (monday) => { const thursday = monday + 3 * DAY, year = new Date(thursday).getUTCFullYear(); return Math.floor((thursday - monthStart((year - 1970) * 12)) / (7 * DAY)) + 1; };
const nowThere = () => { const d = new Date(); return Date.UTC(d.getFullYear(), d.getMonth(), d.getDate(), d.getHours(), d.getMinutes()); };
const LAST = 864e13, FIRST = -62135596800000;

/** Un calendario con lo que se puede elegir en un campo de fecha. */
const calendar = (c, x, y, w, h) => {
  const hasTime = c.kind === 'time' || c.kind === 'datetime-local', hasDays = c.kind !== 'time' && c.kind !== 'month';
  const isStep = (n) => { if (!c.step) return true; const k = (n - c.base) / c.step; return Math.abs(k - Math.round(k)) < 1e-6; };
  const isInside = (n) => (c.kind === 'time' && c.min !== null && c.max !== null && c.min > c.max ? n >= c.min || n <= c.max : (c.min === null || n >= c.min) && (c.max === null || n <= c.max));
  const isGood = (n) => isInside(n) && isStep(n);
  /** Queda algo que elegir entre dos instantes. */
  const hasRoom = (from, to) => { if (c.kind === 'time' && c.min > c.max) return true; const a = c.min === null ? from : Math.max(from, c.min), b = c.max === null ? to : Math.min(to, c.max); return a <= b && (!c.step || c.base + Math.ceil((a - c.base) / c.step - 1e-6) * c.step <= b); };
  const clamp = (n) => Math.min(Math.max(n, c.min ?? n), c.max ?? n);
  const today = c.kind === 'month' ? monthOf(nowThere()) : c.kind === 'week' ? mondayOf(nowThere()) : c.kind === 'time' ? nowThere() % DAY : c.kind === 'date' ? dayOf(nowThere()) : nowThere();
  const start = () => { const n = clamp(picking.value ?? today); return c.step && !isStep(n) ? clamp(c.base + Math.round((n - c.base) / c.step) * c.step) : n; };
  let view = c.kind === 'month' ? 0 : null, isListing = false;
  const button = (text, isOff, work, className = '') => { const e = make('button', className, text); e.disabled = isOff; e.onclick = work; return e; };
  const head = (text, back, forward, onTitle) => { const e = make('nav'); e.append(button(text, !onTitle, onTitle, 'title'), button('‹', false, back), button('›', false, forward)); return e; };
  const foot = () => {
    const e = make('footer');
    const word = { month: 'Este mes', week: 'Esta semana', time: 'Ahora' }[c.kind] ?? 'Hoy';
    e.append(button('Borrar', false, () => finish(null)), button(word, !isGood(today) && !hasTime, () => { const n = hasTime ? snapped(today) : today; view = null; finish(n); }));
    return e;
  };
  const snapped = (n) => { const to = c.step ? c.base + Math.floor((n - c.base) / c.step) * c.step : n; return isInside(to) ? to : clamp(n); };

  const months = (year, current, pick, isOff) => {
    const e = make('div', 'months');
    MONTHS.forEach((name, i) => { const n = (year - 1970) * 12 + i; e.append(button(name.slice(0, 3), isOff(n), () => pick(n), n === current ? 'on' : '')); });
    return e;
  };
  const days = () => {
    const e = make('div'), value = picking.value, chosen = value === null ? null : c.kind === 'week' ? mondayOf(value) : dayOf(value);
    view ??= monthOf(start());
    const year = 1970 + Math.floor(view / 12), move = (n) => () => { view = Math.min(Math.max(view + n, monthOf(FIRST)), monthOf(LAST)); picking.draw(); };
    const title = `${MONTHS[((view % 12) + 12) % 12]} de ${year}`;
    e.append(head(title + (isListing ? ' ▴' : ' ▾'), move(isListing ? -12 : -1), move(isListing ? 12 : 1), () => { isListing = !isListing; picking.draw(); }));
    if (isListing) { e.append(months(year, view, (n) => { view = n; isListing = false; picking.draw(); }, () => false)); return e; }
    const grid = make('div', 'days' + (c.kind === 'week' ? ' weeks' : ''));
    if (c.kind === 'week') grid.append(make('small', '', 'Sem.'));
    for (const name of 'LMXJVSD') grid.append(make('small', '', name));
    const from = mondayOf(monthStart(view));
    for (let i = 0; i < 42; i++) {
      const n = from + i * DAY, monday = from + Math.floor(i / 7) * 7 * DAY, to = c.kind === 'week' ? monday : n;
      const isOff = n > LAST || n < FIRST || (c.kind === 'date' || c.kind === 'week' ? !isGood(to) : !hasRoom(to, to + DAY - 1));
      const pick = () => { if (c.kind !== 'datetime-local') { finish(to); return; } const time = value === null ? snapped(today) - dayOf(snapped(today)) : value - dayOf(value); view = monthOf(to); tryOut(snapped(clamp(to + time))); };
      if (c.kind === 'week' && i % 7 === 0) grid.append(button(String(weekOf(monday)), isOff, pick, 'number' + (chosen === monday ? ' on' : '')));
      grid.append(button(String(new Date(n).getUTCDate()), isOff, pick, [to === chosen ? 'on' : '', monthOf(n) === view ? '' : 'far', dayOf(nowThere()) === n ? 'today' : ''].join(' ')));
    }
    e.append(grid);
    return e;
  };
  const times = () => {
    const e = make('div', 'times'), value = picking.value, base = value ?? start(), day = c.kind === 'time' ? 0 : dayOf(base);
    const hasSeconds = (c.step && c.step % MINUTE !== 0) || (value !== null && value % MINUTE !== 0);
    const column = (count, unit, whole) => {
      const list = make('div'), now = Math.floor((base - day) % whole / unit), rest = base - now * unit;
      for (let i = 0; i < count; i++) {
        const n = rest + i * unit, isOff = !hasRoom(n - (n % unit), n - (n % unit) + unit - 1);
        // Los minutos y los segundos a los que no se llega con ningún paso no están.
        if (isOff && unit !== HOUR && !isGood(n - (n % unit))) continue;
        list.append(button(String(i).padStart(2, '0'), isOff, () => tryOut(isGood(n) ? n : nearest(n - (n % unit), unit)), value !== null && i === now ? 'on' : ''));
      }
      return list;
    };
    e.append(column(24, HOUR, DAY), column(60, MINUTE, HOUR));
    if (hasSeconds) e.append(column(60, 1000, MINUTE));
    return e;
  };
  /** Lo primero que vale desde un instante, sin pasar a la hora o al minuto siguiente. */
  const nearest = (from, unit) => { const a = c.min !== null && !(c.min > c.max) ? Math.max(from, c.min) : from, to = c.step ? c.base + Math.ceil((a - c.base) / c.step - 1e-6) * c.step : a; return to < from + unit ? to : clamp(from); };
  const draw = () => {
    const scrolled = [...picker.querySelectorAll('.times > div')].map((e) => e.scrollTop);
    picker.textContent = '';
    if (offers.length) { const e = make('div', 'offers'); for (const [value, label] of offers) e.append(button(label || value, false, () => finish(value))); picker.append(e); }
    const main = make('div', 'main');
    if (c.kind === 'month') {
      const value = picking.value, year = 1970 + Math.floor(start() / 12) + view, move = (n) => () => { view += year + n < 1 || year + n > 275760 ? 0 : n; picking.draw(); };
      main.append(make('div')); main.lastChild.append(head(String(year), move(-1), move(1), null), months(year, value, finish, (n) => !isGood(n)));
    }
    if (hasDays) main.append(days());
    if (hasTime) main.append(times());
    picker.append(main, foot());
    [...picker.querySelectorAll('.times > div')].forEach((e, i) => { const on = e.querySelector('.on'); if (scrolled.length) e.scrollTop = scrolled[i]; else if (on) e.scrollTop = on.offsetTop - e.offsetTop - 80; });
  };
  const offers = c.offers;
  /** Las teclas mueven lo elegido por lo que vale, saltándose lo que no. */
  let column = 0;
  const key = (event) => {
    const isBack = event.key === 'ArrowLeft' || event.key === 'ArrowUp' || event.key === 'PageUp', sign = isBack ? -1 : 1;
    if (!event.key.startsWith('Arrow') && !event.key.startsWith('Page')) return false;
    const isSide = event.key === 'ArrowLeft' || event.key === 'ArrowRight', isPage = event.key.startsWith('Page'), now = start();
    if (c.kind === 'time' && isSide) { column = Math.min(Math.max(column + sign, 0), 1); return true; }
    let by;
    if (c.kind === 'month') by = isSide ? 1 : isPage ? 12 : 4; else if (c.kind === 'week') by = isPage ? 28 * DAY : 7 * DAY; else if (c.kind === 'time') by = column ? MINUTE : HOUR; else by = isSide ? DAY : isPage ? 0 : 7 * DAY;
    let to = now;
    for (let i = 0; i < 400; i++) {
      to = by ? to + sign * by : (() => { const m = monthOf(to) + sign, at = new Date(to).getUTCDate(), length = (monthStart(m + 1) - monthStart(m)) / DAY; return monthStart(m) + (Math.min(at, length) - 1) * DAY + (to - dayOf(to)); })();
      if (c.kind === 'time') to = ((to % DAY) + DAY) % DAY;
      if (isGood(to)) break;
    }
    if (!isGood(to)) return true;
    view = c.kind === 'month' ? 0 : c.kind === 'time' ? null : monthOf(to);
    tryOut(to);
    return true;
  };
  openPicker({ name: 'calendar', value: c.value, first: c.value, draw, key }, x, y, h);
};

// ---------------------------------------------------------------------- colores

const hex = (rgb) => '#' + rgb.map((v) => Math.round(v).toString(16).padStart(2, '0')).join('');
const rgbOf = (text) => [1, 3, 5].map((i) => parseInt(text.slice(i, i + 2), 16));
/** Tono de 0 a 360, saturación y brillo de 0 a 1. */
const hsvOf = ([r, g, b]) => { const max = Math.max(r, g, b), d = max - Math.min(r, g, b), h = !d ? 0 : max === r ? (g - b) / d : max === g ? 2 + (b - r) / d : 4 + (r - g) / d; return [((h * 60) + 360) % 360, max ? d / max : 0, max / 255]; };
const rgbFrom = ([h, s, v]) => [5, 3, 1].map((n) => { const k = (n + h / 60) % 6; return 255 * v * (1 - s * Math.max(0, Math.min(k, 4 - k, 1))); });

const color = (value, offers, x, y, w, h) => {
  let hsv = hsvOf(rgbOf(value));
  const square = make('div', 'square'), hue = make('div', 'hue'), spot = make('i'), notch = make('i'), text = make('input'), well = make('b');
  square.append(spot); hue.append(notch);
  const show = (writes = true) => {
    square.style.backgroundColor = hex(rgbFrom([hsv[0], 1, 1]));
    spot.style.left = hsv[1] * 100 + '%'; spot.style.top = (1 - hsv[2]) * 100 + '%'; notch.style.left = hsv[0] / 3.6 + '%';
    well.style.backgroundColor = picking.value; if (writes) text.value = picking.value;
  };
  const set = (next) => { hsv = next; tryOut(hex(rgbFrom(hsv))); };
  /** Arrastrar por una superficie da dónde se está, de 0 a 1. */
  const drag = (area, work) => {
    const at = (event) => { const r = area.getBoundingClientRect(), part = (v, size) => Math.min(Math.max(v / size, 0), 1); work(part(event.clientX - r.left, r.width), part(event.clientY - r.top, r.height)); };
    area.onpointerdown = (event) => { area.setPointerCapture(event.pointerId); at(event); };
    area.onpointermove = (event) => { if (event.buttons & 1) at(event); };
  };
  drag(square, (px, py) => set([hsv[0], px, 1 - py])); drag(hue, (px) => set([px * 359.99, hsv[1], hsv[2]]));
  text.maxLength = 7; text.spellcheck = false;
  text.oninput = () => { const own = (text.value.startsWith('#') ? '' : '#') + text.value.toLowerCase(); if (/^#[0-9a-f]{6}$/.test(own)) { hsv = hsvOf(rgbOf(own)); picking.value = own; ask('pick', own, 0); show(false); } };
  const draw = () => {
    if (!square.isConnected) {
      picker.textContent = '';
      const row = make('div', 'row2'); row.append(well, text); picker.append(square, hue, row);
      if (offers.length) { const e = make('div', 'swatches'); for (const [to] of offers) { const b = make('button'); b.style.backgroundColor = to; b.title = to; b.onclick = () => finish(to.toLowerCase()); e.append(b); } picker.append(e); }
    }
    show();
  };
  const key = (event) => {
    const step = { ArrowLeft: [-0.02, 0], ArrowRight: [0.02, 0], ArrowUp: [0, 0.02], ArrowDown: [0, -0.02] }[event.key];
    if (!step || document.activeElement === text) return false;
    const limit = (v) => Math.min(Math.max(v, 0), 1);
    set(event.shiftKey ? [(hsv[0] + step[0] * 250 + 360) % 360, hsv[1], hsv[2]] : [hsv[0], limit(hsv[1] + step[0]), limit(hsv[2] + step[1])]);
    return true;
  };
  openPicker({ name: 'color', value, first: value, draw, key }, x, y, h);
};

// ---------------------------------------------------------------------- sugerencias

// El teclado sigue siendo de la página: aquí solo se ven y se pulsan.
const offersPanel = $('offers');
const hideOffers = () => { offersPanel.hidden = true; };
const showOffers = (list, selected, x, y, w, h) => {
  if (!list.length || picking) { hideOffers(); return; }
  offersPanel.textContent = '';
  list.forEach(([value, label], i) => {
    const e = make('div', 'item' + (i === selected ? ' on' : ''));
    e.append(make('span', '', value)); if (label) e.append(make('small', '', label));
    e.onmousedown = (event) => { event.preventDefault(); hideOffers(); ask('pick', value, 1); ask('page'); };
    offersPanel.append(e);
  });
  offersPanel.style.minWidth = Math.max(w, 120) + 'px';
  settle(offersPanel, x, y, h);
  if (selected >= 0) offersPanel.children[selected]?.scrollIntoView({ block: 'nearest' });
};
/** La página ya no es la misma, o no se ve: lo que tuviera abierto sobra. */
const dismiss = () => { hideOffers(); if (picking) { picking = null; picker.hidden = true; ask('modal', 0); } };
Object.assign(faroUI, { calendar, color, showOffers, hideOffers, dismiss });
