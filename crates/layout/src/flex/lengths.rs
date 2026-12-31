//! Reparto del espacio de una línea entre sus elementos (CSS Flexible Box 1 §9.7).

use faro_base::Lu;

/// Un elemento, visto solo a lo largo de la línea. Las medidas son de la caja de borde.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Flexible {
    /// Tamaño del que se parte.
    pub base: Lu,
    pub min: Lu,
    pub max: Lu,
    /// Borde y relleno: no se encogen, así que no cuentan para repartir lo que falta.
    pub insets: Lu,
    pub margins: Lu,
    pub grow: f32,
    pub shrink: f32,
}

impl Flexible {
    /// Tamaño de partida ya entre sus límites. Si se contradicen, manda el mínimo.
    pub fn hypothetical(&self) -> Lu {
        self.clamp(self.base)
    }

    fn clamp(&self, size: Lu) -> Lu {
        size.min(self.max).max(self.min).max(self.insets)
    }
}

/// Tamaños definitivos de los elementos de una línea de ancho `available`, sin contar los huecos.
pub(super) fn resolve(items: &[Flexible], available: Lu) -> Vec<Lu> {
    let total: Lu = items.iter().map(|i| i.hypothetical() + i.margins).sum();
    let grows = total < available;
    let factor = |item: &Flexible| f64::from(if grows { item.grow } else { item.shrink });

    // Los que no se pueden mover en la dirección que toca quedan fijos desde el principio.
    let mut fixed: Vec<Option<Lu>> = items
        .iter()
        .map(|item| {
            let size = item.hypothetical();
            let stuck = factor(item) == 0.0 || if grows { item.base > size } else { item.base < size };
            stuck.then_some(size)
        })
        .collect();
    let free = |fixed: &[Option<Lu>]| {
        available - items.iter().zip(fixed).map(|(item, size)| size.unwrap_or(item.base) + item.margins).sum()
    };
    let initial = free(&fixed);

    while fixed.iter().any(Option::is_none) {
        let loose = || items.iter().zip(&fixed).filter(|(_, size)| size.is_none()).map(|(item, _)| item);
        let mut remaining = f64::from(free(&fixed).raw());
        let sum: f64 = loose().map(factor).sum();
        if sum < 1.0 {
            // Con factores que no llegan a uno no se reparte todo: `flex-grow: 0.5` se queda con la mitad.
            let part = f64::from(initial.raw()) * sum;
            if part.abs() < remaining.abs() {
                remaining = part;
            }
        }
        // Lo que falta se quita en proporción al tamaño: si no, los pequeños desaparecerían antes que los grandes.
        let weight = |item: &Flexible| {
            let inner = f64::from((item.base - item.insets).non_negative().raw());
            if grows { f64::from(item.grow) } else { f64::from(item.shrink) * inner }
        };
        let mut weights: f64 = loose().map(weight).sum();

        // Cada uno se lleva su parte de lo que queda, empezando por el último. Así lo que se pierde al redondear pasa al siguiente y la línea se llena
        // justa, y además sale lo mismo que en Chromium.
        let mut violation = 0i64;
        let mut sizes: Vec<Option<(Lu, Lu)>> = vec![None; items.len()];
        remaining = remaining.trunc();
        for i in (0..items.len()).rev().filter(|i| fixed[*i].is_none()) {
            let item = &items[i];
            let share = if weights > 0.0 { (remaining * weight(item) / weights + 0.5).floor() } else { 0.0 };
            remaining -= share;
            weights -= weight(item);
            let wanted = item.base + Lu::from_raw(share as i32);
            let clamped = item.clamp(wanted);
            violation += i64::from(clamped.raw()) - i64::from(wanted.raw());
            sizes[i] = Some((wanted, clamped));
        }
        for (slot, sizes) in fixed.iter_mut().zip(sizes) {
            let Some((wanted, clamped)) = sizes else { continue };
            // Se fijan los que han chocado con un límite en el sentido en el que más se choca, y se vuelve a repartir.
            let done = match violation {
                0 => true,
                v if v > 0 => clamped > wanted,
                _ => clamped < wanted,
            };
            if done {
                *slot = Some(clamped);
            }
        }
    }
    fixed.into_iter().map(Option::unwrap_or_default).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(base: i32, grow: f32, shrink: f32) -> Flexible {
        Flexible { base: Lu::px(base), max: Lu::MAX, grow, shrink, ..Flexible::default() }
    }

    fn run(items: &[Flexible], available: i32) -> Vec<i32> {
        resolve(items, Lu::px(available)).into_iter().map(Lu::floor).collect()
    }

    #[test]
    fn lo_que_sobra_se_reparte_segun_flex_grow() {
        assert_eq!(run(&[item(0, 1.0, 1.0), item(0, 2.0, 1.0)], 300), [100, 200]);
        assert_eq!(run(&[item(50, 1.0, 1.0), item(50, 0.0, 1.0)], 300), [250, 50]);
        assert_eq!(run(&[item(50, 0.0, 1.0)], 300), [50]);
    }

    #[test]
    fn con_factores_que_no_llegan_a_uno_sobra_sitio() {
        assert_eq!(run(&[item(0, 0.25, 1.0), item(0, 0.25, 1.0)], 400), [100, 100]);
    }

    #[test]
    fn lo_que_falta_se_quita_en_proporcion_al_tamano() {
        assert_eq!(run(&[item(100, 0.0, 1.0), item(300, 0.0, 1.0)], 200), [50, 150]);
        assert_eq!(run(&[item(100, 0.0, 0.0), item(300, 0.0, 1.0)], 200), [100, 100]);
    }

    #[test]
    fn el_borde_y_el_relleno_no_se_encogen() {
        let padded = Flexible { insets: Lu::px(40), ..item(100, 0.0, 1.0) };
        // Encogen 60 y 100: la proporción sale del contenido.
        assert_eq!(run(&[padded, item(100, 0.0, 1.0)], 120), [70, 50]);
        assert_eq!(run(&[padded], 10), [40]);
    }

    #[test]
    fn al_chocar_con_un_limite_el_resto_va_para_los_demas() {
        let capped = Flexible { max: Lu::px(50), ..item(0, 1.0, 1.0) };
        assert_eq!(run(&[capped, item(0, 1.0, 1.0)], 300), [50, 250]);
        let floored = Flexible { min: Lu::px(180), ..item(200, 0.0, 1.0) };
        assert_eq!(run(&[floored, item(200, 0.0, 1.0)], 300), [180, 120]);
        // Mínimo mayor que el máximo: manda el mínimo.
        let both = Flexible { min: Lu::px(80), max: Lu::px(50), ..item(0, 1.0, 1.0) };
        assert_eq!(run(&[both, item(0, 1.0, 1.0)], 300), [80, 220]);
    }

    #[test]
    fn numeros_absurdos_no_cuelgan_el_reparto() {
        faro_base::rng::check("repartos", 2000, |rng| {
            let any = |rng: &mut faro_base::Rng| {
                let raw = rng.between(i32::MIN.into(), i32::MAX.into()) >> rng.below(32);
                Lu::from_raw(raw as i32)
            };
            let factor = |rng: &mut faro_base::Rng| *rng.pick(&[0.0, 0.3, 1.0, 1e30]);
            let items: Vec<Flexible> = (0..rng.below(6))
                .map(|_| Flexible {
                    base: any(rng),
                    min: any(rng).non_negative(),
                    max: any(rng).non_negative(),
                    insets: any(rng).non_negative(),
                    margins: any(rng),
                    grow: factor(rng),
                    shrink: factor(rng),
                })
                .collect();
            assert_eq!(resolve(&items, any(rng)).len(), items.len());
        });
    }
}
