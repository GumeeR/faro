//! Expresiones regulares hostiles: ni cuelgan a quien aloja el motor ni le agotan la memoria.

use std::cell::Cell;
use std::rc::Rc;

use faro_js::{Context, Host};

/// Un anfitrión que deja preguntar unas pocas veces antes de parar.
struct Impatient {
    left: Cell<u32>,
}

impl Host for Impatient {
    fn should_stop(&self, _: &mut Context) -> bool {
        self.left.set(self.left.get().saturating_sub(1));
        self.left.get() == 0
    }
}

#[test]
fn una_busqueda_interminable_se_puede_parar() {
    let mut ctx = Context::with_host(Rc::new(Impatient { left: Cell::new(2) }));
    let error = ctx.eval("try { /^(a+)+$/.test('a'.repeat(60) + 'b') } catch { 'capturado' }").unwrap_err();
    assert_eq!(error.to_std_string(&mut ctx).unwrap(), "Script execution was interrupted");
    assert!(ctx.was_stopped());
    ctx.set_host(Rc::new(Impatient { left: Cell::new(1000) }));
    assert!(ctx.eval("/^(a+)+$/.test('a'.repeat(60))").unwrap().to_boolean());
}

#[test]
fn demasiadas_alternativas_son_un_error_corriente() {
    let mut ctx = Context::new();
    let text = ctx.eval("try { /^(?:(a)|(ab)|b)*$/.test('ab'.repeat(3e6)) } catch (e) { String(e) }").unwrap();
    assert_eq!(text.to_std_string(&mut ctx).unwrap(), "RangeError: Maximum call stack size exceeded");
    assert!(ctx.eval("/b/.test('abc')").unwrap().to_boolean());
}

#[test]
fn las_coincidencias_pendientes_cuentan_como_memoria() {
    let mut ctx = Context::new();
    ctx.set_memory_limit(20 << 20);
    let error = ctx.eval("'a'.repeat(1 << 22).replace(/(a)/g, () => '')").unwrap_err();
    assert_eq!(error.to_std_string(&mut ctx).unwrap(), "Out of memory");
}

#[test]
fn compilar_muchas_no_las_guarda_todas() {
    let mut ctx = Context::new();
    let before = ctx.memory_used();
    ctx.eval("for (let i = 0; i < 20000; i++) new RegExp('patrón número ' + i).test('x')").unwrap();
    ctx.collect_garbage();
    assert!(ctx.memory_used() - before < 4 << 20, "quedan {} bytes", ctx.memory_used() - before);
}

#[test]
fn las_repeticiones_anidadas_no_se_despliegan() {
    let mut ctx = Context::new();
    let found = ctx.eval("/(?:(?:(?:a{1000}){1000}){1000}){0,1000}b/.exec('aab')[0]").unwrap();
    assert_eq!(found.to_std_string(&mut ctx).unwrap(), "b");
}
