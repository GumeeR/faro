//! Los objetos, según su clase.

use super::layout::{Braces, Kind};
use super::{InspectOptions, Inspector, MAX_ITEMS, MAX_OUTPUT, Preview, length};
use crate::binary::View;
use crate::builtins::Wrapper;
use crate::builtins::map::{self, CollectionIterator, MapData, Wanted};
use crate::builtins::set::{self, SetData};
use crate::describe::{constructor_name, function_name, function_source};
use crate::function::Closure;
use crate::key::PropertyKey;
use crate::object::{self, ArgumentsMap, Flags, Namespace, Object, Property};
use crate::vm::arith::{instance_of, ordinary_has_instance};
use crate::{JsResult, PromiseState, Value};

/// Lo que se va a enseñar de un objeto antes de repartirlo en líneas.
pub(super) struct Parts {
    pub(super) base: String,
    pub(super) braces: Braces,
    pub(super) kind: Kind,
    pub(super) contents: Contents,
    pub(super) keys: Vec<PropertyKey>,
}

/// Lo que va delante de las propiedades.
pub(super) enum Contents {
    Nothing,
    Array,
    Typed(View),
    Values(Vec<Value>),
    Pairs(Vec<(Value, Value)>),
    /// Parejas que se enseñan como `[ clave, valor ]`: las de un iterador.
    PairLists(Vec<(Value, Value)>),
    Text(&'static str),
    Promise(PromiseState),
    Fields(Vec<(&'static str, Value)>),
    /// Entradas ya escritas.
    Lines(Vec<String>),
    Namespace,
}

pub(super) fn remaining(count: usize) -> String {
    format!("... {count} more item{}", if count > 1 { "s" } else { "" })
}

fn empty_items(count: u64) -> String {
    format!("<{count} empty item{}>", if count > 1 { "s" } else { "" })
}

/// Cómo se presenta una clase. Sin constructor es que el prototipo es `null`.
pub(super) fn prefix(constructor: Option<&str>, tag: &str, fallback: &str, size: &str) -> String {
    match constructor {
        None if !tag.is_empty() && fallback != tag => format!("[{fallback}{size}: null prototype] [{tag}] "),
        None => format!("[{fallback}{size}: null prototype] "),
        Some(constructor) if !tag.is_empty() => {
            let last = match tag.rfind('.') {
                Some(dot) if dot >= 1 => &tag[dot + 1..],
                _ => tag,
            };
            if constructor == last { format!("{tag}{size} ") } else { format!("{constructor}{size} [{tag}] ") }
        }
        Some(constructor) => format!("{constructor}{size} "),
    }
}

impl Inspector<'_> {
    pub(super) fn raw_object(&mut self, object: &Object, depth: i32) -> JsResult<String> {
        let is_deep = depth > self.options.depth;
        let mut inherited = Vec::new();
        let constructor =
            self.constructor_of(object, depth, (self.options.show_hidden && !is_deep).then_some(&mut inherited))?;
        let constructor = constructor.as_deref();
        let tag = self.tag_of(object)?;
        let parts = match self.classify(object, constructor, &tag, inherited.is_empty(), is_deep)? {
            Ok(parts) => parts,
            Err(whole) => return Ok(whole),
        };
        if is_deep {
            let name = self.style(object, constructor, &tag);
            let name = name.trim_end();
            return Ok(if constructor.is_some() { format!("[{name}]") } else { name.to_owned() });
        }

        let depth = depth + 1;
        self.seen.enter(object, ());
        self.current_depth = depth;
        let indentation = self.indentation;
        let entries = self.entries(object, &parts, depth);
        self.seen.leave();
        let mut output = match entries {
            Ok(output) => output,
            // Demasiado anidado: se dice, y se sigue con lo demás.
            Err(error) if !self.ctx.is_stopping && self.is_overflow(&error) => {
                self.indentation = indentation;
                let name = self.style(object, constructor, &tag);
                let name = name.trim_end();
                return Ok(format!("[{name}: Inspection interrupted prematurely. Maximum call stack size exceeded.]"));
            }
            Err(error) => return Err(error),
        };
        output.append(&mut inherited);
        let mut base = parts.base;
        if let Some(index) = self.circular.iter().position(|seen| seen == object) {
            let reference = format!("<ref *{}>", index + 1);
            base = if base.is_empty() { reference } else { format!("{reference} {base}") };
        }
        let items = match parts.kind {
            Kind::List => self.items_of(object, &parts.contents),
            Kind::Fields => None,
        };
        let text = self.lay_out(output, base, &parts.braces, parts.kind, depth, items.as_deref());
        let written = self.written.entry(self.indentation).or_insert(0);
        *written += length(&text);
        if *written > MAX_OUTPUT {
            self.options.depth = -1;
        }
        Ok(text)
    }

    fn is_overflow(&self, error: &Value) -> bool {
        let Value::Object(error) = error else { return false };
        crate::describe::error_text(self.ctx, error) == "RangeError: Maximum call stack size exceeded"
    }

    /// Valores de los elementos, para saber si son todos números.
    fn items_of(&self, object: &Object, contents: &Contents) -> Option<Vec<Value>> {
        match contents {
            Contents::Array => Some((0..=MAX_ITEMS as u32).map_while(|i| object.dense_element(i)).collect()),
            Contents::Typed(view) => {
                Some((0..=MAX_ITEMS).map_while(|index| view.load(index)).map(Value::from).collect())
            }
            Contents::Values(items) => Some(items.clone()),
            _ => None,
        }
    }

    /// Las propiedades propias que se enseñan.
    pub(super) fn keys_of(&mut self, object: &Object, only_names: bool) -> JsResult<Vec<PropertyKey>> {
        // Un array con tipo puede tener cientos de millones de elementos: si no hacen falta, mejor no enumerarlos.
        let is_typed = object.element_type().is_some();
        let mut keys = if only_names && is_typed { object.stored_keys() } else { object.own_keys(self.ctx)? };
        if only_names {
            keys.retain(|key| !matches!(key, PropertyKey::Index(_)));
        }
        if self.options.show_hidden {
            return Ok(keys);
        }
        let mut visible = Vec::with_capacity(keys.len());
        for key in keys {
            if object.own_property(self.ctx, &key)?.is_some_and(|p| p.attrs().is_enumerable()) {
                visible.push(key);
            }
        }
        Ok(visible)
    }

    /// `Symbol.toStringTag`, salvo que vaya a salir entre las propiedades.
    fn tag_of(&mut self, object: &Object) -> JsResult<String> {
        let key = self.ctx.names().symbol_to_string_tag.clone();
        let Ok(Value::String(tag)) = object.get(self.ctx, &key) else { return Ok(String::new()) };
        let is_listed = object
            .own_property(self.ctx, &key)?
            .is_some_and(|property| self.options.show_hidden || property.attrs().is_enumerable());
        Ok(if is_listed { String::new() } else { tag.to_std_string() })
    }

    /// El nombre del constructor del que es instancia. Si se da `inherited`, apunta ahí las propiedades de los prototipos
    /// que ha definido el programa.
    fn constructor_of(
        &mut self,
        object: &Object,
        depth: i32,
        mut inherited: Option<&mut Vec<String>>,
    ) -> JsResult<Option<String>> {
        let names = self.ctx.names();
        let this = Value::Object(object.clone());
        let mut current = Some(object.clone());
        let mut first_proto = None;
        while let Some(holder) = current {
            if let Some((name, constructor)) = self.well_known(&holder)
                && ordinary_has_instance(self.ctx, &constructor, &this)?
            {
                if let Some(output) = inherited.as_deref_mut()
                    && first_proto.as_ref() != Some(&Some(holder.clone()))
                {
                    let from = first_proto.clone().flatten().unwrap_or_else(|| object.clone());
                    self.inherited_properties(object, from, depth, output)?;
                }
                return Ok(Some(name.to_owned()));
            }
            if let Some(Property::Data { value: Value::Object(constructor), .. }) =
                holder.own_property(self.ctx, &names.constructor)?
                && constructor.is_callable()
            {
                let name = function_name(&constructor).to_std_string();
                let constructor = Value::Object(constructor);
                if !name.is_empty() && instance_of(self.ctx, &this, &constructor).unwrap_or(false) {
                    if let Some(output) = inherited.as_deref_mut()
                        && (first_proto.as_ref() != Some(&Some(holder.clone())) || !super::format::is_built_in(&name))
                    {
                        let from = first_proto.clone().flatten().unwrap_or_else(|| object.clone());
                        self.inherited_properties(object, from, depth, output)?;
                    }
                    return Ok(Some(name));
                }
            }
            current = holder.prototype(self.ctx)?;
            if first_proto.is_none() {
                first_proto = Some(current.clone());
            }
        }
        let Some(Some(proto)) = first_proto else { return Ok(None) };
        let own = constructor_name(self.ctx, object);
        if depth > self.options.depth {
            return Ok(Some(format!("{own} <Complex prototype>")));
        }
        Ok(Some(match self.constructor_of(&proto, depth + 1, inherited)? {
            Some(parent) => format!("{own} <{parent}>"),
            None => {
                let options = InspectOptions { depth: -1, ..self.options };
                let parent = self.ctx.inspect_with(&Value::Object(proto), options)?;
                format!("{own} <{parent}>")
            }
        }))
    }

    /// Los prototipos predefinidos, que se reconocen aunque les hayan cambiado `constructor`.
    fn well_known(&self, object: &Object) -> Option<(&'static str, Object)> {
        let realm = self.ctx.current_realm();
        let i = realm.intrinsics();
        [
            ("Object", &i.object_prototype, &i.object),
            ("Array", &i.array_prototype, &i.array),
            ("Function", &i.function_prototype, &i.function),
            ("Map", &i.map_prototype, &i.map),
            ("Set", &i.set_prototype, &i.set),
            ("Error", &i.error_prototype, &i.error),
            ("Boolean", &i.boolean_prototype, &i.boolean),
            ("Number", &i.number_prototype, &i.number),
            ("String", &i.string_prototype, &i.string),
            ("Promise", &i.promise_prototype, &i.promise),
            ("WeakMap", &i.weak_map_prototype, &i.weak_map),
            ("WeakSet", &i.weak_set_prototype, &i.weak_set),
        ]
        .into_iter()
        .find(|(_, prototype, _)| *prototype == object)
        .map(|(name, _, constructor)| (name, constructor.clone()))
    }

    fn inherited_properties(
        &mut self,
        main: &Object,
        from: Object,
        depth: i32,
        output: &mut Vec<String>,
    ) -> JsResult<()> {
        let names = self.ctx.names();
        let mut object = from;
        let mut known: Vec<PropertyKey> = Vec::new();
        // Se miran hasta tres prototipos.
        for level in 0..3 {
            if level > 0 || object == *main {
                let Some(proto) = object.prototype(self.ctx)? else { return Ok(()) };
                object = proto;
                if let Some(Property::Data { value: Value::Object(constructor), .. }) =
                    object.own_property(self.ctx, &names.constructor)?
                    && constructor.is_callable()
                    && super::format::is_built_in(&function_name(&constructor).to_std_string())
                {
                    return Ok(());
                }
            }
            let keys = object.own_keys(self.ctx)?;
            self.seen.enter(main, ());
            for key in &keys {
                if *key == names.constructor || main.has_own_property(self.ctx, key)? || known.contains(key) {
                    continue;
                }
                let Some(property) = object.own_property(self.ctx, key)? else { continue };
                if matches!(&property, Property::Data { value, .. } if value.is_callable()) {
                    continue;
                }
                let text = self.known_property(key, property, depth, false)?;
                output.push(text);
            }
            self.seen.leave();
            known.extend(keys);
        }
        Ok(())
    }

    fn style(&self, object: &Object, constructor: Option<&str>, tag: &str) -> String {
        let fallback = match constructor {
            Some(_) => String::new(),
            None => match constructor_name(self.ctx, object) {
                name if name == tag => "Object".to_owned(),
                name => name,
            },
        };
        prefix(constructor, tag, &fallback, "")
    }

    /// Decide qué se enseña. Da directamente el texto entero (`Err`) si no hace falta entrar en el objeto.
    fn classify(
        &mut self,
        object: &Object,
        constructor: Option<&str>,
        tag: &str,
        nothing_inherited: bool,
        is_deep: bool,
    ) -> JsResult<Result<Parts, String>> {
        let iterator = self.ctx.names().symbol_iterator.clone();
        if (constructor.is_none() || object.has_property(self.ctx, &iterator)?)
            && let Some(found) = self.classify_collection(object, constructor, tag, nothing_inherited)?
        {
            return Ok(found);
        }
        let mut keys = self.keys_of(object, false)?;
        let mut open = "{".to_owned();
        let mut base = String::new();
        let mut contents = Contents::Nothing;
        let is_bare = |keys: &[PropertyKey]| keys.is_empty() && nothing_inherited;
        let named = |fallback: &str| format!("{}{{", prefix(constructor, tag, fallback, ""));
        if object.is_callable() {
            base = self.function_base(object, constructor, tag)?;
            if is_bare(&keys) {
                return Ok(Err(base));
            }
        } else if let Some(preview) = self.preview(object) {
            let class = object.class_name();
            match preview {
                Preview::Text(text) => {
                    let start = prefix(constructor, tag, class, "");
                    base = if start == format!("{class} ") { text } else { format!("{start}{text}") };
                    // Una expresión regular se enseña entera aunque esté demasiado dentro. Lo demás, solo si no tiene nada más que decir.
                    if is_bare(&keys) || (is_deep && class == "RegExp") {
                        return Ok(Err(base));
                    }
                }
                Preview::Fields(fields) => {
                    open = named(class);
                    contents = Contents::Fields(fields);
                }
                // Las listas ya se han visto: tienen iterador.
                Preview::List(items) => {
                    open = named(class);
                    contents = Contents::Values(items);
                }
            }
        } else if constructor == Some("Object") {
            if object.is::<ArgumentsMap>() || object.class_name() == "Arguments" {
                open = "[Arguments] {".to_owned();
            } else if !tag.is_empty() {
                open = named("Object");
            }
            if is_bare(&keys) {
                return Ok(Err(format!("{open}}}")));
            }
        } else if self.is_error(object) {
            base = self.error_base(object, constructor, tag, &mut keys)?;
            if is_bare(&keys) {
                return Ok(Err(base));
            }
        } else if let Some((class, found)) = self.binary_contents(object)? {
            open = named(class);
            contents = found;
        } else if let Some(state) = self.ctx.promise_state(object) {
            open = named("Promise");
            contents = Contents::Promise(state);
        } else if matches!(object.class_name(), "WeakSet" | "WeakMap") {
            open = named(object.class_name());
            contents = Contents::Text("<items unknown>");
        } else if object.is::<Namespace>() {
            open = named("Module");
            contents = Contents::Namespace;
        } else if let Some(wrapper) = object.data::<Wrapper>() {
            base = self.boxed_base(&wrapper.0, constructor, tag, &mut keys);
            if is_bare(&keys) {
                return Ok(Err(base));
            }
        } else {
            open = self.style(object, constructor, tag);
            if is_bare(&keys) {
                return Ok(Err(format!("{open}{{}}")));
            }
            open.push('{');
        }
        Ok(Ok(Parts { base, braces: (open, "}"), kind: Kind::Fields, contents, keys }))
    }

    fn preview(&mut self, object: &Object) -> Option<Preview> {
        let data = match &*object.kind() {
            object::Kind::Data(data) => data.clone(),
            _ => return None,
        };
        data.preview(self.ctx, object)
    }

    /// Arrays, mapas, conjuntos y sus iteradores.
    fn classify_collection(
        &mut self,
        object: &Object,
        constructor: Option<&str>,
        tag: &str,
        nothing_inherited: bool,
    ) -> JsResult<Option<Result<Parts, String>>> {
        let fields = |open: String, contents: Contents, keys: Vec<PropertyKey>| {
            Some(Ok(Parts { base: String::new(), braces: (open, "}"), kind: Kind::Fields, contents, keys }))
        };
        if object.is_array() {
            let length = object.array_length();
            let head = match constructor {
                Some("Array") if tag.is_empty() => String::new(),
                _ => prefix(constructor, tag, "Array", &format!("({length})")),
            };
            let keys = self.keys_of(object, true)?;
            if length == 0 && keys.is_empty() && nothing_inherited {
                return Ok(Some(Err(format!("{head}[]"))));
            }
            let braces = (format!("{head}["), "]");
            let contents = Contents::Array;
            return Ok(Some(Ok(Parts { base: String::new(), braces, kind: Kind::List, contents, keys })));
        }
        if let Some(view) = object.owned_view() {
            return self.classify_typed(object, view, constructor, tag).map(Some);
        }
        if let Some(data) = object.data::<SetData>() {
            let items = data.0.borrow().keys();
            let head = prefix(constructor, tag, "Set", &format!("({})", items.len()));
            let keys = self.keys_of(object, false)?;
            if items.is_empty() && keys.is_empty() && nothing_inherited {
                return Ok(Some(Err(format!("{head}{{}}"))));
            }
            return Ok(fields(format!("{head}{{"), Contents::Values(items), keys));
        }
        if let Some(data) = object.data::<MapData>() {
            let mut cursor = Default::default();
            let items: Vec<_> = std::iter::from_fn(|| data.0.borrow().next(&mut cursor)).collect();
            let head = prefix(constructor, tag, "Map", &format!("({})", items.len()));
            let keys = self.keys_of(object, false)?;
            if items.is_empty() && keys.is_empty() && nothing_inherited {
                return Ok(Some(Err(format!("{head}{{}}"))));
            }
            return Ok(fields(format!("{head}{{"), Contents::Pairs(items), keys));
        }
        if let Some(data) = object.data::<CollectionIterator>() {
            let is_map = crate::NativeData::class_name(&*data) == "Map Iterator";
            let items = if is_map { data.peek(map::next_entry) } else { data.peek(set::next_entry) };
            let kind = if is_map { "Map" } else { "Set" };
            let mut tag = tag.to_owned();
            if tag != format!("{kind} Iterator") {
                if !tag.is_empty() {
                    tag.push_str("] [");
                }
                tag.push_str(&format!("{kind} Iterator"));
            }
            let keys = self.keys_of(object, false)?;
            let (open, contents) = match data.wanted {
                Wanted::Entries => {
                    let start = tag.strip_suffix(" Iterator").unwrap_or(&tag);
                    (format!("[{start} Entries] {{"), Contents::PairLists(items))
                }
                Wanted::Keys => {
                    (format!("[{tag}] {{"), Contents::Values(items.into_iter().map(|(key, _)| key).collect()))
                }
                Wanted::Values => {
                    (format!("[{tag}] {{"), Contents::Values(items.into_iter().map(|(_, value)| value).collect()))
                }
            };
            return Ok(fields(open, contents, keys));
        }
        if let Some(Preview::List(items)) = self.preview(object) {
            let head = prefix(constructor, tag, object.class_name(), &format!("({})", items.len()));
            let keys = self.keys_of(object, true)?;
            if items.is_empty() && keys.is_empty() {
                return Ok(Some(Err(format!("{head}[]"))));
            }
            let braces = (format!("{head}["), "]");
            let contents = Contents::Values(items);
            return Ok(Some(Ok(Parts { base: String::new(), braces, kind: Kind::List, contents, keys })));
        }
        Ok(None)
    }

    fn boxed_base(
        &self,
        primitive: &Value,
        constructor: Option<&str>,
        tag: &str,
        keys: &mut Vec<PropertyKey>,
    ) -> String {
        let kind = match primitive {
            Value::String(text) => {
                // Las letras ya se ven en el texto.
                keys.drain(..text.len().min(keys.len()));
                "String"
            }
            Value::Bool(_) => "Boolean",
            Value::BigInt(_) => "BigInt",
            Value::Symbol(_) => "Symbol",
            _ => "Number",
        };
        let mut base = format!("[{kind}");
        match constructor {
            None => base.push_str(" (null prototype)"),
            Some(constructor) if constructor != kind => base.push_str(&format!(" ({constructor})")),
            Some(_) => {}
        }
        base.push_str(&format!(": {}]", self.primitive(primitive)));
        if !tag.is_empty() && constructor != Some(tag) {
            base.push_str(&format!(" [{tag}]"));
        }
        base
    }

    fn function_base(&mut self, function: &Object, constructor: Option<&str>, tag: &str) -> JsResult<String> {
        let names = self.ctx.names();
        let name = function.get(self.ctx, &names.name)?;
        if function.has_flag(Flags::CLASS) && function_source(function).starts_with("class") {
            let own_name = function.has_own_property(self.ctx, &names.name)?;
            let name = if own_name && name.to_boolean() { name.to_std_string(self.ctx)? } else { "(anonymous)".into() };
            let mut base = format!("class {name}");
            if let Some(constructor) = constructor.filter(|name| *name != "Function") {
                base.push_str(&format!(" [{constructor}]"));
            }
            if !tag.is_empty() && constructor != Some(tag) {
                base.push_str(&format!(" [{tag}]"));
            }
            match constructor {
                None => base.push_str(" extends [null prototype]"),
                Some(_) => {
                    if let Some(parent) = function.prototype(self.ctx)? {
                        let name = parent.get(self.ctx, &names.name)?;
                        if name.to_boolean() {
                            base.push_str(&format!(" extends {}", name.to_std_string(self.ctx)?));
                        }
                    }
                }
            }
            return Ok(format!("[{base}]"));
        }
        let kind = match &*function.kind() {
            object::Kind::Closure(Closure { template, .. }) => match (template.is_async, template.is_generator) {
                (true, true) => "AsyncGeneratorFunction",
                (true, false) => "AsyncFunction",
                (false, true) => "GeneratorFunction",
                (false, false) => "Function",
            },
            _ => "Function",
        };
        let mut base = format!("[{kind}");
        if constructor.is_none() {
            base.push_str(" (null prototype)");
        }
        match &name {
            Value::String(text) if text.is_empty() => base.push_str(" (anonymous)"),
            Value::String(text) => base.push_str(&format!(": {}", text.to_std_string())),
            other => {
                let text = self.value(other, 0)?;
                base.push_str(&format!(": {text}"));
            }
        }
        base.push(']');
        if let Some(constructor) = constructor.filter(|name| *name != kind) {
            base.push_str(&format!(" {constructor}"));
        }
        if !tag.is_empty() && constructor != Some(tag) {
            base.push_str(&format!(" [{tag}]"));
        }
        Ok(base)
    }

    /// Todas las entradas: el contenido y las propiedades.
    fn entries(&mut self, object: &Object, parts: &Parts, depth: i32) -> JsResult<Vec<String>> {
        let mut output = match &parts.contents {
            Contents::Nothing => Vec::new(),
            Contents::Array => self.array_items(object, depth)?,
            Contents::Typed(view) => self.typed_items(view),
            Contents::Lines(lines) => lines.clone(),
            Contents::Values(items) => self.limited(items, |own, item| own.value(item, depth), parts.kind)?,
            Contents::Pairs(items) => self.limited(
                items,
                |own, (key, value)| Ok(format!("{} => {}", own.value(key, depth)?, own.value(value, depth)?)),
                parts.kind,
            )?,
            Contents::PairLists(items) => self.limited(
                items,
                |own, (key, value)| {
                    let pair = vec![own.value(key, depth)?, own.value(value, depth)?];
                    Ok(own.lay_out(pair, String::new(), &("[".to_owned(), "]"), Kind::List, depth, None))
                },
                parts.kind,
            )?,
            Contents::Text(text) => vec![(*text).to_owned()],
            Contents::Promise(PromiseState::Pending) => vec!["<pending>".to_owned()],
            Contents::Promise(PromiseState::Fulfilled(value)) => vec![self.indented(2, |own| own.value(value, depth))?],
            Contents::Promise(PromiseState::Rejected(error)) => {
                vec![format!("<rejected> {}", self.indented(2, |own| own.value(error, depth))?)]
            }
            Contents::Fields(fields) => {
                let mut output = Vec::new();
                for (name, value) in fields {
                    output.push(format!("[{name}]: {}", self.indented(2, |own| own.value(value, depth))?));
                }
                output
            }
            Contents::Namespace => return self.namespace(object, &parts.keys, depth),
        };
        for key in &parts.keys {
            output.push(self.property(object, key, depth, false)?);
        }
        Ok(output)
    }

    /// Los primeros elementos y cuántos faltan.
    fn limited<T>(
        &mut self,
        items: &[T],
        mut show: impl FnMut(&mut Self, &T) -> JsResult<String>,
        kind: Kind,
    ) -> JsResult<Vec<String>> {
        // Los elementos de un `Uint8Array` son números: el sangrado les da igual.
        let spaces = if kind == Kind::Fields { 2 } else { 0 };
        let mut output = self.indented(spaces, |own| {
            items.iter().take(MAX_ITEMS).map(|item| show(own, item)).collect::<JsResult<Vec<String>>>()
        })?;
        if items.len() > MAX_ITEMS {
            output.push(remaining(items.len() - MAX_ITEMS));
        }
        Ok(output)
    }

    /// Los elementos de un array. Los huecos seguidos cuentan como uno.
    fn array_items(&mut self, object: &Object, depth: i32) -> JsResult<Vec<String>> {
        let length = u64::from(object.array_length());
        let mut output = Vec::new();
        let mut at = 0;
        while at < length.min(MAX_ITEMS as u64) && object.has_own(&PropertyKey::Index(at as u32)) {
            output.push(self.property(object, &PropertyKey::Index(at as u32), depth, true)?);
            at += 1;
        }
        if output.len() < MAX_ITEMS && at < length {
            // A partir del primer hueco, Node va de clave en clave y las que no son enumerables no las ve. Se salta tantas como elementos
            // lleva escritos, aunque alguno de ellos no lo fuera.
            let indices = object.stored_keys().into_iter().map_while(|key| match key {
                PropertyKey::Index(index) => Some(index),
                _ => None,
            });
            let is_enumerable = |index: &u32| {
                object.own(&PropertyKey::Index(*index)).is_some_and(|property| property.attrs().is_enumerable())
            };
            for index in indices.filter(is_enumerable).skip(at as usize) {
                if output.len() == MAX_ITEMS {
                    break;
                }
                if u64::from(index) > at {
                    output.push(empty_items(u64::from(index) - at));
                    at = u64::from(index);
                    if output.len() == MAX_ITEMS {
                        break;
                    }
                }
                output.push(self.property(object, &PropertyKey::Index(index), depth, true)?);
                at += 1;
            }
            if output.len() < MAX_ITEMS && at < length {
                output.push(empty_items(length - at));
                at = length;
            }
        }
        if at < length {
            output.push(remaining((length - at) as usize));
        }
        Ok(output)
    }

    /// Lo que exporta un módulo. Lo que aún no se ha inicializado no se puede leer.
    fn namespace(&mut self, object: &Object, keys: &[PropertyKey], depth: i32) -> JsResult<Vec<String>> {
        let mut output = Vec::new();
        for key in keys {
            output.push(match self.property(object, key, depth, false) {
                Ok(text) => text,
                Err(_) => format!("{}: <uninitialized>", self.property_name(key, crate::Attrs::ALL)),
            });
        }
        Ok(output)
    }
}
