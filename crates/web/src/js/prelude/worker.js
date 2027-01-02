// Lo que hay dentro de un `Worker`. Se instala lo mismo que en una página y se quita lo que es solo de ellas.
const G = globalThis, { fire } = faro;
if (!faro.isWorker()) return;

const KEPT = new Set(('Object Function Array Number parseFloat parseInt Infinity NaN undefined Boolean String Symbol Date Promise RegExp Error AggregateError EvalError RangeError ReferenceError SyntaxError TypeError URIError SuppressedError globalThis JSON Math Intl ArrayBuffer SharedArrayBuffer Atomics Uint8Array Int8Array Uint16Array Int16Array Uint32Array Int32Array BigUint64Array BigInt64Array Uint8ClampedArray Float32Array Float64Array Float16Array DataView Map BigInt Set Iterator WeakMap WeakSet Proxy Reflect FinalizationRegistry WeakRef DisposableStack AsyncDisposableStack Temporal decodeURI decodeURIComponent encodeURI encodeURIComponent escape unescape eval isFinite isNaN console '
  + 'ProgressEvent XMLHttpRequestUpload XMLHttpRequestEventTarget XMLHttpRequest WritableStream WritableStreamDefaultWriter Worker WebSocket URLSearchParams URL TransformStream TextEncoder TextDecoder TextEncoderStream TextDecoderStream Response Request ReadableStream ReadableStreamDefaultReader PromiseRejectionEvent PerformanceObserver PerformanceEntry PerformanceMark PerformanceMeasure Performance MessagePort MessageEvent MessageChannel ImageData Headers FormData FileReader FileList File EventTarget EventSource Event ErrorEvent DOMException CustomEvent Crypto SubtleCrypto CryptoKey CloseEvent OffscreenCanvas OffscreenCanvasRenderingContext2D Path2D CanvasGradient CanvasPattern TextMetrics ImageBitmap createImageBitmap DOMRect DOMRectReadOnly DOMPoint DOMPointReadOnly DOMMatrix DOMMatrixReadOnly DOMQuad DOMStringList BroadcastChannel Blob AbortSignal AbortController '
  + 'ReadableStreamBYOBReader ReadableStreamDefaultController ReadableByteStreamController ReadableStreamBYOBRequest WritableStreamDefaultController TransformStreamDefaultController ByteLengthQueuingStrategy CountQueuingStrategy CompressionStream DecompressionStream '
  + 'Lock LockManager MediaCapabilities IDBFactory IDBDatabase IDBObjectStore IDBIndex IDBKeyRange IDBCursor IDBCursorWithValue IDBTransaction IDBRequest IDBOpenDBRequest IDBVersionChangeEvent IDBRecord indexedDB StorageManager Cache CacheStorage caches '
  + 'cancelAnimationFrame requestAnimationFrame setTimeout setInterval clearTimeout clearInterval queueMicrotask reportError structuredClone fetch atob btoa crypto performance isSecureContext crossOriginIsolated origin').split(' '));
// Los avisos que son para una ventana.
for (const name of ['loaded', 'resized', 'shown', 'unload']) faro.hook(name, () => {});
const page = G.navigator;
for (const key of Reflect.ownKeys(G)) if (typeof key === 'string' && !KEPT.has(key)) delete G[key];

const illegal = (name) => { throw new TypeError(`Failed to construct '${name}': Illegal constructor`); };
class WorkerGlobalScope extends EventTarget { constructor() { illegal('WorkerGlobalScope'); } }
class DedicatedWorkerGlobalScope extends WorkerGlobalScope { constructor() { illegal('DedicatedWorkerGlobalScope'); } }
class WorkerLocation { constructor() { illegal('WorkerLocation'); } toString() { return parts[0]; } }
class WorkerNavigator { constructor() { illegal('WorkerNavigator'); } }
faro.expose(WorkerGlobalScope, DedicatedWorkerGlobalScope, WorkerLocation, WorkerNavigator);
Object.setPrototypeOf(G, DedicatedWorkerGlobalScope.prototype);

const parts = faro.url(faro.pageUrl());
['href', 'origin', 'protocol', '', '', 'host', 'hostname', 'port', 'pathname', 'search', 'hash'].forEach((name, i) => name && Object.defineProperty(WorkerLocation.prototype, name, { get() { faro.need(this, 'WorkerLocation'); return parts[i]; }, enumerable: true, configurable: true }));
const location = faro.record(WorkerLocation.prototype, 'WorkerLocation', true), navigator = faro.record(WorkerNavigator.prototype, 'WorkerNavigator', true), name = faro.frameName();
for (const key of ['userAgent', 'globalPrivacyControl', 'appVersion', 'appName', 'appCodeName', 'product', 'platform', 'language', 'languages', 'onLine', 'hardwareConcurrency', 'deviceMemory', 'permissions', ...(faro.isSecure() ? ['storage', 'locks', 'mediaCapabilities'] : [])]) Object.defineProperty(WorkerNavigator.prototype, key, { get() { faro.need(this, 'WorkerNavigator'); return page[key]; }, enumerable: true, configurable: true });

let isModule = false;
faro.mixin(WorkerGlobalScope.prototype, {
  get self() { return G; }, get location() { return location; }, get navigator() { return navigator; },
  importScripts(...urls) {
    const what = "Failed to execute 'importScripts' on 'WorkerGlobalScope': ";
    if (isModule) throw new TypeError(what + "Module scripts don't support importScripts().");
    const all = urls.map((url) => faro.url(String(url), faro.baseUrl())?.[0] ?? faro.fail('SyntaxError', `${what}The URL '${url}' is invalid.`));
    for (const url of all) if (!faro.importScript(url)) faro.fail('NetworkError', `${what}The script at '${url}' failed to load.`);
  },
});
faro.handlers(WorkerGlobalScope.prototype, ['error', 'languagechange', 'offline', 'online', 'rejectionhandled', 'unhandledrejection']);
faro.mixin(DedicatedWorkerGlobalScope.prototype, {
  postMessage(message, options) {
    if (!arguments.length) throw new TypeError("Failed to execute 'postMessage' on 'DedicatedWorkerGlobalScope': 1 argument required, but only 0 present.");
    const what = "'postMessage' on 'DedicatedWorkerGlobalScope'";
    faro.postToOwner(faro.flat(faro.pack(message, what, faro.transferOf(options, what))));
  },
  close() { faro.closeWorker(); },
});
Object.defineProperty(G, 'name', { get: () => name, set(v) { Object.defineProperty(G, 'name', { value: v, writable: true, configurable: true, enumerable: true }); }, configurable: true, enumerable: true });
faro.handlers(DedicatedWorkerGlobalScope.prototype, ['message', 'messageerror']);
faro.hook('input', (list) => { const [data, ports] = faro.unpack(faro.unflat(list)); fire(G, 'message', faro.Events.MessageEvent, { data, ports: Object.freeze(ports) }); });
faro.hook('startModule', (url) => { isModule = true; import(url).then(() => faro.workerReady(), (e) => { faro.workerReady(); faro.report(e); }); });

/** Lee un Blob sin esperar: solo aquí, que no hay nadie mirando. */
const bytesOf = (b, method) => { if (!faro.blobData(b)) throw new TypeError(`Failed to execute '${method}' on 'FileReaderSync': parameter 1 is not of type 'Blob'.`); return faro.bytesOf(b); };
class FileReaderSync {
  readAsText(b, label = 'utf-8') { const s = bytesOf(b, 'readAsText'); return faro.decode(s, label) ?? faro.decode(s, 'utf-8'); }
  readAsArrayBuffer(b) { return faro.toArray(bytesOf(b, 'readAsArrayBuffer')).buffer; } readAsBinaryString(b) { return bytesOf(b, 'readAsBinaryString'); }
  readAsDataURL(b) { const s = bytesOf(b, 'readAsDataURL'); return `data:${b.type || 'application/octet-stream'};base64,${faro.btoa(s)}`; }
}
faro.expose(FileReaderSync);
