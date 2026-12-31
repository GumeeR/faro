//! Ancho de las columnas (CSS Tables 3 §3.9 y §3.10, CSS 2 §17.5.2).
//!
//! La norma deja mucho sin decir y los navegadores se han puesto de acuerdo entre ellos. La idea común son cuatro **repartos de tanteo**, de
//! menor a mayor: todas las columnas a su mínimo; las de porcentaje, a su porcentaje; las de medida fija, a su medida; y las demás, a lo que
//! pide su contenido. El ancho de la tabla cae entre dos de ellos, y solo crece la clase de columna que los diferencia.

use faro_base::Lu;

/// El ancho que se usa cuando los porcentajes no dejan ninguno finito.
pub(super) const WIDEST: Lu = Lu::px(1_000_000);

/// Lo que pide una celda, o lo que dice un `<col>`. Es la caja de borde.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) struct Wanted {
    pub min: Lu,
    pub max: Lu,
    /// Porcentaje del ancho de la tabla.
    pub percent: Option<f32>,
    /// Tiene un ancho en píxeles.
    pub fixed: bool,
    /// Borde y relleno, que se suman al porcentaje en las tablas de reparto fijo.
    pub percent_extra: Lu,
}

/// Una columna.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Column {
    pub min: Lu,
    pub max: Lu,
    pub percent: Option<f32>,
    pub fixed: bool,
    pub percent_extra: Lu,
    /// Ninguna celda empieza en ella: solo la cruzan las que vienen de antes, y entonces no ocupa nada ni lleva separación.
    pub is_spanned: bool,
}

impl Column {
    /// Una columna en la que todavía no ha aparecido nada.
    pub const EMPTY: Column =
        Column { min: Lu::ZERO, max: Lu::ZERO, percent: None, fixed: false, percent_extra: Lu::ZERO, is_spanned: true };

    /// Hace sitio para una celda que solo ocupa esta columna, o para lo que dice su `<col>`.
    pub fn include(&mut self, cell: &Wanted) {
        self.is_spanned = false;
        if cell.min >= self.min {
            self.percent_extra = cell.percent_extra;
        }
        // Lo que pida sin partirse una celda corriente no ensancha una columna con ancho propio; su mínimo, sí.
        let wanted = if self.fixed && !cell.fixed { cell.min } else { cell.max };
        self.max = if cell.fixed && !self.fixed { wanted.max(self.min) } else { self.max.max(wanted) };
        self.min = self.min.max(cell.min);
        self.max = self.max.max(self.min);
        self.percent = match (self.percent, cell.percent) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        self.fixed |= cell.fixed;
    }

    fn percent_width(&self, percent: f32, table: Lu) -> Lu {
        (table.percent(percent) + self.percent_extra).max(self.min)
    }
}

/// Reparte `amount` en proporción a unos pesos, o a partes iguales si todos son cero. Lo que se pierde al redondear va al último.
fn share(amount: Lu, weights: &[(usize, Lu)], mut add: impl FnMut(usize, Lu)) {
    let total: i64 = weights.iter().map(|w| i64::from(w.1.raw())).sum();
    let mut left = amount;
    for (n, (i, weight)) in weights.iter().enumerate() {
        let part = if n + 1 == weights.len() {
            left
        } else if total > 0 {
            Lu::from_raw((i64::from(amount.raw()) * i64::from(weight.raw()) / total) as i32)
        } else {
            amount / i32::try_from(weights.len()).unwrap_or(i32::MAX)
        };
        left -= part;
        add(*i, part);
    }
}

/// Anchos de las columnas cuando la tabla deja `target` para ellas. Con `grows_fixed`, las de medida fija se pueden pasar de ella si no queda
/// otra a la que darle lo que sobra.
pub(super) fn distribute(columns: &[Column], target: Lu, grows_fixed: bool) -> Vec<Lu> {
    #[derive(Clone, Copy, PartialEq)]
    enum Class {
        Percent(Lu),
        Fixed,
        Auto,
    }
    let shown = || columns.iter().enumerate().filter(|(_, c)| !c.is_spanned);
    let least: Lu = shown().map(|(_, c)| c.min).sum();
    let target = target.max(least);
    let class = |c: &Column| match c.percent {
        Some(percent) => Class::Percent(c.percent_width(percent, target)),
        None if c.fixed => Class::Fixed,
        None => Class::Auto,
    };

    // Los tres tanteos que siguen al mínimo. Cada uno cambia lo que mide una clase de columna.
    let with_percent = |c: &Column| if let Class::Percent(width) = class(c) { width } else { c.min };
    let with_fixed = |c: &Column| if class(c) == Class::Fixed { c.max } else { with_percent(c) };
    let with_auto = |c: &Column| if class(c) == Class::Auto { c.max } else { with_fixed(c) };
    let total = |guess: &dyn Fn(&Column) -> Lu| shown().map(|(_, c)| guess(c)).sum::<Lu>();

    let mut out = vec![Lu::ZERO; columns.len()];
    let mut grow = |from: &dyn Fn(&Column) -> Lu, to: &dyn Fn(&Column) -> Lu, grows: &dyn Fn(&Class) -> bool| {
        for (i, c) in shown() {
            out[i] = from(c);
        }
        let weights: Vec<_> = shown().filter(|(_, c)| grows(&class(c))).map(|(i, c)| (i, to(c) - from(c))).collect();
        share(target - total(from), &weights, |i, part| out[i] += part);
    };
    if target <= least {
        for (i, c) in shown() {
            out[i] = c.min;
        }
    } else if target <= total(&with_percent) {
        grow(&|c| c.min, &with_percent, &|c| matches!(c, Class::Percent(_)));
    } else if target <= total(&with_fixed) {
        grow(&with_percent, &with_fixed, &|c| *c == Class::Fixed);
    } else if target == total(&with_auto) {
        // Justo lo que pide el contenido, como pasa en cualquier tabla sin ancho: sin cuentas que puedan partir una palabra por un redondeo.
        for (i, c) in shown() {
            out[i] = with_auto(c);
        }
    } else if target < total(&with_auto) {
        grow(&with_fixed, &with_auto, &|c| *c == Class::Auto);
    } else {
        // Sobra sitio: para las columnas corrientes; si no hay, para las fijas; y si tampoco, para las de porcentaje.
        for (i, c) in shown() {
            out[i] = with_auto(c);
        }
        let of = |wanted: &dyn Fn(&Class) -> bool, weight: &dyn Fn(&Column) -> Lu| {
            shown().filter(|(_, c)| wanted(&class(c))).map(|(i, c)| (i, weight(c))).collect::<Vec<_>>()
        };
        let auto = of(&|c| *c == Class::Auto, &|c| c.max);
        let fixed = of(&|c| *c == Class::Fixed, &|c| c.max);
        let percent = of(&|c| matches!(c, Class::Percent(_)), &|c| Lu::from_f32(c.percent.unwrap_or(0.0)));
        let extra = target - total(&with_auto);
        let growing = if !auto.is_empty() {
            auto
        } else if grows_fixed && !fixed.is_empty() {
            fixed
        } else {
            percent
        };
        share(extra, &growing, |i, part| out[i] += part);
    }
    out
}

/// Reparte entre las columnas que cruza lo que pide una celda ancha. `spacing` es la separación entre dos columnas.
pub(super) fn include_spanning(columns: &mut [Column], cell: &Wanted, spacing: Lu) {
    let shown = columns.iter().filter(|c| !c.is_spanned).count();
    let inner = spacing * i32::try_from(shown.saturating_sub(1)).unwrap_or(i32::MAX);
    if let Some(percent) = cell.percent {
        let taken: f32 = columns.iter().filter_map(|c| c.percent).sum();
        let extra = percent - taken;
        let free: Vec<usize> =
            (0..columns.len()).filter(|i| !columns[*i].is_spanned && columns[*i].percent.is_none()).collect();
        if extra > 0.0 {
            // El porcentaje que falta, para las que no tienen, según lo que piden.
            let total: Lu = free.iter().map(|i| columns[*i].max).sum();
            for i in &free {
                let part =
                    if total > Lu::ZERO { columns[*i].max.to_f32() / total.to_f32() } else { 1.0 / free.len() as f32 };
                columns[*i].percent = Some(extra * part);
            }
        }
    }
    let min = distribute(columns, (cell.min - inner).non_negative(), cell.fixed);
    for (column, width) in columns.iter_mut().zip(min) {
        column.min = column.min.max(width);
        column.max = column.max.max(column.min);
    }
    let max = distribute(columns, (cell.max - inner).non_negative(), cell.fixed);
    for (column, width) in columns.iter_mut().zip(max) {
        column.max = column.max.max(width);
    }
}

/// Los porcentajes no pueden sumar más de cien: los que se pasan se quedan con lo que dejan los de delante, y puede que con nada.
pub(super) fn cap_percentages(columns: &mut [Column]) {
    let mut left = 100.0f32;
    for percent in columns.iter_mut().filter_map(|c| c.percent.as_mut()) {
        *percent = percent.min(left);
        left -= *percent;
    }
}

/// Anchos de las columnas con `table-layout: fixed`: el contenido no cuenta.
pub(super) fn distribute_fixed(columns: &[Column], target: Lu) -> Vec<Lu> {
    let (mut fixed, mut percent, mut auto) = (Vec::new(), Vec::new(), Vec::new());
    for (i, c) in columns.iter().enumerate() {
        match c.percent {
            Some(p) => percent.push((i, c.percent_width(p, target))),
            // Una columna de ancho cero se trata como si no dijera nada, en todos los navegadores.
            None if c.fixed && c.max > Lu::ZERO => fixed.push((i, c.max)),
            None => auto.push((i, Lu::ZERO)),
        }
    }
    let sum = |list: &[(usize, Lu)]| list.iter().map(|x| x.1).sum::<Lu>();

    let mut out = vec![Lu::ZERO; columns.len()];
    let mut left = target;
    // Primero las fijas, en lo que dejan libre las de porcentaje, y luego estas. Encogen si no caben, y crecen si no hay columnas corrientes
    // que se lleven lo que sobra.
    let steps = [(&fixed, (target - sum(&percent)).non_negative(), target), (&percent, Lu::MAX, Lu::MAX)];
    for (list, room, limit) in steps {
        if list.is_empty() || left <= Lu::ZERO {
            continue;
        }
        let (room, limit, wanted) = (room.min(left), limit.min(left), sum(list));
        let given = if wanted > limit || (wanted < room && auto.is_empty()) { room } else { wanted };
        share(given, list, |i, part| out[i] = part);
        left -= given;
    }
    if left > Lu::ZERO {
        share(left, &auto, |i, part| out[i] = part);
    }
    out
}

/// Anchos mínimo y máximo de todas las columnas juntas, sin separaciones. Con `percentages`, el máximo es tan grande que cada columna puede
/// medir a la vez lo que pide su contenido y su porcentaje de la tabla.
pub(super) fn totals(columns: &[Column], is_fixed_layout: bool, percentages: bool) -> (Lu, Lu) {
    let shown = || columns.iter().filter(|c| !c.is_spanned);
    let least = |c: &Column| if is_fixed_layout && c.fixed && c.percent.is_none() { c.max } else { c.min };
    let min: Lu = shown().map(least).sum();
    let mut max: Lu = shown().map(|c| c.max).sum();
    let percent: f32 = shown().filter_map(|c| c.percent).sum::<f32>().min(100.0);
    if percentages && percent > 0.0 {
        let limit = |width: f64| if width < f64::from(WIDEST.to_f32()) { Lu::from_f32(width as f32) } else { WIDEST };
        for c in shown() {
            if let Some(own) = c.percent.filter(|p| *p > 0.0) {
                max = max.max(limit(100.0 / f64::from(own) * f64::from((c.max - c.percent_extra).to_f32())));
            }
        }
        let others: Lu = shown().filter(|c| c.percent.is_none_or(|p| p <= 0.0)).map(|c| c.max).sum();
        if others > Lu::ZERO {
            max = max.max(if percent >= 100.0 {
                WIDEST
            } else {
                limit(100.0 / f64::from(100.0 - percent) * f64::from(others.to_f32()))
            });
        }
    }
    (min, max.max(min))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto(min: i32, max: i32) -> Column {
        Column { min: Lu::px(min), max: Lu::px(max), is_spanned: false, ..Column::EMPTY }
    }

    fn fixed(min: i32, width: i32) -> Column {
        Column { fixed: true, ..auto(min, width) }
    }

    fn percent(min: i32, max: i32, percent: f32) -> Column {
        Column { percent: Some(percent), ..auto(min, max) }
    }

    fn run(columns: &[Column], target: i32) -> Vec<i32> {
        distribute(columns, Lu::px(target), true).into_iter().map(Lu::round).collect()
    }

    #[test]
    fn cada_ancho_de_tabla_hace_crecer_a_una_clase_de_columna() {
        let columns = [auto(20, 120), fixed(10, 60), percent(10, 30, 25.0)];
        assert_eq!(run(&columns, 10), [20, 10, 10], "nunca menos del mínimo");
        assert_eq!(run(&columns, 60), [20, 25, 15], "la cuarta parte de 60, y lo que queda es para la fija");
        assert_eq!(run(&columns, 200), [90, 60, 50]);
        assert_eq!(run(&columns, 400), [240, 60, 100], "lo que sobra, para la corriente");
    }

    #[test]
    fn las_corrientes_crecen_segun_lo_que_piden() {
        assert_eq!(run(&[auto(10, 100), auto(10, 300)], 800), [200, 600]);
        assert_eq!(
            run(&[auto(10, 110), auto(10, 310)], 220),
            [60, 160],
            "entre el mínimo y el máximo cuenta la diferencia"
        );
        assert_eq!(run(&[auto(0, 0), auto(0, 0)], 100), [50, 50], "si nadie pide nada, a partes iguales");
    }

    #[test]
    fn sin_columnas_corrientes_crecen_las_demas() {
        assert_eq!(run(&[fixed(10, 50), fixed(10, 100)], 300), [100, 200]);
        assert_eq!(run(&[percent(0, 0, 20.0), percent(0, 0, 30.0)], 100), [40, 60]);
        let unforced = distribute(&[fixed(10, 50), fixed(10, 100)], Lu::px(300), false);
        assert_eq!(unforced, [Lu::px(50), Lu::px(100)], "una celda ancha sin medida propia no las estira");
    }

    #[test]
    fn una_celda_ancha_reparte_lo_que_falta() {
        let mut columns = [auto(20, 40), auto(20, 80)];
        let cell = Wanted { min: Lu::px(100), max: Lu::px(250), ..Wanted::default() };
        include_spanning(&mut columns, &cell, Lu::px(10));
        // 90 de mínimo entre los 40 y los 120 que ya había: crecen según su diferencia (20 y 60).
        assert_eq!(columns.map(|c| c.min.round()), [33, 58]);
        assert_eq!(columns.iter().map(|c| c.max).sum::<Lu>().round(), 240);
        let mut columns = [Column::EMPTY, auto(0, 0)];
        include_spanning(&mut columns, &cell, Lu::px(10));
        assert_eq!(columns.map(|c| c.min.round()), [0, 100], "por una columna que nadie empieza no hay separación");
    }

    #[test]
    fn el_porcentaje_de_una_celda_ancha_es_de_las_columnas_que_no_tienen() {
        let mut columns = [percent(0, 10, 10.0), auto(0, 30), auto(0, 10)];
        include_spanning(&mut columns, &Wanted { percent: Some(50.0), ..Wanted::default() }, Lu::ZERO);
        assert_eq!(columns.map(|c| c.percent), [Some(10.0), Some(30.0), Some(10.0)]);
    }

    #[test]
    fn el_maximo_deja_que_los_porcentajes_se_cumplan() {
        assert_eq!(
            totals(&[percent(0, 50, 25.0), auto(0, 30)], false, true).1,
            Lu::px(200),
            "50 es la cuarta parte de 200"
        );
        assert_eq!(totals(&[percent(0, 0, 50.0), auto(0, 30)], false, true).1, Lu::px(60));
        assert_eq!(totals(&[percent(0, 0, 100.0), auto(0, 30)], false, true).1, WIDEST);
        assert_eq!(totals(&[percent(0, 50, 25.0), auto(0, 30)], false, false).1, Lu::px(80));
    }

    #[test]
    fn reparto_fijo() {
        let run = |columns: &[Column], target| -> Vec<i32> {
            distribute_fixed(columns, Lu::px(target)).into_iter().map(Lu::round).collect()
        };
        let none = auto(0, 0);
        assert_eq!(run(&[fixed(0, 60), percent(0, 0, 20.0), none], 300), [60, 60, 180]);
        assert_eq!(run(&[none, none, none], 300), [100, 100, 100]);
        assert_eq!(run(&[fixed(0, 50), fixed(0, 100)], 300), [100, 200], "sin otras, crecen");
        assert_eq!(run(&[fixed(0, 200), fixed(0, 200), none], 300), [150, 150, 0], "si no caben, encogen");
        assert_eq!(run(&[fixed(0, 0), fixed(0, 100)], 300), [200, 100], "cero es como no decir nada");
        assert_eq!(run(&[percent(0, 0, 25.0), percent(0, 0, 25.0)], 300), [150, 150]);
    }

    #[test]
    fn numeros_al_azar_llenan_el_ancho_y_respetan_los_minimos() {
        faro_base::rng::check("columnas", 2000, |rng| {
            let columns: Vec<Column> = (0..1 + rng.below(6))
                .map(|_| {
                    let min = Lu::from_raw(rng.below(8000) as i32);
                    Column {
                        min,
                        max: min + Lu::from_raw(rng.below(20_000) as i32),
                        percent: rng.chance(0.3).then(|| rng.f32() * 60.0),
                        fixed: rng.chance(0.3),
                        percent_extra: Lu::ZERO,
                        is_spanned: rng.chance(0.1),
                    }
                })
                .collect();
            let target = Lu::from_raw(rng.below(60_000) as i32);
            let out = distribute(&columns, target, true);
            let least: Lu = columns.iter().filter(|c| !c.is_spanned).map(|c| c.min).sum();
            for (c, width) in columns.iter().zip(&out) {
                assert!(if c.is_spanned { *width == Lu::ZERO } else { *width >= c.min }, "{columns:?} {out:?}");
            }
            if columns.iter().any(|c| !c.is_spanned) {
                assert_eq!(out.iter().copied().sum::<Lu>(), target.max(least), "{columns:?} {out:?}");
            }
        });
    }
}
