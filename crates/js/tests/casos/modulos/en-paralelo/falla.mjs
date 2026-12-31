globalThis.failures = (globalThis.failures ?? 0) + 1;
await null;
throw new RangeError('fallo número ' + failures);
