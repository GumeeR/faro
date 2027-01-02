// En lugar de `adsbygoogle.js` (AdSense). Cada hueco que se pide se queda marcado como los que Google deja sin anuncio, y los juegos que esperan uno
// siguen adelante.
(() => {
  'use strict';
  const waiting = self.adsbygoogle;
  if (waiting?.loaded) return;
  const call = (work, ...args) => { if (typeof work === 'function') setTimeout(() => work(...args), 0); };
  const fill = (box) => { box?.setAttribute('data-adsbygoogle-status', 'done'); box?.setAttribute('data-ad-status', 'unfilled'); };
  const push = (order) => {
    if (typeof order === 'function') { call(order); return; }
    if (!order || typeof order !== 'object') return;
    // Los anuncios entre partidas: `adConfig` y `adBreak`.
    if (typeof order.onReady === 'function') call(order.onReady);
    if (order.type) {
      const breakFormat = ['reward', 'preroll'].includes(order.type) ? order.type : 'interstitial';
      call(order.adBreakDone, { breakType: order.type, breakName: order.name, breakFormat, breakStatus: 'noAdPreloaded' });
      return;
    }
    // Los de página entera no tienen hueco, y los ajustes sueltos tampoco.
    if (order.enable_page_level_ads || order.onReady || order.preloadAdBreaks || order.sound) return;
    fill(order.element ?? document.querySelector('ins.adsbygoogle:not([data-adsbygoogle-status])'));
  };
  self.adsbygoogle = { loaded: true, push };
  if (Array.isArray(waiting)) waiting.forEach(push);
})();
