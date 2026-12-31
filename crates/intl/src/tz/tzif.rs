//! El formato TZif (RFC 9636) de los archivos de `/usr/share/zoneinfo`.
//!
//! Trae los cambios de hora de una zona a lo largo de la historia. Un archivo puede estar dañado o no ser de este formato: todas
//! las cuentas que declara se comprueban contra los bytes que hay antes de reservar nada.

use super::posix::{Offset, PosixRule};

/// El mayor desplazamiento que admite la RFC: algo más de un día.
const MAX_OFFSET: i32 = 26 * 3600;

/// La historia de una zona.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ZoneHistory {
    /// Lo que valía antes del primer cambio: casi siempre la hora solar del lugar.
    initial: Offset,
    /// Instantes de cambio en segundos desde 1970, en orden estricto, y lo que vale desde cada uno.
    changes: Vec<(i64, Offset)>,
    /// Lo que vale después del último.
    rule: Option<PosixRule>,
}

struct Header {
    version: u8,
    utc_flags: usize,
    standard_flags: usize,
    leaps: usize,
    times: usize,
    types: usize,
    names: usize,
}

const HEADER: usize = 44;

impl Header {
    fn parse(data: &[u8]) -> Option<Header> {
        let head = data.get(..HEADER)?;
        if &head[..4] != b"TZif" {
            return None;
        }
        let count = |i: usize| -> Option<usize> {
            let bytes = head.get(20 + 4 * i..24 + 4 * i)?;
            usize::try_from(u32::from_be_bytes(bytes.try_into().ok()?)).ok()
        };
        Some(Header {
            version: head[4],
            utc_flags: count(0)?,
            standard_flags: count(1)?,
            leaps: count(2)?,
            times: count(3)?,
            types: count(4)?,
            names: count(5)?,
        })
    }

    /// Lo que ocupa el bloque de datos con instantes de `width` bytes.
    fn body(&self, width: usize) -> Option<usize> {
        let sizes = [
            self.times.checked_mul(width + 1)?,
            self.types.checked_mul(6)?,
            self.names,
            self.leaps.checked_mul(width + 4)?,
            self.standard_flags,
            self.utc_flags,
        ];
        sizes.into_iter().try_fold(0usize, usize::checked_add)
    }
}

impl ZoneHistory {
    /// Una zona con el mismo desplazamiento siempre.
    pub fn fixed(seconds: i32) -> ZoneHistory {
        ZoneHistory { initial: Offset { seconds, is_dst: false }, changes: Vec::new(), rule: None }
    }

    /// `None` si el archivo no es TZif o está dañado.
    pub fn parse(data: &[u8]) -> Option<ZoneHistory> {
        let first = Header::parse(data)?;
        if first.version == 0 {
            return ZoneHistory::block(&first, data.get(HEADER..)?, 4, None);
        }
        // Desde la versión 2 los datos van dos veces, y la segunda, con 64 bits, es la buena.
        let second = data.get(HEADER.checked_add(first.body(4)?)?..)?;
        let header = Header::parse(second)?;
        let body = second.get(HEADER..)?;
        let footer = body.get(header.body(8)?..)?.strip_prefix(b"\n")?;
        let footer = &footer[..footer.iter().position(|b| *b == b'\n')?];
        let rule = if footer.is_empty() { None } else { Some(PosixRule::parse(footer)?) };
        ZoneHistory::block(&header, body, 8, rule)
    }

    fn block(header: &Header, body: &[u8], width: usize, rule: Option<PosixRule>) -> Option<ZoneHistory> {
        let body = body.get(..header.body(width)?)?;
        let (times, rest) = body.split_at(header.times * width);
        let (indices, rest) = rest.split_at(header.times);
        let types = &rest[..header.types * 6];
        let offset = |i: usize| -> Option<Offset> {
            let t = types.get(6 * i..6 * i + 6)?;
            let seconds = i32::from_be_bytes([t[0], t[1], t[2], t[3]]);
            (seconds.abs() <= MAX_OFFSET && t[4] <= 1).then_some(Offset { seconds, is_dst: t[4] == 1 })
        };
        let mut changes: Vec<(i64, Offset)> = Vec::with_capacity(header.times);
        for (time, index) in times.chunks_exact(width).zip(indices) {
            let time = match time.try_into() {
                Ok(bytes) => i64::from_be_bytes(bytes),
                Err(_) => i64::from(i32::from_be_bytes(time.try_into().ok()?)),
            };
            if changes.last().is_some_and(|(last, _)| *last >= time) {
                return None;
            }
            changes.push((time, offset(usize::from(*index))?));
        }
        // Los que solo cambian la abreviatura no son cambios.
        let initial = offset(0)?;
        let mut current = initial;
        changes.retain(|(_, offset)| std::mem::replace(&mut current, *offset) != *offset);
        Some(ZoneHistory { initial, changes, rule })
    }

    /// Lo que vale en un instante, en segundos desde 1970.
    pub fn at(&self, time: i64) -> Offset {
        let passed = self.changes.partition_point(|(t, _)| *t <= time);
        match (&self.rule, passed.checked_sub(1)) {
            (Some(rule), _) if passed == self.changes.len() => rule.at(time),
            (_, Some(i)) => self.changes[i].1,
            (_, None) => self.initial,
        }
    }

    /// El primer cambio después de un instante, aunque solo sea de hora normal a hora de verano permanente.
    pub fn next_change(&self, time: i64) -> Option<i64> {
        let passed = self.changes.partition_point(|(t, _)| *t <= time);
        match self.changes.get(passed) {
            Some((t, _)) => Some(*t),
            None => self.rule.as_ref()?.next_change(time),
        }
    }

    /// El último cambio en un instante o antes de él, entre los que trae escritos el archivo.
    pub fn previous_change(&self, time: i64) -> Option<i64> {
        let passed = self.changes.partition_point(|(t, _)| *t <= time);
        passed.checked_sub(1).map(|i| self.changes[i].0)
    }

    /// Llama horario de verano al que rige en ese instante aunque después se quede para siempre y el archivo diga que ya es el normal.
    pub fn keep_daylight_from(&mut self, time: i64) {
        let seconds = self.at(time).seconds;
        for (_, offset) in self.changes.iter_mut().filter(|(t, o)| *t >= time && o.seconds == seconds) {
            offset.is_dst = true;
        }
        if let Some(rule) = &mut self.rule {
            rule.rename_as_daylight(seconds);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_base::rng::check;

    /// Un archivo pequeño: dos cambios y una regla.
    fn sample() -> Vec<u8> {
        let mut out = Vec::new();
        for width in [4usize, 8] {
            out.extend(b"TZif2");
            out.extend([0; 15]);
            for count in [0u32, 0, 0, 2, 3, 8] {
                out.extend(count.to_be_bytes());
            }
            for time in [-1_000_000_000i64, 1_000_000_000] {
                out.extend(&time.to_be_bytes()[8 - width..]);
            }
            out.extend([1, 2]);
            for (seconds, dst) in [(-17_776i32, 0u8), (-18_000, 0), (-14_400, 1)] {
                out.extend(seconds.to_be_bytes());
                out.extend([dst, 0]);
            }
            out.extend(b"LMT\0-05\0");
        }
        out.extend(b"\n<-05>5\n");
        out
    }

    #[test]
    fn se_lee_la_historia_y_despues_la_regla() {
        let zone = ZoneHistory::parse(&sample()).expect("el archivo es válido");
        assert_eq!(zone.at(-2_000_000_000).seconds, -17_776);
        assert_eq!(zone.at(-1_000_000_001).seconds, -17_776);
        assert_eq!(zone.at(-1_000_000_000).seconds, -18_000);
        assert_eq!(zone.at(999_999_999).seconds, -18_000);
        assert_eq!(zone.at(1_000_000_000).seconds, -18_000, "tras el último cambio manda la regla");
        assert_eq!(zone.next_change(0), Some(1_000_000_000));
        assert_eq!(zone.next_change(1_000_000_000), None);
    }

    #[test]
    fn un_archivo_danado_no_rompe_nada() {
        let good = sample();
        for end in 0..good.len() {
            assert_eq!(ZoneHistory::parse(&good[..end]), None, "cortado en {end}");
        }
        check("bytes cambiados", 20_000, |rng| {
            let mut data = good.clone();
            for _ in 0..rng.between(1, 4) {
                let at = rng.below(data.len());
                data[at] = rng.u64() as u8;
            }
            if let Some(zone) = ZoneHistory::parse(&data) {
                for time in [i64::from(i32::MIN), 0, 8_640_000_000_000, -8_640_000_000_000] {
                    zone.at(time);
                    zone.next_change(time);
                }
            }
        });
        // Dice tener cuatro mil millones de cambios.
        let mut huge = good;
        huge[32..36].fill(0xff);
        assert_eq!(ZoneHistory::parse(&huge), None);
    }
}
