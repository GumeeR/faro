//! Lo que hace el teclado en un campo por partes: moverse, escribir cifras, subir, bajar y borrar. Es lo que hace Chromium, tecla a tecla.

use super::value::Fields;
use super::{Kind, Pattern, Steps, Unit, parse};

/// Cuánto se espera la letra siguiente al escribir un nombre, en milisegundos.
const PAUSE: f64 = 1000.0;
/// Más letras que en cualquier nombre.
const LONGEST: usize = 32;

/// Lo que hay puesto en cada parte. La hora va como se ve: con el reloj de doce, de uno a doce y su mitad del día aparte.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct Values([Option<i64>; 9]);

impl Values {
    pub fn get(&self, unit: Unit) -> Option<i64> {
        self.0[unit as usize]
    }

    fn set(&mut self, unit: Unit, value: Option<i64>) {
        self.0[unit as usize] = value;
    }

    /// No hay nada puesto.
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    /// Las partes de un valor. Con uno que no vale, ninguna.
    pub fn of(kind: Kind, text: &str) -> Values {
        let mut out = Values::default();
        let Some(number) = parse(kind, text) else { return out };
        let f = Fields::of(kind, number);
        let units: &[(Unit, i64)] = match kind {
            Kind::Month => &[(Unit::Year, f.year), (Unit::Month, f.month)],
            Kind::Week => &[(Unit::Year, f.year), (Unit::Week, f.week)],
            _ => &[(Unit::Year, f.year), (Unit::Month, f.month), (Unit::Day, f.day)],
        };
        if kind.has_date() {
            units.iter().for_each(|(unit, value)| out.set(*unit, Some(*value)));
        }
        if kind.has_time() {
            let time =
                [(Unit::Hour, f.hour), (Unit::Minute, f.minute), (Unit::Second, f.second), (Unit::Milli, f.milli)];
            time.iter().for_each(|(unit, value)| out.set(*unit, Some(*value)));
        }
        out
    }

    /// Pasa la hora al reloj de la pantalla.
    pub fn on_clock(mut self, pattern: &Pattern) -> Values {
        if let Some(hour) = self.get(Unit::Hour).filter(|_| !pattern.halves.is_empty()) {
            let twelve = if pattern.starts_at_zero { 0 } else { 12 };
            self.set(Unit::Hour, Some(if hour % 12 == 0 { twelve } else { hour % 12 }));
            self.set(Unit::Meridiem, Some(hour / 12));
        }
        self
    }

    /// El número de lo que hay puesto. `None` si falta algo o no es una fecha.
    pub fn number(&self, pattern: &Pattern) -> Option<f64> {
        if pattern.units().any(|unit| self.get(unit).is_none()) {
            return None;
        }
        let of = |unit| self.get(unit).unwrap_or(0);
        let hour =
            if pattern.halves.is_empty() { of(Unit::Hour) } else { of(Unit::Hour) % 12 + 12 * of(Unit::Meridiem) };
        let fields = Fields {
            year: of(Unit::Year),
            month: of(Unit::Month),
            day: of(Unit::Day),
            week: of(Unit::Week),
            hour,
            minute: of(Unit::Minute),
            second: of(Unit::Second),
            milli: of(Unit::Milli),
        };
        fields.number(pattern.kind)
    }
}

/// En qué parte está el teclado y lo que se lleva escrito en ella.
#[derive(Clone, Default, Debug)]
pub(crate) struct Typing {
    /// Cuál de las partes, por orden. La que va detrás de la última es el botón que abre el calendario.
    pub at: Option<usize>,
    typed: String,
    typed_time: f64,
}

/// Lo que ha hecho una tecla.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Done {
    /// Nada: no era para este campo.
    Nothing,
    /// Ha cambiado de parte, o la tecla era suya aunque no haya hecho nada.
    Moved,
    /// Ha cambiado lo que hay puesto.
    Changed,
}

/// Un campo mientras se escribe en él.
pub(crate) struct Desk<'a> {
    pub pattern: &'a Pattern,
    pub steps: &'a Steps,
    pub values: &'a mut Values,
    pub typing: &'a mut Typing,
    /// El año en el que estamos, que es por donde se empieza a buscar.
    pub year: i64,
}

/// Lo más pequeño y lo más grande que se puede escribir en una parte.
fn hard_limits(pattern: &Pattern, unit: Unit) -> (i64, i64) {
    match unit {
        Unit::Day => (1, 31),
        Unit::Month => (1, 12),
        Unit::Year => (1, 275_760),
        Unit::Week => (1, 53),
        Unit::Hour if pattern.halves.is_empty() => (0, 23),
        Unit::Hour if pattern.starts_at_zero => (0, 11),
        Unit::Hour => (1, 12),
        Unit::Minute | Unit::Second => (0, 59),
        Unit::Milli => (0, 999),
        Unit::Meridiem => (0, 1),
    }
}

/// Entre qué valores se mueven las flechas: los de `min` y `max` estrechan una parte cuando los dos coinciden en todas las de más arriba.
pub(crate) fn range(pattern: &Pattern, steps: &Steps, unit: Unit) -> (i64, i64) {
    let kind = pattern.kind;
    let hard = hard_limits(pattern, unit);
    if steps.is_reversed() {
        return hard;
    }
    let of = |limit: Option<f64>| limit.map(|n| Fields::of(kind, n));
    let (min, max) = (of(steps.min), of(steps.max));
    if unit == Unit::Year {
        return (min.map_or(hard.0, |f| f.year), max.map_or(hard.1, |f| f.year));
    }
    let Some((min, max)) = min.zip(max) else { return hard };
    let same_year = min.year == max.year;
    let same_month = same_year && min.month == max.month;
    let same_day = same_month && min.day == max.day;
    match unit {
        Unit::Month if same_year => (min.month, max.month),
        Unit::Week if same_year => (min.week, max.week),
        Unit::Day if same_month => (min.day, max.day),
        Unit::Hour if same_day && pattern.halves.is_empty() => (min.hour, max.hour),
        Unit::Minute if same_day && min.hour == max.hour => (min.minute, max.minute),
        _ => hard,
    }
}

/// De cuánto en cuánto cambia una parte de la hora con las flechas, y desde dónde se cuenta.
fn stride(steps: &Steps, unit: Unit) -> (i64, i64) {
    let (own, whole) = match unit {
        Unit::Hour => (3_600_000.0, 86_400_000.0),
        Unit::Minute => (60_000.0, 3_600_000.0),
        Unit::Second => (1000.0, 60_000.0),
        Unit::Milli => (1.0, 1000.0),
        _ => return (1, 0),
    };
    let step = steps.step.unwrap_or(steps.default_step);
    let step = if step % whole == 0.0 { whole } else { step };
    if step < 1.0 || whole % step != 0.0 || step % own != 0.0 {
        return (1, 0);
    }
    ((step / own) as i64, (steps.base / own).floor().rem_euclid(whole / own) as i64)
}

impl Typing {
    /// Se pone en una parte y olvida lo que se llevara escrito.
    pub fn go(&mut self, at: Option<usize>) {
        self.at = at;
        self.typed.clear();
    }

    /// Lo que se está escribiendo en una parte, si no es ya su valor: el cero de «05».
    pub fn pending(&self) -> Option<i64> {
        self.typed.parse().ok()
    }
}

impl Desk<'_> {
    fn unit(&self) -> Option<Unit> {
        self.pattern.units().nth(self.typing.at?)
    }

    fn count(&self) -> usize {
        self.pattern.units().count()
    }

    /// Pasa a la parte de al lado. Devuelve si había otra.
    pub fn step_aside(&mut self, is_back: bool, reaches_button: bool) -> bool {
        let at = self.typing.at.unwrap_or(0);
        let last = self.count() - usize::from(!reaches_button);
        let next = if is_back { at.checked_sub(1) } else { Some(at + 1).filter(|next| *next <= last) };
        if next.is_some() {
            self.typing.go(next);
        }
        next.is_some()
    }

    /// Una tecla con nombre.
    pub fn key(&mut self, key: &str) -> Done {
        if matches!(key, "ArrowLeft" | "ArrowRight") {
            self.step_aside(key == "ArrowLeft", false);
            return Done::Moved;
        }
        let Some(unit) = self.unit() else { return Done::Nothing };
        match key {
            "ArrowUp" | "ArrowDown" => {
                self.typing.typed.clear();
                let value = self.stepped(unit, key == "ArrowUp");
                self.values.set(unit, Some(value));
                Done::Changed
            }
            "Backspace" | "Delete" => {
                self.typing.typed.clear();
                self.values.set(unit, None);
                Done::Changed
            }
            _ => Done::Nothing,
        }
    }

    fn stepped(&self, unit: Unit, is_up: bool) -> i64 {
        let (min, max) = range(self.pattern, self.steps, unit);
        let (step, base) = stride(self.steps, unit);
        let round = |n: i64, is_up: bool| {
            let from = n - base;
            base + if is_up { (from + step - 1).div_euclid(step) } else { from.div_euclid(step) } * step
        };
        let start = |limit: i64, given: Option<f64>| {
            // Sin límite, el año empieza por el de hoy.
            if unit == Unit::Year && given.is_none() { self.year } else { limit }
        };
        let next = match (self.values.get(unit), is_up) {
            (Some(now), true) => now + 1,
            (Some(now), false) => now - 1,
            (None, true) => start(min, self.steps.min),
            (None, false) => start(max, self.steps.max),
        };
        let next = round(next, is_up);
        if (min..=max).contains(&next) {
            next
        } else if is_up {
            round(min, true)
        } else {
            round(max, false)
        }
    }

    /// Una letra o una cifra. `now` es la hora, en milisegundos.
    pub fn write(&mut self, c: char, now: f64) -> Done {
        let Some(unit) = self.unit() else { return Done::Nothing };
        let names = match unit {
            Unit::Month => &self.pattern.months,
            _ => &self.pattern.halves,
        };
        let has_names = unit == Unit::Meridiem || unit == Unit::Month && !self.pattern.months.is_empty();
        let old = *self.values;
        if has_names {
            if now - self.typing.typed_time > PAUSE || self.typing.typed.len() >= LONGEST {
                self.typing.typed.clear();
            }
            self.typing.typed_time = now;
            self.typing.typed.extend(c.to_lowercase());
            let first = i64::from(unit == Unit::Month);
            let chosen = self.values.get(unit).map(|value| (value - first) as usize);
            if let Some(found) = search(names, &self.typing.typed, chosen) {
                self.values.set(unit, Some(found as i64 + first));
            }
        } else {
            let Some(digit) = c.to_digit(10) else { return Done::Moved };
            self.typing.typed.push(char::from(b'0' + digit as u8));
            let typed = self.typing.pending().unwrap_or(0);
            let (min, max) = hard_limits(self.pattern, unit);
            let is_midnight = unit == Unit::Hour && !self.pattern.halves.is_empty() && self.typing.typed == "00";
            let value = match typed {
                _ if is_midnight => Some(if self.pattern.starts_at_zero { 0 } else { 12 }),
                typed if typed < min => None,
                typed => Some(typed.min(max)),
            };
            self.values.set(unit, value);
            let (_, max) = range(self.pattern, self.steps, unit);
            let is_full = self.typing.typed.len() >= max.to_string().len();
            if is_full || typed * 10 > max {
                let is_last = self.typing.at.is_some_and(|at| at + 1 >= self.count());
                if is_last && is_full {
                    self.typing.typed.clear();
                } else {
                    self.step_aside(false, false);
                }
            }
        }
        if *self.values == old { Done::Moved } else { Done::Changed }
    }
}

/// El nombre que empieza por lo escrito. Repetir una letra pasa al siguiente que empiece por ella, y un número elige por orden.
fn search(names: &[String], typed: &str, chosen: Option<usize>) -> Option<usize> {
    let first = typed.chars().next()?;
    let is_repeated = typed.chars().all(|c| c == first);
    let wanted = if is_repeated { &typed[..first.len_utf8()] } else { typed };
    let from = chosen.map_or(0, |at| at + usize::from(is_repeated));
    let starts = |at: &usize| names[*at].to_lowercase().starts_with(wanted);
    let found = (0..names.len()).map(|i| (from + i) % names.len()).find(starts);
    found.or_else(|| typed.parse::<usize>().ok()?.checked_sub(1).filter(|at| *at < names.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Escribe en un campo vacío de ese idioma: `<` y `>` mueven, `+` y `-` suben y bajan, `~` borra. Devuelve lo que se ve y la parte en la que está.
    fn typed(tag: &str, kind: Kind, limits: [&str; 3], keys: &str) -> (String, usize) {
        let html = format!("<input min='{}' max='{}' step='{}'>", limits[0], limits[1], limits[2]);
        let document = faro_html::parse_document(&html, faro_html::Options::default());
        let input = document.descendants(document.root()).find(|n| document.is_html(*n, &faro_dom::names::INPUT));
        let name = ["date", "time", "datetime-local", "month", "week"][kind as usize];
        let steps = Steps::of(&document, input.expect("está"), name).expect("tiene pasos");
        let pattern = Pattern::new(tag, kind, false, false);
        let (mut values, mut typing) = (Values::default(), Typing::default());
        typing.go(Some(0));
        let mut desk = Desk { pattern: &pattern, steps: &steps, values: &mut values, typing: &mut typing, year: 2026 };
        for c in keys.chars() {
            match c {
                '<' => desk.key("ArrowLeft"),
                '>' => desk.key("ArrowRight"),
                '+' => desk.key("ArrowUp"),
                '-' => desk.key("ArrowDown"),
                '~' => desk.key("Delete"),
                c => desk.write(c, 0.0),
            };
        }
        let units = pattern.units().map(|u| values.get(u).map_or_else(|| pattern.blank(u), |v| pattern.text(u, v)));
        (units.collect::<Vec<_>>().join(" "), typing.at.unwrap_or(99))
    }

    const FREE: [&str; 3] = ["", "", ""];

    #[test]
    fn al_llenar_una_parte_se_pasa_a_la_siguiente() {
        assert_eq!(typed("es-ES", Kind::Date, FREE, "3122024"), ("31 02 2024".into(), 2));
        assert_eq!(typed("es-ES", Kind::Date, FREE, "4"), ("04 mm aaaa".into(), 1), "ningún día empieza por cuatro");
        assert_eq!(typed("es-ES", Kind::Date, FREE, "3/4"), ("31 mm aaaa".into(), 1), "la barra no hace nada");
        assert_eq!(typed("en-US", Kind::Date, FREE, "0305"), ("03 05 yyyy".into(), 2));
        assert_eq!(typed("es-ES", Kind::Week, FREE, "542020"), ("53 2020".into(), 1));
    }

    #[test]
    fn las_flechas_dan_la_vuelta_y_respetan_los_limites() {
        assert_eq!(typed("es-ES", Kind::Date, FREE, "-+>+->+"), ("01 12 2026".into(), 2));
        let near = ["2024-02-10", "2024-02-20", ""];
        assert_eq!(typed("es-ES", Kind::Date, near, "+>+>+"), ("10 02 2024".into(), 2));
        assert_eq!(typed("es-ES", Kind::Date, near, "+-"), ("20 mm aaaa".into(), 0));
        assert_eq!(typed("es-ES", Kind::Time, ["", "", "900"], "+>+++"), ("00 30".into(), 1));
        assert_eq!(typed("es-ES", Kind::Time, ["10:07", "", "900"], "+>+"), ("00 07".into(), 1));
        assert_eq!(typed("es-ES", Kind::Date, FREE, "12~+"), ("12 01 aaaa".into(), 1));
    }

    #[test]
    fn los_nombres_se_buscan_por_como_empiezan() {
        assert_eq!(typed("es-ES", Kind::Month, FREE, "s"), ("septiembre ----".into(), 0));
        assert_eq!(typed("es-ES", Kind::Month, FREE, "jul"), ("julio ----".into(), 0));
        assert_eq!(typed("es-ES", Kind::Month, FREE, "mm"), ("mayo ----".into(), 0));
        assert_eq!(typed("es-ES", Kind::Month, FREE, "12"), ("diciembre ----".into(), 0));
        assert_eq!(typed("es-ES", Kind::Month, FREE, "x"), ("---------- ----".into(), 0));
        assert_eq!(typed("en-US", Kind::Time, FREE, "953p"), ("09 53 PM".into(), 2));
        assert_eq!(typed("en-US", Kind::Time, FREE, "00"), ("12 -- --".into(), 1), "la medianoche son las doce");
    }

    #[test]
    fn con_doce_horas_se_guarda_la_de_verdad() {
        let pattern = Pattern::new("en-US", Kind::Time, false, false);
        for (text, shown) in [("00:05", "12 AM"), ("12:05", "12 PM"), ("23:05", "11 PM")] {
            let values = Values::of(Kind::Time, text).on_clock(&pattern);
            let of = |unit| pattern.text(unit, values.get(unit).expect("está"));
            assert_eq!(format!("{} {}", of(Unit::Hour), of(Unit::Meridiem)), shown);
            assert_eq!(values.number(&pattern), parse(Kind::Time, text));
        }
    }

    #[test]
    fn teclear_sin_parar_no_desborda_nada() {
        let long = "9".repeat(500);
        for kind in [Kind::Date, Kind::Time, Kind::DateTime, Kind::Month, Kind::Week] {
            for limits in [FREE, ["0001-01-01", "275760-09-13", "1e300"], ["mal", "mal", "-5"], ["", "", "1e-300"]] {
                let _ = typed("en-US", kind, limits, &format!("{long}+-<<<{long}~~--"));
            }
        }
    }
}
