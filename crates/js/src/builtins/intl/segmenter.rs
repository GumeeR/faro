//! `Intl.Segmenter`: partir un texto en letras, palabras o frases.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::sentence::next_sentence;
use super::{create, install_service, prototype_of, put, receiver, record};
use crate::builtins::locale::locales_from;
use crate::builtins::locale::options::Options;
use crate::memory::{List, Reservation};
use crate::object::{NativeData, Object};
use crate::{Args, Context, JsResult, JsString, Trace, Tracer, Value};

const NAME: &str = "Intl.Segmenter";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Granularity {
    Grapheme,
    Word,
    Sentence,
}

impl Granularity {
    fn parse(text: &str) -> Option<Granularity> {
        [Granularity::Grapheme, Granularity::Word, Granularity::Sentence].into_iter().find(|g| g.as_str() == text)
    }

    fn as_str(self) -> &'static str {
        match self {
            Granularity::Grapheme => "grapheme",
            Granularity::Word => "word",
            Granularity::Sentence => "sentence",
        }
    }
}

pub(super) struct Segmenter {
    locale: String,
    granularity: Granularity,
}

pub(super) fn install(ctx: &mut Context, intl: &Object) {
    install_service::<Segmenter>(ctx, intl, 0, construct);
    let realm = ctx.realm();
    let intrinsics = realm.intrinsics();
    ctx.define(&intrinsics.intl_segmenter_prototype)
        .method("resolvedOptions", 0, |ctx, this, _| {
            let segmenter = &receiver::<Segmenter>(ctx, this, "resolvedOptions")?.kind;
            Ok(record(
                ctx,
                [
                    ("locale", Value::from(segmenter.locale.as_str())),
                    ("granularity", Value::from(segmenter.granularity.as_str())),
                ],
            ))
        })
        .method("segment", 1, |ctx, this, args| {
            let segmenter = receiver::<Segmenter>(ctx, this, "segment")?;
            let input = args.arg(0).to_js_string(ctx)?;
            let text = Text::new(ctx, input, segmenter.kind.granularity)?;
            let prototype = ctx.realm().intrinsics().intl_segments_prototype.clone();
            let segments = Segments { text: Rc::new(text), starts: RefCell::default() };
            segments.starts.borrow_mut().push(Position::default());
            Ok(Value::Object(ctx.new_object_with(&prototype, segments)))
        })
        .tag(NAME);
    let symbol_iterator = ctx.names().symbol_iterator.clone();
    let segments = &intrinsics.intl_segments_prototype;
    segments.set_raw_proto(Some(intrinsics.object_prototype.clone()));
    ctx.define(segments).method("containing", 1, containing).method(&symbol_iterator, 0, |ctx, this, _| {
        let segments = ctx.this_data::<Segments>(this, "%SegmentIsPrototype%[@@iterator]")?;
        let prototype = ctx.realm().intrinsics().intl_segment_iterator_prototype.clone();
        let iterator = SegmentIterator { text: segments.text.clone(), at: Cell::default() };
        Ok(Value::Object(ctx.new_object_with(&prototype, iterator)))
    });
    let iterator = &intrinsics.intl_segment_iterator_prototype;
    iterator.set_raw_proto(Some(intrinsics.iterator_prototype.clone()));
    ctx.define(iterator)
        .method("next", 0, |ctx, this, _| {
            let iterator = ctx.this_data::<SegmentIterator>(this, "%SegmentIterator.prototype%.next")?;
            let start = iterator.at.get();
            let Some((end, is_word)) = iterator.text.next(start) else {
                return Ok(ctx.iter_result_object(Value::Undefined, true));
            };
            iterator.at.set(end);
            let segment = iterator.text.describe(ctx, start, end, is_word);
            Ok(ctx.iter_result_object(segment, false))
        })
        .tag("Segmenter String Iterator");
}

fn construct(ctx: &mut Context, _: &Value, args: &[Value]) -> JsResult {
    ctx.require_new(NAME)?;
    let prototype = prototype_of::<Segmenter>(ctx)?;
    let locales = locales_from(ctx, args.arg(0))?;
    let options = Options::strict(ctx, args.arg(1), NAME)?;
    options.check_locale_matcher(ctx)?;
    let granularity = options.choice(ctx, "granularity", Granularity::parse)?.unwrap_or(Granularity::Grapheme);
    Ok(Value::Object(create(ctx, &prototype, Segmenter { locale: locales.chosen(), granularity })))
}

/// Un sitio del texto, en las unidades de JavaScript y en las de Rust.
#[derive(Debug, Clone, Copy, Default)]
struct Position {
    utf16: usize,
    utf8: usize,
}

/// Un texto que se va a partir. Lo comparten sus trozos y sus iteradores.
struct Text {
    input: JsString,
    /// El mismo en UTF-8, con U+FFFD en vez de los sustitutos sueltos, que tampoco se unen a nada.
    utf8: String,
    granularity: Granularity,
    _memory: Reservation,
}

impl Text {
    fn new(ctx: &mut Context, input: JsString, granularity: Granularity) -> JsResult<Text> {
        // Una unidad de UTF-16 son tres octetos como mucho.
        let Some(memory) = ctx.reserve_memory(input.len() * 3) else { return Err(ctx.string_too_long()) };
        Ok(Text { utf8: input.to_std_string(), input, granularity, _memory: memory })
    }

    /// Dónde acaba el trozo que empieza en `start` y, si se parte en palabras, si es una.
    fn next(&self, start: Position) -> Option<(Position, Option<bool>)> {
        let rest = &self.utf8[start.utf8..];
        if rest.is_empty() {
            return None;
        }
        let (length, is_word) = match self.granularity {
            Granularity::Grapheme => (faro_unicode::next_grapheme(rest, 0), None),
            Granularity::Word => faro_unicode::words(rest).next().map(|word| (word.text.len(), Some(word.is_word)))?,
            Granularity::Sentence => (next_sentence(rest), None),
        };
        let units: usize = rest[..length].chars().map(char::len_utf16).sum();
        Some((Position { utf16: start.utf16 + units, utf8: start.utf8 + length }, is_word))
    }

    /// El objeto que describe un trozo.
    fn describe(&self, ctx: &mut Context, start: Position, end: Position, is_word: Option<bool>) -> Value {
        let object = ctx.new_object();
        put(ctx, &object, "segment", Value::String(self.input.substring(start.utf16, end.utf16)));
        put(ctx, &object, "index", Value::number(start.utf16 as f64));
        put(ctx, &object, "input", Value::String(self.input.clone()));
        put(ctx, &object, "isWordLike", is_word.map_or(Value::Undefined, Value::Bool));
        Value::Object(object)
    }
}

/// Lo que devuelve `segment`.
struct Segments {
    text: Rc<Text>,
    /// Dónde empieza cada trozo, hasta donde se haya mirado: preguntar por todos no obliga a empezar cada vez.
    starts: RefCell<List<Position>>,
}

impl Trace for Segments {
    fn trace(&self, _: &mut Tracer<'_>) {}
}

impl NativeData for Segments {
    fn class_name(&self) -> &'static str {
        "Segments"
    }
}

struct SegmentIterator {
    text: Rc<Text>,
    at: Cell<Position>,
}

impl Trace for SegmentIterator {
    fn trace(&self, _: &mut Tracer<'_>) {}
}

impl NativeData for SegmentIterator {
    fn class_name(&self) -> &'static str {
        "Segmenter String Iterator"
    }
}

/// El trozo que contiene la unidad `args[0]`.
fn containing(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let segments = ctx.this_data::<Segments>(this, "%Segments.prototype%.containing")?;
    let index = args.arg(0).to_integer(ctx)?;
    if index < 0.0 || index >= segments.text.input.len() as f64 {
        return Ok(Value::Undefined);
    }
    let index = index as usize;
    let mut starts = segments.starts.borrow_mut();
    while let Some(last) = starts.last().copied().filter(|last| last.utf16 <= index) {
        let Some((end, _)) = segments.text.next(last) else { break };
        ctx.tick()?;
        starts.push(end);
    }
    let at = starts.partition_point(|start| start.utf16 <= index).saturating_sub(1);
    let start = starts[at];
    drop(starts);
    let Some((end, is_word)) = segments.text.next(start) else { return Ok(Value::Undefined) };
    Ok(segments.text.describe(ctx, start, end, is_word))
}
