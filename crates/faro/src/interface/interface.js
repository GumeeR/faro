'use strict';
// Lo que se ve alrededor de las páginas. El programa llama a las funciones de `faroUI`; lo que hay que hacer se le pide con `ask`.
const pedidos = [];
const $ = (id) => document.getElementById(id);
// Los separadores no pueden venir dentro de un dato: hay páginas que ponen texto en la interfaz, y con ellos escribirían órdenes.
const ask = (...what) => pedidos.push(what.map((part) => String(part).replace(/[\x1e\x1f]/g, '')).join('\x1f'));
const make = (tag, className = '', text = '') => { const e = document.createElement(tag); e.className = className; e.textContent = text; return e; };
const CROSS = '<svg viewBox="0 0 16 16"><path d="m3 3 10 10M13 3 3 13"/></svg>';
let active = 0, url = '', host = '', isLoading = false;

// ---------------------------------------------------------------------- pestañas

const tabs = $('tabs');
/** [identificador, título, icono, si carga] de cada una, y cuál está delante. */
const showTabs = (list, current) => {
  active = current;
  const known = new Map([...tabs.children].map((e) => [e.dataset.id, e]));
  list.forEach(([id, title, icon, busy, asleep], i) => {
    let e = known.get(String(id));
    known.delete(String(id));
    if (!e) {
      e = make('div', 'tab'); e.dataset.id = id;
      const shut = make('button'); shut.innerHTML = CROSS;
      e.append(make('i'), make('span'), shut);
    }
    e.className = `tab${id === current ? ' on' : ''}${busy ? ' busy' : ''}${asleep ? ' asleep' : ''}`;
    e.title = asleep ? `${title || 'Pestaña nueva'}\nDormida para no gastar memoria. Se despierta al pulsarla.` : '';
    e.children[1].textContent = title || 'Pestaña nueva';
    if (e.dataset.icon !== icon || !!e.dataset.busy !== busy) {
      e.dataset.icon = icon; busy ? (e.dataset.busy = 1) : delete e.dataset.busy;
      const mark = make(icon && !busy ? 'img' : 'i');
      if (mark.tagName === 'IMG') { mark.onerror = () => mark.replaceWith(make('i')); mark.src = icon; }
      e.children[0].replaceWith(mark);
    }
    if (tabs.children[i] !== e) tabs.insertBefore(e, tabs.children[i] ?? null);
  });
  for (const e of known.values()) e.remove();
  tabs.querySelector('.on')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  measure();
};
const measure = () => ask('strip', $('add').getBoundingClientRect().right);
let held = null;
tabs.addEventListener('mousedown', (event) => {
  const tab = event.target.closest('.tab');
  if (!tab || event.target.closest('button')) return;
  if (event.button === 0) { ask('activate', tab.dataset.id); held = tab; } else if (event.button === 1) ask('close', tab.dataset.id);
});
tabs.addEventListener('click', (event) => { if (event.target.closest('button')) ask('close', event.target.closest('.tab').dataset.id); });
// Al arrastrar una pestaña cambia de sitio con la que tenga debajo.
document.addEventListener('mousemove', (event) => {
  if (!held?.isConnected || !event.buttons) { held = null; return; }
  const over = document.elementFromPoint(event.clientX, 20)?.closest('.tab');
  if (!over || over === held) return;
  const all = [...tabs.children], box = over.getBoundingClientRect(), isAfter = all.indexOf(over) > all.indexOf(held);
  if (isAfter ? event.clientX > box.left + box.width / 2 : event.clientX < box.left + box.width / 2) { isAfter ? over.after(held) : over.before(held); ask('order', ...[...tabs.children].map((e) => e.dataset.id)); }
});
$('add').onclick = () => ask('new');

// ---------------------------------------------------------------------- barra

const address = $('address'), field = $('field'), suggestions = $('suggestions');
const pretty = () => {
  write();
  // Si no hay nada que enseñar, se ve la ayuda.
  field.classList.toggle('full', $('shown').textContent !== '');
};
const write = () => {
  const shown = $('shown'), web = /^https?:\/\/[^/?#]*(.*)$/s.exec(url);
  shown.textContent = '';
  if (url.startsWith('faro:inicio') || url === 'about:blank') return;
  // Solo las páginas de un servidor llevan su nombre delante. De las demás se ve la dirección entera, para que no parezcan una de esas.
  if (!web) { shown.append(make('b', '', decode(url))); return; }
  const name = make('b', '', host.startsWith('www.') ? host.slice(4) : host), whole = [...name.textContent];
  shown.append(name);
  // Si el nombre no cabe se ve el final, que es lo que dice de quién es la página.
  const isTooLong = () => shown.scrollWidth > shown.clientWidth;
  if (isTooLong()) {
    let from = 1, to = whole.length - 1;
    while (from < to) { const half = (from + to) >> 1; name.textContent = '…' + whole.slice(half).join(''); if (isTooLong()) from = half + 1; else to = half; }
    name.textContent = '…' + whole.slice(from).join('');
  }
  if (web[1] !== '/') shown.append(decode(web[1]));
};
/** Lo que no se ve, o cambia el orden de las letras: se deja en su forma `%E2%80%AE`, porque con ello una dirección parecería otra. */
const HIDDEN = /[\0-\x20\x7f-\xa0\xad\u061c\u115f\u1160\u1680\u180e\u2000-\u200f\u2028-\u202f\u205f-\u206f\u3000\u3164\ufeff\uffa0\ufff0-\uffff]|\udb40[\udc00-\udfff]/g;
const decode = (text) => { try { return decodeURI(text).replace(HIDDEN, encodeURIComponent); } catch { return text; } };
const showState = (state) => {
  const isNew = url !== state.url;
  ({ url, isLoading, host } = state);
  $('back').disabled = !state.back; $('forward').disabled = !state.forward;
  $('reload').className = isLoading ? 'busy' : '';
  $('star').className = state.marked ? 'on' : '';
  showShield(state.shield);
  $('lock').style.visibility = /^https?:/.test(url) && !state.isFailed ? '' : 'hidden';
  $('lock').classList.toggle('open', url.startsWith('http:'));
  if (isNew) { $('status').hidden = true; dismiss(); }
  if (document.activeElement !== address) address.value = url.startsWith('faro:inicio') ? '' : url;
  pretty();
  progress();
};
/** Lo que se ha parado en la página, y dónde se puede elegir. Las páginas de Faro no tienen. */
let shield = null;
const showShield = (next = null) => {
  shield = next;
  const button = $('shield'), count = shield?.count ?? 0, isIdle = !!shield && (shield.isTrusted || shield.isOff);
  button.hidden = !shield;
  button.className = isIdle ? 'off' : count ? 'on' : '';
  $('stopped').textContent = isIdle || !count ? '' : count > 99 ? '99+' : count;
  button.title = told(isIdle, count);
  // La dirección acaba donde empieza el primer botón.
  $('shown').style.right = field.clientWidth - (shield ? button : $('star')).offsetLeft + 6 + 'px';
};
const told = (isIdle, count) => {
  if (isIdle) return 'Aquí no se bloquean los anuncios';
  return count === 1 ? 'Se ha parado un anuncio o rastreador' : count ? `Se han parado ${count} anuncios y rastreadores` : 'No se ha parado ningún anuncio';
};
$('shield').onclick = () => {
  const { site, count, isTrusted, isOff } = shield, r = $('shield').getBoundingClientRect(), group = told(isTrusted || isOff, count);
  const list = [{ id: 'all', text: isOff ? 'Volver a bloquear en todas las webs' : 'No bloquear en ninguna web', group }];
  // Si no se bloquea en ninguna, no hay nada que elegir para esta.
  if (site && !isOff) list.unshift({ id: 'site', text: `${isTrusted ? 'Volver a bloquear' : 'No bloquear'} en ${site}`, group });
  openMenu(list, r.right - 240, r.bottom + 4, (id) => ask('shield', id));
};
const progress = () => $('progress').classList.toggle('on', isLoading);
$('back').onclick = () => ask('go', -1);
$('forward').onclick = () => ask('go', 1);
$('reload').onclick = () => ask(isLoading ? 'stop' : 'reload');
$('star').onclick = () => ask('mark');

let chosen = -1, typed = '', offered = [];
const offer = (list) => {
  offered = document.activeElement === address ? list : []; chosen = -1;
  suggestions.textContent = '';
  for (const [to, title] of offered) {
    const row = make('div', 'row'); row.append(make('span', '', title || to), make('small', '', title ? decode(to) : ''));
    row.onmousemove = () => mark(offered.findIndex(([u]) => u === to), false);
    row.onmousedown = (event) => { event.preventDefault(); leave(); ask('open', to); };
    suggestions.append(row);
  }
  suggestions.hidden = !offered.length;
};
const mark = (i, fills = true) => { suggestions.children[chosen]?.classList.remove('on'); chosen = i; suggestions.children[i]?.classList.add('on'); if (fills) address.value = offered[i]?.[0] ?? typed; };
const leave = () => { address.blur(); suggestions.hidden = true; ask('page'); };
address.addEventListener('focus', () => { field.classList.add('on'); setTimeout(() => address.select()); });
address.addEventListener('blur', () => { field.classList.remove('on'); suggestions.hidden = true; address.value = url.startsWith('faro:inicio') ? '' : url; });
address.addEventListener('input', () => { typed = address.value; ask('suggest', typed); });
address.addEventListener('keydown', (event) => {
  if (event.key === 'Enter') { const to = address.value.trim(); if (!to) return; leave(); ask(event.metaKey || event.altKey ? 'opennew' : 'open', to); } else if (event.key === 'Escape') { leave(); } else if (event.key === 'ArrowDown' && offered.length) { event.preventDefault(); mark(chosen + 1 >= offered.length ? -1 : chosen + 1); } else if (event.key === 'ArrowUp' && offered.length) { event.preventDefault(); mark(chosen < 0 ? offered.length - 1 : chosen - 1); }
});

// ---------------------------------------------------------------------- menús y listas

const menu = $('menu');
let entries = [], onPick = null;
/** Cada opción es `null`, una raya, o { id, text, key, off, mark, group }. */
const openMenu = (list, x, y, pick, width = 0, above = y) => {
  menu.textContent = ''; entries = []; onPick = pick;
  let group = null;
  for (const o of list) {
    if (!o) { menu.append(make('hr')); continue; }
    if ((o.group ?? null) !== group) { group = o.group ?? null; if (group) menu.append(make('h6', '', group)); }
    const e = make('div', `item${o.off ? ' off' : ''}${o.mark ? ' mark' : ''}${group ? ' in' : ''}`);
    e.append(make('span', '', o.text || '\xa0')); if (o.key) e.append(make('small', '', o.key));
    e.onmousemove = () => light(o.off ? null : e);
    e.onmouseup = () => { if (!o.off) take(o.id); };
    menu.append(e); entries.push([e, o]);
  }
  menu.style.minWidth = width ? width + 'px' : '';
  menu.hidden = false;
  const w = menu.offsetWidth, h = menu.offsetHeight;
  menu.style.left = Math.max(4, Math.min(x, innerWidth - w - 6)) + 'px';
  menu.style.top = (y + h > innerHeight - 6 ? Math.max(6, Math.min(above, innerHeight - 6) - h) : y) + 'px';
  const first = entries.find(([, o]) => o.mark); if (first) { light(first[0]); first[0].scrollIntoView({ block: 'nearest' }); }
  opened = performance.now();
  ask('modal', 1);
};
let opened = 0;
const light = (e) => { menu.querySelector('.on')?.classList.remove('on'); e?.classList.add('on'); };
// El mismo clic que abre la lista no debe elegir nada.
const take = (id) => { if (performance.now() - opened < 250) return; const pick = onPick; closeMenu(); pick(id); };
const closeMenu = () => { if (menu.hidden) return; menu.hidden = true; onPick = null; ask('modal', 0); };
document.addEventListener('mousedown', (event) => { if (!menu.hidden && !menu.contains(event.target)) { closeMenu(); event.stopPropagation(); event.preventDefault(); } }, true);
document.addEventListener('keydown', (event) => {
  if (menu.hidden) return;
  event.preventDefault(); event.stopPropagation();
  const free = entries.filter(([, o]) => !o.off), i = free.findIndex(([e]) => e.classList.contains('on')), n = free.length;
  if (event.key === 'Escape') closeMenu(); else if (event.key === 'Enter' || event.key === ' ') { if (i >= 0) { opened = 0; take(free[i][1].id); } } else if (n && (event.key === 'ArrowDown' || event.key === 'ArrowUp')) { const e = free[event.key === 'ArrowDown' ? (i + 1) % n : (i - 1 + n) % n][0]; light(e); e.scrollIntoView({ block: 'nearest' }); }
}, true);
$('more').onclick = () => { const r = $('more').getBoundingClientRect(); openMenu([{ id: 'new', text: 'Pestaña nueva', key: '⌘T' }, null, { id: 'history', text: 'Historial', key: '⌘Y' }, { id: 'find', text: 'Buscar en la página…', key: '⌘F' }, { id: 'capture', text: 'Guardar una captura…', key: '⇧⌘S' }, null, { id: 'bigger', text: 'Ampliar', key: '⌘+' }, { id: 'smaller', text: 'Reducir', key: '⌘−' }, { id: 'normal', text: 'Tamaño real', key: '⌘0' }, null, { id: 'source', text: 'Ver el código fuente', key: '⌥⌘U' }, { id: 'tools', text: 'Inspector', key: '⌥⌘I' }, null, { id: 'forget', text: 'Borrar historial y cookies…' }, { id: 'about', text: 'Acerca de Faro' }], r.right - 240, r.bottom + 4, (id) => (id === 'forget' ? forget() : ask(id))); };

// ---------------------------------------------------------------------- buscar, avisos y preguntas

const query = $('query');
const openFind = () => { $('find').hidden = false; query.focus(); query.select(); if (query.value) ask('search', query.value, 0); };
const closeFind = () => { if ($('find').hidden) return; $('find').hidden = true; ask('search', '', 0); ask('page'); };
query.oninput = () => { if (!query.value) $('count').textContent = ''; ask('search', query.value, 0); };
query.onkeydown = (event) => { if (event.key === 'Enter') ask('search', query.value, event.shiftKey ? 1 : 0); else if (event.key === 'Escape') closeFind(); };
$('next').onclick = () => ask('search', query.value, 0); $('previous').onclick = () => ask('search', query.value, 1); $('shut').onclick = closeFind;

let waiting = 0;
const hideNotice = () => { $('notice').hidden = true; };
/** Con una dirección, ofrece abrirla. */
const showNotice = (text, to = '') => {
  $('notice').textContent = text;
  if (to) { const open = make('button', '', 'Abrirla'); open.onclick = () => { hideNotice(); ask('opennew', to); }; $('notice').append(open); }
  $('notice').hidden = false; clearTimeout(waiting); waiting = setTimeout(hideNotice, to ? 8000 : 4000);
};
/** Una web ocupa toda la ventana. El aviso se ve hasta un rato después de que la ventana esté lista, y no lo puede quitar ella. */
const enter = (host) => {
  const [name, rest] = $('owner').children;
  clearTimeout(leaving); closeMenu(); hideNotice();
  name.textContent = host || 'Esta página'; rest.textContent = ' está en pantalla completa · Esc para salir';
  document.body.classList.add('filled'); $('owner').hidden = false;
};
let leaving = 0;
const count = () => { clearTimeout(leaving); leaving = setTimeout(() => { $('owner').hidden = true; }, 3000); };
const unfill = () => { clearTimeout(leaving); $('owner').hidden = true; document.body.classList.remove('filled'); };
const whole = (isWhole) => { document.body.classList.toggle('whole', isWhole); measure(); };
const showStatus = (text) => { $('status').textContent = decode(text); $('status').hidden = !text; };

// Lo que se hace al contestar, si no pregunta una página.
let onAnswer = null;
const openDialog = (what, who, message, value, canSilence = false, own = null) => {
  onAnswer = own; $('hush').hidden = !canSilence; $('who').textContent = who; $('message').textContent = message;
  $('reply').hidden = what !== 'prompt'; $('reply').value = value; $('cancel').hidden = what === 'alert';
  $('veil').hidden = false; (what === 'prompt' ? $('reply') : $('accept')).focus(); ask('modal', 1);
};
const answer = (isYes, silences = false) => {
  if ($('veil').hidden) return;
  $('veil').hidden = true; ask('modal', 0);
  if (onAnswer) { const work = onAnswer; onAnswer = null; if (isYes) work(); ask('unanswered'); } else ask('answer', isYes ? 1 : 0, $('reply').value, ...(silences ? [1] : []));
  ask('page');
};
const forget = () => openDialog('confirm', 'Borrar historial y cookies', 'Se olvidará por dónde has pasado, se cerrarán las sesiones de los sitios y se borrará lo que han guardado. Los marcadores se quedan. No se puede deshacer.', '', false, () => ask('forget'));
/** Se ve otra pestaña: todo lo que hubiera por encima era de la de antes. Nadie ha contestado, y si vuelve se le pregunta otra vez. */
const clear = () => { dismiss(); hideNotice(); closeMenu(); if (!$('veil').hidden) { $('veil').hidden = true; onAnswer = null; ask('modal', 0); } };
$('dialog').onsubmit = (event) => { event.preventDefault(); answer(true); };
$('cancel').onclick = () => answer(false); $('hush').onclick = () => answer(false, true);
$('dialog').onkeydown = (event) => { if (event.key === 'Escape') answer(false); };

// ---------------------------------------------------------------------- inspector

const log = $('log'), code = $('code'), past = [];
let back = 0;
const showTools = (isOpen) => { $('tools').hidden = !isOpen; if (isOpen) code.focus(); };
const line = (level, text) => { const list = $('console'), isLow = list.scrollTop + list.clientHeight > list.scrollHeight - 30; log.append(make('div', level, text)); while (log.childElementCount > 500) log.firstElementChild.remove(); if (isLow) list.scrollTop = list.scrollHeight; };
const clearLog = () => { log.textContent = ''; };
const showTree = (list) => {
  const tree = $('tree'); tree.textContent = '';
  for (const [depth, type, name, more = '', size = ''] of list) {
    const row = make('div'), text = make('span'); row.style.paddingLeft = 12 + depth * 14 + 'px';
    if (type === 'e') { text.append('<', make('b', '', name), more ? make('em', '', ' ' + more) : '', '>'); row.append(text, make('small', '', size)); } else { text.append(type === 'c' ? make('em', '', `<!-- ${name} -->`) : name); row.append(text); }
    tree.append(row);
  }
};
code.onkeydown = (event) => {
  if (event.key === 'Enter' && code.value.trim()) { line('in', '› ' + code.value); past.push(code.value); back = past.length; ask('evaluate', code.value); code.value = ''; } else if (event.key === 'ArrowUp' && back > 0) { event.preventDefault(); code.value = past[--back]; } else if (event.key === 'ArrowDown' && back < past.length) { event.preventDefault(); code.value = past[++back] ?? ''; }
};
document.querySelector('#tools nav').onclick = (event) => {
  const tool = event.target.dataset.tool; if (!tool) return;
  for (const b of document.querySelectorAll('#tools [data-tool]')) { b.classList.toggle('on', b.dataset.tool === tool); $(b.dataset.tool).hidden = b.dataset.tool !== tool; }
  if (tool === 'tree') ask('inspect');
};
$('clear').onclick = clearLog; $('hide').onclick = () => ask('tools');

// ---------------------------------------------------------------------- lo que llama el programa

const faroUI = {
  showTabs, showState, offer, clear, openMenu, openFind, showNotice, showStatus, fill: enter, settle: count, unfill, whole, openDialog, showTools, line, clearLog, showTree,
  focusAddress() { address.focus(); address.select(); },
  leave() { document.activeElement?.blur(); },
  found(i, n) { $('count').textContent = query.value ? (n ? `${i} de ${n}` : 'Nada') : ''; },
  dark(isDark) { document.documentElement.className = isDark ? 'dark' : ''; },
  /** La lista de un campo de la página. */
  options(list, x, y, w, h) { openMenu(list, x, y + h + 2, (i) => ask('choose', i), w, y - 2); },
  context(list, x, y) { openMenu(list, x, y, (id) => ask(...id.split('\x1f'))); },
};
addEventListener('resize', () => { measure(); pretty(); });
ask('ready');
