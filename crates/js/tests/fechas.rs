//! El reloj, la zona horaria y el idioma los da el anfitrión, y puede cambiarlos. Y los métodos que los usan aguantan entradas hostiles.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use faro_js::{Context, Host, TimeZone};

/// Un anfitrión con la hora parada que viaja cuando se le dice.
struct Traveller {
    now: Cell<f64>,
    zone: RefCell<Arc<TimeZone>>,
    locale: &'static str,
    /// Preguntas que faltan para parar. Con 0 no para nunca.
    left: Cell<u32>,
}

fn traveller(zone: &str, locale: &'static str) -> Rc<Traveller> {
    let zone = RefCell::new(TimeZone::get(zone).unwrap());
    Rc::new(Traveller { now: Cell::new(1_704_456_549_078.9), zone, locale, left: Cell::new(0) })
}

impl Host for Traveller {
    fn now(&self) -> f64 {
        self.now.get()
    }

    fn time_zone(&self) -> Arc<TimeZone> {
        self.zone.borrow().clone()
    }

    fn locale(&self) -> &str {
        self.locale
    }

    fn should_stop(&self, _: &mut Context) -> bool {
        self.left.set(self.left.get().saturating_sub(1));
        self.left.get() == 1
    }
}

fn text(ctx: &mut Context, source: &str) -> String {
    let value = ctx.eval(source).unwrap_or_else(|error| error);
    value.to_std_string(ctx).unwrap()
}

#[test]
fn la_hora_y_la_zona_son_las_del_anfitrion() {
    let host = traveller("Europe/Madrid", "es-ES");
    let mut ctx = Context::with_host(host.clone());
    assert_eq!(text(&mut ctx, "Date.now()"), "1704456549078");
    assert_eq!(
        text(&mut ctx, "globalThis.d = new Date(); Date()"),
        "Fri Jan 05 2024 13:09:09 GMT+0100 (hora estándar de Europa central)"
    );
    assert_eq!(text(&mut ctx, "d.toLocaleString()"), "5/1/2024, 13:09:09");
    // La misma fecha en otro sitio, también para el formato que se había guardado.
    *host.zone.borrow_mut() = TimeZone::get("Asia/Tokyo").unwrap();
    host.now.set(0.0);
    assert_eq!(
        text(&mut ctx, "[d.toLocaleString(), d.getHours(), new Date(2024, 0).getTime(), Date.now()]"),
        "5/1/2024, 21:09:09,21,1704034800000,0"
    );
}

#[test]
fn el_idioma_por_defecto_es_el_del_anfitrion() {
    let source = "[(12345.5).toLocaleString(), new Date(0).toLocaleDateString(), 'I'.toLocaleLowerCase(), new Date(0).toTimeString()]";
    let mut ctx = Context::with_host(traveller("UTC", "en-US"));
    assert_eq!(text(&mut ctx, source), "12,345.5,1/1/1970,i,00:00:00 GMT+0000 (Coordinated Universal Time)");
    ctx.set_host(traveller("UTC", "de"));
    assert_eq!(text(&mut ctx, source), "12.345,5,1.1.1970,i,00:00:00 GMT+0000 (Koordinierte Weltzeit)");
    // Uno sin sentido es como no decir ninguno.
    ctx.set_host(traveller("UTC", "¿?"));
    assert_eq!(text(&mut ctx, source), "12,345.5,1/1/1970,i,00:00:00 GMT+0000 (Coordinated Universal Time)");
}

#[test]
fn un_reloj_absurdo_da_una_fecha_que_no_es_valida() {
    let host = traveller("Europe/Madrid", "es");
    let mut ctx = Context::with_host(host.clone());
    for now in [f64::NAN, f64::INFINITY, -1e300] {
        host.now.set(now);
        assert_eq!(text(&mut ctx, "[Date.now(), new Date(), Date()]"), "NaN,Invalid Date,Invalid Date");
    }
}

#[test]
fn una_lista_de_idiomas_interminable_se_puede_parar() {
    let host = traveller("UTC", "es");
    let mut ctx = Context::with_host(host.clone());
    host.left.set(50);
    assert_eq!(text(&mut ctx, "(5).toLocaleString({ length: 2 ** 53 })"), "Script execution was interrupted");
    assert!(ctx.was_stopped());
}

#[test]
fn los_textos_enormes_no_son_fechas() {
    let mut ctx = Context::with_host(traveller("UTC", "es"));
    assert_eq!(text(&mut ctx, "new Date('('.repeat(1e6) + '9'.repeat(1e6))"), "Invalid Date");
    assert_eq!(text(&mut ctx, "Date.parse('1:'.repeat(1e6))"), "NaN");
}
