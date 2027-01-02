// La clase `Worker`, para quien los crea.
const { expose, fire } = faro, G = globalThis;
// Los que están en marcha: no se pierden aunque la página suelte el objeto.
const running = new Map();
class Worker extends EventTarget {
  #id;
  constructor(url, options = undefined) {
    if (!arguments.length) throw new TypeError("Failed to construct 'Worker': 1 argument required, but only 0 present.");
    super();
    const type = String(options?.type ?? 'classic'), to = faro.url(String(url), faro.baseUrl())?.[0];
    if (type !== 'classic' && type !== 'module') throw new TypeError(`Failed to construct 'Worker': Failed to read the 'type' property from 'WorkerOptions': The provided value '${type}' is not a valid enum value of type WorkerType.`);
    if (!to) faro.fail('SyntaxError', `Failed to construct 'Worker': '${url}' is not a valid URL.`);
    this.#id = faro.startWorker(to, type === 'module', String(options?.name ?? ''));
    if (!this.#id) faro.fail('SecurityError', `Failed to construct 'Worker': Script at '${to}' cannot be accessed from origin '${faro.origin()}'.`);
    running.set(this.#id, this);
  }
  postMessage(message, options) {
    if (!arguments.length) throw new TypeError("Failed to execute 'postMessage' on 'Worker': 1 argument required, but only 0 present.");
    const what = "'postMessage' on 'Worker'";
    faro.postToWorker(this.#id, faro.flat(faro.pack(message, what, faro.transferOf(options, what))));
  }
  terminate() { running.delete(this.#id); faro.stopWorker(this.#id); }
}
faro.handlers(Worker.prototype, ['message', 'messageerror', 'error']);
expose(Worker);
faro.hook('workerNews', (id, kind, a, filename, lineno, colno) => {
  const worker = running.get(id);
  if (!worker) return true;
  switch (kind) {
    case 'message': { const [data, ports] = faro.unpack(faro.unflat(a)); fire(worker, 'message', faro.Events.MessageEvent, { data, ports: Object.freeze(ports) }); return true; }
    case 'error': return !fire(worker, 'error', faro.Events.ErrorEvent, { message: a, filename, lineno, colno, error: null, cancelable: true });
    case 'failed': running.delete(id); fire(worker, 'error', Event, { cancelable: true }); return true;
    default: running.delete(id); return true;
  }
});
