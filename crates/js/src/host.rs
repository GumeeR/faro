//! Lo que el motor le pide a quien lo aloja.

use std::sync::{Arc, LazyLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{Context, JsResult, ModuleRequest, Object, TimeZone, Value};

/// Importancia de un mensaje de `console`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum ConsoleLevel {
    Log,
    Info,
    Debug,
    Warn,
    Error,
}

/// Servicios que da el anfitrión. Todos tienen un comportamiento razonable si no se definen: uno que solo quiera evaluar
/// expresiones no necesita ninguno.
///
/// ```
/// use faro_js::{ConsoleLevel, Context, Host, JsResult, Value};
/// use std::cell::RefCell;
/// use std::rc::Rc;
///
/// #[derive(Default)]
/// struct Recorder { lines: RefCell<Vec<String>> }
///
/// impl Host for Recorder {
///     fn console(&self, ctx: &mut Context, _: ConsoleLevel, args: &[Value]) -> JsResult<()> {
///         let line = ctx.format_log(args)?;
///         self.lines.borrow_mut().push(line);
///         Ok(())
///     }
/// }
///
/// let host = Rc::new(Recorder::default());
/// let mut ctx = Context::with_host(host.clone());
/// ctx.eval("console.log('a', {b: [1, 2]})").unwrap();
/// assert_eq!(*host.lines.borrow(), ["a { b: [ 1, 2 ] }"]);
/// ```
pub trait Host {
    /// Escribe un mensaje de `console`. [`Context::format_log`] da el texto que mostraría Node.
    ///
    /// # Errors
    ///
    /// Lo que deba recibir el programa. Los navegadores nunca dan un error aquí.
    fn console(&self, ctx: &mut Context, level: ConsoleLevel, args: &[Value]) -> JsResult<()> {
        let text = ctx.format_log(args)?;
        match level {
            ConsoleLevel::Warn | ConsoleLevel::Error => eprintln!("{text}"),
            _ => println!("{text}"),
        }
        Ok(())
    }

    /// Un error que nadie ha capturado en una microtarea. Los de los guiones los devuelve quien los ejecuta.
    fn uncaught_error(&self, ctx: &mut Context, error: &Value) {
        let text = ctx.format_error(error);
        eprintln!("Uncaught {text}");
    }

    /// Una promesa rechazada de la que nadie se ha hecho cargo cuando se vacía la cola de microtareas. En un navegador es el
    /// suceso `unhandledrejection`.
    fn unhandled_rejection(&self, ctx: &mut Context, promise: &Object, reason: &Value) {
        let _ = promise;
        let text = ctx.format_error(reason);
        eprintln!("Uncaught (in promise) {text}");
    }

    /// Alguien atiende por fin una promesa de la que ya se había avisado: el suceso `rejectionhandled`.
    fn rejection_handled(&self, ctx: &mut Context, promise: &Object) {
        let _ = (ctx, promise);
    }

    /// Se consulta de vez en cuando mientras se ejecuta JavaScript. Si responde que sí, la ejecución termina con un error
    /// que ningún `catch` puede capturar y [`Context::was_stopped`] lo recuerda.
    fn should_stop(&self, ctx: &mut Context) -> bool {
        let _ = ctx;
        false
    }

    /// Convierte lo que se escribe en un `import` en la dirección que identifica al módulo. `referrer` es la de quien lo
    /// importa.
    ///
    /// # Errors
    ///
    /// Lo que deba recibir quien importa, normalmente un `TypeError`.
    fn resolve_module(&self, ctx: &mut Context, specifier: &str, referrer: Option<&str>) -> JsResult<String> {
        let _ = referrer;
        Err(ctx.type_error(format!("Failed to resolve module specifier '{specifier}'")))
    }

    /// Consigue el código de un módulo y se lo entrega a [`ModuleRequest::finish`], en el momento o más tarde. Cada
    /// dirección se pide una sola vez.
    fn load_module(&self, ctx: &mut Context, request: ModuleRequest) {
        let error = ctx.type_error(format!("Failed to fetch module: {}", request.url()));
        request.finish(ctx, Err(error));
    }

    /// Rellena el objeto `import.meta` de un módulo la primera vez que se usa.
    fn import_meta(&self, ctx: &mut Context, url: &str, meta: &Object) {
        // Es un objeto recién creado: escribir en él no puede fallar.
        let _ = meta.set(ctx, "url", url);
    }

    /// Qué hora es, en milisegundos desde 1970: lo que da `Date.now()`, sin decimales. Si no se define, la del sistema.
    ///
    /// ```
    /// use faro_js::{Context, Host, TimeZone};
    /// use std::rc::Rc;
    /// use std::sync::Arc;
    ///
    /// struct Fixed;
    ///
    /// impl Host for Fixed {
    ///     fn now(&self) -> f64 { 1.7e12 }
    ///     fn time_zone(&self) -> Arc<TimeZone> { TimeZone::get("Europe/Madrid").unwrap_or_else(TimeZone::utc) }
    /// }
    ///
    /// let mut ctx = Context::with_host(Rc::new(Fixed));
    /// let text = ctx.eval("new Date().toString()").unwrap();
    /// assert_eq!(text.to_std_string(&mut ctx).unwrap(), "Tue Nov 14 2023 23:13:20 GMT+0100 (hora estándar de Europa central)");
    /// ```
    fn now(&self) -> f64 {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(since) => since.as_secs_f64() * 1000.0,
            Err(before) => -before.duration().as_secs_f64() * 1000.0,
        }
    }

    /// La zona horaria en la que `Date` da la hora local. Se consulta en cada operación, así que quien la calcule debe guardarla.
    ///
    /// Si no se define, es la del sistema cuando se usó por primera vez: la de `TZ` o la de `/etc/localtime`.
    fn time_zone(&self) -> Arc<TimeZone> {
        static SYSTEM: LazyLock<Arc<TimeZone>> = LazyLock::new(TimeZone::system);
        SYSTEM.clone()
    }

    /// El idioma de los métodos `toLocale…` y `localeCompare` cuando el programa no pide otro, y el de los nombres de las zonas horarias.
    /// Es una etiqueta BCP 47, y debería ser la misma que `navigator.language`.
    fn locale(&self) -> &str {
        "es-ES"
    }
}

/// Anfitrión que no aporta nada.
pub(crate) struct DefaultHost;

impl Host for DefaultHost {}
