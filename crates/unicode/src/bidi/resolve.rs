//! Las reglas del algoritmo bidireccional sobre un párrafo, en el orden en que las da el anexo.

use super::BaseDirection;
use crate::properties::bidi_class;
use crate::tables::BRACKETS;
use crate::tables::BidiClass::{self, *};

/// Cuántos niveles se pueden anidar (BD2).
const MAX_DEPTH: u8 = 125;

/// Cuántos paréntesis abiertos se recuerdan (BD16).
const MAX_BRACKETS: usize = 63;

/// Un párrafo a medio resolver. Todos los vectores van por caracteres.
pub(super) struct Paragraph {
    chars: Vec<char>,
    /// La clase de cada carácter tal como es.
    original: Vec<BidiClass>,
    /// La que le van dejando las reglas.
    classes: Vec<BidiClass>,
    levels: Vec<u8>,
    base: u8,
}

fn is_isolate_initiator(class: BidiClass) -> bool {
    matches!(class, LeftToRightIsolate | RightToLeftIsolate | FirstStrongIsolate)
}

/// Los que la regla X9 quita. Aquí siguen, pero nadie los mira y al final toman el nivel de lo que tienen delante.
fn is_removed(class: BidiClass) -> bool {
    matches!(
        class,
        LeftToRightEmbedding
            | RightToLeftEmbedding
            | LeftToRightOverride
            | RightToLeftOverride
            | PopDirectionalFormat
            | BoundaryNeutral
    )
}

fn is_neutral(class: BidiClass) -> bool {
    matches!(class, ParagraphSeparator | SegmentSeparator | WhiteSpace | OtherNeutral | PopDirectionalIsolate)
        || is_isolate_initiator(class)
}

fn direction_of(level: u8) -> BidiClass {
    if level.is_multiple_of(2) { Left } else { Right }
}

/// Si la primera letra va de derecha a izquierda (P2 y P3). Salta los trozos aislados y se para en un cierre que no abrió nadie.
pub(super) fn first_strong(classes: impl Iterator<Item = BidiClass>) -> Option<bool> {
    let mut depth = 0u32;
    for class in classes {
        match class {
            _ if is_isolate_initiator(class) => depth += 1,
            PopDirectionalIsolate => depth = depth.saturating_sub(1),
            Left if depth == 0 => return Some(false),
            Right | ArabicLetter if depth == 0 => return Some(true),
            _ => {}
        }
    }
    None
}

impl Paragraph {
    pub(super) fn new(text: &str, base: BaseDirection) -> Paragraph {
        let chars: Vec<char> = text.chars().collect();
        let original: Vec<BidiClass> = chars.iter().map(|&c| bidi_class(c)).collect();
        let base = match base {
            BaseDirection::LeftToRight => 0,
            BaseDirection::RightToLeft => 1,
            BaseDirection::Auto => u8::from(first_strong(original.iter().copied()) == Some(true)),
        };
        Paragraph { levels: vec![base; chars.len()], classes: original.clone(), chars, original, base }
    }

    pub(super) fn levels(&self) -> &[u8] {
        &self.levels
    }

    pub(super) fn resolve(&mut self) {
        self.explicit_levels();
        for sequence in self.isolating_run_sequences() {
            let (start, end) = self.outer_directions(&sequence);
            self.resolve_weak(&sequence, start);
            self.resolve_brackets(&sequence, start);
            self.resolve_neutral(&sequence, start, end);
        }
        // I1 e I2
        for (level, &class) in self.levels.iter_mut().zip(&self.classes) {
            *level += match (class, *level % 2) {
                (Right, 0) | (Left | EuropeanNumber | ArabicNumber, 1) => 1,
                (EuropeanNumber | ArabicNumber, 0) => 2,
                _ => 0,
            };
        }
        self.level_removed();
        self.reset_trailing_spaces();
    }

    /// Reglas X1 a X8: lo que dicen los caracteres de control.
    fn explicit_levels(&mut self) {
        #[derive(Clone, Copy)]
        struct Status {
            level: u8,
            /// Sentido que se impone a todo, sea lo que sea.
            forced: Option<BidiClass>,
            is_isolate: bool,
        }
        let mut stack = vec![Status { level: self.base, forced: None, is_isolate: false }];
        let (mut overflow_isolates, mut overflow_embeddings, mut valid_isolates) = (0u32, 0u32, 0u32);
        for i in 0..self.chars.len() {
            let class = self.original[i];
            let current = *stack.last().expect("la base no se quita nunca");
            let goes_right_to_left = match class {
                RightToLeftEmbedding | RightToLeftOverride | RightToLeftIsolate => true,
                // X5c: se decide por lo que hay dentro, hasta su cierre.
                FirstStrongIsolate => self.first_strong_inside(i),
                _ => false,
            };
            let next_level = if goes_right_to_left { (current.level + 1) | 1 } else { (current.level + 2) & !1 };
            let fits = next_level <= MAX_DEPTH && overflow_isolates == 0 && overflow_embeddings == 0;
            match class {
                LeftToRightEmbedding | RightToLeftEmbedding | LeftToRightOverride | RightToLeftOverride => {
                    self.levels[i] = current.level;
                    if fits {
                        let forced = match class {
                            LeftToRightOverride => Some(Left),
                            RightToLeftOverride => Some(Right),
                            _ => None,
                        };
                        stack.push(Status { level: next_level, forced, is_isolate: false });
                    } else if overflow_isolates == 0 {
                        overflow_embeddings += 1;
                    }
                }
                LeftToRightIsolate | RightToLeftIsolate | FirstStrongIsolate => {
                    self.levels[i] = current.level;
                    self.classes[i] = current.forced.unwrap_or(class);
                    if fits {
                        valid_isolates += 1;
                        stack.push(Status { level: next_level, forced: None, is_isolate: true });
                    } else {
                        overflow_isolates += 1;
                    }
                }
                PopDirectionalIsolate => {
                    if overflow_isolates > 0 {
                        overflow_isolates -= 1;
                    } else if valid_isolates > 0 {
                        overflow_embeddings = 0;
                        while stack.pop().is_some_and(|status| !status.is_isolate) {}
                        valid_isolates -= 1;
                    }
                    let current = stack.last().expect("la base no se quita nunca");
                    self.levels[i] = current.level;
                    self.classes[i] = current.forced.unwrap_or(class);
                }
                PopDirectionalFormat => {
                    self.levels[i] = current.level;
                    if overflow_isolates > 0 {
                    } else if overflow_embeddings > 0 {
                        overflow_embeddings -= 1;
                    } else if !current.is_isolate && stack.len() > 1 {
                        stack.pop();
                    }
                }
                ParagraphSeparator => self.levels[i] = self.base,
                BoundaryNeutral => self.levels[i] = current.level,
                _ => {
                    self.levels[i] = current.level;
                    self.classes[i] = current.forced.unwrap_or(class);
                }
            }
        }
    }

    /// Si lo que hay dentro del aislamiento que abre `at` va de derecha a izquierda.
    fn first_strong_inside(&self, at: usize) -> bool {
        let mut depth = 1u32;
        let inside = self.original[at + 1..].iter().copied().take_while(|&class| {
            match class {
                PopDirectionalIsolate => depth -= 1,
                _ if is_isolate_initiator(class) => depth += 1,
                _ => {}
            }
            depth > 0
        });
        first_strong(inside) == Some(true)
    }

    /// Regla X10: los tramos de un mismo nivel, unidos por encima de los trozos aislados que tienen en medio.
    fn isolating_run_sequences(&self) -> Vec<Vec<usize>> {
        let mut sequences: Vec<Vec<usize>> = Vec::new();
        // Los que han quedado interrumpidos por un aislamiento que aún no se ha cerrado.
        let mut open: Vec<usize> = Vec::new();
        let mut current: Option<usize> = None;
        let mut last_level = None;
        for i in (0..self.chars.len()).filter(|&i| !is_removed(self.original[i])) {
            if last_level != Some(self.levels[i]) {
                // La vuelta de un aislamiento continúa donde se quedó.
                let resumed = if self.original[i] == PopDirectionalIsolate { open.pop() } else { None };
                current = resumed.or_else(|| {
                    sequences.push(Vec::new());
                    Some(sequences.len() - 1)
                });
                last_level = Some(self.levels[i]);
            }
            let sequence = current.expect("se acaba de elegir");
            sequences[sequence].push(i);
            if is_isolate_initiator(self.original[i]) && self.opens_level(i) {
                open.push(sequence);
            }
        }
        sequences
    }

    /// Si tras el que abre un aislamiento cambia de verdad el nivel. No cambia si se ha pasado el máximo.
    fn opens_level(&self, at: usize) -> bool {
        let next = (at + 1..self.chars.len()).find(|&i| !is_removed(self.original[i]));
        next.is_some_and(|next| self.levels[next] > self.levels[at])
    }

    /// El sentido de lo que rodea a una secuencia: `sos` y `eos`.
    fn outer_directions(&self, sequence: &[usize]) -> (BidiClass, BidiClass) {
        let (first, last) = (sequence[0], sequence[sequence.len() - 1]);
        let is_present = |&i: &usize| !is_removed(self.original[i]);
        let before = (0..first).rev().find(is_present).map_or(self.base, |i| self.levels[i]);
        // Si acaba abriendo un aislamiento que nadie cierra, lo siguiente es el párrafo.
        let after = if is_isolate_initiator(self.original[last]) {
            self.base
        } else {
            (last + 1..self.chars.len()).find(is_present).map_or(self.base, |i| self.levels[i])
        };
        let level = self.levels[first];
        (direction_of(level.max(before)), direction_of(level.max(after)))
    }

    /// Reglas W1 a W7: los números y sus signos.
    fn resolve_weak(&mut self, sequence: &[usize], start: BidiClass) {
        let classes = &mut self.classes;
        // W1, W2 y W3
        let mut previous = start;
        let mut strong = start;
        for &i in sequence {
            classes[i] = match classes[i] {
                NonspacingMark if is_isolate_initiator(previous) || previous == PopDirectionalIsolate => OtherNeutral,
                NonspacingMark => previous,
                class => class,
            };
            previous = classes[i];
            match classes[i] {
                Left | Right | ArabicLetter => strong = classes[i],
                EuropeanNumber if strong == ArabicLetter => classes[i] = ArabicNumber,
                _ => {}
            }
        }
        for &i in sequence {
            if classes[i] == ArabicLetter {
                classes[i] = Right;
            }
        }
        // W4: un separador entre dos números del mismo tipo es parte del número.
        for window in sequence.windows(3) {
            let [before, middle, after] = [window[0], window[1], window[2]].map(|i| classes[i]);
            if before == after
                && (middle == CommonSeparator && matches!(before, EuropeanNumber | ArabicNumber)
                    || middle == EuropeanSeparator && before == EuropeanNumber)
            {
                classes[window[1]] = before;
            }
        }
        // W5 y W6: `%` o `$` junto a un número europeo también lo son; lo demás se queda en neutro.
        let mut k = 0;
        while k < sequence.len() {
            if classes[sequence[k]] != EuropeanTerminator {
                k += 1;
                continue;
            }
            let run = sequence[k..].iter().take_while(|&&i| classes[i] == EuropeanTerminator).count();
            let touches = |at: Option<&usize>| at.is_some_and(|&i| classes[i] == EuropeanNumber);
            let is_number = touches(sequence.get(k + run)) || k > 0 && touches(sequence.get(k - 1));
            for &i in &sequence[k..k + run] {
                classes[i] = if is_number { EuropeanNumber } else { OtherNeutral };
            }
            k += run;
        }
        // W6 y W7
        let mut strong = start;
        for &i in sequence {
            match classes[i] {
                EuropeanSeparator | CommonSeparator => classes[i] = OtherNeutral,
                Left | Right => strong = classes[i],
                EuropeanNumber if strong == Left => classes[i] = Left,
                _ => {}
            }
        }
    }

    /// Regla N0: los dos paréntesis de una pareja van en el mismo sentido.
    fn resolve_brackets(&mut self, sequence: &[usize], start: BidiClass) {
        let embedding = direction_of(self.levels[sequence[0]]);
        // Para estas reglas los números van hacia la derecha en hebreo y en árabe.
        let strong = |class| match class {
            Left => Some(Left),
            Right | EuropeanNumber | ArabicNumber => Some(Right),
            _ => None,
        };
        for (open, close) in self.bracket_pairs(sequence) {
            let mut inside = sequence[open + 1..close].iter().filter_map(|&i| strong(self.classes[i])).peekable();
            if inside.peek().is_none() {
                continue; // N0d
            }
            let direction = if inside.any(|d| d == embedding) {
                embedding
            } else {
                // N0c: dentro solo hay texto del otro sentido. Vale ese si es también el de lo que hay delante.
                let before = sequence[..open].iter().rev().find_map(|&i| strong(self.classes[i])).unwrap_or(start);
                if before == embedding { embedding } else { before }
            };
            for at in [open, close] {
                self.classes[sequence[at]] = direction;
                // Las marcas que llevara el paréntesis van con él.
                for &i in sequence[at + 1..].iter().take_while(|&&i| self.original[i] == NonspacingMark) {
                    self.classes[i] = direction;
                }
            }
        }
    }

    /// Las parejas de paréntesis, por orden de apertura y como posiciones en la secuencia (BD16).
    fn bracket_pairs(&self, sequence: &[usize]) -> Vec<(usize, usize)> {
        let mut open: Vec<(u32, usize)> = Vec::new();
        let mut pairs = Vec::new();
        for (at, &i) in sequence.iter().enumerate() {
            if self.classes[i] != OtherNeutral {
                continue;
            }
            let Ok(found) = BRACKETS.binary_search_by_key(&u32::from(self.chars[i]), |b| b.0) else { continue };
            let (_, pair, opens) = BRACKETS[found];
            if opens {
                if open.len() == MAX_BRACKETS {
                    break;
                }
                open.push((pair, at));
            } else if let Some(depth) = open.iter().rposition(|&(other, _)| other == pair) {
                pairs.push((open[depth].1, at));
                open.truncate(depth);
            }
        }
        pairs.sort_unstable();
        pairs
    }

    /// Reglas N1 y N2: espacios y signos van con lo que tienen a los dos lados si coincide, y si no, con el párrafo.
    fn resolve_neutral(&mut self, sequence: &[usize], start: BidiClass, end: BidiClass) {
        let direction = |class| if class == Left { Left } else { Right };
        let embedding = direction_of(self.levels[sequence[0]]);
        let mut before = start;
        let mut k = 0;
        while k < sequence.len() {
            let class = self.classes[sequence[k]];
            if !is_neutral(class) {
                before = direction(class);
                k += 1;
                continue;
            }
            let run = sequence[k..].iter().take_while(|&&i| is_neutral(self.classes[i])).count();
            let after = sequence.get(k + run).map_or(end, |&i| direction(self.classes[i]));
            for &i in &sequence[k..k + run] {
                self.classes[i] = if before == after { before } else { embedding };
            }
            k += run;
        }
    }

    /// Los que quitó X9 toman el nivel de lo que tienen delante, para que no partan ningún tramo.
    fn level_removed(&mut self) {
        let mut level = self.base;
        for (i, &class) in self.original.iter().enumerate() {
            if is_removed(class) {
                self.levels[i] = level;
            }
            level = self.levels[i];
        }
    }

    /// Regla L1: los separadores, y los espacios que los preceden o que acaban el párrafo, vuelven al nivel del párrafo.
    fn reset_trailing_spaces(&mut self) {
        let mut is_trailing = true;
        for (level, &class) in self.levels.iter_mut().zip(&self.original).rev() {
            is_trailing = match class {
                ParagraphSeparator | SegmentSeparator => true,
                WhiteSpace | PopDirectionalIsolate => is_trailing,
                _ if is_isolate_initiator(class) || is_removed(class) => is_trailing,
                _ => false,
            };
            if is_trailing {
                *level = self.base;
            }
        }
    }
}
