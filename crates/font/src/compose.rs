//! Compone un texto con todas las fuentes que hagan falta.
//!
//! El texto se divide por escrituras y por palabras, y lo que ya se ha compuesto antes no se repite. Como en Chromium,
//! cada trozo se compone entero con la primera fuente de la lista. Lo que esa no tenga deja huecos, que se componen con
//! la siguiente, y así hasta que no queda ninguno. Una letra y sus marcas van siempre con la misma fuente: si falta una
//! de las partes, el hueco es todo el grupo.

use faro_base::hash::HashSet;
use std::ops::Range;
use std::sync::Arc;

use crate::caps::{self, CapsPlan, Shrunk};
use crate::context::ShapedRun;
use crate::itemize::{Item, Presentation, itemize};
use crate::library::{FontList, Library};
use crate::shape::spaces::Joint;
use crate::tables::otl::Interest;
use crate::words::{self, Setting, Table};
use crate::{Caps, Direction, Feature, Font, Glyph, RunStyle, Script, ucd};

/// Compone `text[range]`. Los tramos van de izquierda a derecha.
pub(crate) fn compose(
    library: &mut Library,
    list: &FontList,
    text: &str,
    range: Range<usize>,
    direction: Direction,
) -> Vec<ShapedRun> {
    let mut composer = Composer { library, list, text, direction, pieces: Vec::new() };
    for item in itemize(text, range) {
        composer.item(&item);
    }
    let mut pieces = composer.pieces;
    if direction == Direction::RightToLeft {
        pieces.reverse();
    }
    let mut runs: Vec<ShapedRun> = Vec::with_capacity(1);
    for piece in pieces {
        match runs.last_mut() {
            Some(run) if Arc::ptr_eq(&run.font, &piece.font) => run.glyphs.extend(piece.glyphs),
            _ => runs.push(ShapedRun { font: piece.font, glyphs: piece.glyphs }),
        }
    }
    runs
}

struct Composer<'a> {
    library: &'a mut Library,
    list: &'a FontList,
    text: &'a str,
    direction: Direction,
    /// En orden de lectura.
    pieces: Vec<Piece>,
}

/// Un trozo ya compuesto. Sus glifos van de izquierda a derecha.
#[derive(Clone)]
pub(crate) struct Piece {
    start: usize,
    pub font: Arc<Font>,
    pub glyphs: Vec<Glyph>,
}

impl Piece {
    /// El mismo trozo en un texto que empieza `offset` bytes más allá.
    fn moved(&self, offset: usize) -> Piece {
        let glyphs = self.glyphs.iter().map(|glyph| moved(glyph, offset)).collect();
        Piece { start: self.start + offset, font: self.font.clone(), glyphs }
    }
}

fn moved(glyph: &Glyph, offset: usize) -> Glyph {
    Glyph { cluster: glyph.cluster + offset as u32, ..*glyph }
}

impl Composer<'_> {
    /// Compone un trozo, aprovechando lo que ya esté compuesto.
    fn item(&mut self, item: &Item) {
        if !words::is_apart(self.text, &item.range) {
            return self.whole(item);
        }
        let (list, direction) = (self.list, self.direction);
        let setting = Setting { list: list.id, script: item.script, presentation: item.presentation, direction };
        let mut table = self.library.words.take(setting).unwrap_or_else(|| {
            // Con versalitas fingidas una palabra puede cambiar de tamaño por medio, y los emoji no van por palabras.
            let is_plain = list.request.caps == Caps::Normal && item.presentation == Presentation::Text;
            let interest = || list.fonts[0].space_interest(&self.style(item.script, &list.request.features));
            Table::new(if is_plain { interest() } else { Interest::Context })
        });
        if !self.by_words(item, &mut table) {
            let pieces = self.cached(item, &mut table);
            self.pieces.extend(pieces.iter().map(|piece| piece.moved(item.range.start)));
        }
        self.library.words.put(setting, table);
    }

    /// Compone un trozo palabra a palabra. Devuelve falso, sin haber hecho nada, si así no saldría lo mismo.
    fn by_words(&mut self, item: &Item, table: &mut Table) -> bool {
        let text = &self.text[item.range.clone()];
        if table.interest == Interest::Context || !text.contains(' ') {
            return false;
        }
        let font = &self.list.fonts[0];
        let mut glyphs: Vec<Glyph> = Vec::with_capacity(text.len());
        let mut words = words::split(text);
        let from_left = self.direction == Direction::LeftToRight;
        while let Some(word) = if from_left { words.next() } else { words.next_back() } {
            let range = item.range.start + word.start..item.range.start + word.end;
            let start = range.start;
            let pieces = self.cached(&Item { range, ..item.clone() }, table);
            // Si a la primera fuente le falta algo, la que lo sustituya depende de todo el trozo.
            let [piece] = &*pieces else { return false };
            if !Arc::ptr_eq(&piece.font, font) || piece.glyphs.is_empty() {
                return false;
            }
            let end = glyphs.len();
            glyphs.extend(piece.glyphs.iter().map(|glyph| moved(glyph, start)));
            if end > 0 && table.interest == Interest::Pair && !self.join(item.script, &mut glyphs, end, table) {
                return false;
            }
        }
        self.pieces.push(Piece { start: item.range.start, font: font.clone(), glyphs });
        true
    }

    /// Ajusta la distancia entre un espacio y la palabra que lo sigue. Uno acaba y la otra empieza en `at`, o al revés
    /// si el texto va de derecha a izquierda. Devuelve falso si no basta con ajustar dos glifos.
    fn join(&self, script: Script, glyphs: &mut [Glyph], at: usize, table: &mut Table) -> bool {
        let (space, first) = if self.direction == Direction::LeftToRight { (at - 1, at) } else { (at, at - 1) };
        let joint = table.joint(glyphs[first].id, || {
            self.list.fonts[0].joint(&self.style(script, &self.list.request.features), glyphs[first].id)
        });
        if joint == Joint::default() {
            return true;
        }
        // Las marcas de la primera letra tendrían que moverse con ella.
        let neighbor = if first == at { glyphs.get(at + 1) } else { at.checked_sub(2).map(|i| &glyphs[i]) };
        if neighbor.is_some_and(|next| next.cluster == glyphs[first].cluster) {
            return false;
        }
        for (i, change) in [(space, joint.space), (first, joint.first)] {
            glyphs[i].advance += change.advance;
            glyphs[i].x += change.x;
        }
        glyphs[first].safe_to_break = false;
        true
    }

    /// Un trozo compuesto por separado, con las posiciones contadas desde su principio.
    fn cached(&mut self, item: &Item, table: &mut Table) -> Arc<[Piece]> {
        let text = &self.text[item.range.clone()];
        if let Some(pieces) = table.get(text) {
            return pieces;
        }
        let mut composer =
            Composer { library: self.library, list: self.list, text, direction: self.direction, pieces: Vec::new() };
        composer.whole(&Item { range: 0..text.len(), ..item.clone() });
        let pieces: Arc<[Piece]> = composer.pieces.into();
        table.insert(text, pieces.clone());
        pieces
    }

    /// Compone un trozo de una vez.
    fn whole(&mut self, item: &Item) {
        let first_piece = self.pieces.len();
        let mut holes = vec![item.range.clone()];
        let mut tried: Vec<Arc<Font>> = Vec::new();
        for font in self.preferred(item.presentation) {
            self.fill(&font, item, &mut holes);
            tried.push(font);
            if holes.is_empty() {
                break;
            }
        }
        // Las letras que cada hueco ya ha hecho buscar. Si su fuente no lo ha llenado, buscarla otra vez no sirve de
        // nada.
        let mut asked = HashSet::default();
        while !holes.is_empty()
            && let Some(font) = self.next_substitute(&holes, &mut asked, &tried)
        {
            self.fill(&font, item, &mut holes);
            tried.push(font);
        }
        // Lo que no tiene ninguna se ve como un cuadro, y el cuadro es el de la primera.
        for hole in holes {
            let glyphs = self.shape(&tried[0], item.script, hole.clone(), Case::AsWritten, &[]);
            self.pieces.push(Piece { start: hole.start, font: tried[0].clone(), glyphs });
        }
        self.pieces[first_piece..].sort_by_key(|piece| piece.start);
    }

    /// Las fuentes que se prueban primero, por orden. Siempre hay alguna.
    fn preferred(&mut self, presentation: Presentation) -> Vec<Arc<Font>> {
        let fonts = &self.list.fonts;
        let with_color = |color| fonts.iter().filter(move |font| font.has_color() == color).cloned();
        let emoji = |library: &mut Library| library.emoji(&self.list.request);
        match presentation {
            Presentation::Text => fonts.clone(),
            Presentation::Emoji => fonts.iter().cloned().chain(emoji(self.library)).collect(),
            Presentation::ExplicitEmoji => {
                with_color(true).chain(emoji(self.library)).chain(with_color(false)).collect()
            }
            // Las fuentes en color quedan para el final de la búsqueda.
            Presentation::ExplicitText if with_color(false).next().is_some() => with_color(false).collect(),
            Presentation::ExplicitText => fonts.clone(),
        }
    }

    /// La siguiente fuente del equipo que puede llenar algún hueco.
    fn next_substitute(
        &mut self,
        holes: &[Range<usize>],
        asked: &mut HashSet<char>,
        tried: &[Arc<Font>],
    ) -> Option<Arc<Font>> {
        let text = self.text;
        let holes = || holes.iter().map(|hole| &text[hole.clone()]);
        // Primero las letras de una escritura concreta. Los signos que valen para todas están en muchas fuentes y no
        // dicen cuál pega más: solo se pregunta por el primero de cada hueco.
        let letters = holes().flat_map(str::chars).filter(|c| is_definite(*c));
        for c in letters.chain(holes().filter_map(|hole| hole.chars().next()).filter(|c| !is_private(*c))) {
            if asked.len() >= MAX_ASKED {
                break;
            }
            if asked.insert(c)
                && let Some(font) = self.library.substitute(c, self.list)
                && !tried.iter().any(|t| Arc::ptr_eq(t, &font))
            {
                return Some(font);
            }
        }
        None
    }

    /// Llena con una fuente lo que puede y deja en `holes` lo que no.
    fn fill(&mut self, font: &Arc<Font>, item: &Item, holes: &mut Vec<Range<usize>>) {
        let plan = CapsPlan::new(font, item.script, &self.list.request);
        let shrunk = match plan {
            CapsPlan::Features(features) => {
                for hole in std::mem::take(holes) {
                    let glyphs = self.shape(font, item.script, hole.clone(), Case::AsWritten, features);
                    self.keep(font, hole, glyphs, holes);
                }
                return;
            }
            CapsPlan::Fake(shrunk) => shrunk,
            CapsPlan::LowerThenSmall => Shrunk::Others,
        };
        // Cómo se escriben los trozos que cambian: en mayúscula y más pequeños, o con las versalitas de sus minúsculas.
        let (changed, case, features) = if plan == CapsPlan::LowerThenSmall {
            (font.clone(), Case::Lower, caps::SMALL)
        } else {
            (self.library.resized(font, caps::fake_size(font.size())), Case::Upper, &[][..])
        };
        for hole in std::mem::take(holes) {
            let mut start = hole.start;
            for (end, changes) in caps::split(&self.text[hole.clone()], shrunk) {
                let part = start..hole.start + end;
                start = part.end;
                let (font, case, features) =
                    if changes { (&changed, case, features) } else { (font, Case::AsWritten, &[][..]) };
                let glyphs = self.shape(font, item.script, part.clone(), case, features);
                self.keep(font, part, glyphs, holes);
            }
        }
    }

    fn shape(&self, font: &Font, script: Script, range: Range<usize>, case: Case, extra: &[Feature]) -> Vec<Glyph> {
        let request = &self.list.request;
        let joined: Vec<Feature>;
        let features = if extra.is_empty() {
            &request.features
        } else {
            // Lo que se pide con `font-feature-settings` manda más.
            joined = extra.iter().chain(&*request.features).copied().collect();
            &joined[..]
        };
        let style = self.style(script, features);
        let around = [&self.text[..range.start], &self.text[range.end..]];
        let text = &self.text[range.clone()];
        match case {
            Case::AsWritten => {
                let chars = text.char_indices().map(|(i, c)| (c, (range.start + i) as u32));
                font.shape_chars(chars, around, &style)
            }
            Case::Upper => font.shape_chars(caps::uppercase(text, range.start, style.language), around, &style),
            Case::Lower => font.shape_chars(caps::lowercase(text, range.start), around, &style),
        }
    }

    fn style<'b>(&'b self, script: Script, features: &'b [Feature]) -> RunStyle<'b> {
        let language = self.list.request.language.as_deref();
        RunStyle { script: Some(script), language, direction: self.direction, features }
    }

    /// Guarda los glifos de un trozo y apunta como huecos los grupos a los que les falta alguno.
    fn keep(&mut self, font: &Arc<Font>, range: Range<usize>, glyphs: Vec<Glyph>, holes: &mut Vec<Range<usize>>) {
        const MISSING: u16 = 0;
        if glyphs.iter().all(|glyph| glyph.id != MISSING) {
            self.pieces.push(Piece { start: range.start, font: font.clone(), glyphs });
            return;
        }
        let mut groups: Vec<&[Glyph]> = glyphs.chunk_by(|a, b| a.cluster == b.cluster).collect();
        if self.direction == Direction::RightToLeft {
            groups.reverse();
        }
        let is_missing = |group: &[Glyph]| group.iter().any(|glyph| glyph.id == MISSING);
        let mut start = range.start;
        let mut done = 0;
        for same in groups.chunk_by(|a, b| is_missing(a) == is_missing(b)) {
            done += same.len();
            let end = groups.get(done).map_or(range.end, |next| next[0].cluster as usize);
            if is_missing(same[0]) {
                holes.push(start..end);
            } else {
                // De vuelta a la posición en que se dibujan.
                let glyphs = if self.direction == Direction::RightToLeft {
                    same.iter().rev().flat_map(|group| group.iter().copied()).collect()
                } else {
                    same.concat()
                };
                self.pieces.push(Piece { start, font: font.clone(), glyphs });
            }
            start = end;
        }
    }
}

/// Letras de un trozo por las que se pregunta antes de dar por perdidas las que quedan.
const MAX_ASKED: usize = 200;

/// Verdadero si un carácter dice de qué escritura es el texto. Los signos japoneses lo dicen, aunque los usen también
/// en China y en Corea.
fn is_definite(c: char) -> bool {
    matches!(c, '\u{3000}'..='\u{30ff}') || !ucd::script(c.into()).is_generic()
}

/// Los códigos que cada fuente usa para lo que quiere.
fn is_private(c: char) -> bool {
    matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..)
}

/// Qué letras se componen: las que hay, sus mayúsculas o sus minúsculas.
#[derive(Clone, Copy)]
enum Case {
    AsWritten,
    Upper,
    Lower,
}

#[cfg(test)]
mod tests {
    use faro_base::Rng;

    use super::*;
    use crate::catalog::Catalog;
    use crate::{Family, FontRequest};

    const LATIN: &[&str] = &[
        "AVA",
        "Te",
        "fi",
        "office",
        "ff",
        "VAT",
        "\u{201c}Tú\u{201d}",
        "11",
        "1/2",
        "Yo,",
        "añil",
        "e\u{301}l",
        "a",
        "Wa.",
        "th",
        "st",
        "ct",
        "A",
        "T",
        "--",
        "f",
        "¿Y",
        "(j)",
        "\u{2014}",
        "r,",
        "'s",
        "fj",
        "Qu",
        "Zapfino",
        "y",
    ];
    const ARABIC: &[&str] = &["لا", "سلام", "الله", "و", "في", "مُحَمَّد", "ر", "،", "12", "عليكم", "ﷺ", "كتاب", "اَ"];
    const HEBREW: &[&str] = &["שלום", "בְּרֵאשִׁית", "על", "12", "ו", "ירושלים", "\"א\""];

    /// En todas las fuentes del equipo, componer palabra a palabra da lo mismo que componer de una vez.
    #[test]
    fn por_palabras_sale_lo_mismo() {
        let catalog = Catalog::system();
        let mut library = Library::new(Some(catalog));
        let mut families: Vec<&str> =
            catalog.ids().map(|id| catalog.entry(id).family()).filter(|name| !name.starts_with('.')).collect();
        families.dedup();
        let mut rng = Rng::new(5);
        let (mut by_words, mut total) = (0, 0);
        for family in families {
            for (words, direction) in
                [(LATIN, Direction::LeftToRight), (ARABIC, Direction::RightToLeft), (HEBREW, Direction::RightToLeft)]
            {
                let mut request = FontRequest::new(Family::Named(family.into()), 20.0);
                request.weight = [400.0, 700.0][rng.below(2)];
                let list = library.list(&request);
                let text = (0..60).map(|_| *rng.pick(words)).collect::<Vec<_>>().join(" ");
                let item = &itemize(&text, 0..text.len())[0];
                let mut run = |quick: bool| {
                    let mut composer =
                        Composer { library: &mut library, list: &list, text: &text, direction, pieces: Vec::new() };
                    if quick {
                        composer.item(item)
                    } else {
                        composer.whole(item)
                    }
                    let mut pieces = composer.pieces;
                    if direction == Direction::RightToLeft {
                        pieces.reverse();
                    }
                    let count = pieces.len();
                    (count, pieces.into_iter().flat_map(|piece| piece.glyphs).collect::<Vec<Glyph>>())
                };
                let ((_, quick), (count, whole)) = (run(true), run(false));
                assert_eq!(quick.len(), whole.len(), "{family}: {text}");
                for (a, b) in quick.iter().zip(&whole) {
                    let close = |a: f32, b: f32| (a - b).abs() < 0.001;
                    assert!(
                        a.id == b.id
                            && a.cluster == b.cluster
                            && close(a.advance, b.advance)
                            && close(a.x, b.x)
                            && close(a.y, b.y),
                        "{family}, {direction:?}: {a:?} en vez de {b:?} en «{}»",
                        &text[..a.cluster as usize + 12]
                    );
                    assert!(
                        !a.safe_to_break || b.safe_to_break || a.cluster == 0,
                        "{family}: {a:?} y {b:?} no se corta igual"
                    );
                }
                let setting =
                    Setting { list: list.id, script: item.script, presentation: item.presentation, direction };
                let table = library.words.take(setting).expect("se acaba de usar");
                if count == 1 {
                    total += 1;
                    by_words += usize::from(table.interest != Interest::Context);
                }
            }
        }
        println!("{by_words} de {total}");
    }
}
