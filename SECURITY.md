# Seguridad

**Faro no está auditado. No lo uses para iniciar sesión en ningún sitio, ni para nada que no quieras perder.**

## Qué protege y qué no

| Sí | No |
|---|---|
| Comprueba los certificados y el nombre del servidor | Los certificados revocados |
| Separa los documentos de orígenes distintos: solo se cruzan mensajes copiados | Aislar cada web en un proceso encerrado por el sistema |
| Pone tope a lo que reserva y a lo que tarda la entrada ajena | La política de seguridad de contenidos (CSP), salvo en marcos |
| Bloquea ventanas y descargas que nadie ha pedido | Avisar de sitios peligrosos |

La criptografía y el TLS están escritos aquí. Siguen la norma y se comparan con OpenSSL y otras implementaciones, pero nadie ha comprobado que
resistan un ataque de verdad, por ejemplo midiendo tiempos.

Casi todo el código es Rust sin `unsafe`. Está permitido solo en `window`, `codec`, `native` y `js/src/vm/native`, que son los sitios donde
más daño haría un fallo.

## Las claves del repositorio

`crates/tls/tests/datos` contiene certificados y **claves privadas de prueba**, generados por `herramientas/tls_certificados.mjs`. No protegen nada: si un
buscador de secretos avisa de ellas, es normal.

## Avisar de un fallo

Si puede hacer daño a alguien, usa el aviso privado de la pestaña *Security* del repositorio en GitHub en vez de una incidencia pública. Ayuda mucho una
página pequeña que lo reproduzca.
