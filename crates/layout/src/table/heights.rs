//! Alto de las filas (CSS Tables 3 §3.13).

use faro_base::Lu;

/// Una fila mientras se decide lo que mide.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) struct Row {
    pub height: Lu,
    /// Lo que hay de su borde superior a la línea base común de sus celdas.
    pub baseline: Lu,
    /// Porcentaje de la altura de la tabla.
    pub percent: Option<f32>,
    /// Ella o alguna de sus celdas tiene una altura en píxeles o en porcentaje.
    pub is_sized: bool,
    /// En ella empieza una celda que ocupa varias filas.
    pub starts_span: bool,
}

/// Reparte `amount` según unos pesos, o a partes iguales si no se dan. Lo que se pierde al redondear va a la última fila.
fn share(rows: &mut [Row], which: &[usize], amount: Lu, weight: Option<&dyn Fn(&Row) -> Lu>) {
    let total: Lu = weight.map_or(Lu::ZERO, |w| which.iter().map(|i| w(&rows[*i])).sum());
    let mut left = amount;
    for (n, i) in which.iter().enumerate() {
        let part = match weight {
            _ if n + 1 == which.len() => left,
            Some(weight) => amount.mul_div(weight(&rows[*i]), total),
            None => amount / i32::try_from(which.len()).unwrap_or(i32::MAX),
        };
        rows[*i].height += part;
        left -= part;
    }
}

/// Estira unas filas seguidas hasta que midan `wanted` entre todas, separaciones incluidas. Si ya miden más, no hace nada.
///
/// `percent_of` es la altura a la que se refieren los porcentajes, si se conoce. `for_span` dice que se está haciendo sitio para una celda que
/// las ocupa todas, y no llenando la tabla: entonces cambian las filas preferidas.
pub(super) fn stretch(rows: &mut [Row], wanted: Lu, spacing: Lu, percent_of: Option<Lu>, for_span: bool) {
    let gaps = spacing * i32::try_from(rows.len().saturating_sub(1)).unwrap_or(i32::MAX);
    let mut extra = wanted - gaps - rows.iter().map(|r| r.height).sum();
    if rows.is_empty() || extra <= Lu::ZERO {
        return;
    }
    let deficit = |row: &Row| match (row.percent, percent_of) {
        (Some(percent), Some(base)) => (base.percent(percent) - row.height).non_negative(),
        _ => Lu::ZERO,
    };
    let is_sized = |row: &Row| row.is_sized && (row.percent.is_none() || percent_of.is_some());
    let pick = |rows: &[Row], wanted: &dyn Fn(usize, &Row) -> bool| -> Vec<usize> {
        rows.iter().enumerate().filter(|(i, r)| wanted(*i, r)).map(|(i, _)| i).collect()
    };

    // 1. Las de porcentaje, hasta su porcentaje.
    let short = pick(rows, &|_, r| deficit(r) > Lu::ZERO);
    let filled: Vec<bool> = rows.iter().map(|r| r.height > Lu::ZERO || deficit(r) > Lu::ZERO).collect();
    if !short.is_empty() {
        let part = extra.min(short.iter().map(|i| deficit(&rows[*i])).sum());
        share(rows, &short, part, Some(&deficit));
        extra -= part;
        if extra <= Lu::ZERO {
            return;
        }
    }
    // 2. Si otra celda que ocupa varias filas empieza a media altura, lo que falta va a la fila en la que empieza.
    let starts = pick(rows, &|i, r| for_span && i > 0 && r.starts_span);
    if !starts.is_empty() {
        return share(rows, &starts, extra, None);
    }
    // 3. Las que tienen algo y no una altura propia, según lo que ya miden.
    let free = pick(rows, &|i, r| filled[i] && !is_sized(r));
    if !free.is_empty() {
        return share(rows, &free, extra, Some(&|r| r.height));
    }
    // 4. Las vacías. Aquí todas están vacías o tienen altura propia.
    let empty = pick(rows, &|i, _| !filled[i]);
    if !empty.is_empty() {
        if !for_span {
            let free = pick(rows, &|i, r| !filled[i] && !is_sized(r));
            return share(rows, if free.is_empty() { &empty } else { &free }, extra, None);
        }
        if empty.len() == rows.len() {
            return share(rows, &empty[empty.len() - 1..], extra, None);
        }
    }
    // 5. Todas las que miden algo.
    let all = pick(rows, &|i, _| filled[i]);
    share(rows, &all, extra, Some(&|r| r.height));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(height: i32) -> Row {
        Row { height: Lu::px(height), ..Row::default() }
    }

    fn sized(height: i32) -> Row {
        Row { is_sized: true, ..row(height) }
    }

    fn run(rows: &[Row], wanted: i32, for_span: bool) -> Vec<f32> {
        let mut rows = rows.to_vec();
        stretch(&mut rows, Lu::px(wanted), Lu::ZERO, Some(Lu::px(wanted)), for_span);
        rows.iter().map(|r| r.height.to_f32()).collect()
    }

    #[test]
    fn lo_que_sobra_va_a_las_filas_sin_altura_propia() {
        assert_eq!(run(&[row(10), row(30)], 80, false), [20.0, 60.0]);
        assert_eq!(run(&[sized(10), row(30)], 80, false), [10.0, 70.0]);
        assert_eq!(run(&[sized(10), row(0)], 80, false), [10.0, 70.0], "también si está vacía");
        assert_eq!(run(&[sized(10), sized(30)], 80, false), [20.0, 60.0], "si todas la tienen, crecen igual");
        assert_eq!(run(&[row(0), row(0)], 80, false), [40.0, 40.0]);
        assert_eq!(run(&[row(50), row(50)], 80, false), [50.0, 50.0], "nunca encogen");
    }

    #[test]
    fn los_porcentajes_se_llenan_primero() {
        let half = Row { percent: Some(50.0), is_sized: true, ..row(10) };
        assert_eq!(run(&[half, row(10)], 100, false), [50.0, 50.0]);
        assert_eq!(run(&[half, row(70)], 100, false), [30.0, 70.0], "hasta donde llegue");
    }

    #[test]
    fn una_celda_de_varias_filas() {
        // 60 de alto sobre dos filas de 10, separadas 3: lo comprobado en Chromium.
        let mut rows = [Row { starts_span: true, ..row(10) }, row(10)];
        stretch(&mut rows, Lu::px(60), Lu::px(3), None, true);
        assert_eq!(rows.map(|r| r.height.to_f32()), [28.5, 28.5]);
        assert_eq!(run(&[row(0), row(0)], 40, true), [0.0, 40.0], "si todas están vacías, la última");
        let later = Row { starts_span: true, ..row(10) };
        assert_eq!(run(&[row(10), later, row(10)], 60, true), [10.0, 40.0, 10.0]);
    }
}
