//! Reparto de un párrafo en líneas (CSS Text 3 §5, CSS Inline 3 §2).
//!
//! Se van tomando elementos hasta que uno no cabe, y entonces se vuelve al último sitio en el que se podía cortar. Solo se decide **qué** va
//! en cada línea: la altura, la alineación y el orden en que se ve los pone [`line`](super::line).

use std::ops::Range;
use std::rc::Rc;

use faro_base::Lu;
use faro_css::values::Hyphens;
use faro_font::FontContext;
use faro_unicode::{next_grapheme, previous_grapheme};

use super::paragraph::{InlineStyle, Item, ItemKind, LineEndSpaces, Paragraph};
use super::shape::Shaped;

/// Lo que ocupa a lo ancho un elemento que no es texto.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) enum ItemSize {
    #[default]
    None,
    /// Margen, borde y relleno del lado por el que empieza una caja en línea, o por el que acaba.
    Edge(Lu),
    /// Caja de margen de una caja atómica.
    Atomic(Lu),
}

/// Hasta dónde puede llegar una línea que tiene `available`. Se perdona el paso más pequeño, que casi siempre sale de haber redondeado. Tiene que
/// decirlo igual quien la reparte y quien la coloca: si no, una línea justa no cabe en ninguna parte.
pub(super) fn limit(available: Lu) -> Lu {
    available + Lu::from_raw(1)
}

/// Por dónde va el reparto.
#[derive(Clone, Debug, Default)]
pub(super) struct Cursor {
    /// Primer elemento de la línea.
    pub item: usize,
    /// Posición en el texto.
    pub at: u32,
    /// Lo que queda de ese elemento, compuesto de nuevo porque la línea anterior lo cortó por un sitio donde las letras se tocaban.
    pub rest: Option<Rc<Shaped>>,
}

/// La parte de un elemento que cae en una línea.
#[derive(Clone, Debug)]
pub(super) struct Piece {
    pub item: usize,
    pub range: Range<u32>,
    pub width: Lu,
    /// Glifos propios, si no valen los del elemento.
    pub shaped: Option<Rc<Shaped>>,
}

/// Por qué acaba una línea.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Ending {
    /// No cabía más.
    Wrap,
    /// Un salto obligado.
    Forced,
    /// No queda nada.
    End,
}

/// Una línea.
#[derive(Clone, Debug)]
pub(super) struct Row {
    pub pieces: Vec<Piece>,
    /// Lo que ocupa, sin los espacios que cuelgan al final.
    pub width: Lu,
    /// Lo que ocupan los espacios que cuelgan.
    pub hang: Lu,
    pub ending: Ending,
    /// Hay algo más que cajas en línea que empiezan o acaban.
    pub has_content: bool,
    /// Acaba partiendo una palabra por un guion opcional, que hay que dibujar. Ya está contado en `width`.
    pub is_hyphenated: bool,
    /// Dónde empieza la siguiente.
    pub next: Cursor,
}

pub(super) struct Breaker<'a> {
    pub paragraph: &'a Paragraph,
    pub fonts: &'a FontContext,
    /// Uno por elemento.
    pub sizes: &'a [ItemSize],
    /// Se busca el ancho mínimo: algunos estilos que parten palabras no cuentan para él.
    pub for_min: bool,
}

/// Una línea a medio llenar.
struct Filling {
    /// Lo que se mete la línea por delante.
    indent: Lu,
    /// Sitio que hay, sangría incluida.
    available: Lu,
    pieces: Vec<Piece>,
    /// Lo que ocupan, con la sangría y los espacios.
    x: Lu,
    /// Cuánto de eso son espacios que no contarían si la línea acabara aquí.
    trailing: Lu,
    /// Ya hay algo que se ve: a partir de aquí tiene sentido cortar.
    has_content: bool,
    /// Sitio que se guarda para el guion opcional con el que acaba el último texto. Chromium lo cuenta aunque no llegue a dibujarlo.
    reserved: Lu,
}

impl Breaker<'_> {
    fn style(&self, item: &Item) -> &InlineStyle {
        &self.paragraph.styles[item.style]
    }

    fn breaks_words(&self, item: &Item) -> bool {
        let style = self.style(item);
        if self.for_min { style.breaks_words_in_min } else { style.breaks_words }
    }

    /// Llena una línea de ancho `available` a partir de `start`, dejando `indent` de sangría.
    ///
    /// Al llegar a un flotante llama a `place_float` con su elemento y con lo que ocupa ya la línea. Si lo ha puesto al lado, devuelve el
    /// ancho que queda para la línea entera.
    pub fn next_row(
        &self,
        start: Cursor,
        indent: Lu,
        available: Lu,
        mut place_float: impl FnMut(usize, Lu) -> Option<Lu>,
    ) -> Row {
        let p = self.paragraph;
        let mut line = Filling {
            indent,
            available,
            pieces: Vec::new(),
            x: indent,
            trailing: Lu::ZERO,
            has_content: false,
            reserved: Lu::ZERO,
        };
        let mut at = start.at;
        let mut rest = start.rest.clone();
        // Ya no cabe y no hay dónde cortar: se corta en cuanto se pueda.
        let mut overflows = false;
        // Cuánto contenido había al empezar cada caja abierta, para saber si tiene algo dentro cuando acaba.
        let (mut contents, mut opened) = (0, Vec::new());
        // Lo último que se ha puesto es texto que se puede partir por cualquier letra: también detrás de la última.
        let mut is_after_loose = false;
        let mut i = start.item;
        while let Some(item) = p.items.get(i) {
            let is_new_content =
                matches!(item.kind, ItemKind::Text(_) | ItemKind::Atomic | ItemKind::Tab | ItemKind::WordBreak);
            let here = Cursor { item: i, at, rest: None };
            // Las cajas que se abren justo antes van con lo que tienen dentro, aunque lleven un carácter que cambia el sentido.
            let edge = |at: u32| {
                let is_open = |item: &&Item| item.range.is_empty() || matches!(item.kind, ItemKind::Open);
                p.items[..i].iter().rev().take_while(is_open).last().map_or(at, |item| item.range.start.min(at))
            };
            if overflows && is_new_content && line.has_content {
                let edge = edge(at);
                if p.breaks_at(edge) || (matches!(item.kind, ItemKind::Text(_)) && is_after_loose) {
                    return self.cut_at(&line, edge, here);
                }
            }
            let splits_before = line.has_content && is_after_loose;
            if is_new_content {
                contents += 1;
                is_after_loose = matches!(item.kind, ItemKind::Text(_)) && self.breaks_words(item);
            }
            match &item.kind {
                ItemKind::Text(whole) => {
                    // De lo que viene de la línea anterior solo hay lo justo: tiene que llegar para llenar esta.
                    let mut own = rest.take().map(|own| own.grown(whole, at, line.limit() - line.x, 0));
                    let shaped = own.as_deref().unwrap_or(whole);
                    let end = item.range.end;
                    // Un corte delante de un espacio lo deja al principio de la línea, donde tampoco se ve.
                    let is_first = || line.pieces.iter().all(|piece| piece.range.is_empty());
                    let vanishes = self.style(item).spaces == LineEndSpaces::Vanish;
                    if start.at > 0 && vanishes && p.text[at as usize..end as usize].starts_with(' ') && is_first() {
                        at += 1;
                        if at == end {
                            line.push(i, at..at, Lu::ZERO);
                            i += 1;
                            continue;
                        }
                    }
                    let room = line.limit() - line.x;
                    line.reserved = self.hyphen_after(item);
                    let width = shaped.width(at..p.trimmed(item.style, at..end)) + line.reserved;
                    let first_inside = || p.breaks_inside(at..end).first().map(|b| b.at as u32);
                    let cut = if overflows {
                        first_inside()
                    } else if width <= room {
                        None
                    } else if let Some(cut) = self.last_fitting(item, shaped, at..end, room) {
                        Some(cut)
                    } else if let Some(row) = self.rewind(&line, start.at, here.clone(), at) {
                        return row;
                    } else if self.breaks_words(item) {
                        let mut cut = self.cut_word(item, shaped, at..end, room, splits_before);
                        // Si justo ahí hay un guion opcional también tiene que caber.
                        let hyphen = if p.is_after_soft_hyphen(cut, true) { self.hyphen_width(item) } else { Lu::ZERO };
                        if hyphen > Lu::ZERO && shaped.width(at..p.trimmed(item.style, at..cut)) + hyphen > room {
                            cut = self.cut_word(item, shaped, at..end, room - hyphen, splits_before);
                        }
                        if cut == at {
                            return self.cut_at(&line, edge(at), here);
                        }
                        // Ni siquiera la última letra cabe, pero alguna tiene que haber: lo que siga va en otra línea.
                        overflows = cut == end;
                        Some(cut).filter(|cut| *cut < end)
                    } else if splits_before {
                        return self.cut_at(&line, edge(at), here);
                    } else {
                        overflows = true;
                        first_inside()
                    };
                    let stop = cut.unwrap_or(end);
                    own = own.map(|own| own.grown(whole, at, Lu::MIN, stop));
                    let shaped = own.as_deref().unwrap_or(whole);
                    self.push_text(&mut line, i, at..stop, shaped, own.clone());
                    if let Some(cut) = cut {
                        let rest = self.rest(item, shaped, own.clone(), cut);
                        return self.finish(line, Ending::Wrap, Cursor { item: i, at: cut, rest });
                    }
                    at = end;
                }
                ItemKind::Atomic => {
                    let ItemSize::Atomic(width) = self.sizes[i] else {
                        unreachable!("toda caja atómica tiene medida")
                    };
                    if !overflows && line.x + width > line.limit() {
                        if let Some(row) = self.rewind(&line, start.at, here.clone(), at) {
                            return row;
                        }
                        overflows = true;
                    }
                    line.push(i, item.range.clone(), width);
                    (line.has_content, line.reserved) = (true, Lu::ZERO);
                    at = item.range.end;
                }
                ItemKind::Tab => {
                    let width = self.tab_width(item, line.x);
                    let hangs = self.style(item).spaces == LineEndSpaces::Hang;
                    if !overflows && !hangs && line.x + width > line.limit() {
                        if let Some(row) = self.rewind(&line, start.at, here.clone(), at) {
                            return row;
                        }
                        overflows = true;
                    }
                    let trailing = if hangs { line.trailing + width } else { Lu::ZERO };
                    line.push(i, item.range.clone(), width);
                    (line.trailing, line.has_content) = (trailing, true);
                    at = item.range.end;
                }
                ItemKind::WordBreak => {
                    line.push(i, item.range.clone(), Lu::ZERO);
                    // Ha pasado por aquí: el corte que hay detrás ya vale.
                    line.has_content = true;
                    at = item.range.end;
                }
                ItemKind::Break => {
                    line.push(i, item.range.clone(), Lu::ZERO);
                    at = item.range.end;
                    i += 1;
                    // Las cajas que acaban justo aquí no pasan a la línea siguiente.
                    while p.items.get(i).is_some_and(|next| matches!(next.kind, ItemKind::Close)) {
                        line.push(i, p.items[i].range.clone(), self.edge(i));
                        at = p.items[i].range.end;
                        i += 1;
                    }
                    return self.finish(line, Ending::Forced, Cursor { item: i, at, rest: None });
                }
                ItemKind::Open => {
                    opened.push(contents);
                    let trailing = line.trailing;
                    line.push(i, item.range.clone(), self.edge(i));
                    line.trailing = trailing;
                    at = item.range.end;
                }
                ItemKind::Close => {
                    let width = self.edge(i);
                    // El borde final va con la palabra que tiene delante: si no cabe, bajan los dos. Si la caja está vacía o acaba en un espacio, se
                    // queda aunque no quepa.
                    let before = &p.text[..at as usize];
                    let is_after_space = before.ends_with(' ') && (before.len() == p.text.len() || p.breaks_at(at));
                    // El carácter con el que se cierra un cambio de sentido cuenta como contenido.
                    let has_word = (contents > opened.pop().unwrap_or(0) || !item.range.is_empty()) && !is_after_space;
                    let used = line.x - line.trailing + line.reserved;
                    if !overflows && has_word && width > Lu::ZERO && used + width > line.limit() {
                        if let Some(row) = self.rewind(&line, start.at, here, at.saturating_sub(1)) {
                            return row;
                        }
                        overflows = true;
                    }
                    let trailing = line.trailing;
                    line.push(i, item.range.clone(), width);
                    line.trailing = trailing;
                    at = item.range.end;
                }
                ItemKind::Float => {
                    if let Some(width) = place_float(i, line.x - line.trailing) {
                        line.available = width;
                    }
                }
                ItemKind::OutOfFlow => {
                    // Detrás de algo que se sale de la línea ya no cabe nada más.
                    let is_last = || p.items[i..].iter().all(|item| item.range.is_empty());
                    let wraps = || {
                        let last = line.pieces.iter().rev().find(|piece| !piece.range.is_empty());
                        last.is_some_and(|piece| self.style(&p.items[piece.item]).wraps)
                    };
                    if overflows && is_last() && wraps() {
                        return self.cut_at(&line, at, here);
                    }
                    let trailing = line.trailing;
                    line.push(i, item.range.clone(), Lu::ZERO);
                    line.trailing = trailing;
                }
            }
            i += 1;
        }
        self.finish(line, Ending::End, Cursor { item: i, at, rest: None })
    }

    fn edge(&self, item: usize) -> Lu {
        if let ItemSize::Edge(width) = self.sizes[item] { width } else { Lu::ZERO }
    }

    fn push_text(&self, line: &mut Filling, i: usize, range: Range<u32>, shaped: &Shaped, own: Option<Rc<Shaped>>) {
        let item = &self.paragraph.items[i];
        let visible = self.paragraph.trimmed(item.style, range.clone());
        // Un corte entre letras que se tocan cambia sus formas: hay que componer el trozo de nuevo.
        let own = if range.end < item.range.end && !shaped.is_safe(range.end) {
            Some(self.shape(item, range.clone()))
        } else {
            own
        };
        let shaped = own.as_deref().unwrap_or(shaped);
        let width = shaped.width(range.clone()).non_negative();
        let trailing = width - shaped.width(range.start..visible).non_negative();
        let was_trailing = line.trailing;
        line.pieces.push(Piece { item: i, range: range.clone(), width, shaped: own });
        line.x += width;
        line.trailing = if visible > range.start { trailing } else { was_trailing + trailing };
        line.has_content |= !range.is_empty();
    }

    fn shape(&self, item: &Item, range: Range<u32>) -> Rc<Shaped> {
        let style = &self.style(item).text;
        Rc::new(Shaped::new(self.fonts, style, &self.paragraph.text, range, item.level % 2 == 1))
    }

    /// Los glifos con los que empieza la línea siguiente si se corta un texto en `cut`. `own` son los suyos, si no son los del elemento.
    fn rest(&self, item: &Item, shaped: &Shaped, own: Option<Rc<Shaped>>, cut: u32) -> Option<Rc<Shaped>> {
        if shaped.is_safe(cut) {
            return own;
        }
        Some(Rc::new(shaped.rest(self.fonts, &self.style(item).text, &self.paragraph.text, cut)))
    }

    /// El último corte de dentro de un texto que deja en la línea algo que cabe.
    fn last_fitting(&self, item: &Item, shaped: &Shaped, range: Range<u32>, room: Lu) -> Option<u32> {
        let p = self.paragraph;
        let breaks = p.breaks_inside(range.clone());
        let width = |cut: u32| shaped.width(range.start..p.trimmed(item.style, range.start..cut));
        let mut count = breaks.partition_point(|b| width(b.at as u32) <= room);
        while count > 0 {
            let cut = breaks[count - 1].at as u32;
            if !p.is_after_soft_hyphen(cut, true) || width(cut) + self.hyphen_width(item) <= room {
                return Some(cut);
            }
            count -= 1;
        }
        None
    }

    fn hyphen_width(&self, item: &Item) -> Lu {
        let (text, shaped) = self.style(item).hyphen(self.fonts);
        shaped.width(0..text.len() as u32)
    }

    /// Lo mínimo que ocupa el último texto con los bordes de las cajas que acaban detrás. Chromium los suma a su palabra más larga, y no a la última.
    pub fn last_item_min(&self) -> Lu {
        let p = self.paragraph;
        let mut edges = Lu::ZERO;
        for (i, item) in p.items.iter().enumerate().rev() {
            match &item.kind {
                ItemKind::Close => edges += self.edge(i),
                ItemKind::OutOfFlow => {}
                ItemKind::Text(shaped) if !self.breaks_words(item) => {
                    let stops = p.breaks_inside(item.range.clone()).iter().map(|b| b.at as u32).chain([item.range.end]);
                    let mut from = item.range.start;
                    let mut widest = Lu::ZERO;
                    for to in stops {
                        let hyphen = if to < item.range.end && p.is_after_soft_hyphen(to, false) {
                            self.hyphen_width(item)
                        } else {
                            Lu::ZERO
                        };
                        widest = widest.max(shaped.width(from..p.trimmed(item.style, from..to)) + hyphen);
                        from = to;
                    }
                    return if edges > Lu::ZERO { widest + edges } else { Lu::ZERO };
                }
                _ => break,
            }
        }
        Lu::ZERO
    }

    /// Lo que ocuparía el guion si un texto acaba en uno opcional.
    fn hyphen_after(&self, item: &Item) -> Lu {
        let is_shown = self.paragraph.is_after_soft_hyphen(item.range.end, false)
            && *self.style(item).computed.hyphens() != Hyphens::None;
        if is_shown { self.hyphen_width(item) } else { Lu::ZERO }
    }

    /// Lo mismo con el final de todo.
    pub fn closing_hyphen(&self) -> Lu {
        let last = self.paragraph.items.iter().rev().find(|item| !item.range.is_empty());
        last.filter(|item| self.style(item).wraps).map_or(Lu::ZERO, |item| self.hyphen_after(item))
    }

    /// Dónde partir una palabra que no cabe ni sola: por la última letra que entra, y como poco por la primera si no puede bajar entera
    /// (`splits_before`). Los espacios que vengan justo detrás se quedan.
    fn cut_word(&self, item: &Item, shaped: &Shaped, range: Range<u32>, room: Lu, splits_before: bool) -> u32 {
        let text = &self.paragraph.text;
        let fits = shaped.fit(range.start, room.non_negative()).min(range.end);
        // Una letra con sus acentos no se separa.
        let is_boundary = |at: u32| next_grapheme(text, previous_grapheme(text, at as usize)) == at as usize;
        let mut cut = fits;
        while cut > range.start && !is_boundary(cut) {
            cut = previous_grapheme(text, cut as usize) as u32;
        }
        if cut == range.start {
            if splits_before {
                return cut;
            }
            cut = (next_grapheme(text, range.start as usize) as u32).min(range.end);
        }
        if self.style(item).spaces != LineEndSpaces::Stay {
            let after = &text[cut as usize..range.end as usize];
            cut += (after.len() - after.trim_start_matches(' ').len()) as u32;
        }
        cut
    }

    /// Distancia hasta la siguiente parada de tabulación. Si queda a menos de medio espacio, se salta a la otra (CSS Text 3 §4.2).
    fn tab_width(&self, item: &Item, x: Lu) -> Lu {
        use faro_css::values::TabSize;
        // Las paradas son las del bloque: se cuentan con sus espacios aunque la tabulación esté en otra letra.
        let around = &self.paragraph.styles[0].text;
        let metrics = around.font.metrics();
        let space = Shaped::new(self.fonts, around, " ", 0..1, false).width(0..1).to_f32();
        let stop = match self.style(item).computed.tab_size() {
            TabSize::Number(n) => *n * space,
            TabSize::Length(px) => px.0,
        };
        if stop <= 0.0 {
            return Lu::ZERO;
        }
        let x = x.to_f32();
        let mut width = stop - x.rem_euclid(stop);
        if width < metrics.zero_width / 2.0 {
            width += stop;
        }
        Lu::from_f32(width)
    }

    /// Vuelve al último corte de la línea que no pase de `limit`. `here` es por donde iba el reparto.
    fn rewind(&self, line: &Filling, start: u32, here: Cursor, limit: u32) -> Option<Row> {
        if !line.has_content {
            return None;
        }
        let breaks = &self.paragraph.breaks;
        let to = breaks.partition_point(|b| b.at <= limit as usize);
        let candidates = breaks[..to].iter().rev().map(|b| b.at as u32).take_while(|cut| *cut > start);
        let mut first = None;
        for cut in candidates {
            // Partir un texto que no ocupa nada no arregla nada.
            let is_inside = |piece: &Piece| piece.range.start < cut && cut < piece.range.end;
            if line.pieces.iter().any(|piece| is_inside(piece) && piece.width == Lu::ZERO) {
                continue;
            }
            let row = self.cut_at(line, cut, here.clone());
            // Todo lo que había en la línea cabía, pero el guion que se añade al partir una palabra puede no caber. Si no cabe ninguno, por el primero.
            let fits = !row.is_hyphenated || row.width <= line.limit();
            first = Some(row);
            if fits {
                break;
            }
        }
        first
    }

    /// Acaba la línea en un corte que ya ha pasado o que está justo aquí.
    ///
    /// Muchas veces hay varios elementos vacíos en la misma posición. Las cajas que acaban ahí se quedan en esta línea; las que empiezan y las que
    /// están fuera del flujo van en la siguiente, salvo que quepan.
    fn cut_at(&self, line: &Filling, cut: u32, here: Cursor) -> Row {
        let items = &self.paragraph.items;
        let stays = |piece: &Piece| {
            piece.range.end <= cut && piece.range.start < cut || matches!(items[piece.item].kind, ItemKind::Close)
        };
        let mut count = line.pieces.iter().take_while(|piece| stays(piece)).count();
        // Las que empiezan y acaban ahí sin nada dentro también se quedan, y las que las rodean empiezan en esta línea.
        for (k, piece) in line.pieces.iter().enumerate().skip(count) {
            match items[piece.item].kind {
                ItemKind::Open => {}
                ItemKind::Close => count = k + 1,
                _ => break,
            }
        }
        let mut x = line.indent + line.pieces[..count].iter().map(|p| p.width).sum();
        // Lo que está fuera del flujo se queda con lo que tiene delante, si eso cabe con sus espacios.
        while x <= line.limit()
            && line.pieces.get(count).is_some_and(|p| matches!(items[p.item].kind, ItemKind::OutOfFlow))
        {
            x += line.pieces[count].width;
            count += 1;
        }
        let pieces = line.pieces[..count].to_vec();
        let mut kept = Filling { x, pieces, trailing: Lu::ZERO, has_content: true, ..*line };
        let Some(piece) = line.pieces.get(count) else { return self.finish(kept, Ending::Wrap, here) };
        let item = &items[piece.item];
        let ItemKind::Text(original) = &item.kind else {
            return self.finish(kept, Ending::Wrap, Cursor { item: piece.item, at: item.range.start, rest: None });
        };
        let shaped = piece.shaped.as_deref().unwrap_or(original);
        if piece.range.start >= cut {
            let next = Cursor { item: piece.item, at: piece.range.start, rest: piece.shaped.clone() };
            return self.finish(kept, Ending::Wrap, next);
        }
        self.push_text(&mut kept, piece.item, piece.range.start..cut, shaped, piece.shaped.clone());
        let rest = self.rest(item, shaped, piece.shaped.clone(), cut);
        self.finish(kept, Ending::Wrap, Cursor { item: piece.item, at: cut, rest })
    }

    /// Quita los espacios del final y hace las cuentas.
    fn finish(&self, mut line: Filling, ending: Ending, next: Cursor) -> Row {
        let p = self.paragraph;
        let mut hang = Lu::ZERO;
        // Con sus espacios se salía, y sin ellos cabe.
        let mut fits_trimmed = false;
        for k in (0..line.pieces.len()).rev() {
            let piece = &line.pieces[k];
            let item = &p.items[piece.item];
            let spaces = self.style(item).spaces;
            match &item.kind {
                ItemKind::Text(original) => {
                    let visible = p.trimmed(item.style, piece.range.clone());
                    let shaped = piece.shaped.as_deref().unwrap_or(original);
                    let width = shaped.width(piece.range.start..visible).non_negative();
                    let extra = piece.width - width;
                    if spaces == LineEndSpaces::Vanish && hang > Lu::ZERO && line.x <= line.available {
                        // Detrás hay espacios que se conservan: este no es el último de la línea.
                        break;
                    }
                    let was_over = line.x > line.limit();
                    line.x -= extra;
                    fits_trimmed |= was_over && line.x <= line.limit();
                    if spaces == LineEndSpaces::Vanish {
                        line.pieces[k].width = width;
                        line.pieces[k].range.end = visible;
                    } else {
                        hang += extra;
                    }
                    if visible > line.pieces[k].range.start {
                        break;
                    }
                }
                ItemKind::Tab if spaces == LineEndSpaces::Hang => {
                    hang += piece.width;
                    line.x -= piece.width;
                }
                ItemKind::Open | ItemKind::Close | ItemKind::OutOfFlow | ItemKind::WordBreak => {}
                _ => break,
            }
        }
        // Los que cuelgan al final de un párrafo sí ocupan, hasta donde quepan (CSS Text 3 §4.1.3).
        if ending != Ending::Wrap && !self.for_min {
            let counted = hang.min((line.available - line.x).non_negative());
            line.x += counted;
            hang -= counted;
        }
        let mut is_hyphenated = false;
        let mut width = line.x;
        let mut texts = line.pieces.iter().rev().filter(|piece| matches!(p.items[piece.item].kind, ItemKind::Text(_)));
        if ending == Ending::Wrap
            && let Some(last) = texts.next()
        {
            // Con un espacio detrás, solo si se ha cortado por él: porque sigue el mismo trozo de texto o porque él ya no cabía.
            let is_inside = next.item == last.item || fits_trimmed;
            let item = &p.items[last.item];
            is_hyphenated =
                p.is_after_soft_hyphen(next.at, is_inside) && *self.style(item).computed.hyphens() != Hyphens::None;
            if is_hyphenated {
                let hyphen = self.hyphen_width(item);
                // Si se ha cortado por el espacio que hay detrás y el guion no cabe, no se pone.
                let is_direct = next.item == last.item || p.is_after_soft_hyphen(next.at, false);
                is_hyphenated = is_direct || width + hyphen <= line.limit();
                width += if is_hyphenated { hyphen } else { Lu::ZERO };
            }
        }
        Row { pieces: line.pieces, width, hang, ending, has_content: line.has_content, is_hyphenated, next }
    }
}

impl Filling {
    fn limit(&self) -> Lu {
        limit(self.available)
    }

    /// Añade algo que no es un espacio del final.
    fn push(&mut self, item: usize, range: Range<u32>, width: Lu) {
        self.pieces.push(Piece { item, range, width, shaped: None });
        self.x += width;
        self.trailing = Lu::ZERO;
    }
}

#[cfg(test)]
mod tests {
    use super::super::paragraph::tests::{Part, paragraph};
    use super::*;

    /// Reparte un párrafo y devuelve el texto de cada línea con lo que ocupa.
    fn rows(parts: &[Part], available: i32) -> Vec<(String, i32)> {
        run(parts, available, false).into_iter().map(|(text, row)| (text, row.width.round())).collect()
    }

    fn run(parts: &[Part], available: i32, for_min: bool) -> Vec<(String, Row)> {
        let (paragraph, sizes) = paragraph(parts);
        let fonts = FontContext::system();
        let breaker = Breaker { paragraph: &paragraph, fonts: &fonts, sizes: &sizes, for_min };
        let mut cursor = Cursor::default();
        let mut out = Vec::new();
        while cursor.item < paragraph.items.len() {
            let row = breaker.next_row(cursor.clone(), Lu::ZERO, Lu::px(available), |_, _| None);
            assert!((row.next.item, row.next.at) > (cursor.item, cursor.at), "no avanza: {row:?}");
            cursor = row.next.clone();
            let text = row.pieces.iter().map(|p| &paragraph.text[p.range.start as usize..p.range.end as usize]);
            out.push((text.collect::<String>().replace('\u{fffc}', "#"), row));
        }
        out
    }

    fn line(text: &str, width: i32) -> (String, i32) {
        (text.into(), width)
    }

    #[test]
    fn se_corta_en_el_ultimo_espacio_que_cabe_y_el_espacio_desaparece() {
        assert_eq!(rows(&[Part::Text("aa bb cc")], 45), [line("aa bb", 45), line("cc", 20)]);
        assert_eq!(rows(&[Part::Text("aa bb cc")], 44), [line("aa", 20), line("bb", 20), line("cc", 20)]);
        assert_eq!(rows(&[Part::Text("aa bb cc")], 500), [line("aa bb cc", 70)]);
    }

    #[test]
    fn una_palabra_que_no_cabe_se_sale_y_la_linea_acaba_en_cuanto_puede() {
        assert_eq!(rows(&[Part::Text("a bbbbbb c")], 30), [line("a", 10), line("bbbbbb", 60), line("c", 10)]);
        assert_eq!(rows(&[Part::Text("bbbbbb")], 0), [line("bbbbbb", 60)]);
    }

    #[test]
    fn una_palabra_puede_empezar_en_una_caja_y_acabar_en_otra() {
        let parts = [Part::Text("aa b"), Part::Open(0), Part::Text("bb"), Part::Close(0), Part::Text("b cc")];
        // «bbbb» no se parte aunque haya una caja por medio.
        assert_eq!(rows(&parts, 50), [line("aa", 20), line("bbbb", 40), line("cc", 20)]);
        assert_eq!(rows(&parts, 65), [line("aa bbbb", 65), line("cc", 20)]);
    }

    #[test]
    fn los_bordes_de_las_cajas_ocupan_y_bajan_con_su_palabra() {
        let parts = [Part::Text("aa "), Part::Open(8), Part::Text("bb"), Part::Close(8), Part::Text(" cc")];
        assert_eq!(rows(&parts, 61), [line("aa bb", 61), line("cc", 20)]);
        assert_eq!(
            rows(&parts, 60),
            [line("aa", 20), line("bb", 36), line("cc", 20)],
            "el borde final no cabe: baja todo"
        );
    }

    #[test]
    fn la_caja_que_acaba_en_el_corte_se_queda_arriba_y_la_que_empieza_se_va_abajo() {
        let parts = [Part::Open(0), Part::Text("aa "), Part::Close(0), Part::Open(0), Part::Text("bb"), Part::Close(0)];
        let rows = run(&parts, 30, false);
        let items: Vec<Vec<usize>> = rows.iter().map(|(_, r)| r.pieces.iter().map(|p| p.item).collect()).collect();
        assert_eq!(items, [vec![0, 1, 2], vec![3, 4, 5]]);
    }

    #[test]
    fn una_caja_sin_nada_dentro_se_queda_en_la_linea_que_acaba_aunque_no_quepa() {
        let parts = [Part::Text("aaa "), Part::Open(5), Part::Close(5), Part::Text("bb")];
        let rows = run(&parts, 34, false);
        let items: Vec<Vec<usize>> = rows.iter().map(|(_, r)| r.pieces.iter().map(|p| p.item).collect()).collect();
        assert_eq!(items, [vec![0, 1, 2], vec![3]]);
        assert_eq!(rows[0].1.width.round(), 40, "el espacio que tiene delante desaparece igual");
    }

    #[test]
    fn una_caja_atomica_se_puede_separar_de_lo_que_tiene_al_lado() {
        let parts = [Part::Text("aa"), Part::Atomic(30), Part::Atomic(30), Part::Text("bb")];
        assert_eq!(rows(&parts, 50), [line("aa#", 50), line("#bb", 50)]);
        assert_eq!(rows(&parts, 40), [line("aa", 20), line("#", 30), line("#", 30), line("bb", 20)]);
        assert_eq!(rows(&[Part::Atomic(90), Part::Text("bb")], 50), [line("#", 90), line("bb", 20)]);
    }

    #[test]
    fn un_salto_obligado_acaba_la_linea_y_uno_al_final_no_abre_otra() {
        assert_eq!(
            rows(&[Part::Text("a"), Part::Break, Part::Break, Part::Text("b")], 50),
            [line("a\n", 10), line("\n", 0), line("b", 10)]
        );
        assert_eq!(rows(&[Part::Text("a"), Part::Break], 50), [line("a\n", 10)]);
    }

    #[test]
    fn sin_partir_solo_se_corta_donde_lo_permite_el_texto_de_alrededor() {
        assert_eq!(
            rows(&[Part::Text("a "), Part::Nowrap("b c d"), Part::Text(" e")], 30),
            [line("a", 10), line("b c d", 40), line("e", 10)]
        );
    }

    #[test]
    fn las_palabras_largas_se_parten_si_se_pide_pero_solo_si_no_hay_otra_salida() {
        assert_eq!(rows(&[Part::Anywhere("a bbbbbb c")], 40), [line("a", 10), line("bbbb", 40), line("bb c", 35)]);
        assert_eq!(
            rows(&[Part::Anywhere("bbb")], 3),
            [line("b", 10), line("b", 10), line("b", 10)],
            "una letra por línea"
        );
        let min = |part| run(&[part], 0, true).iter().map(|(_, r)| r.width.round()).max();
        assert_eq!(min(Part::Anywhere("aaa bb")), Some(10));
        assert_eq!(min(Part::BreakWord("aaa bb")), Some(30), "`break-word` no cambia el ancho mínimo");
    }

    #[test]
    fn los_espacios_que_se_conservan_cuelgan_sin_contar() {
        let got = run(&[Part::PreWrap("aa   bb")], 25, false);
        assert_eq!(got[0].0, "aa   ");
        assert_eq!((got[0].1.width, got[0].1.hang), (Lu::px(20), Lu::px(15)));
        assert_eq!(got[1].0, "bb");
    }

    #[test]
    fn el_guion_opcional_se_ve_solo_si_se_corta_por_el() {
        let hyphenated: Vec<bool> =
            run(&[Part::Text("aaa\u{ad}bbb")], 45, false).iter().map(|(_, r)| r.is_hyphenated).collect();
        assert_eq!(hyphenated, [true, false]);
        assert!(!run(&[Part::Text("aaa\u{ad}bbb")], 500, false)[0].1.is_hyphenated);
    }

    #[test]
    fn un_flotante_que_cabe_estrecha_la_linea_en_la_que_aparece() {
        let (paragraph, sizes) = paragraph(&[Part::Text("aa "), Part::Float, Part::Text("bb cc")]);
        let fonts = FontContext::system();
        let breaker = Breaker { paragraph: &paragraph, fonts: &fonts, sizes: &sizes, for_min: false };
        let mut seen = Vec::new();
        let row = breaker.next_row(Cursor::default(), Lu::ZERO, Lu::px(100), |item, used| {
            seen.push((item, used));
            Some(Lu::px(50))
        });
        assert_eq!(seen, [(1, Lu::px(20))], "el espacio del final no cuenta");
        assert_eq!((row.width, row.next.at), (Lu::px(45), 6), "«cc» ya no cabe");
    }

    #[test]
    fn cualquier_parrafo_avanza_y_no_pierde_nada() {
        faro_base::rng::check("líneas", 600, |rng| {
            let words = ["a", "bb ", " ", "ccc", "dddd e", "f\u{ad}g"];
            let mut open = 0;
            let mut parts = Vec::new();
            for _ in 0..rng.below(12) {
                parts.push(match rng.below(9) {
                    0 => {
                        open += 1;
                        Part::Open(rng.below(12) as i32)
                    }
                    1 if open > 0 => {
                        open -= 1;
                        Part::Close(rng.below(12) as i32)
                    }
                    2 => Part::Atomic(rng.below(40) as i32),
                    3 => Part::Break,
                    4 => Part::Nowrap(rng.pick(&words)),
                    5 => Part::Anywhere(rng.pick(&words)),
                    6 => Part::PreWrap(rng.pick(&words)),
                    _ => Part::Text(rng.pick(&words)),
                });
            }
            parts.extend((0..open).map(|_| Part::Close(0)));
            let count = parts.len();
            let rows = run(&parts, rng.below(80) as i32, rng.chance(0.2));
            // Cada elemento está en alguna línea, y todas están en orden.
            let items: Vec<usize> = rows.iter().flat_map(|(_, r)| r.pieces.iter().map(|p| p.item)).collect();
            assert!(items.is_sorted(), "{parts:?} {items:?}");
            let mut distinct = items;
            distinct.dedup();
            assert_eq!(distinct, (0..count).collect::<Vec<_>>(), "{parts:?}");
        });
    }
}
