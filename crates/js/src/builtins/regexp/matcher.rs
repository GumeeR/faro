//! Los datos de una expresión regular y lo que hace `exec`.

use faro_base::hash::HashMap;
use std::cell::{OnceCell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use faro_regex::{Flags, Match, MatchError, Regex, Searcher};

use super::escaped_source;
use super::legacy::LastMatch;
use crate::gc::Heap;
use crate::key::PropertyKey;
use crate::memory::Reservation;
use crate::object::{NativeData, NewObject, Object, Property, Slot};
use crate::realm::Intrinsics;
use crate::shape::{Attrs, Shape};
use crate::{Context, Forker, JsResult, JsString, Preview, StrView, Trace, Tracer, Value};

/// Pasos que se dan en una búsqueda antes de mirar si hay que parar: unas décimas de segundo. Cada vez que se agotan se empieza de nuevo
/// con el doble, así que lo repetido nunca es más que lo útil.
const FIRST_LIMIT: u64 = 1 << 26;

/// Expresiones compiladas que se recuerdan, y unidades que pueden sumar sus patrones.
const MAX_CACHED: usize = 1024;
const MAX_CACHED_UNITS: usize = 1 << 20;

/// Lo que ocupa, más o menos, una expresión compilada: una parte fija y otra por cada unidad del patrón.
const COMPILED_BYTES: usize = 600;
const COMPILED_BYTES_PER_UNIT: usize = 40;

/// Una expresión compilada, que comparten todas las que tienen el mismo texto. No sabe de las marcas `d` y `g`, que no cambian lo que se
/// encuentra.
pub(crate) struct Compiled {
    pattern: JsString,
    regex: Regex,
    source: OnceCell<JsString>,
    /// Los grupos con nombre: la clave de cada uno en `groups`.
    names: Vec<PropertyKey>,
    /// Forma de los objetos `groups`, que no tienen prototipo.
    groups_shape: OnceCell<Rc<Shape>>,
    _memory: Reservation,
}

/// Las expresiones ya compiladas de un contexto, y la memoria de trabajo de las búsquedas.
pub(crate) struct RegexEngine {
    cache: RefCell<Cache>,
    searcher: RefCell<Searcher>,
}

#[derive(Default)]
struct Cache {
    entries: HashMap<(JsString, Flags), Rc<Compiled>>,
    units: usize,
}

impl Default for RegexEngine {
    fn default() -> RegexEngine {
        RegexEngine { cache: RefCell::default(), searcher: RefCell::new(Searcher::with_step_limit(FIRST_LIMIT)) }
    }
}

impl Heap {
    /// Compila una expresión, o encuentra la que ya se había compilado con ese texto.
    ///
    /// # Errors
    ///
    /// El mensaje del `SyntaxError` si el patrón no es correcto.
    pub(crate) fn compile_regex(&self, pattern: &JsString, flags: Flags) -> Result<Rc<Compiled>, String> {
        let key = (pattern.clone(), Flags { has_indices: false, global: false, ..flags });
        if let Some(known) = self.regexes.cache.borrow().entries.get(&key) {
            return Ok(known.clone());
        }
        let units = pattern.to_vec();
        let regex = Regex::new(&units, key.1).map_err(|error| match Regex::new(&units, flags) {
            Err(error) => error.to_string(),
            Ok(_) => error.to_string(),
        })?;
        let pattern = pattern.detached();
        let compiled = Rc::new(Compiled {
            names: regex.group_names().map(|name| self.key_from_str(name)).collect(),
            regex,
            pattern: pattern.clone(),
            source: OnceCell::new(),
            groups_shape: OnceCell::new(),
            _memory: Reservation::new(COMPILED_BYTES + COMPILED_BYTES_PER_UNIT * units.len()),
        });
        let mut cache = self.regexes.cache.borrow_mut();
        if cache.entries.len() >= MAX_CACHED || cache.units + units.len() > MAX_CACHED_UNITS {
            *cache = Cache::default();
        }
        if units.len() <= MAX_CACHED_UNITS {
            cache.units += units.len();
            cache.entries.insert((pattern, key.1), compiled.clone());
        }
        Ok(compiled)
    }
}

impl Compiled {
    fn groups_shape(&self, heap: &Heap) -> &Rc<Shape> {
        let add = |shape: Rc<Shape>, name| shape.add(heap, name, Attrs::ALL);
        self.groups_shape.get_or_init(|| self.names.iter().fold(Shape::root(heap), add))
    }

    /// El objeto `groups` de una coincidencia: `value` dice qué se pone por cada grupo. Sin nombres es `undefined`.
    fn groups(
        &self,
        ctx: &mut Context,
        found: &Match,
        mut value: impl FnMut(&mut Context, Option<Range<usize>>) -> Value,
    ) -> Value {
        if self.names.is_empty() {
            return Value::Undefined;
        }
        let ranges: Vec<_> = self.regex.group_names().map(|name| found.named(name)).collect();
        let values: Vec<Value> = ranges.into_iter().map(|range| value(ctx, range)).collect();
        let heap = ctx.heap().clone();
        let shape = self.groups_shape(&heap);
        if shape.is_dictionary() {
            // Tantos nombres no caben en una forma compartida.
            let object = ctx.new_object_with_proto(None);
            for (name, value) in self.names.iter().zip(values) {
                object.put_own(name, Property::data(value, Attrs::ALL));
            }
            return Value::Object(object);
        }
        let mut new = NewObject::ordinary(shape.clone(), None);
        new.slots.extend(values.into_iter().map(Slot::Data));
        Value::Object(new.alloc(&heap))
    }
}

/// Una expresión regular escrita en el programa. Se compila la primera vez que se evalúa, y todas las demás la aprovechan.
pub(crate) struct RegexLiteral {
    pattern: JsString,
    flags: Flags,
    compiled: OnceCell<Rc<Compiled>>,
}

impl RegexLiteral {
    pub(crate) fn new(pattern: &[u16], flags: &str) -> RegexLiteral {
        // El analizador ya ha comprobado las marcas.
        let flags = Flags::parse(flags).unwrap_or_default();
        RegexLiteral { pattern: JsString::from_utf16(pattern), flags, compiled: OnceCell::new() }
    }

    pub(super) fn instantiate(&self, ctx: &mut Context) -> JsResult<RegExpData> {
        if let Some(compiled) = self.compiled.get() {
            return Ok(RegExpData(RefCell::new((compiled.clone(), self.flags))));
        }
        let data = RegExpData::new(ctx, &self.pattern, self.flags)?;
        let _ = self.compiled.set(data.0.borrow().0.clone());
        Ok(data)
    }
}

/// Lo que lleva dentro una expresión regular. Solo `compile` lo cambia.
#[derive(Clone)]
pub(crate) struct RegExpData(RefCell<(Rc<Compiled>, Flags)>);

impl RegExpData {
    pub(super) fn new(ctx: &mut Context, pattern: &JsString, flags: Flags) -> JsResult<RegExpData> {
        match ctx.heap().compile_regex(pattern, flags) {
            Ok(compiled) => Ok(RegExpData(RefCell::new((compiled, flags)))),
            Err(message) => Err(ctx.syntax_error(message)),
        }
    }

    pub(super) fn flags(&self) -> Flags {
        self.0.borrow().1
    }

    pub(super) fn compiled(&self) -> Rc<Compiled> {
        self.0.borrow().0.clone()
    }

    pub(super) fn pattern(&self) -> JsString {
        self.0.borrow().0.pattern.clone()
    }

    pub(super) fn source(&self, ctx: &mut Context) -> JsResult<JsString> {
        let compiled = self.compiled();
        if let Some(source) = compiled.source.get() {
            return Ok(source.clone());
        }
        let source = ctx.finish_string(escaped_source(compiled.pattern.view()))?;
        Ok(compiled.source.get_or_init(|| source).clone())
    }

    pub(super) fn replace_with(&self, other: RegExpData) {
        let old = self.0.replace(other.0.into_inner());
        drop(old);
    }

    /// La misma expresión sin la marca `y`: `split` busca hacia delante en vez de probar en cada posición.
    pub(super) fn without_sticky(&self, ctx: &mut Context) -> JsResult<Rc<Compiled>> {
        let flags = self.flags();
        if !flags.sticky {
            return Ok(self.compiled());
        }
        let pattern = self.pattern();
        ctx.heap().compile_regex(&pattern, Flags { sticky: false, ..flags }).map_err(|error| ctx.syntax_error(error))
    }
}

crate::no_trace!(RegExpData);

impl NativeData for RegExpData {
    fn class_name(&self) -> &'static str {
        "RegExp"
    }

    fn fork(&self, _: &mut Forker) -> Option<Rc<dyn NativeData>> {
        Some(Rc::new(self.clone()))
    }

    fn preview(&self, ctx: &mut Context, object: &Object) -> Option<Preview> {
        // Node se lo pregunta al propio objeto, salvo que no tenga prototipo.
        let text = match object.raw_proto() {
            Some(_) => super::to_text(ctx, &Value::Object(object.clone())).ok(),
            None => None,
        };
        let text = match text {
            Some(text) => text.to_std_string(),
            None => format!("/{}/{}", self.source(ctx).ok()?, self.flags()),
        };
        Some(Preview::Text(text))
    }
}

/// Lo que cada mundo guarda para sus expresiones regulares.
pub(crate) struct RegexState {
    /// Forma de una expresión recién creada: solo tiene `lastIndex`, que se puede escribir.
    instance_shape: Rc<Shape>,
    /// Las de lo que devuelve `exec`, según se le van añadiendo `index`, `input`, `groups` e `indices`.
    result_shapes: [Rc<Shape>; 4],
    /// La de la lista `indices`, que tiene `groups`.
    indices_shape: Rc<Shape>,
    /// Número de la forma de `RegExp.prototype` y las funciones que tenía al principio en cada hueco.
    prototype_shape: u64,
    prototype_functions: Vec<Object>,
    /// La que lee `RegExp[Symbol.species]`.
    species: Option<Object>,
    pub(super) last_match: RefCell<LastMatch>,
}

fn function_in(slot: &Slot) -> Option<&Object> {
    match slot {
        Slot::Data(value) => value.as_object(),
        Slot::Accessor(accessor) => accessor.get.as_ref(),
    }
}

impl RegexState {
    /// Fotografía el prototipo, que ya está lleno.
    pub(super) fn new(ctx: &mut Context) -> RegexState {
        let realm = ctx.realm();
        let (intrinsics, names, heap) = (realm.intrinsics(), ctx.names(), ctx.heap().clone());
        let prototype = &intrinsics.regexp_prototype;
        let add = |shape: &Rc<Shape>, key| shape.add(&heap, key, Attrs::ALL);
        let array = intrinsics.array_prototype.root_shape();
        let index = add(&array, &names.index);
        let input = add(&index, &names.input);
        let groups = add(&input, &names.groups);
        let indices = add(&groups, &names.indices);
        let functions = prototype.props().borrow().slots.iter().filter_map(function_in).cloned().collect();
        RegexState {
            instance_shape: prototype.root_shape().add(&heap, &names.last_index, Attrs::WRITABLE),
            result_shapes: [index, input, groups, indices],
            indices_shape: add(&array, &names.groups),
            prototype_shape: prototype.cacheable_shape_id(),
            prototype_functions: functions,
            species: species_getter(ctx, &intrinsics.regexp),
            last_match: RefCell::default(),
        }
    }

    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        self.prototype_functions.trace(tracer);
        self.species.trace(tracer);
    }

    /// Lo mismo para la copia de su mundo, que ya tiene lleno el prototipo.
    pub(crate) fn fork(&self, from: &Intrinsics, into: &Intrinsics, forker: &mut Forker) -> RegexState {
        let array = Some(&from.array_prototype);
        let is_same = from.regexp_prototype.cacheable_shape_id() == self.prototype_shape;
        RegexState {
            instance_shape: forker.shape(&self.instance_shape, Some(&from.regexp_prototype)),
            result_shapes: self.result_shapes.each_ref().map(|shape| forker.shape(shape, array)),
            indices_shape: forker.shape(&self.indices_shape, array),
            // Si ya lo había cambiado alguien, que tampoco valga para la copia: ninguna forma tiene el cero.
            prototype_shape: if is_same { into.regexp_prototype.cacheable_shape_id() } else { 0 },
            prototype_functions: self.prototype_functions.iter().map(|function| forker.object(function)).collect(),
            species: self.species.as_ref().map(|species| forker.object(species)),
            last_match: RefCell::default(),
        }
    }

    fn is_prototype_untouched(&self, prototype: &Object) -> bool {
        if prototype.cacheable_shape_id() != self.prototype_shape {
            return false;
        }
        let props = prototype.props().borrow();
        props.slots.iter().map(function_in).eq(self.prototype_functions.iter().map(Some))
    }
}

fn species_getter(ctx: &Context, constructor: &Object) -> Option<Object> {
    match constructor.own(&ctx.names_ref().symbol_species) {
        Some(Property::Accessor { get, .. }) => get,
        _ => None,
    }
}

/// Los datos de una expresión regular corriente: ni ella ni `RegExp.prototype` tienen nada que no tuvieran al crearse, y `lastIndex` se
/// puede escribir. De una así se sabe lo que haría cada paso de la norma, y no hace falta darlo.
pub(super) fn untouched(ctx: &Context, object: &Object) -> Option<Rc<RegExpData>> {
    let realm = ctx.current_realm();
    let state = realm.inner().regex.get()?;
    if object.shape_id() != state.instance_shape.id
        || !state.is_prototype_untouched(&realm.intrinsics().regexp_prototype)
    {
        return None;
    }
    object.data()
}

/// Lo mismo, y además las que se creen a partir de ella serán también corrientes.
pub(super) fn untouched_with_species(ctx: &Context, object: &Object) -> Option<Rc<RegExpData>> {
    let data = untouched(ctx, object)?;
    let realm = ctx.current_realm();
    let state = realm.inner().regex.get()?;
    (species_getter(ctx, &realm.intrinsics().regexp) == state.species).then_some(data)
}

/// Un objeto nuevo, con `lastIndex` a cero.
pub(super) fn new_regexp(ctx: &mut Context, proto: &Object, data: RegExpData) -> Object {
    let realm = ctx.realm();
    let shape = match realm.inner().regex.get() {
        Some(state) if *proto == realm.intrinsics().regexp_prototype => state.instance_shape.clone(),
        _ => proto.root_shape().add(ctx.heap(), &ctx.names().last_index, Attrs::WRITABLE),
    };
    let mut new = NewObject::ordinary(shape, Some(proto.clone())).data(data);
    new.slots.push(Slot::Data(Value::Int(0)));
    new.alloc(ctx.heap())
}

/// `ToLength(regexp.lastIndex)`. Es siempre su primera propiedad, porque no se puede borrar.
fn last_index(ctx: &mut Context, regexp: &Object) -> JsResult<u64> {
    let value = regexp.props().borrow().slots.first().and_then(Slot::value).cloned();
    match value {
        Some(Value::Int(n)) => Ok(u64::from(n.max(0).cast_unsigned())),
        Some(value) => value.to_length(ctx),
        None => Ok(0),
    }
}

/// `regexp.lastIndex = index`
pub(super) fn set_last_index(ctx: &mut Context, regexp: &Object, index: usize) -> JsResult<()> {
    let key = ctx.names().last_index.clone();
    match regexp.find_own(&key) {
        Some((at, attrs)) if attrs.is_writable() && !attrs.is_accessor() => {
            regexp.write_slot(at, Value::from(index));
            Ok(())
        }
        _ => regexp.set(ctx, &key, index),
    }
}

/// La posición siguiente a `at`, sin partir una pareja de sustitutos si se trabaja con caracteres enteros.
pub(super) fn advance(text: StrView<'_>, at: usize, is_unicode: bool) -> usize {
    let step = if is_unicode { text.code_point_at(at).map_or(1, |(_, units)| units) } else { 1 };
    at.saturating_add(step)
}

/// Busca desde `from`, sin tocar nada del objeto.
///
/// # Errors
///
/// Un `RangeError` si no hay memoria para probar todos los caminos, o lo que diga el anfitrión si tarda demasiado.
pub(super) fn search(ctx: &mut Context, compiled: &Compiled, text: &JsString, from: usize) -> JsResult<Option<Match>> {
    let find = |searcher: &mut Searcher| match text.view() {
        StrView::Latin1(bytes) => searcher.find(&compiled.regex, bytes, from),
        StrView::Utf16(units) => searcher.find(&compiled.regex, units, from),
    };
    let heap = ctx.heap().clone();
    let mut result = find(&mut heap.regexes.searcher.borrow_mut());
    let mut limit = FIRST_LIMIT;
    while result == Err(MatchError::StepLimit) {
        ctx.checkpoint()?;
        limit = limit.saturating_mul(2);
        result = find(&mut Searcher::with_step_limit(limit));
    }
    result.map_err(|_| ctx.stack_overflow())
}

/// Lo que hace `exec` antes de construir su resultado: lee `lastIndex`, busca y lo actualiza.
pub(super) fn find(ctx: &mut Context, regexp: &Object, data: &RegExpData, text: &JsString) -> JsResult<Option<Match>> {
    let from = last_index(ctx, regexp)?;
    // Leer `lastIndex` puede haber ejecutado un `valueOf` que llame a `compile`.
    let (compiled, flags) = data.0.borrow().clone();
    let is_moving = flags.global || flags.sticky;
    let from = if is_moving { from } else { 0 };
    let found = if from > text.len() as u64 { None } else { search(ctx, &compiled, text, from as usize)? };
    if is_moving {
        set_last_index(ctx, regexp, found.as_ref().map_or(0, |found| found.range().end))?;
    }
    if let Some(found) = &found {
        remember(ctx, text, found.clone());
    }
    Ok(found)
}

/// Apunta la última coincidencia, que es la que enseñan `RegExp.$1` y las demás.
pub(super) fn remember(ctx: &Context, text: &JsString, found: Match) {
    if let Some(state) = ctx.current_realm().inner().regex.get() {
        let old = state.last_match.replace(LastMatch::new(text, found));
        drop(old);
    }
}

fn piece(text: &JsString, range: Option<Range<usize>>) -> Value {
    range.map_or(Value::Undefined, |range| Value::String(text.substring(range.start, range.end)))
}

/// Lo que ha capturado cada grupo. El cero es la coincidencia entera.
pub(super) fn captures(text: &JsString, found: &Match) -> Vec<Value> {
    found.groups().iter().map(|range| piece(text, range.clone())).collect()
}

/// El objeto `groups`, con textos.
pub(super) fn named_captures(ctx: &mut Context, compiled: &Compiled, text: &JsString, found: &Match) -> Value {
    compiled.groups(ctx, found, |_, range| piece(text, range))
}

/// `RegExpBuiltinExec`: el array con la coincidencia.
pub(super) fn exec(ctx: &mut Context, regexp: &Object, data: &RegExpData, text: &JsString) -> JsResult<Option<Object>> {
    let Some(found) = find(ctx, regexp, data, text)? else { return Ok(None) };
    let (compiled, flags) = data.0.borrow().clone();
    let groups = named_captures(ctx, &compiled, text, &found);
    let result = ctx.new_array(captures(text, &found));
    let realm = ctx.realm();
    let Some(state) = realm.inner().regex.get() else { return Ok(Some(result)) };
    let [index_shape, input_shape, groups_shape, indices_shape] = &state.result_shapes;
    result.extend(index_shape, Value::from(found.range().start));
    result.extend(input_shape, Value::from(text));
    result.extend(groups_shape, groups);
    if flags.has_indices {
        let pair = |ctx: &mut Context, range: Option<Range<usize>>| match range {
            Some(range) => Value::Object(ctx.new_array(vec![Value::from(range.start), Value::from(range.end)])),
            None => Value::Undefined,
        };
        let pairs = found.groups().iter().map(|range| pair(ctx, range.clone())).collect();
        let indices = ctx.new_array(pairs);
        let groups = compiled.groups(ctx, &found, pair);
        indices.extend(&state.indices_shape, groups);
        result.extend(indices_shape, Value::Object(indices));
    }
    Ok(Some(result))
}

/// `RegExpExec`: usa el `exec` que tenga el objeto, que puede ser del programa.
pub(super) fn run(ctx: &mut Context, regexp: &Object, text: &JsString) -> JsResult<Option<Object>> {
    let key = ctx.names().exec.clone();
    let method = regexp.get(ctx, &key)?;
    let is_own = |method: &Object| *method != ctx.current_realm().intrinsics().regexp_exec;
    if let Some(method) = method.as_callable().filter(|method| is_own(method)) {
        return match method.call(ctx, &Value::Object(regexp.clone()), &[Value::from(text)])? {
            Value::Object(result) => Ok(Some(result)),
            Value::Null => Ok(None),
            _ => Err(ctx.type_error("RegExp exec method returned something other than an Object or null")),
        };
    }
    let data = ctx.this_data::<RegExpData>(&Value::Object(regexp.clone()), "RegExp.prototype.exec")?;
    exec(ctx, regexp, &data, text)
}
