//! Los suplentes, ejecutados de verdad en una página de mentira: lo que pidió la web antes de que llegaran, lo que pide después y lo que se le contesta.

use faro_filter::Blocker;
use faro_http::{Destination, Gate, Initiator, Request, Verdict};
use faro_js::{Context, Value};
use faro_url::Url;

/// Lo poco que usan de un navegador. `pasa()` deja correr el tiempo, y `dice` apunta lo que va pasando.
const PAGE: &str = r#"
    var self = globalThis, window = globalThis, log = [], tasks = [], boxes = {};
    var dice = (...what) => { log.push(what.map((x) => typeof x === 'string' ? x : JSON.stringify(x) ?? String(x)).join(' ')); };
    var setTimeout = (work) => { tasks.push(work); };
    var pasa = () => { while (tasks.length) tasks.shift()(); };
    var console = { error: (e) => dice('error: ' + e.message), warn: () => dice('aviso') };
    var URLSearchParams = class { constructor(all = {}) { this.all = all; } get(name) { return this.all[name] ?? null; } };
    var URL = class { constructor(text) { this.searchParams = new URLSearchParams(Object.fromEntries(text.split('?')[1].split('&').map((p) => p.split('=')))); } };
    var make = (id) => boxes[id] = { id, style: {}, marks: {}, setAttribute(name, value) { this.marks[name] = value; } };
    var document = {
        currentScript: { src: 'https://x/y?id=GTM-1' }, getElementById: (id) => boxes[id] ?? null,
        querySelector: () => Object.values(boxes).find((box) => !('data-adsbygoogle-status' in box.marks)) ?? null,
    };
"#;

fn script(address: &str) -> &'static str {
    let page = Initiator::page(&Url::parse("https://web.es/").unwrap());
    match Blocker::new().judge(&Request::subresource(Url::parse(address).unwrap(), Destination::Script, &page)) {
        Verdict::Answer(script) => script,
        other => panic!("{address}: {other:?}"),
    }
}

/// Ejecuta lo de antes, el suplente y lo de después, y devuelve lo que se ha dicho.
fn play(address: &str, before: &str, after: &str) -> Vec<String> {
    let mut ctx = Context::new();
    let mut run =
        |code: &str| -> Value { ctx.eval(code).unwrap_or_else(|error| panic!("{}\n{code}", ctx.describe(&error))) };
    for code in [PAGE, before, script(address), after] {
        run(code);
    }
    let said = run("pasa(); log.join('\\n')");
    let text = said.to_std_string(&mut ctx).unwrap();
    text.lines().map(str::to_owned).collect()
}

const GPT: &str = "https://securepubads.g.doubleclick.net/tag/js/gpt.js";
const GTM: &str = "https://www.googletagmanager.com/gtm.js?id=GTM-1";
const ANALYTICS: &str = "https://www.google-analytics.com/analytics.js";
const ADSENSE: &str = "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js";
const APSTAG: &str = "https://c.amazon-adsystem.com/aax2/apstag.js";

#[test]
fn gpt_dice_que_cada_hueco_esta_vacio() {
    let before = "
        make('uno'); make('dos');
        var googletag = { cmd: [], mio: 1 };
        googletag.cmd.push(() => {
            const ads = googletag.pubads();
            for (const type of ['slotRequested', 'slotResponseReceived', 'slotRenderEnded'])
                ads.addEventListener(type, (e) => dice(type, e.slot.getSlotElementId(), e.isEmpty, e.serviceName));
            ads.addEventListener('slotRenderEnded', () => { throw new Error('de la web'); });
            googletag.defineSlot('/1/a', [[300, 250], 'fluid'], 'uno').setTargeting('k', 'v').addService(ads);
            googletag.defineSlot('/1/b', [728, 90], 'dos').addService(ads);
            googletag.display('uno');
            dice('antes de activarlo');
            googletag.enableServices();
        }, () => { throw new Error('otro'); }, () => dice('sigue'));";
    let after = "pasa(); googletag.cmd.push(() => googletag.display('dos')); googletag.display('dos');
        dice(googletag.mio, googletag.apiReady, googletag.pubadsReady);";
    let said = play(GPT, before, after);
    let expected = [
        "antes de activarlo",
        "error: otro",
        "sigue",
        r#"slotRequested uno undefined publisher_ads"#,
        "slotResponseReceived uno undefined publisher_ads",
        "slotRenderEnded uno true publisher_ads",
        "error: de la web",
        "1 true true",
        "slotRequested dos undefined publisher_ads",
        "slotResponseReceived dos undefined publisher_ads",
        "slotRenderEnded dos true publisher_ads",
        "error: de la web",
    ];
    assert_eq!(said, expected);
}

#[test]
fn gpt_en_un_objeto_que_la_pagina_envuelve() {
    // Lo que devuelve la trampa es lo que se pone, así que con algo falso parece que dice que no. Así lo hace la portada de Marca.
    let before = "
        var puesto = [], sitio = { cmd: [() => dice('lo de antes', googletag.pubadsReady)] };
        var googletag = new Proxy(sitio, { set(all, name, value) { puesto.push(name); return all[name] = value; } });";
    let after = "pasa(); googletag.enableServices(); googletag.cmd.push(() => dice('lo de después'));
        dice(googletag.apiReady, googletag.pubadsReady, puesto.includes('defineSlot'));";
    assert_eq!(play(GPT, before, after), ["lo de antes undefined", "lo de después", "true true true"]);
    // Ni uno en el que no se puede poner nada se lleva por delante lo que esperaba.
    let before = "var googletag = Object.freeze({ cmd: [() => dice('lo de antes')] });";
    assert_eq!(play(GPT, before, "dice(Object.keys(googletag))"), ["lo de antes", r#"["cmd"]"#]);
}

#[test]
fn gpt_con_la_carga_en_manos_de_la_pagina() {
    let before = "
        make('a'); make('b'); make('c');
        var googletag = { cmd: [() => {
            const ads = googletag.pubads();
            ads.addEventListener('slotRenderEnded', (e) => dice('fin', e.slot.getSlotElementId()));
            ads.disableInitialLoad(); ads.collapseEmptyDivs(); ads.enableSingleRequest();
            for (const id of ['a', 'b', 'c']) googletag.defineSlot('/1/' + id, [1, 1], id).addService(ads);
            googletag.enableServices();
            for (const id of ['a', 'b', 'c']) googletag.display(id);
        }] };";
    let after = "pasa(); dice('nada aún');
        const [a, b, c] = googletag.pubads().getSlots();
        b.setCollapseEmptyDiv(false);
        googletag.pubads().refresh([a, b]); pasa();
        dice(boxes.a.style, boxes.b.style, boxes.c.style);
        googletag.pubads().refresh(); googletag.destroySlots([c]); pasa();
        dice(googletag.pubads().getSlots().length, googletag.defineSlot('/1/a', [1, 1], 'a'));
        googletag.destroySlots(); dice(googletag.pubads().getSlots().length, googletag.defineSlot('/1/a', [1, 1], 'a') !== null);";
    let expected =
        ["nada aún", "fin a", "fin b", r#"{"display":"none"} {} {}"#, "fin a", "fin b", "aviso", "2 null", "0 true"];
    assert_eq!(play(GPT, before, after), expected);
}

#[test]
fn gpt_recuerda_lo_que_se_le_dice_de_un_hueco() {
    let after = "
        const slot = googletag.defineSlot('/1/a', [[300, 250], [1, 2], 'fluid'], 'a');
        dice(slot.getSizes().map((s) => typeof s === 'string' ? s : s.getWidth() + 'x' + s.getHeight()));
        dice(googletag.defineSlot('/1/b', [5, 6], 'b').getSizes()[0].getHeight(), googletag.defineOutOfPageSlot('/1/c', 5).getOutOfPage());
        slot.setTargeting('a', 1).setTargeting('b', ['x', 'y']).updateTargetingFromMap({ c: 'z' });
        dice(slot.getTargeting('a'), slot.getTargeting('b'), slot.getTargeting('no'), slot.getTargetingKeys(), slot.clearTargeting('a').getTargetingKeys());
        dice(slot.getAdUnitPath(), slot.getSlotId().getDomId(), slot.getResponseInformation(), slot.set('k', 'v').get('k'), slot.get('no'));
        dice(googletag.sizeMapping().addSize([1, 1], []).build(), googletag.sizeMapping().build());
        googletag.setConfig({ singleRequest: true }); dice(googletag.getConfig(['singleRequest', 'otra']));
        googletag.companionAds().setRefreshUnfilledSlots(true); googletag.content().setContent(slot, '');
        googletag.pubads().setPrivacySettings({}).setCentering(true).set('page_url', 'x').setTargeting('p', 'q');
        googletag.pubads().definePassback('/1/p', [1, 1]).setTargeting('a', 'b').display();
        googletag.secureSignals.push({ id: 'x', collectorFunction: () => dice('no se pide') });";
    let expected = [
        r#"["300x250","1x2","fluid"]"#,
        "6 true",
        r#"["1"] ["x","y"] [] ["a","b","c"] ["b","c"]"#,
        "/1/a a null v null",
        "[[[1,1],[]]] null",
        r#"{"singleRequest":true}"#,
    ];
    assert_eq!(play(GPT, "", after), expected);
}

#[test]
fn gtm_contesta_a_quien_espera_y_destapa_la_pagina() {
    let before = "
        var dataLayer = [{ 'gtm.start': 1 }, { event: 'antes', eventCallback: (id) => dice('antes', id) }];
        dataLayer.hide = { end: () => dice('destapada') };
        function gtag() { dataLayer.push(arguments); }
        gtag('event', 'compra', { event_callback: (id) => dice('compra', id) });
        gtag('get', 'G-1', 'client_id', (id) => dice('identificador', id, typeof id));";
    let after = "pasa();
        dice(dataLayer.push({ event: 'clic', usuario: { id: 7 }, eventCallback: () => dice('clic') }), dataLayer.length);
        dataLayer.push(function () { dice('función', this.get('usuario.id'), this.get('no.existe')); });
        gtag('config', 'G-1', { event_callback: () => dice('config') });
        dataLayer.push(['js'], null, 5); pasa();
        dice(Object.keys(google_tag_manager), google_tag_manager['GTM-1'].dataLayer.get('event'), Object.hasOwn(Array.prototype.push, 'x'));";
    let expected = [
        "destapada",
        "antes GTM-1",
        "compra GTM-1",
        "identificador  string",
        "5 5",
        "función 7 undefined",
        "clic",
        "config",
        r#"["GTM-1"] clic false"#,
    ];
    assert_eq!(play(GTM, before, after), expected);
}

#[test]
fn gtm_cargado_dos_veces_contesta_una() {
    let before = format!("var dataLayer = [], otra = []; {}", script(GTM));
    let after = format!(
        "dataLayer.push({{ eventCallback: () => dice('una') }}); pasa();
        document.currentScript = {{ src: 'https://x/y?id=GTM-2&l=otra' }}; {}
        otra.push({{ eventCallback: (id) => dice('otra', id) }}); document.currentScript = null; {0}
        dice(Object.keys(google_tag_manager));",
        script(GTM)
    );
    assert_eq!(play(GTM, &before, &after), ["una", r#"["GTM-1","GTM-2","GTM"]"#, "otra GTM-2"]);
}

#[test]
fn analytics_dice_que_ya_lo_ha_mandado() {
    let before = "
        var dataLayer = { hide: { end: () => dice('destapada') } };
        var ga = function () { (ga.q = ga.q || []).push(arguments); }; ga.l = 5;
        ga('create', 'UA-1', 'auto'); ga('create', 'UA-2', 'auto', 'otro');
        ga('send', 'event', 'enlace', { hitCallback: () => dice('enviado') });
        ga((t) => dice('función', t.get('name'), t.get('trackingId'), t.get('clientId')));";
    let after = "
        ga('send', { hitType: 'event', hitCallback: () => dice('uno solo') });
        ga('otro.set', 'hitCallback', () => dice('del otro')); ga('otro.send', 'pageview'); ga('nadie.send', 'pageview', { hitCallback: () => dice('de nadie') });
        ga('send', 'pageview'); ga('require', 'ecommerce'); ga('ecommerce:send'); ga(() => { throw new Error('mal'); });
        dice(ga.loaded, ga.l, ga.getAll().length, ga.getByName('otro').get('trackingId')); ga('otro.remove'); dice(ga.getAll().length);
        ga.create('UA-3', { name: 'tres', cookieDomain: 'none' }).send('pageview', { hitCallback: () => dice('tres') });";
    let expected = [
        "función t0 UA-1 ",
        "destapada",
        "error: mal",
        "true 5 2 UA-2",
        "1",
        "enviado",
        "uno solo",
        "del otro",
        "de nadie",
        "tres",
    ];
    assert_eq!(play(ANALYTICS, before, after), expected);
    assert_eq!(
        play(ANALYTICS, "var GoogleAnalyticsObject = 'medir';", "dice(typeof medir, typeof ga)"),
        ["function undefined"]
    );
}

#[test]
fn adsense_marca_los_huecos_como_vacios() {
    let before = "make('a'); make('b'); make('c'); make('d'); var adsbygoogle = [{}, { google_ad_client: 'x', enable_page_level_ads: true }];";
    let after = "adsbygoogle.push({ element: boxes.c }); adsbygoogle.push({ params: {} });
        for (const id in boxes) dice(id, boxes[id].marks);
        const adBreak = (o) => adsbygoogle.push(o);
        adBreak({ preloadAdBreaks: 'on', onReady: () => dice('listo') });
        adBreak({ type: 'next', name: 'nivel', beforeAd: () => dice('no'), adBreakDone: (info) => dice(info) });
        dice(adsbygoogle.loaded, boxes.d.marks);";
    let marks = r#"{"data-adsbygoogle-status":"done","data-ad-status":"unfilled"}"#;
    let expected = [
        format!("a {marks}"),
        format!("b {marks}"),
        format!("c {marks}"),
        "d {}".to_owned(),
        "true {}".to_owned(),
        "listo".to_owned(),
        r#"{"breakType":"next","breakName":"nivel","breakFormat":"interstitial","breakStatus":"noAdPreloaded"}"#
            .to_owned(),
    ];
    assert_eq!(play(ADSENSE, before, after), expected);
}

#[test]
fn apstag_contesta_que_no_hay_pujas() {
    let before = "
        var apstag = { init() { this._Q.push(['i', arguments]); }, fetchBids() { this._Q.push(['f', arguments]); }, _Q: [], mio: 1 };
        apstag.init({ pubID: '1' }); apstag.fetchBids({ slots: [] }, (bids) => dice('antes', bids));";
    let after = "apstag.fetchBids({ slots: [], timeout: 1 }, (bids) => dice('después', bids)); apstag.setDisplayBids(); dice(apstag.targetingKeys(), apstag.mio);";
    assert_eq!(play(APSTAG, before, after), ["[] 1", "antes []", "después []"]);
    assert_eq!(play(APSTAG, "", "apstag.init({}, () => dice('listo'));"), ["listo"]);
}
