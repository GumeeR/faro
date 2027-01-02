//! Motor de JavaScript: el lenguaje de ES2024 entero y la parte de su biblioteca que el propio lenguaje necesita.
//!
//! [`Context`] es un entorno donde ejecutar programas, [`Value`] es un valor cualquiera y [`Object`] es una referencia a un objeto. Lo que un
//! programa lanza con `throw` llega a Rust como un `Err`, y al revés.
//!
//! ```
//! use faro_js::{Args, Context, Value};
//!
//! let mut ctx = Context::new();
//! let shout = ctx.new_function("shout", 1, |ctx, _this, args| {
//!     let text = args.arg(0).to_std_string(ctx)?;
//!     Ok(Value::from(format!("¡{text}!")))
//! });
//! ctx.global().set(&mut ctx, "shout", shout)?;
//!
//! let result = ctx.eval("['hola', 'adiós'].map(word => shout(word)).join(' ')")?;
//! assert_eq!(result.to_std_string(&mut ctx)?, "¡hola! ¡adiós!");
//!
//! let error = ctx.eval("const user = null;\nshout(user.name)").unwrap_err();
//! assert_eq!(ctx.describe(&error), "TypeError: Cannot read properties of null (reading 'name')");
//! assert_eq!(ctx.error_location(&error).unwrap().line, 2);
//! # Ok::<(), Value>(())
//! ```
//!
//! `examples/anfitrion.rs` monta con esta API un navegador en miniatura, y `examples/faro-js.rs` ejecuta un archivo como lo haría Node.
//!
//! # Del texto al resultado
//!
//! 1. `faro-js-syntax` convierte el texto en un árbol.
//! 2. `compiler` averigua dónde vive cada variable (`resolve.rs`) y traduce el programa a las instrucciones de `code/op.rs`. Cada función se
//!    compila la primera vez que se la llama. [`Context::disassemble`] enseña el resultado.
//! 3. `vm` las ejecuta. Una llamada entre funciones de JavaScript es un marco más en una lista, no una llamada de Rust: por eso un
//!    generador puede guardar el suyo, y por eso una recursión infinita acaba en un `RangeError` y no con el proceso.
//! 4. `object` guarda las propiedades por *formas* compartidas (`shape.rs`), y cada acceso del programa recuerda la última que vio y en qué
//!    hueco estaba lo que buscaba.
//! 5. `gc` libera los ciclos. Lo demás desaparece en cuanto se suelta su última referencia, porque [`Object`] es un `Rc`.
//!
//! # Lo que necesita un anfitrión
//!
//! | Para | |
//! |---|---|
//! | Ejecutar código | [`Context::eval`], [`Context::run_script`], [`Context::import_module`], [`Context::eval_module`] y, para los atributos como `onclick`, [`Context::compile_handler`] |
//! | Usar objetos | [`Object::get`], [`Object::set`], [`Object::call`], [`Object::construct`] y los demás métodos de [`Object`] |
//! | Dar funciones | [`Context::new_function`]; [`Context::new_closure`] y [`Context::new_function_with`], si llevan datos |
//! | Definir clases | [`Context::class`], con un tipo de Rust que implementa [`NativeData`]. [`Context::receiver`] lo recupera de `this` |
//! | Listas y diccionarios vivos | [`NativeData::indexed`] y [`NativeData::named`], como en `NodeList` o `dataset` |
//! | Dar y recibir octetos | [`Context::new_uint8_array`], [`Context::new_uint8_clamped_array`] y [`Context::new_array_buffer`] se quedan con un `Vec<u8>` sin copiarlo. [`Object::byte_view`] presta los de cualquier búfer o vista, y [`Object::detach_array_buffer`] se los lleva |
//! | Guardar su estado | [`Context::set_state`] y [`Context::state`] |
//! | Módulos, consola y errores que nadie captura | [`Host`] |
//! | La hora, la zona horaria y el idioma | [`Host::now`], [`Host::time_zone`] y [`Host::locale`] |
//! | Microtareas | [`Context::run_jobs`] cuando toque, [`Context::queue_job`], [`Context::new_promise`] y [`Context::when_settled`] |
//! | Marcos | [`Context::new_realm`] y [`Context::in_realm`]: cada documento tiene su propio `Array`. [`Context::fork_realm`] copia uno ya lleno. [`Realm::set_state`] guarda su estado, y [`Object::home`] dice en cuál se atiende a un objeto |
//! | Que nadie abuse | [`Host::should_stop`], [`Context::set_memory_limit`] y [`Context::set_stack_size`] |
//!
//! # Lo que conviene saber
//!
//! - **Un [`Value`] se puede guardar en cualquier sitio** y seguirá siendo válido: no hay raíces que declarar. Si está dentro de un objeto,
//!   su tipo tiene que enseñárselo al recolector con [`Trace`]; olvidarlo no rompe nada, pero ese ciclo no se liberará nunca.
//! - **Casi todo puede ejecutar JavaScript**: leer una propiedad, convertir a texto… No hay que tener un `RefCell` prestado al hacerlo.
//! - **Las microtareas no se ejecutan solas.** Una promesa no avanza hasta que se llama a [`Context::run_jobs`].
//! - **La memoria tiene un tope**, de 1 GB si no se dice otra cosa, que comparten los contextos de un hilo. Quien lo pasa termina con un
//!   error que ningún `catch` puede atrapar. Un texto demasiado largo es un `RangeError` corriente.
//! - **La pila de Rust la gastan** el análisis de un programa muy anidado y las funciones de JavaScript que se llaman desde Rust, como la
//!   comparación de `sort`. Una página necesita un hilo con 256 MB, y [`Context::set_stack_size`] tiene que decirlo.
//! - **Los textos son UTF-16**, como los ve el programa. [`JsString::view`] da sus unidades sin copiarlas, y [`JsString::to_std_string`]
//!   cambia los sustitutos sueltos por U+FFFD.
//! - Los mensajes de error y las pilas de llamadas son los de V8, y lo que muestra `console.log` es lo que escribiría Node.
//!
//! # Añadir a la biblioteca
//!
//! Cada objeto predefinido es un archivo de `builtins`, con una función `install` que define sus miembros en el orden en que los enumera V8:
//!
//! ```text
//! pub(super) fn install(ctx: &mut Context) {
//!     let realm = ctx.realm();
//!     let i = realm.intrinsics();
//!     ctx.install_constructor(&i.date, &i.date_prototype, "Date", 7, construct);
//!     ctx.define(&i.date).method("now", 0, |ctx, _, _| Ok(Value::number(now(ctx))));
//!     ctx.define(&i.date_prototype)
//!         .method("getTime", 0, |ctx, this, _| Ok(Value::number(time(ctx, this, "getTime")?)))
//!         .tag("Date");
//! }
//! ```
//!
//! Los objetos que el motor necesita encontrar aunque el programa cambie los globales se declaran en `Intrinsics`, en `realm.rs`. Lo que se
//! parece a un array pero no lo es redefine los métodos internos que haga falta con su propia tabla [`InternalMethods`]:
//! `object/typed.rs`, el de los arrays con tipo, y `object/namespace.rs` son dos ejemplos cortos. Lo que ocupe memoria aparte se apunta con
//! [`Context::reserve_memory`].
//!
//! # Lo que no hace
//!
//! - Una expresión regular que tarda mucho se puede parar con [`Host::should_stop`], pero se pregunta menos a menudo que al ejecutar JavaScript:
//!   a las décimas de segundo, y después cada vez que se dobla el tiempo.
//! - `Atomics.wait` lanza el `TypeError` de los hilos que no pueden esperar, y a una promesa de `Atomics.waitAsync` no se le acaba el plazo:
//!   solo la cumple `Atomics.notify`. El motor no tiene temporizadores.
//! - `Temporal` no está definido. `Intl` sí, con los idiomas de `faro-intl`: de los que no tiene, se usa el de [`Host::locale`]. Además, frente
//!   a V8:
//!   - Solo hay un calendario, el gregoriano, y una ordenación por idioma, así que `Intl.supportedValuesOf` da menos en esos dos casos y
//!     `Intl.Collator` siempre dice `default`.
//!   - `Intl.Segmenter` no parte en palabras las lenguas que se escriben sin espacios: ICU lo hace con diccionarios.
//!   - `getCollations` de una lengua que ICU no sabe ordenar da `emoji` y `eor`; en V8 depende del idioma del equipo.
//!   - `maximize` y `minimize` no cambian las lenguas menos habladas, de las que no hay datos.
//!   - Una duración escrita con una unidad repetida, o de más de 2^63, es un error. V8 se queda con la última o la vuelve negativa.
//! - Lo posterior a ES2024, salvo lo que ya llevan todos los navegadores: los ayudantes de `Iterator`, las operaciones de `Set`, `Promise.try`,
//!   `Array.fromAsync`, `JSON.rawJSON` y `import` con atributos. `using` y `DisposableStack` no están.
//! - En las pilas de llamadas, una función sin nombre no recibe uno por el sitio donde se guardó: donde V8 dice `at o.f`, por `o.f = function () {}`,
//!   aquí se ve el tipo del receptor. Tampoco existe `Error.prepareStackTrace`.
//! - La última cifra de `Math.sin` y las demás funciones trascendentes es la de la biblioteca del sistema, que no siempre coincide con la de V8.
//! - Un `BigInt` tiene como mucho 2²⁴ bits. En V8 son 2³⁰.
//! - No hay compilación a código máquina: es un intérprete.

// Las claves y los objetos llevan celdas dentro, pero se comparan por su identidad, que no cambia.
#![allow(clippy::mutable_key_type)]

mod bigint;
mod binary;
mod builtins;
mod class;
mod code;
mod compiler;
mod context;
mod convert;
mod describe;
mod env;
mod error;
mod fork;
mod function;
mod gc;
mod host;
mod inspect;
mod iteration;
mod jobs;
mod key;
mod listing;
mod memory;
mod module;
mod names;
mod number;
mod object;
mod program;
mod realm;
mod shape;
mod string;
mod symbol;
mod tally;
mod value;
mod vm;

pub use bigint::{BigInt, BigIntError};
pub use binary::{ByteView, ElementType};
pub use builtins::promise::{PromiseResolver, PromiseState};
pub use class::{ClassBuilder, Definer};
pub use context::Context;
pub use convert::Hint;
pub use error::ErrorLocation;
/// Una zona horaria, para [`Host::time_zone`]. Es la de `faro-intl`.
pub use faro_intl::TimeZone;
pub use fork::Forker;
pub use function::{Args, NativeFn};
pub use gc::{Group, Trace, Tracer};
pub use host::{ConsoleLevel, Host};
pub use inspect::{InspectOptions, Preview};
pub use iteration::IteratorRecord;
pub use key::{Atom, PropertyKey, ToKey};
pub use memory::Reservation;
pub use module::{Module, ModuleRequest};
pub use names::WellKnownSymbol;
pub use object::{
    IndexedAccess, InternalMethods, KnowsName, NamedAccess, NativeData, Object, Property, PropertyDescriptor,
    WeakObject,
};
pub use program::{HandlerSource, Script};
pub use realm::Realm;
pub use shape::Attrs;
pub use string::{JsString, StrView, StringBuilder};
pub use symbol::Symbol;
pub use tally::{Sweep, SweepDue, Urgency};
pub use value::{JsResult, Value};
#[doc(hidden)]
pub use vm::native::set_native_threshold;
