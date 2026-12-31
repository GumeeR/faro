//! Texto compuesto: cuánto mide cada trozo y con qué glifos se dibuja.

use std::ops::Range;
use std::rc::Rc;

use faro_base::Lu;
use faro_font::{Direction, FontContext, Glyph};

use super::spacing::{Cursive, has_no_width, space_out};
use crate::fonts::TextStyle;
use crate::tree::GlyphRun;

/// Principio de un grupo de letras que va siempre junto. Casi siempre es una sola.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Stop {
    /// Posición en el texto del párrafo.
    at: u32,
    /// Cuánto se ha avanzado hasta aquí, en el orden en que se lee.
    x: f32,
    /// Se puede cortar delante sin volver a componer los dos trozos.
    safe: bool,
}

/// Dónde empieza cada grupo de letras de un tramo, en orden de lectura. El último no es de ninguna letra: marca el final.
#[derive(Clone, Debug, Default)]
pub(crate) struct Stops(Vec<Stop>);

/// Un tramo de texto ya compuesto, todo en un sentido.
#[derive(Clone, Debug, Default)]
pub(super) struct Shaped {
    pub rtl: bool,
    /// De izquierda a derecha.
    runs: Vec<GlyphRun>,
    stops: Stops,
}

impl Stops {
    /// `runs` va de izquierda a derecha y es el texto de `range`.
    pub fn new(runs: &[GlyphRun], range: Range<u32>, rtl: bool) -> Stops {
        let mut stops: Vec<Stop> = Vec::new();
        let mut x = 0.0;
        let mut add = |glyph: &Glyph| {
            match stops.last_mut() {
                Some(last) if last.at == glyph.cluster => last.safe &= glyph.safe_to_break,
                _ => stops.push(Stop { at: glyph.cluster, x, safe: glyph.safe_to_break }),
            }
            x += glyph.advance;
        };
        if rtl {
            runs.iter().rev().for_each(|run| run.glyphs.iter().rev().for_each(&mut add));
        } else {
            runs.iter().for_each(|run| run.glyphs.iter().for_each(&mut add));
        }
        // Las letras que no se ven pueden no tener glifo, tampoco las primeras.
        match stops.first_mut() {
            Some(first) => first.at = range.start,
            None => stops.push(Stop { at: range.start, x: 0.0, safe: true }),
        }
        stops.push(Stop { at: range.end, x, safe: true });
        Stops(stops)
    }

    /// El último principio de grupo que no pasa de `at`.
    fn index(&self, at: u32) -> usize {
        self.0.partition_point(|s| s.at <= at).saturating_sub(1)
    }

    /// Avance hasta una posición. Dentro de una ligadura se reparte a partes iguales entre sus letras.
    pub fn x_at(&self, at: u32) -> f32 {
        let i = self.index(at);
        let Some(stop) = self.0.get(i) else { return 0.0 };
        match self.0.get(i + 1) {
            Some(next) if at > stop.at && next.at > stop.at => {
                stop.x + (next.x - stop.x) * (at - stop.at) as f32 / (next.at - stop.at) as f32
            }
            _ => stop.x,
        }
    }

    /// El principio de grupo más cercano a un avance.
    pub fn nearest(&self, x: f32) -> u32 {
        let far = |s: &&Stop| (s.x - x).abs();
        self.0.iter().min_by(|a, b| far(a).total_cmp(&far(b))).map_or(0, |s| s.at)
    }
}

/// Letras que se copian de más al seguir un texto en otra línea.
const WINDOW: u32 = 256;
/// Letras que se vuelven a componer como mucho cuando se corta por donde se tocaban.
const MAX_RESHAPED: u32 = 2048;

/// Una suma de avances puede quedar una millonésima por encima de su valor exacto, y al redondear hacia arriba sería un paso entero.
const NOISE: f32 = 1e-4;

impl Shaped {
    /// Compone un trozo de `text`. El resto del texto sirve de contexto.
    pub fn new(fonts: &FontContext, style: &TextStyle, text: &str, range: Range<u32>, rtl: bool) -> Shaped {
        let direction = if rtl { Direction::RightToLeft } else { Direction::LeftToRight };
        let runs = fonts.shape(&style.request, text, range.start as usize..range.end as usize, direction);
        let mut runs: Vec<GlyphRun> = runs.into_iter().map(|r| GlyphRun { font: r.font, glyphs: r.glyphs }).collect();
        if style.letter_spacing != 0.0 || style.word_spacing != 0.0 {
            let cursive = Cursive::new(text, range.clone());
            space_out(&mut runs, rtl, |cluster| match text[cluster as usize..].chars().next() {
                Some(' ' | '\u{a0}') => style.letter_spacing + style.word_spacing,
                Some(c) if has_no_width(c) || cursive.contains(cluster) => 0.0,
                _ => style.letter_spacing,
            });
        }
        Shaped::from_runs(runs, range, rtl)
    }

    pub fn from_runs(mut runs: Vec<GlyphRun>, range: Range<u32>, rtl: bool) -> Shaped {
        runs.retain(|run| !run.glyphs.is_empty());
        let stops = Stops::new(&runs, range, rtl);
        Shaped { rtl, runs, stops }
    }

    /// Avance hasta una posición. Dentro de una ligadura se reparte a partes iguales entre sus letras.
    pub fn x_at(&self, at: u32) -> f32 {
        self.stops.x_at(at)
    }

    /// Lo que mide un trozo.
    pub fn width(&self, range: Range<u32>) -> Lu {
        Lu::from_f32_ceil(self.x_at(range.end) - self.x_at(range.start) - NOISE)
    }

    /// Hasta dónde se puede llegar desde `from` sin pasar de `room` y sin partir un grupo.
    pub fn fit(&self, from: u32, room: Lu) -> u32 {
        let limit = self.x_at(from) + room.to_f32() + NOISE;
        let i = self.stops.0.partition_point(|s| s.x <= limit).saturating_sub(1);
        self.stops.0.get(i).map_or(from, |s| s.at.max(from))
    }

    /// Se puede cortar ahí y aprovechar los glifos de los dos lados.
    pub fn is_safe(&self, at: u32) -> bool {
        let stop = &self.stops.0[self.stops.index(at)];
        stop.at == at && stop.safe
    }

    /// Los tramos de una sola fuente que tienen algo de un trozo.
    pub fn runs_in(&self, range: &Range<u32>) -> &[GlyphRun] {
        // Un texto con letras y emoji alternos tiene miles de tramos, y cada línea solo toca unos pocos.
        let position = |run: &GlyphRun| run.glyphs[0].cluster;
        let last = |run: &GlyphRun| run.glyphs[run.glyphs.len() - 1].cluster;
        let (first, count) = if self.rtl {
            let first = self.runs.partition_point(|run| last(run) >= range.end);
            (first, self.runs[first..].partition_point(|run| position(run) >= range.start))
        } else {
            let first = self.runs.partition_point(|run| last(run) < range.start);
            (first, self.runs[first..].partition_point(|run| position(run) < range.end))
        };
        &self.runs[first..first + count]
    }

    /// Los glifos de un trozo, de izquierda a derecha y con las posiciones contadas desde `base`.
    pub fn slice(&self, range: Range<u32>, base: u32) -> Vec<GlyphRun> {
        let runs = self.runs_in(&range);
        let mut out = Vec::with_capacity(runs.len());
        for run in runs {
            // Dentro de un tramo las posiciones van siempre a más, o siempre a menos si va al revés.
            let (from, to) = if self.rtl {
                (
                    run.glyphs.partition_point(|g| g.cluster >= range.end),
                    run.glyphs.partition_point(|g| g.cluster >= range.start),
                )
            } else {
                (
                    run.glyphs.partition_point(|g| g.cluster < range.start),
                    run.glyphs.partition_point(|g| g.cluster < range.end),
                )
            };
            if from < to {
                let mut glyphs = run.glyphs[from..to].to_vec();
                glyphs.iter_mut().for_each(|g| g.cluster -= base);
                out.push(GlyphRun { font: run.font.clone(), glyphs });
            }
        }
        out
    }

    /// Dónde acaba el texto compuesto.
    fn end(&self) -> u32 {
        self.stops.0.last().map_or(0, |s| s.at)
    }

    /// El primer sitio a partir de `at` en el que se puede dejar de copiar o de componer. Si las letras se tocan unas a otras sin fin, el primero que
    /// no parta un grupo pasado un trecho.
    fn stopping_place(&self, at: u32) -> u32 {
        let from = self.stops.0.partition_point(|s| s.at < at);
        let far = at.saturating_add(MAX_RESHAPED);
        self.stops.0[from..].iter().find(|s| s.safe || s.at > far).map_or(self.end(), |s| s.at)
    }

    /// Lo que sigue desde `from`, donde las letras de los dos lados se tocaban. Solo se compone de nuevo hasta el primer sitio en el que ya da
    /// igual lo que hubiera delante, y no llega hasta el final sino un poco más allá: si cada línea copiara todo lo que queda, un texto de un
    /// megabyte en una caja estrecha no acabaría nunca. Lo que falte se añade con [`grown`](Self::grown).
    pub fn rest(&self, fonts: &FontContext, style: &TextStyle, text: &str, from: u32) -> Shaped {
        let next = self.stopping_place(from + 1);
        let to = self.stopping_place(next.saturating_add(WINDOW));
        let head = Shaped::new(fonts, style, text, from..next, self.rtl).runs;
        self.joined(head, from, next..to)
    }

    /// Unos glifos que empiezan en `from` con los que tiene este en `range`, que vienen justo detrás.
    fn joined(&self, mut head: Vec<GlyphRun>, from: u32, range: Range<u32>) -> Shaped {
        let end = range.end;
        let mut tail = self.slice(range, 0);
        if self.rtl {
            std::mem::swap(&mut head, &mut tail);
        }
        head.append(&mut tail);
        Shaped::from_runs(head, from..end, self.rtl)
    }

    /// El mismo con más texto del que hay detrás en `whole`, que es del que salió: hasta que llegue a `to` y desde `at` ocupe más que `room`.
    pub fn grown(self: Rc<Shaped>, whole: &Shaped, at: u32, room: Lu, to: u32) -> Rc<Shaped> {
        let mut own = self;
        let mut window = WINDOW;
        while own.end() < whole.end() && (own.end() < to || own.width(at..own.end()) <= room) {
            let (from, middle) = (own.stops.0[own.stops.index(at)].at, own.end());
            let end = whole.stopping_place(middle.max(to.min(whole.end())).saturating_add(window));
            own = Rc::new(whole.joined(own.slice(from..middle, 0), from, middle..end));
            window = window.saturating_mul(2);
        }
        own
    }

    /// Donde acaba el primer grupo que empieza en `from` o después.
    pub fn after_first(&self, from: u32) -> u32 {
        self.stops.0.iter().map(|s| s.at).find(|at| *at > from).unwrap_or(from)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::sync::{Arc, OnceLock};

    /// Una fuente cualquiera: a estas pruebas solo les importan los avances que se ponen a mano.
    fn any_font() -> Arc<faro_font::Font> {
        static FONT: OnceLock<Arc<faro_font::Font>> = OnceLock::new();
        FONT.get_or_init(|| {
            let style = faro_css::ComputedStyle::initial();
            FontContext::system().primary(&crate::fonts::font_request(style))
        })
        .clone()
    }

    /// Texto en el que cada letra mide diez píxeles, y un espacio, cinco.
    pub fn fake(text: &str, range: Range<u32>, rtl: bool) -> Shaped {
        let part = &text[range.start as usize..range.end as usize];
        let mut glyphs: Vec<Glyph> = part
            .char_indices()
            .map(|(i, c)| Glyph {
                id: 1,
                cluster: range.start + i as u32,
                advance: if c == ' ' { 5.0 } else { 10.0 },
                x: 0.0,
                y: 0.0,
                safe_to_break: true,
            })
            .collect();
        if rtl {
            glyphs.reverse();
        }
        Shaped::from_runs(vec![GlyphRun { font: any_font(), glyphs }], range, rtl)
    }

    #[test]
    fn medidas_y_cortes() {
        let s = fake("ab cd", 0..5, false);
        assert_eq!(s.width(0..5), Lu::px(45));
        assert_eq!(s.width(1..4), Lu::px(25));
        assert_eq!(s.fit(0, Lu::px(20)), 2);
        assert_eq!(s.fit(0, Lu::px(29)), 3);
        assert_eq!(s.fit(3, Lu::px(5)), 3, "no cabe ninguna");
        assert_eq!(s.fit(0, Lu::px(500)), 5);
        let part = s.slice(1..4, 1);
        assert_eq!(part[0].glyphs.iter().map(|g| g.cluster).collect::<Vec<_>>(), [0, 1, 2]);
    }

    #[test]
    fn de_derecha_a_izquierda_se_mide_en_orden_de_lectura() {
        let s = fake("ab cd", 0..5, true);
        assert_eq!(s.width(0..3), Lu::px(25));
        let part = s.slice(0..3, 0);
        assert_eq!(part[0].glyphs.iter().map(|g| g.cluster).collect::<Vec<_>>(), [2, 1, 0], "los glifos, como se ven");
    }

    #[test]
    fn lo_que_sigue_en_otra_linea_crece_segun_hace_falta() {
        let text = "ab ".repeat(1000);
        let end = text.len() as u32;
        for rtl in [false, true] {
            let whole = fake(&text, 0..end, rtl);
            let part = Rc::new(fake(&text, 3..6, rtl));
            let wide = part.clone().grown(&whole, 3, Lu::px(50), 0);
            assert!(wide.end() > 6 && wide.end() < end, "solo un trozo: {}", wide.end());
            assert_eq!(wide.width(3..12), whole.width(3..12));
            assert_eq!(part.clone().grown(&whole, 3, Lu::px(50), 2000).width(3..2000), whole.width(3..2000));
            assert_eq!(part.grown(&whole, 3, Lu::MAX, 0).width(3..end), whole.width(3..end), "si cabe todo, todo");
        }
    }

    #[test]
    fn una_ligadura_se_reparte_entre_sus_letras_y_no_se_parte() {
        let mut s = fake("ofi", 0..3, false);
        let mut glyphs = s.runs[0].glyphs.clone();
        glyphs.pop();
        s = Shaped::from_runs(vec![GlyphRun { font: any_font(), glyphs }], 0..3, false);
        assert_eq!(s.x_at(2), 15.0);
        assert_eq!(s.fit(0, Lu::px(15)), 1);
        assert!(!s.is_safe(2));
    }

    #[test]
    fn el_espacio_entre_letras_va_detras_de_cada_una_en_orden_de_lectura() {
        let mut ltr = fake("ab", 0..2, false).runs;
        space_out(&mut ltr, false, |_| 3.0);
        assert_eq!(ltr[0].glyphs.iter().map(|g| (g.x, g.advance)).collect::<Vec<_>>(), [(0.0, 13.0), (0.0, 13.0)]);
        let mut rtl = fake("ab", 0..2, true).runs;
        space_out(&mut rtl, true, |_| 3.0);
        assert_eq!(rtl[0].glyphs.iter().map(|g| (g.x, g.advance)).collect::<Vec<_>>(), [(3.0, 13.0), (3.0, 13.0)]);
    }
}
