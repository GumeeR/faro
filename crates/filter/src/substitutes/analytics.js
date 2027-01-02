// En lugar de `analytics.js` (Universal Analytics). No manda nada, pero dice que ya lo ha mandado: hay enlaces que esperan a eso para irse.
(() => {
  'use strict';
  const name = self.GoogleAnalyticsObject || 'ga', before = self[name], trackers = new Map();
  const later = (work) => { if (typeof work === 'function') setTimeout(work, 0); };
  const isFields = (value) => value !== null && typeof value === 'object';

  class Tracker {
    #fields;
    // Sin nadie que mida no hay identificador, pero quien lo pide espera un texto.
    constructor(fields) { this.#fields = { clientId: '', ...fields }; }
    get(field) { return this.#fields[field]; }
    set(field, value) { if (isFields(field)) Object.assign(this.#fields, field); else this.#fields[field] = value; }
    send(...what) { later(what.findLast((part) => isFields(part) && part.hitCallback)?.hitCallback ?? this.#fields.hitCallback); }
  }
  const create = (...what) => {
    const places = ['trackingId', 'cookieDomain', 'name'], fields = {};
    for (const part of what) if (isFields(part)) Object.assign(fields, part); else if (places.length) fields[places.shift()] = part;
    fields.name ??= 't0';
    if (!trackers.has(fields.name)) trackers.set(fields.name, new Tracker(fields));
    return trackers.get(fields.name);
  };
  const ga = (order, ...what) => {
    if (typeof order === 'function') { try { order(trackers.get('t0')); } catch (error) { console.error(error); } return; }
    // «nombre.orden» es para uno en concreto.
    const text = String(order), dot = text.indexOf('.'), who = dot < 0 ? 't0' : text.slice(0, dot), verb = text.slice(dot + 1);
    if (verb === 'create') create(...what);
    else if (verb === 'remove') trackers.delete(who);
    else if (verb === 'set') trackers.get(who)?.set(...what);
    // Aunque no se haya creado, quien espera tiene que enterarse.
    else if (verb === 'send') (trackers.get(who) ?? new Tracker({})).send(...what);
  };
  Object.assign(ga, {
    create, getAll: () => [...trackers.values()], getByName: (who) => trackers.get(who), remove: (who) => { trackers.delete(who); },
    loaded: true, l: before?.l, q: [],
  });
  self[name] = ga;
  for (const order of before?.q ?? []) ga(...order);
  // El guion que esconde la página hasta que esto llega.
  try { self.dataLayer?.hide?.end?.(); } catch (error) { console.error(error); }
})();
