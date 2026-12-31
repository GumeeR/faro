// Casos de criptografía de `crypto.subtle` hechos con OpenSSL (a través de Node) para `crates/crypto/tests/paginas.rs`.
// Uso: node herramientas/crypto_paginas.mjs > crates/crypto/tests/datos/paginas.txt
import * as c from 'node:crypto';

// Los números son al azar, pero siempre los mismos: salen de una secuencia con semilla.
let turn = 0;
const bytes = (n) => c.createHash('shake256', { outputLength: n || 1 }).update(`faro ${turn++}`).digest().subarray(0, n);
const pick = (n) => bytes(4).readUInt32LE() % n, hex = (b) => (b.length ? Buffer.from(b).toString('hex') : '-'), line = (...x) => console.log(x.join(' '));

for (let i = 0; i < 150; i++) {
  const size = [16, 24, 32][i % 3], key = bytes(size), iv = bytes(16), data = bytes(pick(1200));
  for (const mode of ['cbc', 'ctr']) { const x = c.createCipheriv(`aes-${size * 8}-${mode}`, key, iv); line(mode, hex(key), hex(iv), hex(data), hex(Buffer.concat([x.update(data), x.final()]))); }
  const nonce = bytes(1 + pick(80)), aad = bytes(pick(60)), tag = [4, 8, 12, 13, 14, 15, 16][pick(7)], g = c.createCipheriv(`aes-${size * 8}-gcm`, key, nonce, { authTagLength: tag });
  g.setAAD(aad);
  line('gcm', hex(key), hex(nonce), hex(aad), tag, hex(data), hex(Buffer.concat([g.update(data), g.final(), g.getAuthTag()])));
  const secret = bytes(16 + 8 * pick(12)), w = c.createCipheriv(`id-aes${size * 8}-wrap`, key, Buffer.alloc(8, 0xa6));
  line('kw', hex(key), hex(secret), hex(Buffer.concat([w.update(secret), w.final()])));
}
for (const hash of ['sha1', 'sha256', 'sha384', 'sha512']) for (let i = 0; i < 6; i++) {
  const password = bytes(pick(150)), salt = bytes(pick(80)), turns = 1 + pick(500), out = 1 + pick(150);
  line('pbkdf2', hash, hex(password), hex(salt), turns, hex(c.pbkdf2Sync(password, salt, turns, out, hash)));
}
for (const [bits, exponent] of [[1024, 65537], [2048, 65537], [2048, 3], [1032, 65537], [3072, 65537]]) {
  const { privateKey, publicKey } = c.generateKeyPairSync('rsa', { modulusLength: bits, publicExponent: exponent });
  line('rsa', hex(privateKey.export({ format: 'der', type: 'pkcs8' })), hex(publicKey.export({ format: 'der', type: 'spki' })));
  for (const hash of ['sha1', 'sha256', 'sha384', 'sha512']) {
    const message = bytes(50), label = bytes(pick(20)), size = { sha1: 20, sha256: 32, sha384: 48, sha512: 64 }[hash];
    line('firma', hash, hex(message), hex(c.sign(hash, message, privateKey)));
    const pss = { key: privateKey, padding: c.constants.RSA_PKCS1_PSS_PADDING, saltLength: 12 };
    if (bits / 8 > size + 14) line('pss', hash, 12, hex(message), hex(c.sign(hash, message, pss)));
    if (bits / 8 > 2 * size + 2 + 20) { const data = bytes(20); line('oaep', hash, hex(label), hex(data), hex(c.publicEncrypt({ key: publicKey, oaepHash: hash, oaepLabel: label }, data))); }
  }
}
for (const [name, type] of [['prime256v1', 'ec'], ['secp384r1', 'ec'], ['', 'ed25519'], ['', 'x25519']]) {
  const { privateKey, publicKey } = c.generateKeyPairSync(type, name ? { namedCurve: name } : undefined);
  line('clave', name || type, hex(privateKey.export({ format: 'der', type: 'pkcs8' })), hex(publicKey.export({ format: 'der', type: 'spki' })));
}
