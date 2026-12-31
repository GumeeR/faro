// Las listas de idiomas y `Intl.Locale`.
const intentar = (f) => { try { const r = f(); return typeof r === 'object' && r !== null && !(r instanceof Intl.Locale) ? JSON.stringify(r) : String(r); } catch (e) { return String(e); } };
const ver = (...fs) => fs.forEach((f) => console.log(String(f).slice(6), '→', intentar(f)));
const L = Intl.Locale;
ver(
  () => Intl.getCanonicalLocales(), () => Intl.getCanonicalLocales('ES-co'), () => Intl.getCanonicalLocales(['es', 'ES', 'en-us', 'iw']),
  () => Intl.getCanonicalLocales(['es-u-nu-latn-ca-gregory']), () => Intl.getCanonicalLocales(new L('de-u-kn')), () => Intl.getCanonicalLocales([new L('de'), 'fr', new String('it')]),
  () => Intl.getCanonicalLocales(null), () => Intl.getCanonicalLocales(5), () => Intl.getCanonicalLocales([5]), () => Intl.getCanonicalLocales(['es', undefined]), () => Intl.getCanonicalLocales([, 'es']),
  () => Intl.getCanonicalLocales(''), () => Intl.getCanonicalLocales('es_CO'), () => Intl.getCanonicalLocales({ length: 2, 1: 'pt-br' }), () => Intl.getCanonicalLocales([Symbol()]), () => Intl.getCanonicalLocales(true),
  () => Intl.getCanonicalLocales({ length: 1, 0: { toString: () => 'fr' } }), () => Intl.getCanonicalLocales([{}]), () => Intl.getCanonicalLocales([null]),
  () => Intl.NumberFormat.supportedLocalesOf(['es-CO', 'de-u-co-phonebk', 'xx', 'zz-Latn']), () => Intl.Segmenter.supportedLocalesOf('en-GB', { localeMatcher: 'lookup' }), () => Intl.PluralRules.supportedLocalesOf(),
  () => Intl.supportedValuesOf('nada'), () => Intl.supportedValuesOf(), () => Intl.supportedValuesOf('unit').length, () => Intl.supportedValuesOf('currency').length, () => Intl.supportedValuesOf('numberingSystem').length, () => Intl.supportedValuesOf('unit').join(),
);
ver(
  () => new L(), () => new L(''), () => new L(5), () => new L(null), () => new L('x_y'), () => new L('es', null), () => new L('', null), () => new L('es', 'hola'), () => new L({ toString: () => 'pt-br' }), () => new L(['en']), () => new L({}),
  () => new L('es', { language: 'en' }), () => new L('es-ES', { region: 'co', script: 'LATN' }), () => new L('es', { region: '419' }), () => new L('iw'), () => new L('es', { language: 'iw' }), () => new L('es-ES-u-ca-buddhist', { calendar: 'islamicc' }),
  () => new L('es', { calendar: 'gregory', collation: 'phonebk', hourCycle: 'h11', caseFirst: 'upper', numeric: true, numberingSystem: 'arab', firstDayOfWeek: 'wed' }),
  () => new L('es', { numeric: false }), () => new L('es', { numeric: 'x', caseFirst: 'false' }), () => new L('es', { firstDayOfWeek: 7 }), () => new L('es', { firstDayOfWeek: 0 }), () => new L('es', { firstDayOfWeek: 8 }), () => new L('es', { firstDayOfWeek: 'MON' }), () => new L('es', { firstDayOfWeek: true }), () => new L('es', { firstDayOfWeek: 'abcd-efgh' }),
  () => new L('es', { calendar: '' }), () => new L('es', { calendar: 'ab' }), () => new L('es', { language: 'root' }), () => new L('es', { language: 'es-CO' }), () => new L('es-t-en-x-hola', { region: 'MX' }), () => new L(new L('es-CO'), { numeric: true }), () => new L('sl-rozaj-u-kn', { script: 'Latn' }), () => new L('und', { region: 'CO' }),
);
const etiquetas = ['es', 'es-CO', 'zh-Hant-TW-u-co-stroke-nu-hanidec', 'es-u-ca', 'es-u-kf', 'es-u-kf-lower', 'es-u-kn', 'es-u-kn-false', 'es-u-kn-true', 'es-u-fw-tue', 'es-u-fw', 'es-u-hc-h23', 'es-u-nu', 'es-u-co', 'es-valencia-u-attr-ca-gregory', 'de-DE-u-co-phonebk-x-yo'];
for (const texto of etiquetas) {
  const l = new L(texto);
  console.log(texto, String(l), ['language', 'script', 'region', 'baseName', 'calendar', 'caseFirst', 'collation', 'firstDayOfWeek', 'hourCycle', 'numeric', 'numberingSystem'].map((c) => `${c}=${JSON.stringify(l[c])}`).join(' '));
}
for (const texto of ['es', 'es-CO', 'es-US', 'en', 'en-GB', 'en-AU', 'fr-CA', 'ar-EG', 'he', 'ja', 'fa-IR', 'hi-IN', 'zh-TW', 'th', 'pt-BR', 'de-CH', 'ur', 'az-Arab', 'es-419', 'es-ZZ', 'es-u-ca-buddhist-co-emoji-hc-h11-nu-thai-fw-fri', 'es-u-ca-nu-hc-co', 'en-US-u-rg-gbzzzz', 'en-u-rg-419zzzz', 'en-u-sd-gbeng', 'en-GB-u-sd-usca', 'es-u-rg-xxzzzz', 'und', 'sr-RS', 'pa-PK']) {
  const l = new L(texto);
  console.log(texto, String(l.maximize()), String(l.minimize()), JSON.stringify([l.getCalendars(), l.getCollations(), l.getHourCycles(), l.getNumberingSystems(), l.getTextInfo(), l.getWeekInfo()]));
  console.log(JSON.stringify(l.getTimeZones()?.slice(0, 4)), l.getTimeZones()?.length);
}
console.log(new L('es').maximize() instanceof L, new L('es').getCalendars() === new L('es').getCalendars());
// La etiqueta de un Locale vale aunque se cambie su texto.
const trucado = new L('de');
trucado.toString = () => 'fr';
console.log(new Intl.NumberFormat(trucado).resolvedOptions().locale, new Intl.NumberFormat([trucado]).resolvedOptions().locale, (1234.5).toLocaleString(trucado));
ver(() => L.prototype.language, () => L.prototype.toString(), () => L.prototype.getWeekInfo.call({}), () => L.prototype.maximize.call('es'));
