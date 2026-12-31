//! Lo que se comprueba contra las respuestas de un Chromium de verdad, guardadas en `tests/datos`.
//!
//! Los casos están en `tests/casos` y los datos los vuelve a escribir cada guion de `herramientas/css_*.mjs`. Lo que no coincide está
//! apuntado, con su motivo, en los `diferencias-*.txt`, y si una diferencia apuntada deja de serlo la prueba también falla.
//!
//! `dependencias` aprovecha las mismas páginas para otra cosa, que no se le puede preguntar a nadie: si un estilo dice bien cuándo hay que
//! volver a calcularlo.
//!
//! `LIMITE=1000` enseña más fallos de una vez.

mod comun;

mod animaciones;
mod cascada;
mod condiciones;
mod declaraciones;
mod dependencias;
mod elementos;
mod hojas;
mod pseudoelementos;
mod selectores;
mod sombra;
