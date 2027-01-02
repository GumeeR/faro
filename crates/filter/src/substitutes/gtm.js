// En lugar de `gtm.js` y `gtag/js` (Google Tag Manager). No apunta nada, pero contesta a quien espera: hay enlaces que no se van, y webs que no se
// enseñan, hasta que esto avisa.
(() => {
  'use strict';
  const source = (() => { try { return new URL(document.currentScript.src).searchParams; } catch { return new URLSearchParams(); } })();
  const name = source.get('l') || 'dataLayer', id = source.get('id') || 'GTM', layer = (self[name] ??= []);
  const later = (work, ...args) => setTimeout(() => work(...args), 0);

  /** Atiende lo que se mete en la capa, y recuerda lo último de cada cosa para las funciones que lo preguntan. */
  const attend = () => {
    const data = {};
    const model = {
      get: (key) => String(key).split('.').reduce((value, part) => value?.[part], data),
      set(key, value) { data[key] = value; },
      reset() { for (const key of Object.keys(data)) delete data[key]; },
    };
    const handle = (item) => {
      if (typeof item === 'function') { try { item.call(model); } catch (error) { console.error(error); } return; }
      if (!item || typeof item !== 'object' || Array.isArray(item)) return;
      // `gtag('event', …)` mete sus propios argumentos.
      if (Object.prototype.toString.call(item) === '[object Arguments]') {
        const [order, , more, answer] = item;
        // Sin nadie que mida no hay identificador, pero quien lo pide espera un texto.
        if (order === 'get' && typeof answer === 'function') later(answer, '');
        else if ((order === 'event' || order === 'config') && typeof more?.event_callback === 'function') later(more.event_callback, id);
        return;
      }
      Object.assign(data, item);
      if (typeof item.eventCallback === 'function') later(item.eventCallback, id);
    };
    const waiting = [...layer], push = layer.push;
    layer.push = function (...items) { const length = push.apply(this, items); items.forEach(handle); return length; };
    waiting.forEach(handle);
    return model;
  };

  // Una web puede cargarlo varias veces con varios identificadores, y se contesta una sola vez. Lo que ya se atiende se apunta donde no se ve al recorrerlo.
  const manager = (self.google_tag_manager ??= {}), models = (manager[Symbol.for('suplente')] ??= new Map());
  if (!models.has(layer)) models.set(layer, attend());
  manager[id] ??= { dataLayer: models.get(layer) };
  try { layer.hide?.end?.(); } catch (error) { console.error(error); }
})();
