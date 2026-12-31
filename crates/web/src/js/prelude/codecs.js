// Flujos que traducen lo que pasa por ellos: texto a octetos y al revés, y comprimir y descomprimir.
const { making, need, illegal, isObject, dictionary, publish, pair, then } = faro.streams;

/** Una clase con un `TransformStream` dentro. `make` recibe lo que se le pasa al construirla y devuelve qué hace y qué más enseña. */
const codec = (name, length, make, extra = {}) => {
  let find;
  const C = { [name]: class {
    #s;
    static { find = (x) => (isObject(x) && #s in x ? x.#s : illegal()); }
    constructor(...args) { const own = make(args, making(name)); this.#s = { pair: pair(own), own }; }
    get readable() { return find(this).pair.readable; }
    get writable() { return find(this).pair.writable; }
  } }[name];
  for (const key in extra) Object.defineProperty(C.prototype, key, { get() { return extra[key](find(this).own); }, configurable: true });
  Object.defineProperty(C, 'length', { value: length, configurable: true });
  publish(C);
};

// ---------------------------------------------------------------------- texto

codec('TextEncoderStream', 0, () => {
  // La primera mitad de un carácter, si la segunda viene en el trozo siguiente.
  let half = '';
  const send = (text, to) => { if (text) to.enqueue(faro.toArray(faro.encodeUtf8(text))); };
  return {
    transform(chunk, to) {
      let text = half + `${chunk}`;
      const last = text.charCodeAt(text.length - 1), isHalf = last >= 0xd800 && last < 0xdc00;
      half = isHalf ? text.slice(-1) : '';
      if (isHalf) text = text.slice(0, -1);
      send(text, to);
    },
    flush(to) { send(half, to); },
  };
}, { encoding: () => 'utf-8' });

const BYTES = "The provided value is not of type '(ArrayBuffer or ArrayBufferView)'.";
const bytesOf = (chunk) => { const bytes = chunk instanceof Blob ? undefined : faro.fromArray(chunk); if (bytes === undefined) throw new TypeError(BYTES); return bytes; };
codec('TextDecoderStream', 0, ([label = 'utf-8', options], what) => {
  const { fatal, ignoreBOM } = dictionary(options, 'TextDecoderOptions', what), encoding = faro.encoding(String(label));
  if (!encoding || encoding === 'replacement') throw new RangeError(`${what}The encoding label provided ('${label}') is invalid.`);
  const decoder = new TextDecoder(encoding, { fatal, ignoreBOM });
  const decode = (bytes, stream, to) => {
    let text;
    try { text = decoder.decode(bytes, { stream }); } catch { throw new TypeError('The encoded data is not valid.'); }
    if (text) to.enqueue(text);
  };
  return { decoder, transform(chunk, to) { bytesOf(chunk); decode(chunk, true, to); }, flush(to) { decode(undefined, false, to); } };
}, { encoding: (o) => o.decoder.encoding, fatal: (o) => o.decoder.fatal, ignoreBOM: (o) => o.decoder.ignoreBOM });

// ---------------------------------------------------------------------- compresión

const format = (args, what) => {
  need(args, 1, what);
  const name = String(args[0]);
  if (name !== 'gzip' && name !== 'deflate' && name !== 'deflate-raw') throw new TypeError(`${what}Unsupported compression format: '${name}'`);
  return name;
};
codec('CompressionStream', 1, (args, what) => {
  const packer = faro.newPacker(format(args, what)), send = (bytes, to) => { if (bytes) to.enqueue(faro.toArray(bytes)); };
  return { transform(chunk, to) { send(faro.deflate(packer, bytesOf(chunk)), to); }, flush(to) { send(faro.deflate(packer, null), to); } };
});
/** Lo que puede salir de un solo trozo antes de esperar a que alguien lo lea. */
const AHEAD = 16 << 20, PIECE = 65536;
codec('DecompressionStream', 1, (args, what) => {
  const unpacker = faro.newUnpacker(format(args, what)), fail = (text) => { throw new TypeError(text); };
  return {
    transform(chunk, to) {
      let sent = 0, input = bytesOf(chunk);
      const step = () => {
        for (;;) {
          const [bytes, hasMore, error] = faro.inflate(unpacker, input, PIECE);
          input = '';
          if (bytes) { to.enqueue(faro.toArray(bytes)); sent += bytes.length; }
          if (error) fail(error);
          if (!hasMore) return undefined;
          // Unos pocos octetos pueden dar gigas: a partir de cierto punto, quien lee marca el paso.
          if (sent > AHEAD) return then(faro.streams.relief(to), step);
        }
      };
      return step();
    },
    flush() { const error = faro.inflate(unpacker, null, 0)[2]; if (error) fail(error); },
  };
});
