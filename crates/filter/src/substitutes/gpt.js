// En lugar de `gpt.js` (Google Publisher Tag). Lleva la cuenta de los huecos como el de verdad y, de cada uno que se pide, dice que no hay anuncio.
(() => {
  'use strict';
  const googletag = (self.googletag ??= {}), SERVICE = 'publisher_ads';
  const later = (work) => setTimeout(work, 0);
  // Lo que falle en la página es cosa suya, y no puede llevarse por delante lo que venga detrás.
  const attempt = (work, ...args) => { try { work(...args); } catch (error) { console.error(error); } };
  const list = (value) => (Array.isArray(value) ? value : [value]).map(String);

  /** Lo que se puede poner y quitar en un hueco o en todos: para quién es el anuncio, qué no se quiere y los ajustes sueltos. */
  class Settings {
    #targeting = new Map(); #attributes = new Map(); #exclusions = []; #config = {};
    setTargeting(key, value) { this.#targeting.set(String(key), list(value)); return this; }
    updateTargetingFromMap(map) { for (const key of Object.keys(map ?? {})) this.setTargeting(key, map[key]); return this; }
    getTargeting(key) { return [...(this.#targeting.get(String(key)) ?? [])]; }
    getTargetingKeys() { return [...this.#targeting.keys()]; }
    getTargetingMap() { return Object.fromEntries(this.#targeting); }
    clearTargeting(key) { if (key === undefined) this.#targeting.clear(); else this.#targeting.delete(String(key)); return this; }
    set(key, value) { this.#attributes.set(String(key), value); return this; }
    get(key) { return this.#attributes.get(String(key)) ?? null; }
    getAttributeKeys() { return [...this.#attributes.keys()]; }
    setCategoryExclusion(name) { this.#exclusions.push(String(name)); return this; }
    getCategoryExclusions() { return [...this.#exclusions]; }
    clearCategoryExclusions() { this.#exclusions = []; return this; }
    setConfig(config) { Object.assign(this.#config, config); if (config?.targeting) this.updateTargetingFromMap(config.targeting); }
    getConfig(keys) { return Object.fromEntries([keys].flat().filter((key) => key in this.#config).map((key) => [key, this.#config[key]])); }
    setForceSafeFrame() { return this; }
    setSafeFrameConfig() { return this; }
  }

  class Size {
    #width; #height;
    constructor([width, height]) { this.#width = width; this.#height = height; }
    getWidth() { return this.#width; }
    getHeight() { return this.#height; }
  }

  let count = 0;
  class Slot extends Settings {
    #path; #sizes; #id; #isOutOfPage; #services = []; #url = ''; collapses = null; isShown = false;
    constructor(path, sizes, id, isOutOfPage) { super(); [this.#path, this.#sizes, this.#id, this.#isOutOfPage] = [String(path), sizes, id, isOutOfPage]; }
    addService(service) { if (!this.#services.includes(service)) this.#services.push(service); return this; }
    getServices() { return [...this.#services]; }
    getAdUnitPath() { return this.#path; }
    getSlotElementId() { return this.#id; }
    getSlotId() {
      const name = `${this.#path}_0`;
      return { getId: () => name, getName: () => this.#path, getAdUnitPath: () => this.#path, getDomId: () => this.#id, toString: () => name };
    }
    // Un tamaño es [ancho, alto] o una palabra, y puede venir uno solo o una lista de ellos.
    getSizes() {
      const all = this.#sizes, isOne = typeof all === 'string' || typeof all?.[0] === 'number';
      return (isOne ? [all] : all ?? []).map((size) => (Array.isArray(size) ? new Size(size) : size));
    }
    getOutOfPage() { return this.#isOutOfPage; }
    getResponseInformation() { return null; }
    getHtml() { return ''; }
    getContentUrl() { return ''; }
    getClickUrl() { return this.#url; }
    setClickUrl(url) { this.#url = String(url); return this; }
    setCollapseEmptyDiv(collapses) { this.collapses = !!collapses; return this; }
    defineSizeMapping() { return this; }
  }

  const slots = [], waiting = new Set();
  let isEnabled = false, isHeld = false, collapses = false;
  const find = (what) => slots.find((slot) => slot === what || slot.getSlotElementId() === (what?.id ?? what));

  class Service {
    #listeners = new Map(); #name;
    constructor(name) { this.#name = name; }
    getName() { return this.#name; }
    getSlots() { return slots.filter((slot) => slot.getServices().includes(this)); }
    addEventListener(type, listener) { const all = this.#listeners.get(type) ?? []; if (!all.includes(listener)) this.#listeners.set(type, [...all, listener]); return this; }
    removeEventListener(type, listener) { const all = this.#listeners.get(type) ?? []; this.#listeners.set(type, all.filter((other) => other !== listener)); return all.includes(listener); }
    tell(type, slot, more = {}) { for (const listener of this.#listeners.get(type) ?? []) attempt(listener, { serviceName: this.#name, slot, ...more }); }
  }

  const NOTHING = {
    isEmpty: true, size: null, advertiserId: null, campaignId: null, creativeId: null, creativeTemplateId: null, lineItemId: null, sourceAgnosticCreativeId: null,
    sourceAgnosticLineItemId: null, companyIds: null, labelIds: null, yieldGroupIds: null, isBackfill: false, slotContentChanged: false,
  };
  const request = (slot) => later(() => {
    if (!slots.includes(slot)) return;
    pubads.tell('slotRequested', slot);
    later(() => {
      if (!slots.includes(slot)) return;
      pubads.tell('slotResponseReceived', slot);
      const box = document.getElementById(slot.getSlotElementId());
      if (box && (slot.collapses ?? collapses)) box.style.display = 'none';
      pubads.tell('slotRenderEnded', slot, NOTHING);
    });
  });

  // Ajustes que sin anuncios no cambian nada.
  const mixed = (Base, names) => { for (const name of names) Base.prototype[name] = function () { return this; }; return Base; };
  class PubAds extends Settings {
    #service = new Service(SERVICE);
    getName() { return SERVICE; }
    getSlots() { return slots.filter((slot) => slot.getServices().includes(this)); }
    addEventListener(type, listener) { this.#service.addEventListener(type, listener); return this; }
    removeEventListener(type, listener) { return this.#service.removeEventListener(type, listener); }
    tell(...what) { this.#service.tell(...what); }
    refresh(which) { if (isEnabled) for (const slot of which ? [which].flat().map(find) : [...slots]) if (slot) request(slot); }
    clear() { return isEnabled; }
    disableInitialLoad() { isHeld = true; }
    isInitialLoadDisabled() { return isHeld; }
    enableSingleRequest() { return !isEnabled; }
    enableAsyncRendering() { return true; }
    enableSyncRendering() { return false; }
    enableLazyLoad() {}
    enableVideoAds() {}
    isSRA() { return true; }
    collapseEmptyDivs() { const isNew = !isEnabled; if (isNew) collapses = true; return isNew; }
    updateCorrelator() { return this; }
    setVideoContent() {}
    definePassback(path, size) { return Object.assign(new Slot(path, size, '', false), { display() {} }); }
    defineOutOfPagePassback(path) { return this.definePassback(path, []); }
    display(path, size, box) { const slot = googletag.defineSlot(path, size, box?.id ?? box); slot?.addService(this); googletag.enableServices(); googletag.display(slot); }
  }
  mixed(PubAds, [
    'setCentering', 'setCookieOptions', 'setLocation', 'setPrivacySettings', 'setPublisherProvidedId', 'setRequestNonPersonalizedAds', 'setTagForChildDirectedTreatment',
    'clearTagForChildDirectedTreatment', 'setTagForUnderAgeOfConsent', 'clearTagForUnderAgeOfConsent',
  ]);
  const pubads = new PubAds(), companions = mixed(class extends Service { enableSyncLoading() {} }, ['setRefreshUnfilledSlots']), contents = class extends Service { setContent() {} };
  const companionAds = new companions('companion_ads'), content = new contents('content');

  const define = (path, sizes, id, isOutOfPage) => {
    id ??= `gpt_unit_${path}_${count++}`;
    if (slots.some((slot) => slot.getSlotElementId() === id)) { console.warn(`googletag: ya hay un hueco para «${id}»`); return null; }
    const slot = new Slot(path, sizes, id, isOutOfPage);
    slots.push(slot);
    return slot;
  };
  class CommandArray {
    push(...all) { for (const work of all) if (typeof work === 'function') attempt(work.bind(googletag)); return all.length; }
  }
  // El objeto es de la página, y a veces lo envuelve para enterarse de lo que se le pone: si no se deja poner algo, lo demás sigue.
  const put = (name, value) => Reflect.set(googletag, name, value);
  const settings = new Settings(), pending = googletag.cmd, commands = new CommandArray();
  const all = {
    apiReady: true, cmd: commands, secureSignals: { push() {}, clearAllCache() {} },
    enums: {
      OutOfPageFormat: { TOP_ANCHOR: 2, BOTTOM_ANCHOR: 3, REWARDED: 4, INTERSTITIAL: 5, GAME_MANUAL_INTERSTITIAL: 7, LEFT_SIDE_RAIL: 8, RIGHT_SIDE_RAIL: 9 },
      TrafficSource: { ORGANIC: 1, PURCHASED: 2 },
    },
    getVersion: () => '', pubads: () => pubads, companionAds: () => companionAds, content: () => content,
    defineSlot: (path, sizes, id) => define(path, sizes, id, false),
    // Con un número pide uno que se pone solo en la página, sin recipiente.
    defineOutOfPageSlot: (path, where) => define(path, [], typeof where === 'string' ? where : undefined, true),
    enableServices() { if (isEnabled) return; isEnabled = true; put('pubadsReady', true); for (const slot of waiting) request(slot); waiting.clear(); },
    display(what) {
      const slot = find(what);
      if (!slot || slot.isShown) return;
      slot.isShown = true;
      if (isHeld) return;
      if (isEnabled) request(slot); else waiting.add(slot);
    },
    destroySlots(which) { const gone = which ? [which].flat() : [...slots]; for (const slot of gone) if (slots.includes(slot)) slots.splice(slots.indexOf(slot), 1); return true; },
    sizeMapping() { const all = []; return { addSize(viewport, size) { all.push([viewport, size]); return this; }, build: () => (all.length ? all : null) }; },
    setConfig: (config) => settings.setConfig(config), getConfig: (keys) => settings.getConfig(keys),
    disablePublisherConsole() {}, openConsole() {}, setAdIframeTitle() {},
  };
  for (const name in all) put(name, all[name]);
  if (Array.isArray(pending)) commands.push(...pending);
})();
