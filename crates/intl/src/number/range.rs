//! Intervalos de números: «3-5 kilómetros».
//!
//! Lo que tienen en común los dos extremos se escribe una vez, y si redondeados son el mismo número, queda uno con «~» delante.

use super::decimal::Decimal;
use super::format::{NumberFormat, Prepared};
use crate::Error;
use crate::parts::{Part, PartKind, PartSource, Parts, Sink};
use crate::plural;

impl NumberFormat {
    /// `formatRange`. El principio puede ser mayor que el final.
    ///
    /// ```
    /// use faro_intl::{Locales, NumberFormat, NumberFormatOptions, NumberStyle, Width};
    /// let options = NumberFormatOptions {
    ///     style: Some(NumberStyle::Unit),
    ///     unit: Some("kilometer".to_string()),
    ///     unit_display: Some(Width::Long),
    ///     ..Default::default()
    /// };
    /// let distance = NumberFormat::new(&Locales::new(&["es"])?, options)?;
    /// assert_eq!(distance.format_range(&3.0.into(), &5.0.into())?, "3-5 kilómetros");
    /// assert_eq!(distance.format_range(&3.0.into(), &3.0001.into())?, "~3 kilómetros");
    /// # Ok::<(), faro_intl::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Un `RangeError` si un extremo es `NaN`.
    pub fn format_range(&self, start: &Decimal, end: &Decimal) -> Result<String, Error> {
        let mut out = String::with_capacity(48);
        self.for_ranges().write_range(start, end, &mut out)?;
        Ok(out)
    }

    /// `formatRangeToParts`.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si un extremo es `NaN`.
    pub fn format_range_to_parts(&self, start: &Decimal, end: &Decimal) -> Result<Vec<Part>, Error> {
        let mut out = Parts::new();
        self.for_ranges().write_range(start, end, &mut out)?;
        Ok(out.finish())
    }

    fn write_range(&self, start: &Decimal, end: &Decimal, out: &mut impl Sink) -> Result<(), Error> {
        for (name, value) in [("start", start), ("end", end)] {
            if value.is_nan() {
                return Err(Error::range(format!("Invalid {name} : NaN")));
            }
        }
        // ICU compara los extremos como `number`, aunque uno se haya dado con más cifras.
        let equal = start.same_number(end);
        let (start, end) = (self.prepare(start), self.prepare(end));
        let same_affixes = self.same_affixes(&start, &end);
        if same_affixes && start.exponent() == end.exponent() && (equal || start.value() == end.value()) {
            self.write_approximately(&start, out);
        } else {
            self.write_both(&start, &end, same_affixes, out);
        }
        Ok(())
    }

    fn write_approximately(&self, number: &Prepared, out: &mut impl Sink) {
        let form = self.has_outer().then(|| number.outer_plural(self.data()));
        self.write_outer(form, false, out);
        self.write_affix(number, false, true, out);
        self.write_number(number, out);
        self.write_exponent(number, out);
        self.write_affix(number, true, false, out);
        self.write_outer(form, true, out);
    }

    fn write_both(&self, start: &Prepared, end: &Prepared, same_affixes: bool, out: &mut impl Sink) {
        // Un solo carácter («$», «%») se repite: ocupa poco y así cada extremo se entiende solo.
        let affix_length = self.affix_length(start);
        let share_affixes = same_affixes && affix_length > 1;
        let form = self.has_outer().then(|| {
            let data = self.data();
            plural::range(data, start.outer_plural(data), end.outer_plural(data))
        });
        let [pattern]: [&str; 1] = self.data().by_digits("range", self.resolved().numbering_system, "");
        let between = pattern.trim_start_matches("{0}").trim_end_matches("{1}");
        // Con cosas repetidas a los lados, el guion necesita aire: «$3 – $5». Solo se mira el primero, así que «3–-5» queda junto.
        let needs_air = self.has_exponent(start) || (!share_affixes && affix_length > 0);

        self.write_outer(form, false, out);
        if share_affixes {
            self.write_affix(start, false, false, out);
        }
        out.set_source(PartSource::Start);
        self.write_side(start, share_affixes, out);
        out.set_source(PartSource::Shared);
        if needs_air && !between.starts_with(char::is_whitespace) {
            out.push(PartKind::Literal, " ");
        }
        out.push(PartKind::Literal, between);
        if needs_air && !between.ends_with(char::is_whitespace) {
            out.push(PartKind::Literal, " ");
        }
        out.set_source(PartSource::End);
        self.write_side(end, share_affixes, out);
        out.set_source(PartSource::Shared);
        if share_affixes {
            self.write_affix(end, true, false, out);
        }
        self.write_outer(form, true, out);
    }

    fn write_side(&self, number: &Prepared, share_affixes: bool, out: &mut impl Sink) {
        if !share_affixes {
            self.write_affix(number, false, false, out);
        }
        self.write_number(number, out);
        self.write_exponent(number, out);
        if !share_affixes {
            self.write_affix(number, true, false, out);
        }
    }
}
