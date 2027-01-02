//! Colocación automática (CSS Grid 2 §8.5).
//!
//! Se trabaja con los ejes de `grid-auto-flow`: el **mayor** es el de las filas si se rellena por filas, y el **menor**, el otro.

use faro_base::hash::HashMap;

use super::lines::{MAX_TRACKS, Placement};

/// Pistas que ocupa un elemento en los dos ejes, con el final sin entrar.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) struct Area {
    pub major: (i32, i32),
    pub minor: (i32, i32),
}

/// Tramos ocupados de una pista, en orden. Los que se tocan se juntan: entre ellos no cabe nada.
#[derive(Clone, Default, Debug)]
struct Runs(Vec<(i32, i32)>);

impl Runs {
    fn add(&mut self, (start, end): (i32, i32)) {
        let from = self.0.partition_point(|run| run.1 < start);
        let to = self.0.partition_point(|run| run.0 <= end).max(from);
        let start = self.0[from..to].first().map_or(start, |run| run.0.min(start));
        let end = self.0[from..to].last().map_or(end, |run| run.1.max(end));
        self.0.splice(from..to, [(start, end)]);
    }

    /// Final del último tramo que estorba.
    fn obstacle(&self, (start, end): (i32, i32)) -> Option<i32> {
        let last = self.0[..self.0.partition_point(|run| run.0 < end)].last()?;
        (last.1 > start).then_some(last.1)
    }
}

/// Lo ocupado hasta ahora.
///
/// Es un árbol de segmentos sobre las pistas del eje mayor: un elemento que cruza miles de ellas se apunta en unos pocos nodos, y preguntar por
/// una zona también mira pocos. El nodo 1 es la raíz y los hijos del `n` son `2n` y `2n + 1`.
#[derive(Default)]
struct Occupied {
    nodes: HashMap<u32, Node>,
}

#[derive(Default)]
struct Node {
    /// Lo que ocupan los elementos que cruzan todas las pistas del nodo.
    whole: Runs,
    /// Lo que ocupan todos los que cruzan alguna.
    any: Runs,
}

/// Hojas del árbol: caben todas las pistas que se admiten a los dos lados de la primera, y lo que se salga por el elemento más largo.
const LEAVES: u32 = 1 << 17;

impl Occupied {
    /// Los nodos que, juntos, son justo esas pistas.
    fn cover(tracks: (i32, i32)) -> impl Iterator<Item = u32> {
        let leaf = |track: i32| (track.saturating_add(LEAVES as i32 / 2)).clamp(0, LEAVES as i32) as u32 + LEAVES;
        let (mut from, mut to) = (leaf(tracks.0), leaf(tracks.1));
        let mut found = Vec::with_capacity(4);
        while from < to {
            if from % 2 == 1 {
                found.push(from);
                from += 1;
            }
            if to % 2 == 1 {
                to -= 1;
                found.push(to);
            }
            (from, to) = (from / 2, to / 2);
        }
        found.into_iter()
    }

    /// Los nodos que contienen a otro, del más cercano a la raíz.
    fn above(node: u32) -> impl Iterator<Item = u32> {
        std::iter::successors(Some(node / 2), |n| Some(n / 2)).take_while(|n| *n > 0)
    }

    fn add(&mut self, area: Area) {
        for node in Occupied::cover(area.major) {
            let own = self.nodes.entry(node).or_default();
            own.whole.add(area.minor);
            own.any.add(area.minor);
            for node in Occupied::above(node) {
                self.nodes.entry(node).or_default().any.add(area.minor);
            }
        }
    }

    /// Final, en el eje menor, de algo que estorbe en esa zona. `None` si está libre.
    fn obstacle(&self, area: Area) -> Option<i32> {
        let get = |node: u32| self.nodes.get(&node);
        Occupied::cover(area.major)
            .flat_map(|node| {
                let own = get(node).and_then(|n| n.any.obstacle(area.minor));
                own.into_iter().chain(Occupied::above(node).filter_map(|n| get(n)?.whole.obstacle(area.minor)))
            })
            .max()
    }
}

/// Dónde se puso el último elemento de cada forma. Lo ocupado solo crece, así que con `dense` otro igual no cabe antes: sin esto, cada uno
/// volvería a recorrer todas las filas llenas.
type Hints = HashMap<(Placement, Placement), Area>;

/// Lo mismo en una rejilla que usa las pistas de otra y no puede añadir ninguna (§9.2): en el eje mayor, en el menor o en los dos no hay más que esas, y
/// lo que se sale se queda en la última. Cómo se llega hasta ella no lo dice la norma: es como en Chromium.
pub(super) fn place_within(
    items: &[(Placement, Placement)],
    minor_count: i32,
    dense: bool,
    (major_limit, minor_limit): (Option<i32>, Option<i32>),
) -> Vec<Area> {
    let clamp = |(start, end): (i32, i32), limit: Option<i32>| {
        let Some(count) = limit else { return (start, end) };
        let start = start.clamp(0, count - 1);
        (start, end.clamp(start + 1, count))
    };
    // El final no se recorta siempre antes de empezar: los demás esquivan algo donde decía que iba, no donde acaba.
    let fit = |placement: Placement, limit: Option<i32>, is_whole: bool| match placement {
        Placement::At(start, end) if limit.is_some() && is_whole => Placement::At(start.max(0), end.max(1)),
        Placement::At(start, end) => {
            let (start, end) = clamp((start, end), limit);
            Placement::At(start, end)
        }
        Placement::Auto(span) if is_whole => Placement::Auto(span),
        Placement::Auto(span) => Placement::Auto(span.min(limit.unwrap_or(i32::MAX))),
    };
    // Lo que se sale por delante se recorta, pero ensancha igual lo que se recorre.
    let ahead = items.iter().filter_map(|i| if let Placement::At(start, _) = i.1 { Some(-start) } else { None }).max();
    let fit_both = |(major, minor): &(Placement, Placement)| {
        (
            fit(*major, major_limit, true),
            fit(*minor, minor_limit, matches!((major, minor), (Placement::At(..), Placement::At(..)))),
        )
    };
    let fitted: Vec<_> = items.iter().map(fit_both).collect();
    let minor_count = minor_limit.map_or(minor_count, |count| count + ahead.unwrap_or(0).max(0));
    let mut out = spread(&fitted, minor_count, dense, minor_limit.is_some());
    for area in &mut out {
        (area.major, area.minor) = (clamp(area.major, major_limit), clamp(area.minor, minor_limit));
    }
    out
}

/// Da sitio a todos los elementos. `items` son las colocaciones pedidas, en los ejes mayor y menor; `minor_count`, las pistas declaradas en
/// el menor.
pub(super) fn place(items: &[(Placement, Placement)], minor_count: i32, dense: bool) -> Vec<Area> {
    spread(items, minor_count, dense, false)
}

fn spread(items: &[(Placement, Placement)], minor_count: i32, dense: bool, is_limited: bool) -> Vec<Area> {
    let mut out = vec![Area::default(); items.len()];
    let mut occupied = Occupied::default();

    // 1. Los que dicen dónde van en los dos ejes.
    for (area, item) in out.iter_mut().zip(items) {
        if let (Placement::At(a, b), Placement::At(c, d)) = *item {
            *area = Area { major: (a, b), minor: (c, d) };
            occupied.add(*area);
        }
    }

    // 2. Los que solo dicen la pista mayor: el primer hueco. Sin `dense`, detrás del último que se puso en ella en este paso.
    let mut last = HashMap::default();
    let mut hints = Hints::default();
    let first_minor = items.iter().filter_map(|i| if let Placement::At(a, _) = i.1 { Some(a) } else { None }).min();
    let first_minor = first_minor.unwrap_or(0).min(0);
    for (area, item) in out.iter_mut().zip(items) {
        let (Placement::At(a, b), Placement::Auto(span)) = *item else { continue };
        let start = if dense { first_minor } else { *last.get(&a).unwrap_or(&first_minor) };
        let first = Area { major: (a, b), minor: (start, start + span) };
        let mut candidate = hints.get(item).copied().filter(|_| dense).unwrap_or(first);
        while let Some(end) = occupied.obstacle(candidate) {
            candidate.minor = (end, end + span);
        }
        if is_limited && candidate.minor.0 > minor_count {
            // Ya no hay dónde: se queda al principio sin que nadie lo esquive.
            *area = Area { minor: (0, span), ..candidate };
            continue;
        }
        last.insert(a, candidate.minor.1);
        hints.insert(*item, candidate);
        *area = candidate;
        occupied.add(candidate);
    }

    // 3. Ancho del eje menor, que ya no puede crecer.
    let mut minor = (first_minor, minor_count);
    for (area, item) in out.iter().zip(items).filter(|_| !is_limited) {
        match item {
            (_, Placement::At(_, end)) => minor.1 = minor.1.max(*end),
            (Placement::At(..), _) => minor.1 = minor.1.max(area.minor.1),
            (_, Placement::Auto(span)) => minor.1 = minor.1.max(minor.0 + *span),
        }
    }

    // 4. Los demás, en orden, avanzando un cursor.
    let first_major = items.iter().filter_map(|i| if let Placement::At(a, _) = i.0 { Some(a) } else { None }).min();
    let first_major = first_major.unwrap_or(0).min(0);
    let mut cursor = (first_major, minor.0);
    for (area, item) in out.iter_mut().zip(items) {
        let Placement::Auto(rows) = item.0 else { continue };
        if dense {
            cursor = hints.get(item).map_or((first_major, minor.0), |area| (area.major.0, area.minor.0));
        }
        let candidate = match item.1 {
            Placement::At(start, end) => {
                if !dense && start < cursor.1 {
                    cursor.0 += 1;
                }
                cursor.1 = start;
                let mut candidate = Area { major: (cursor.0, cursor.0 + rows), minor: (start, end) };
                while candidate.major.0 < MAX_TRACKS && occupied.obstacle(candidate).is_some() {
                    candidate.major = (candidate.major.0 + 1, candidate.major.1 + 1);
                }
                candidate
            }
            Placement::Auto(columns) => {
                let mut candidate = Area { major: (cursor.0, cursor.0 + rows), minor: (cursor.1, cursor.1 + columns) };
                loop {
                    if candidate.major.0 >= MAX_TRACKS {
                        break candidate;
                    }
                    if candidate.minor.1 > minor.1 {
                        candidate.major = (candidate.major.0 + 1, candidate.major.1 + 1);
                        candidate.minor = (minor.0, minor.0 + columns);
                        continue;
                    }
                    match occupied.obstacle(candidate) {
                        // Hasta que no acabe lo que estorba no hay nada que probar.
                        Some(end) => candidate.minor = (end, end + columns),
                        None => break candidate,
                    }
                }
            }
        };
        cursor = (candidate.major.0, candidate.minor.1);
        if matches!(item.1, Placement::At(..)) {
            cursor.1 = candidate.minor.0;
        }
        hints.insert(*item, candidate);
        *area = candidate;
        occupied.add(candidate);
    }
    // Una página con más filas de las que se admiten amontona las que sobran en la última.
    for area in &mut out {
        area.major.0 = area.major.0.min(MAX_TRACKS - 1);
        area.major.1 = area.major.1.min(MAX_TRACKS);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use Placement::{At, Auto};

    fn run(items: &[(Placement, Placement)], columns: i32, dense: bool) -> Vec<(i32, i32)> {
        place(items, columns, dense).into_iter().map(|a| (a.major.0, a.minor.0)).collect()
    }

    const ONE: (Placement, Placement) = (Auto(1), Auto(1));

    #[test]
    fn uno_detras_de_otro_por_filas() {
        assert_eq!(run(&[ONE; 5], 3, false), [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1)]);
    }

    #[test]
    fn sin_pistas_que_anadir_lo_que_sobra_se_queda_en_la_ultima() {
        let within = |items: &[(Placement, Placement)], limits| {
            place_within(items, 2, false, limits).into_iter().map(|a| (a.major, a.minor)).collect::<Vec<_>>()
        };
        let (none, two) = ((None, Some(2)), (Some(2), None));
        assert_eq!(within(&[(Auto(1), At(1, 5)), (Auto(1), Auto(7))], none), [((0, 1), (1, 2)), ((1, 2), (0, 2))]);
        assert_eq!(within(&[(Auto(1), At(6, 7)), ONE], none), [((0, 1), (1, 2)), ((1, 2), (0, 1))]);
        assert_eq!(within(&[(At(4, 5), Auto(1))], two), [((1, 2), (0, 1))]);
        let full = [ONE; 6];
        let rows: Vec<_> = within(&full, two).into_iter().map(|a| a.0.0).collect();
        assert_eq!(rows, [0, 0, 1, 1, 1, 1], "unos encima de otros");
    }

    #[test]
    fn sin_dense_no_se_vuelve_atras_a_llenar_huecos() {
        let items = [(Auto(1), Auto(2)), (Auto(1), Auto(2)), ONE];
        assert_eq!(run(&items, 3, false), [(0, 0), (1, 0), (1, 2)]);
        assert_eq!(run(&items, 3, true), [(0, 0), (1, 0), (0, 2)]);
    }

    #[test]
    fn los_fijos_se_esquivan() {
        let items = [ONE, (At(0, 1), At(1, 2)), ONE, ONE];
        assert_eq!(run(&items, 3, false), [(0, 0), (0, 1), (0, 2), (1, 0)]);
    }

    #[test]
    fn con_fila_fija_se_busca_columna_y_con_columna_fija_fila() {
        assert_eq!(run(&[(At(1, 2), Auto(1)), (At(1, 2), Auto(1))], 3, false), [(1, 0), (1, 1)]);
        let items = [(Auto(1), At(1, 2)), (Auto(1), At(1, 2)), (Auto(1), At(0, 1))];
        assert_eq!(run(&items, 3, false), [(0, 1), (1, 1), (2, 0)], "volver a una columna anterior baja de fila");
        assert_eq!(run(&items, 3, true), [(0, 1), (1, 1), (0, 0)]);
    }

    #[test]
    fn uno_mas_ancho_que_la_rejilla_la_ensancha() {
        assert_eq!(run(&[(Auto(1), Auto(4)), ONE], 2, false), [(0, 0), (1, 0)]);
    }

    #[test]
    fn los_que_ocupan_varias_filas_dejan_sitio_al_lado() {
        assert_eq!(run(&[(Auto(2), Auto(1)), ONE, ONE, ONE], 2, false), [(0, 0), (0, 1), (1, 1), (2, 0)]);
        assert_eq!(
            run(&[(Auto(200), Auto(1)), ONE, ONE], 2, false),
            [(0, 0), (0, 1), (1, 1)],
            "también los muy largos"
        );
    }

    #[test]
    fn nadie_pisa_a_nadie() {
        faro_base::rng::check("rejillas", 400, |rng| {
            let side = |rng: &mut faro_base::Rng| {
                let span = rng.between(1, 4) as i32;
                let start = rng.between(-2, 6) as i32;
                if rng.chance(0.3) { At(start, start + span) } else { Auto(span) }
            };
            let items: Vec<_> = (0..rng.below(14)).map(|_| (side(rng), side(rng))).collect();
            let areas = place(&items, rng.between(1, 5) as i32, rng.chance(0.5));
            for (i, a) in areas.iter().enumerate() {
                for (j, b) in areas.iter().enumerate().skip(i + 1) {
                    let is_fixed = |k: usize| matches!(items[k], (At(..), At(..)));
                    let crosses = |a: (i32, i32), b: (i32, i32)| a.0 < b.1 && b.0 < a.1;
                    let overlap = crosses(a.major, b.major) && crosses(a.minor, b.minor);
                    // Solo se pisan los que lo han pedido.
                    assert!(!overlap || (is_fixed(i) && is_fixed(j)), "{items:?} {areas:?}");
                }
            }
        });
    }
}
