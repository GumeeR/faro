//! Lectura del argumento `options`, que comparten los métodos `toLocale…` y los constructores de `Intl`.
//!
//! Cada opción se lee una vez, y se comprueba antes de leer la siguiente: el programa puede verlo si son accesores.

use faro_intl::{
    CompactDisplay, CurrencyDisplay, CurrencySign, DateTimeFormatOptions, DateTimeStyle, DigitOptions, HourCycle,
    Notation, NumberFormatOptions, NumberStyle, NumericWidth, RoundingMode, RoundingPriority, SignDisplay,
    TextOrNumericWidth, TextWidth, TimeZone, TimeZoneStyle, TrailingZeroDisplay, UseGrouping, Width,
    check_keyword_option,
};

use super::check;
use crate::object::Object;
use crate::{Context, JsResult, Value};

/// El argumento `options`.
pub(in crate::builtins) struct Options {
    object: Option<Object>,
    /// Quién las lee, para los mensajes.
    reader: &'static str,
}

impl Options {
    pub(in crate::builtins) fn new(ctx: &mut Context, value: &Value, reader: &'static str) -> JsResult<Options> {
        let object = match value {
            Value::Undefined => None,
            Value::Null => return Err(ctx.type_error(format!("{reader} called on null or undefined"))),
            other => Some(other.to_object(ctx)?),
        };
        Ok(Options { object, reader })
    }

    /// Cambia quién dice leerlas.
    pub(in crate::builtins) fn read_by(self, reader: &'static str) -> Options {
        Options { reader, ..self }
    }

    /// Para los servicios más nuevos, que no convierten en objeto lo que no lo es.
    pub(in crate::builtins) fn strict(ctx: &mut Context, value: &Value, reader: &'static str) -> JsResult<Options> {
        match value {
            Value::Undefined => Ok(Options { object: None, reader }),
            Value::Object(object) => Ok(Options { object: Some(object.clone()), reader }),
            _ => Err(ctx.type_error("invalid_argument")),
        }
    }

    pub(in crate::builtins) fn get(&self, ctx: &mut Context, name: &str) -> JsResult {
        self.object.as_ref().map_or(Ok(Value::Undefined), |object| object.get(ctx, name))
    }

    pub(in crate::builtins) fn text(&self, ctx: &mut Context, name: &str) -> JsResult<Option<String>> {
        match self.get(ctx, name)? {
            Value::Undefined => Ok(None),
            value => value.to_std_string(ctx).map(Some),
        }
    }

    pub(in crate::builtins) fn boolean(&self, ctx: &mut Context, name: &str) -> JsResult<Option<bool>> {
        let value = self.get(ctx, name)?;
        Ok((!value.is_undefined()).then(|| value.to_boolean()))
    }

    pub(in crate::builtins) fn number(&self, ctx: &mut Context, name: &str) -> JsResult<Option<f64>> {
        let value = self.get(ctx, name)?;
        number(ctx, &value)
    }

    /// `calendar`, `numberingSystem` o `collation`.
    pub(in crate::builtins) fn keyword(&self, ctx: &mut Context, name: &str) -> JsResult<Option<String>> {
        let value = self.text(ctx, name)?;
        if let Some(value) = &value {
            check(ctx, check_keyword_option(name, value))?;
        }
        Ok(value)
    }

    /// Una que solo admite unos textos.
    pub(in crate::builtins) fn choice<T>(
        &self,
        ctx: &mut Context,
        name: &str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> JsResult<Option<T>> {
        let Some(text) = self.text(ctx, name)? else { return Ok(None) };
        match parse(&text) {
            Some(value) => Ok(Some(value)),
            None => Err(self.out_of_range(ctx, name, &text)),
        }
    }

    fn out_of_range(&self, ctx: &mut Context, name: &str, value: &str) -> Value {
        ctx.range_error(format!("Value {value} out of range for {} options property {name}", self.reader))
    }

    /// `localeMatcher`: se comprueba, pero solo hay una manera de elegir.
    pub(in crate::builtins) fn check_locale_matcher(&self, ctx: &mut Context) -> JsResult<()> {
        self.choice(ctx, "localeMatcher", |text| matches!(text, "lookup" | "best fit").then_some(())).map(|_| ())
    }

    pub(in crate::builtins) fn dates(&self, ctx: &mut Context) -> JsResult<DateTimeFormatOptions> {
        self.check_locale_matcher(ctx)?;
        // Los campos de una estructura se evalúan en el orden en que se escriben: este es el de V8.
        let mut options = DateTimeFormatOptions {
            calendar: self.keyword(ctx, "calendar")?,
            numbering_system: self.keyword(ctx, "numberingSystem")?,
            hour12: self.boolean(ctx, "hour12")?,
            hour_cycle: self.choice(ctx, "hourCycle", HourCycle::parse)?,
            time_zone: self.time_zone(ctx)?,
            weekday: self.choice(ctx, "weekday", TextWidth::parse)?,
            era: self.choice(ctx, "era", TextWidth::parse)?,
            year: self.choice(ctx, "year", NumericWidth::parse)?,
            month: self.choice(ctx, "month", TextOrNumericWidth::parse)?,
            day: self.choice(ctx, "day", NumericWidth::parse)?,
            day_period: self.choice(ctx, "dayPeriod", TextWidth::parse)?,
            hour: self.choice(ctx, "hour", NumericWidth::parse)?,
            minute: self.choice(ctx, "minute", NumericWidth::parse)?,
            second: self.choice(ctx, "second", NumericWidth::parse)?,
            fractional_second_digits: self.number(ctx, "fractionalSecondDigits")?,
            ..DateTimeFormatOptions::default()
        };
        check(ctx, options.check_fractional_second_digits())?;
        options.time_zone_name = self.choice(ctx, "timeZoneName", TimeZoneStyle::parse)?;
        self.choice(ctx, "formatMatcher", |text| matches!(text, "basic" | "best fit").then_some(()))?;
        options.date_style = self.choice(ctx, "dateStyle", DateTimeStyle::parse)?;
        options.time_style = self.choice(ctx, "timeStyle", DateTimeStyle::parse)?;
        Ok(options)
    }

    fn time_zone(&self, ctx: &mut Context) -> JsResult<Option<String>> {
        let name = self.text(ctx, "timeZone")?;
        if let Some(name) = &name {
            check(ctx, TimeZone::required(name))?;
        }
        Ok(name)
    }

    pub(in crate::builtins) fn numbers(&self, ctx: &mut Context) -> JsResult<NumberFormatOptions> {
        self.check_locale_matcher(ctx)?;
        let mut options = NumberFormatOptions {
            numbering_system: self.keyword(ctx, "numberingSystem")?,
            style: self.choice(ctx, "style", NumberStyle::parse)?,
            currency: self.text(ctx, "currency")?,
            ..NumberFormatOptions::default()
        };
        self.named(ctx, options.check_currency())?;
        options.currency_display = self.choice(ctx, "currencyDisplay", CurrencyDisplay::parse)?;
        options.currency_sign = self.choice(ctx, "currencySign", CurrencySign::parse)?;
        options.unit = self.text(ctx, "unit")?;
        self.named(ctx, options.check_unit())?;
        options.unit_display = self.choice(ctx, "unitDisplay", Width::parse)?;
        options.notation = self.choice(ctx, "notation", Notation::parse)?;
        options.digits = self.digits(ctx)?;
        check(ctx, options.check_digits())?;
        options.compact_display = self.choice(ctx, "compactDisplay", CompactDisplay::parse)?;
        options.use_grouping = self.grouping(ctx)?;
        options.sign_display = self.choice(ctx, "signDisplay", SignDisplay::parse)?;
        Ok(options)
    }

    /// Lanza un error cuyo mensaje nombra a quien se llama, que no siempre es `Intl.NumberFormat`.
    fn named(&self, ctx: &mut Context, result: Result<(), faro_intl::Error>) -> JsResult<()> {
        result.map_err(|error| super::throw_as(ctx, &error, "Intl.NumberFormat", self.reader))
    }

    /// Las opciones de cifras. Quien llama tiene que comprobarlas después: lo que se admite depende de lo demás.
    ///
    /// Los mínimos y los máximos se convierten en números al final, y solo los que vayan a contar.
    pub(in crate::builtins) fn digits(&self, ctx: &mut Context) -> JsResult<DigitOptions> {
        let mut digits = DigitOptions {
            minimum_integer_digits: self.number(ctx, "minimumIntegerDigits")?,
            ..DigitOptions::default()
        };
        check(ctx, digits.check_minimum_integer())?;
        let fraction = [self.get(ctx, "minimumFractionDigits")?, self.get(ctx, "maximumFractionDigits")?];
        let significant = [self.get(ctx, "minimumSignificantDigits")?, self.get(ctx, "maximumSignificantDigits")?];
        digits.rounding_increment = self.number(ctx, "roundingIncrement")?;
        check(ctx, digits.check_increment())?;
        digits.rounding_mode = self.choice(ctx, "roundingMode", RoundingMode::parse)?;
        digits.rounding_priority = self.choice(ctx, "roundingPriority", RoundingPriority::parse)?;
        digits.trailing_zero_display = self.choice(ctx, "trailingZeroDisplay", TrailingZeroDisplay::parse)?;
        let is_auto = digits.rounding_priority.is_none_or(|p| p == RoundingPriority::Auto);
        let has_significant = significant.iter().any(|value| !value.is_undefined());
        if has_significant || !is_auto {
            digits.minimum_significant_digits = number(ctx, &significant[0])?;
            digits.maximum_significant_digits = number(ctx, &significant[1])?;
        }
        if !has_significant || !is_auto {
            digits.minimum_fraction_digits = number(ctx, &fraction[0])?;
            digits.maximum_fraction_digits = number(ctx, &fraction[1])?;
        }
        Ok(digits)
    }

    /// `useGrouping`, que fue un booleano antes de ser un texto: `'true'` y `'false'` valen lo mismo que no decir nada.
    fn grouping(&self, ctx: &mut Context) -> JsResult<Option<UseGrouping>> {
        let value = match self.get(ctx, "useGrouping")? {
            Value::Undefined => return Ok(None),
            Value::Bool(true) => return Ok(Some(UseGrouping::Always)),
            value if !value.to_boolean() => return Ok(Some(UseGrouping::Never)),
            value => value.to_std_string(ctx)?,
        };
        match value.as_str() {
            "true" | "false" => Ok(None),
            text => match UseGrouping::parse(text) {
                Some(grouping) => Ok(Some(grouping)),
                None => Err(self.out_of_range(ctx, "useGrouping", text)),
            },
        }
    }
}

fn number(ctx: &mut Context, value: &Value) -> JsResult<Option<f64>> {
    if value.is_undefined() { Ok(None) } else { value.to_number(ctx).map(Some) }
}
