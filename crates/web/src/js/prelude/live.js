// WebSocket y EventSource. Las conexiones están en Rust y cada una tiene un número; aquí se guardan las que siguen abiertas, que no se pierden aunque
// la página suelte el objeto.
const G = globalThis, { expose, fire } = faro;
const live = new Map();
faro.hook('news', (id, kind, a, b, c) => live.get(id)?.(kind, a, b, c));

// ---------------------------------------------------------------------- WebSocket

const isToken = (s) => { if (!s) return false; for (const c of s) if (c <= ' ' || c >= '\x7f' || '()<>@,;:\\"/[]?={}'.includes(c)) return false; return true; };
class WebSocket extends EventTarget {
  #id = 0; #url; #state = 0; #protocol = ''; #kind = 'blob';
  /** Lo que se ha querido mandar cuando ya no se podía: `bufferedAmount` lo sigue contando. */
  #unsent = 0;
  constructor(url, protocols = []) {
    const fail = (text) => faro.fail('SyntaxError', `Failed to construct 'WebSocket': ${text}`);
    if (!arguments.length) throw new TypeError("Failed to construct 'WebSocket': 1 argument required, but only 0 present.");
    super();
    let parts = faro.url(String(url), faro.baseUrl());
    if (!parts) fail(`The URL '${url}' is invalid.`);
    const safe = { 'http:': 'ws', 'https:': 'wss' }[parts[2]];
    if (safe) parts = faro.changeUrl(parts[0], 'protocol', safe);
    if (parts[2] !== 'ws:' && parts[2] !== 'wss:') fail(`The URL's scheme must be either 'http', 'https', 'ws', or 'wss'. '${parts[2].slice(0, -1)}' is not allowed.`);
    if (parts[0].includes('#')) fail(`The URL contains a fragment identifier ('${parts[10].slice(1)}'). Fragment identifiers are not allowed in WebSocket URLs.`);
    const list = typeof protocols === 'object' && protocols !== null && protocols[Symbol.iterator] ? [...protocols].map(String) : [String(protocols)], seen = new Set();
    for (const p of list) {
      if (!isToken(p)) fail(`The subprotocol '${p}' is invalid.`);
      if (seen.has(p.toLowerCase())) fail(`The subprotocol '${p}' is duplicated.`);
      seen.add(p.toLowerCase());
    }
    this.#url = parts[0];
    if (faro.pageUrl().startsWith('https:') && parts[2] === 'ws:' && !faro.isTrustworthy(parts[0])) faro.fail('SecurityError', "Failed to construct 'WebSocket': An insecure WebSocket connection may not be initiated from a page loaded over HTTPS.");
    this.#id = faro.openSocket(parts[0], list);
    live.set(this.#id, (kind, a, b, c) => this.#hear(kind, a, b, c));
  }
  #hear(kind, a, b, c) {
    switch (kind) {
      case 'open': if (this.#state === 0) { this.#state = 1; this.#protocol = a; fire(this, 'open'); } break;
      case 'text': case 'bytes': {
        if (this.#state !== 1) break;
        const data = kind === 'text' ? a : this.#kind === 'blob' ? faro.blobOf(a) : faro.toArray(a).buffer;
        fire(this, 'message', G.MessageEvent, { data, origin: faro.url(this.#url)[1] });
        break;
      }
      case 'close': this.#end(false, a, b, c); break;
      case 'lost': faro.log('error', `WebSocket connection to '${this.#url}' failed: ${c}`); this.#end(true, 1006, '', false);
    }
  }
  #end(isError, code, reason, wasClean) {
    if (this.#state === 3) return;
    this.#unsent += faro.bufferedAmount(this.#id);
    this.#state = 3; live.delete(this.#id); faro.forgetLive(this.#id);
    // Cortarla antes de que se abriera también es no haber podido.
    if (isError) fire(this, 'error');
    fire(this, 'close', G.CloseEvent, { code, reason, wasClean });
  }
  get url() { return this.#url; } get readyState() { return this.#state; } get protocol() { return this.#protocol; } get extensions() { return ''; }
  get bufferedAmount() { return this.#unsent + faro.bufferedAmount(this.#id); }
  get binaryType() { return this.#kind; } set binaryType(v) { if (v === 'blob' || v === 'arraybuffer') this.#kind = v; }
  send(data) {
    if (!arguments.length) throw new TypeError("Failed to execute 'send' on 'WebSocket': 1 argument required, but only 0 present.");
    if (this.#state === 0) faro.fail('InvalidStateError', "Failed to execute 'send' on 'WebSocket': Still in CONNECTING state.");
    const isBytes = data instanceof Blob || data instanceof ArrayBuffer || ArrayBuffer.isView(data), body = isBytes ? faro.bytesOf(data) : String(data).toWellFormed();
    if (this.#state !== 1) { this.#unsent += isBytes ? body.length : faro.encodeUtf8(body).length; if (this.#state === 3) faro.log('error', 'WebSocket is already in CLOSING or CLOSED state.'); return; }
    if (isBytes ? faro.sendBytes(this.#id, body) : faro.sendText(this.#id, body)) return;
    // Hay demasiado por salir. La norma manda cortar.
    this.#state = 2;
    faro.queueTask(() => this.#end(true, 1006, '', false));
  }
  close(code, reason = '') {
    if (code !== undefined) { code = Math.min(Math.max(Math.round(+code) || 0, 0), 65535); if (code !== 1000 && (code < 3000 || code > 4999)) faro.fail('InvalidAccessError', `Failed to execute 'close' on 'WebSocket': The close code must be either 1000, or between 3000 and 4999. ${code} is neither.`); }
    reason = String(reason).toWellFormed();
    if (faro.encodeUtf8(reason).length > 123) faro.fail('SyntaxError', "Failed to execute 'close' on 'WebSocket': The close reason must not be greater than 123 UTF-8 bytes.");
    if (this.#state >= 2) return;
    const wasOpening = this.#state === 0;
    this.#state = 2;
    if (wasOpening) { faro.log('error', `WebSocket connection to '${this.#url}' failed: WebSocket is closed before the connection is established.`); faro.queueTask(() => this.#end(true, 1006, '', false)); } else faro.closeSocket(this.#id, code, reason);
  }
}
faro.constants(WebSocket, { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 });
faro.handlers(WebSocket.prototype, ['open', 'error', 'close', 'message']);
expose(WebSocket);

// ---------------------------------------------------------------------- EventSource

class EventSource extends EventTarget {
  #id = 0; #url; #state = 0; #withCredentials; #last = ''; #retry = 3000; #origin = ''; #timer = 0;
  constructor(url, o = {}) {
    if (!arguments.length) throw new TypeError("Failed to construct 'EventSource': 1 argument required, but only 0 present.");
    super();
    this.#url = faro.url(String(url), faro.baseUrl())?.[0];
    if (!this.#url) faro.fail('SyntaxError', `Failed to construct 'EventSource': Cannot open an EventSource to '${url}'. The URL is invalid.`);
    this.#withCredentials = !!o?.withCredentials;
    this.#connect();
  }
  #connect() {
    this.#timer = 0;
    this.#id = faro.openStream(this.#url, this.#withCredentials, this.#last);
    live.set(this.#id, (kind, a, b, c) => this.#hear(kind, a, b, c));
  }
  #leave() { live.delete(this.#id); faro.forgetLive(this.#id); }
  #hear(kind, a, b, c) {
    switch (kind) {
      case 'streaming': this.#origin = a; this.#state = 1; fire(this, 'open'); break;
      case 'event': this.#last = c; fire(this, a, G.MessageEvent, { data: b, origin: this.#origin, lastEventId: c }); break;
      case 'lost':
        this.#leave();
        if (b !== null) this.#retry = b;
        if (c && !a) faro.log('error', c);
        this.#state = a ? 0 : 2;
        fire(this, 'error');
        // El propio aviso puede haberlo cerrado.
        if (this.#state === 0) this.#timer = faro.setTimer(() => this.#connect(), this.#retry, false, []);
    }
  }
  get url() { return this.#url; } get readyState() { return this.#state; } get withCredentials() { return this.#withCredentials; }
  close() { if (this.#state === 2) return; this.#state = 2; this.#leave(); if (this.#timer) faro.clearTimer(this.#timer); }
}
faro.constants(EventSource, { CONNECTING: 0, OPEN: 1, CLOSED: 2 });
faro.handlers(EventSource.prototype, ['open', 'message', 'error']);
expose(EventSource);
