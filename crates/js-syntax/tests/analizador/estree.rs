//! Vuelca el árbol en el formato ESTree, el de acorn y casi todas las herramientas de JavaScript, para compararlos.
//!
//! El volcado es JSON sin espacios: primero `type`, `start` y `end`, y después las demás claves por orden alfabético.
//! `herramientas/js-syntax-estree.mjs` escribe lo mismo a partir del árbol de acorn. Para que se puedan comparar como
//! textos, los dos omiten lo que nuestro árbol no guarda (las posiciones de los nodos auxiliares, `raw`) y añaden a cada
//! función `faro`, con su modo y sus [`Facts`], que al otro lado se calculan recorriendo el árbol de acorn.

use std::fmt::Write;

use faro_js_syntax::ast::*;

/// Vuelca un programa entero. Las posiciones son unidades UTF-16 del fuente, como en acorn.
pub fn dump(program: &Program, source: &str) -> String {
    let mut dumper = Dumper { out: String::new(), offsets: utf16_offsets(source) };
    dumper.open("Program", None);
    dumper.key("body");
    dumper.list(&program.body, Dumper::statement);
    dumper.key("faro");
    dumper.facts(program.facts, program.strict);
    dumper.key("topLevelAwait");
    let _ = write!(dumper.out, "{}", program.has_top_level_await);
    dumper.close();
    dumper.out
}

/// Unidad UTF-16 en la que está cada byte. Vacío si el fuente es ASCII, donde coinciden.
fn utf16_offsets(source: &str) -> Vec<u32> {
    if source.is_ascii() {
        return Vec::new();
    }
    let mut offsets = Vec::with_capacity(source.len() + 1);
    let mut units = 0;
    for c in source.chars() {
        offsets.resize(offsets.len() + c.len_utf8(), units);
        units += c.len_utf16() as u32;
    }
    offsets.push(units);
    offsets
}

struct Dumper {
    out: String,
    offsets: Vec<u32>,
}

impl Dumper {
    fn open(&mut self, kind: &str, span: Option<Span>) {
        let _ = write!(self.out, "{{\"type\":\"{kind}\"");
        if let Some(span) = span {
            let at = |byte: u32| self.offsets.get(byte as usize).copied().unwrap_or(byte);
            let _ = write!(self.out, ",\"start\":{},\"end\":{}", at(span.start), at(span.end));
        }
    }

    fn close(&mut self) {
        self.out.push('}');
    }

    fn key(&mut self, key: &str) {
        let _ = write!(self.out, ",\"{key}\":");
    }

    fn list<T>(&mut self, items: &[T], mut each: impl FnMut(&mut Self, &T)) {
        self.out.push('[');
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                self.out.push(',');
            }
            each(self, item);
        }
        self.out.push(']');
    }

    fn optional<T>(&mut self, item: Option<&T>, each: impl FnOnce(&mut Self, &T)) {
        match item {
            Some(item) => each(self, item),
            None => self.out.push_str("null"),
        }
    }

    fn flag(&mut self, key: &str, value: bool) {
        self.key(key);
        let _ = write!(self.out, "{value}");
    }

    fn text(&mut self, text: &[u16]) {
        self.out.push('"');
        for c in char::decode_utf16(text.iter().copied()) {
            match c {
                Ok('"') => self.out.push_str("\\\""),
                Ok('\\') => self.out.push_str("\\\\"),
                Ok('\n') => self.out.push_str("\\n"),
                Ok('\r') => self.out.push_str("\\r"),
                Ok('\t') => self.out.push_str("\\t"),
                Ok('\u{8}') => self.out.push_str("\\b"),
                Ok('\u{c}') => self.out.push_str("\\f"),
                Ok(c) if c < ' ' => drop(write!(self.out, "\\u{:04x}", c as u32)),
                Ok(c) => self.out.push(c),
                Err(lone) => drop(write!(self.out, "\\u{:04x}", lone.unpaired_surrogate())),
            }
        }
        self.out.push('"');
    }

    fn name(&mut self, name: &str) {
        self.text(&name.encode_utf16().collect::<Vec<_>>());
    }

    /// Un número, exacto: los que no son enteros pequeños van con sus bits.
    fn number(&mut self, value: f64) {
        if value.fract() == 0.0 && value < 9e15 {
            let _ = write!(self.out, "{value}");
        } else {
            let _ = write!(self.out, "\"{:016x}\"", value.to_bits());
        }
    }

    fn identifier(&mut self, name: &str, span: Option<Span>) {
        self.open("Identifier", span);
        self.key("name");
        self.name(name);
        self.close();
    }

    fn facts(&mut self, facts: Facts, strict: bool) {
        let flags = [
            (strict, "estricto"),
            (facts.uses_this, "this"),
            (facts.uses_arguments, "arguments"),
            (facts.uses_super, "super"),
            (facts.uses_new_target, "new.target"),
            (facts.has_direct_eval, "eval"),
            (facts.inner_direct_eval, "eval-dentro"),
            (facts.has_with, "with"),
        ];
        let names: Vec<&str> = flags.iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect();
        let _ = write!(self.out, "\"{}\"", names.join(" "));
    }

    // --------------------------------------------------------------------------------------------- sentencias

    /// Un bloque cuya posición no guarda nuestro árbol.
    fn block(&mut self, body: &[Stmt]) {
        self.open("BlockStatement", None);
        self.key("body");
        self.list(body, Self::statement);
        self.close();
    }

    fn label(&mut self, label: Option<&Name>) {
        self.key("label");
        self.optional(label, |d, label| d.identifier(label, None));
    }

    fn statement(&mut self, statement: &Stmt) {
        let span = Some(statement.span);
        match &statement.kind {
            StmtKind::Empty => self.open("EmptyStatement", span),
            StmtKind::Debugger => self.open("DebuggerStatement", span),
            StmtKind::Expr(value) => {
                self.open("ExpressionStatement", span);
                self.key("expression");
                self.expression(value);
            }
            StmtKind::Var(declaration) => return self.variables(declaration, span),
            StmtKind::Function(function) => return self.function("FunctionDeclaration", function),
            StmtKind::Class(class) => return self.class("ClassDeclaration", class),
            StmtKind::Return(value) => {
                self.open("ReturnStatement", span);
                self.key("argument");
                self.optional(value.as_ref(), Self::expression);
            }
            StmtKind::If(test, consequent, alternate) => {
                self.open("IfStatement", span);
                self.key("alternate");
                self.optional(alternate.as_deref(), Self::statement);
                self.key("consequent");
                self.statement(consequent);
                self.key("test");
                self.expression(test);
            }
            StmtKind::For(each) => {
                self.open("ForStatement", span);
                self.key("body");
                self.statement(&each.body);
                self.key("init");
                match &each.init {
                    None => self.out.push_str("null"),
                    Some(ForInit::Var(declaration)) => self.variables(declaration, None),
                    Some(ForInit::Expr(value)) => self.expression(value),
                }
                self.key("test");
                self.optional(each.test.as_ref(), Self::expression);
                self.key("update");
                self.optional(each.update.as_ref(), Self::expression);
            }
            StmtKind::ForIn(each) => {
                self.open("ForInStatement", span);
                self.for_each(each);
            }
            StmtKind::ForOf(each, is_await) => {
                self.open("ForOfStatement", span);
                self.flag("await", *is_await);
                self.for_each(each);
            }
            StmtKind::While(test, body) => {
                self.open("WhileStatement", span);
                self.key("body");
                self.statement(body);
                self.key("test");
                self.expression(test);
            }
            StmtKind::DoWhile(body, test) => {
                self.open("DoWhileStatement", span);
                self.key("body");
                self.statement(body);
                self.key("test");
                self.expression(test);
            }
            StmtKind::Block(body) => {
                self.open("BlockStatement", span);
                self.key("body");
                self.list(body, Self::statement);
            }
            StmtKind::Break(label) => {
                self.open("BreakStatement", span);
                self.label(label.as_ref());
            }
            StmtKind::Continue(label) => {
                self.open("ContinueStatement", span);
                self.label(label.as_ref());
            }
            StmtKind::Throw(value) => {
                self.open("ThrowStatement", span);
                self.key("argument");
                self.expression(value);
            }
            StmtKind::Try(parts) => {
                self.open("TryStatement", span);
                self.key("block");
                self.block(&parts.block);
                self.key("finalizer");
                self.optional(parts.finalizer.as_ref(), |d, body| d.block(body));
                self.key("handler");
                self.optional(parts.handler.as_ref(), |d, (param, body)| {
                    d.open("CatchClause", None);
                    d.key("body");
                    d.block(body);
                    d.key("param");
                    d.optional(param.as_ref(), Self::pattern);
                    d.close();
                });
            }
            StmtKind::Switch(subject, cases) => {
                self.open("SwitchStatement", span);
                self.key("cases");
                self.list(cases, |d, case| {
                    d.open("SwitchCase", None);
                    d.key("consequent");
                    d.list(&case.body, Self::statement);
                    d.key("test");
                    d.optional(case.test.as_ref(), Self::expression);
                    d.close();
                });
                self.key("discriminant");
                self.expression(subject);
            }
            StmtKind::Labeled(label, body) => {
                self.open("LabeledStatement", span);
                self.key("body");
                self.statement(body);
                self.label(Some(label));
            }
            StmtKind::With(object, body) => {
                self.open("WithStatement", span);
                self.key("body");
                self.statement(body);
                self.key("object");
                self.expression(object);
            }
            StmtKind::Import(import) => self.import(import, span),
            StmtKind::Export(export) => self.export(export, span),
        }
        self.close();
    }

    fn variables(&mut self, declaration: &VarDecl, span: Option<Span>) {
        self.open("VariableDeclaration", span);
        self.key("declarations");
        self.list(&declaration.items, |d, (target, value)| d.declarator(target, value.as_ref()));
        self.var_kind(declaration.kind);
        self.close();
    }

    fn declarator(&mut self, target: &Pattern, value: Option<&Expr>) {
        self.open("VariableDeclarator", None);
        self.key("id");
        self.pattern(target);
        self.key("init");
        self.optional(value, Self::expression);
        self.close();
    }

    fn var_kind(&mut self, kind: VarKind) {
        self.key("kind");
        self.out.push_str(match kind {
            VarKind::Var => "\"var\"",
            VarKind::Let => "\"let\"",
            VarKind::Const => "\"const\"",
        });
    }

    fn for_each(&mut self, each: &ForEach) {
        self.key("body");
        self.statement(&each.body);
        self.key("left");
        match &each.left {
            ForTarget::Pattern(target) => self.pattern(target),
            ForTarget::Var(kind, target, value) => {
                self.open("VariableDeclaration", None);
                self.key("declarations");
                self.out.push('[');
                self.declarator(target, value.as_ref());
                self.out.push(']');
                self.var_kind(*kind);
                self.close();
            }
        }
        self.key("right");
        self.expression(&each.right);
    }

    // ------------------------------------------------------------------------------------------------ módulos

    fn attributes(&mut self, attributes: &[(Text, Text)]) {
        self.key("attributes");
        self.list(attributes, |d, (key, value)| d.pair("ImportAttribute", ("key", key), ("value", value)));
    }

    /// Nodo con dos textos, que en acorn son un `Identifier` o un `Literal`.
    fn pair(&mut self, kind: &str, first: (&str, &[u16]), second: (&str, &[u16])) {
        self.open(kind, None);
        for (key, text) in [first, second] {
            self.key(key);
            self.text(text);
        }
        self.close();
    }

    fn import(&mut self, import: &Import, span: Option<Span>) {
        self.open("ImportDeclaration", span);
        self.attributes(&import.attributes);
        self.key("source");
        self.text(&import.source);
        self.key("specifiers");
        self.list(&import.items, |d, item| {
            let kind = match &item.imported {
                ImportName::Default => "ImportDefaultSpecifier",
                ImportName::Namespace => "ImportNamespaceSpecifier",
                ImportName::Named(_) => "ImportSpecifier",
            };
            d.open(kind, None);
            if let ImportName::Named(name) = &item.imported {
                d.key("imported");
                d.text(name);
            }
            d.key("local");
            d.name(&item.local);
            d.close();
        });
    }

    fn export(&mut self, export: &Export, span: Option<Span>) {
        match export {
            Export::Declaration(statement) => {
                self.open("ExportNamedDeclaration", span);
                self.attributes(&[]);
                self.key("declaration");
                self.statement(statement);
                self.out.push_str(",\"source\":null,\"specifiers\":[]");
            }
            Export::DefaultExpr(value) => {
                self.open("ExportDefaultDeclaration", span);
                self.key("declaration");
                self.expression(value);
            }
            Export::DefaultDeclaration(statement) => {
                self.open("ExportDefaultDeclaration", span);
                self.key("declaration");
                self.statement(statement);
            }
            Export::Names(names) => {
                self.open("ExportNamedDeclaration", span);
                self.attributes(&[]);
                self.out.push_str(",\"declaration\":null,\"source\":null");
                self.key("specifiers");
                self.list(names, |d, (local, exported)| {
                    let local: Vec<u16> = local.encode_utf16().collect();
                    d.pair("ExportSpecifier", ("exported", exported), ("local", &local));
                });
            }
            Export::From(names, source, attributes) => {
                self.open("ExportNamedDeclaration", span);
                self.attributes(attributes);
                self.out.push_str(",\"declaration\":null");
                self.key("source");
                self.text(source);
                self.key("specifiers");
                self.list(names, |d, (local, exported)| {
                    d.pair("ExportSpecifier", ("exported", exported), ("local", local));
                });
            }
            Export::All(exported, source, attributes) => {
                self.open("ExportAllDeclaration", span);
                self.attributes(attributes);
                self.key("exported");
                self.optional(exported.as_ref(), |d, name| d.text(name));
                self.key("source");
                self.text(source);
            }
        }
    }

    // -------------------------------------------------------------------------------------- funciones y clases

    fn function(&mut self, kind: &str, function: &Function) {
        let is_expression = matches!(function.body, FunctionBody::Expr(_));
        self.open(kind, Some(function.span));
        self.flag("async", function.is_async);
        self.key("body");
        match &function.body {
            FunctionBody::Block(body) => self.block(body),
            FunctionBody::Expr(value) => self.expression(value),
        }
        self.flag("expression", is_expression);
        self.key("faro");
        self.facts(function.facts, function.strict);
        self.flag("generator", function.is_generator);
        self.key("id");
        self.optional(function.name.as_ref(), |d, name| d.identifier(name, None));
        self.key("params");
        self.out.push('[');
        for (i, param) in function.params.iter().enumerate() {
            if i > 0 {
                self.out.push(',');
            }
            self.item(param);
        }
        if let Some(rest) = &function.rest {
            if !function.params.is_empty() {
                self.out.push(',');
            }
            self.rest(rest);
        }
        self.out.push(']');
        self.close();
    }

    /// Las claves `computed` y `key` de una propiedad.
    fn property_name(&mut self, name: &PropertyName) {
        self.flag("computed", matches!(name, PropertyName::Computed(_)));
        self.key("key");
        match name {
            PropertyName::Ident(name) => self.identifier(name, None),
            PropertyName::String(text) => {
                self.open("Literal", None);
                self.key("value");
                self.text(text);
                self.close();
            }
            PropertyName::Number(value) => {
                self.open("Literal", None);
                self.key("value");
                self.number(*value);
                self.close();
            }
            PropertyName::BigInt(digits) => {
                self.open("Literal", None);
                self.key("bigint");
                self.name(digits);
                self.close();
            }
            PropertyName::Computed(value) => self.expression(value),
            PropertyName::Private(name) => {
                self.open("PrivateIdentifier", None);
                self.key("name");
                self.name(name);
                self.close();
            }
        }
    }

    fn class(&mut self, kind: &str, class: &Class) {
        self.open(kind, Some(class.span));
        self.key("body");
        self.out.push('[');
        let mut is_first = true;
        if let Some(function) = &class.constructor {
            is_first = false;
            self.open("MethodDefinition", None);
            self.property_name(&PropertyName::Ident("constructor".into()));
            self.key("kind");
            self.out.push_str("\"constructor\"");
            self.flag("static", false);
            self.key("value");
            self.function("FunctionExpression", function);
            self.close();
        }
        for member in &class.members {
            if !is_first {
                self.out.push(',');
            }
            is_first = false;
            self.class_member(member);
        }
        self.out.push(']');
        self.key("id");
        self.optional(class.name.as_ref(), |d, name| d.identifier(name, None));
        self.key("superClass");
        self.optional(class.superclass.as_ref(), Self::expression);
        self.close();
    }

    fn class_member(&mut self, member: &ClassMember) {
        let (kind, name, function) = match &member.kind {
            ClassMemberKind::Method(name, function) => ("method", name, function),
            ClassMemberKind::Getter(name, function) => ("get", name, function),
            ClassMemberKind::Setter(name, function) => ("set", name, function),
            ClassMemberKind::Field(name, function) => {
                self.open("PropertyDefinition", None);
                self.property_name(name);
                self.key("faro");
                self.optional(function.as_ref(), |d, function| d.facts(function.facts, function.strict));
                self.flag("static", member.is_static);
                self.key("value");
                self.optional(function.as_ref(), |d, function| match &function.body {
                    FunctionBody::Expr(value) => d.expression(value),
                    FunctionBody::Block(_) => d.out.push_str("\"el valor de un campo es una expresión\""),
                });
                return self.close();
            }
            ClassMemberKind::StaticBlock(function) => {
                self.open("StaticBlock", Some(function.span));
                self.key("body");
                if let FunctionBody::Block(body) = &function.body {
                    self.list(body, Self::statement);
                }
                self.key("faro");
                self.facts(function.facts, function.strict);
                return self.close();
            }
        };
        self.open("MethodDefinition", None);
        self.property_name(name);
        self.key("kind");
        let _ = write!(self.out, "\"{kind}\"");
        self.flag("static", member.is_static);
        self.key("value");
        self.function("FunctionExpression", function);
        self.close();
    }

    // ----------------------------------------------------------------------------------------------- patrones

    fn pattern(&mut self, pattern: &Pattern) {
        let span = Some(pattern.span);
        match &pattern.kind {
            PatternKind::Ident(name) => self.identifier(name, span),
            PatternKind::Expr(target) => self.expression(target),
            PatternKind::Array(items, rest) => {
                self.open("ArrayPattern", span);
                self.key("elements");
                self.out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        self.out.push(',');
                    }
                    self.optional(item.as_ref(), Self::item);
                }
                if let Some(rest) = rest {
                    if !items.is_empty() {
                        self.out.push(',');
                    }
                    self.rest(rest);
                }
                self.out.push(']');
                self.close();
            }
            PatternKind::Object(items, rest) => {
                self.open("ObjectPattern", span);
                self.key("properties");
                self.out.push('[');
                for (i, property) in items.iter().enumerate() {
                    if i > 0 {
                        self.out.push(',');
                    }
                    self.open("Property", None);
                    self.property_name(&property.key);
                    self.out.push_str(",\"kind\":\"init\",\"method\":false");
                    self.key("value");
                    self.item(&property.item);
                    self.close();
                }
                if let Some(rest) = rest {
                    if !items.is_empty() {
                        self.out.push(',');
                    }
                    self.rest(rest);
                }
                self.out.push(']');
                self.close();
            }
        }
    }

    fn item(&mut self, item: &PatternItem) {
        let Some(default) = &item.default else { return self.pattern(&item.target) };
        self.open("AssignmentPattern", None);
        self.key("left");
        self.pattern(&item.target);
        self.key("right");
        self.expression(default);
        self.close();
    }

    fn rest(&mut self, target: &Pattern) {
        self.open("RestElement", None);
        self.key("argument");
        self.pattern(target);
        self.close();
    }

    // --------------------------------------------------------------------------------------------- expresiones

    fn element(&mut self, element: &Element) {
        match element {
            Element::Hole => self.out.push_str("null"),
            Element::Expr(value) => self.expression(value),
            Element::Spread(value) => {
                self.open("SpreadElement", None);
                self.key("argument");
                self.expression(value);
                self.close();
            }
        }
    }

    fn property(&mut self, property: &Property) {
        let (kind, name, function) = match property {
            Property::Spread(value) => {
                self.open("SpreadElement", None);
                self.key("argument");
                self.expression(value);
                return self.close();
            }
            Property::Value(name, value, is_shorthand) => {
                self.open("Property", None);
                self.property_name(name);
                self.out.push_str(",\"kind\":\"init\",\"method\":false");
                self.flag("shorthand", *is_shorthand);
                self.key("value");
                self.expression(value);
                return self.close();
            }
            Property::Method(name, function) => ("init", name, function),
            Property::Getter(name, function) => ("get", name, function),
            Property::Setter(name, function) => ("set", name, function),
        };
        self.open("Property", None);
        self.property_name(name);
        self.key("kind");
        let _ = write!(self.out, "\"{kind}\"");
        self.flag("method", kind == "init");
        self.flag("shorthand", false);
        self.key("value");
        self.function("FunctionExpression", function);
        self.close();
    }

    fn template(&mut self, template: &Template, span: Option<Span>) {
        self.open("TemplateLiteral", span);
        self.key("expressions");
        self.list(&template.exprs, Self::expression);
        self.key("quasis");
        self.list(&template.parts, |d, part| {
            d.open("TemplateElement", None);
            d.key("cooked");
            d.optional(part.cooked.as_ref(), |d, text| d.text(text));
            d.key("raw");
            d.text(&part.raw);
            d.close();
        });
        self.close();
    }

    /// Objeto de un acceso o de una llamada, que puede llevar delante un `?.`.
    fn chained<'e>(&mut self, object: &'e Expr) -> (&'e Expr, bool) {
        match &object.kind {
            ExprKind::Optional(object) => (object, true),
            _ => (object, false),
        }
    }

    fn member(&mut self, object: &Expr, computed: bool, span: Option<Span>, property: impl FnOnce(&mut Self)) {
        let (object, is_optional) = self.chained(object);
        self.open("MemberExpression", span);
        self.flag("computed", computed);
        self.key("object");
        self.expression(object);
        self.flag("optional", is_optional);
        self.key("property");
        property(self);
        self.close();
    }

    fn super_member(&mut self, computed: bool, span: Option<Span>, property: impl FnOnce(&mut Self)) {
        self.open("MemberExpression", span);
        self.flag("computed", computed);
        self.out.push_str(",\"object\":{\"type\":\"Super\"},\"optional\":false");
        self.key("property");
        property(self);
        self.close();
    }

    fn operator(&mut self, operator: &str) {
        self.key("operator");
        let _ = write!(self.out, "\"{operator}\"");
    }

    fn binary(&mut self, kind: &str, operator: &str, left: impl FnOnce(&mut Self), right: &Expr, span: Option<Span>) {
        self.open(kind, span);
        self.key("left");
        left(self);
        self.operator(operator);
        self.key("right");
        self.expression(right);
        self.close();
    }

    fn argument(&mut self, kind: &str, argument: &Expr, span: Option<Span>) {
        self.open(kind, span);
        self.key("argument");
        self.expression(argument);
        self.close();
    }

    fn expression(&mut self, value: &Expr) {
        let span = Some(value.span);
        match &value.kind {
            ExprKind::Null => {
                self.open("Literal", span);
                self.out.push_str(",\"value\":null}");
            }
            ExprKind::Bool(value) => {
                self.open("Literal", span);
                self.flag("value", *value);
                self.close();
            }
            ExprKind::Number(value) => {
                self.open("Literal", span);
                self.key("value");
                self.number(*value);
                self.close();
            }
            ExprKind::BigInt(digits) => {
                self.open("Literal", span);
                self.key("bigint");
                self.name(digits);
                self.close();
            }
            ExprKind::String(text) => {
                self.open("Literal", span);
                self.key("value");
                self.text(text);
                self.close();
            }
            ExprKind::Regex(pattern, flags) => {
                self.open("Literal", span);
                self.key("flags");
                self.name(flags);
                self.key("pattern");
                self.text(pattern);
                self.close();
            }
            ExprKind::Template(template) => self.template(template, span),
            ExprKind::TaggedTemplate(tag, template) => {
                self.open("TaggedTemplateExpression", span);
                self.key("quasi");
                self.template(template, None);
                self.key("tag");
                self.expression(tag);
                self.close();
            }
            ExprKind::Ident(name) => self.identifier(name, span),
            ExprKind::This => {
                self.open("ThisExpression", span);
                self.close();
            }
            ExprKind::Array(elements) => {
                self.open("ArrayExpression", span);
                self.key("elements");
                self.list(elements, Self::element);
                self.close();
            }
            ExprKind::Object(properties) => {
                self.open("ObjectExpression", span);
                self.key("properties");
                self.list(properties, Self::property);
                self.close();
            }
            ExprKind::Function(function) if function.kind == FunctionKind::Arrow => {
                self.function("ArrowFunctionExpression", function);
            }
            ExprKind::Function(function) => self.function("FunctionExpression", function),
            ExprKind::Class(class) => self.class("ClassExpression", class),
            ExprKind::Unary(op, operand) => {
                self.open("UnaryExpression", span);
                self.key("argument");
                self.expression(operand);
                self.operator(unary_text(*op));
                self.flag("prefix", true);
                self.close();
            }
            ExprKind::Update { increment, prefix, target } => {
                self.open("UpdateExpression", span);
                self.key("argument");
                self.expression(target);
                self.operator(if *increment { "++" } else { "--" });
                self.flag("prefix", *prefix);
                self.close();
            }
            ExprKind::Binary(op, left, right) => {
                self.binary("BinaryExpression", binary_text(*op), |d| d.expression(left), right, span);
            }
            ExprKind::PrivateIn(name, object) => {
                let left = |d: &mut Self| {
                    d.open("PrivateIdentifier", None);
                    d.key("name");
                    d.name(name);
                    d.close();
                };
                self.binary("BinaryExpression", "in", left, object, span);
            }
            ExprKind::Logical(op, left, right) => {
                self.binary("LogicalExpression", logical_text(*op), |d| d.expression(left), right, span);
            }
            ExprKind::Assign(target, value) => {
                self.binary("AssignmentExpression", "=", |d| d.pattern(target), value, span);
            }
            ExprKind::AssignOp(op, target, value) => {
                let operator = format!("{}=", binary_text(*op));
                self.binary("AssignmentExpression", &operator, |d| d.expression(target), value, span);
            }
            ExprKind::AssignLogical(op, target, value) => {
                let operator = format!("{}=", logical_text(*op));
                self.binary("AssignmentExpression", &operator, |d| d.expression(target), value, span);
            }
            ExprKind::Conditional(test, consequent, alternate) => {
                self.open("ConditionalExpression", span);
                self.key("alternate");
                self.expression(alternate);
                self.key("consequent");
                self.expression(consequent);
                self.key("test");
                self.expression(test);
                self.close();
            }
            ExprKind::Call(callee, arguments) => {
                let (callee, is_optional) = self.chained(callee);
                self.open("CallExpression", span);
                self.key("arguments");
                self.list(arguments, Self::element);
                self.key("callee");
                self.expression(callee);
                self.flag("optional", is_optional);
                self.close();
            }
            ExprKind::SuperCall(arguments) => {
                self.open("CallExpression", span);
                self.key("arguments");
                self.list(arguments, Self::element);
                self.out.push_str(",\"callee\":{\"type\":\"Super\"},\"optional\":false}");
            }
            ExprKind::New(callee, arguments) => {
                self.open("NewExpression", span);
                self.key("arguments");
                self.list(arguments, Self::element);
                self.key("callee");
                self.expression(callee);
                self.close();
            }
            ExprKind::Member(object, name) => self.member(object, false, span, |d| d.identifier(name, None)),
            ExprKind::Index(object, index) => self.member(object, true, span, |d| d.expression(index)),
            ExprKind::PrivateMember(object, name) => self.member(object, false, span, |d| {
                d.open("PrivateIdentifier", None);
                d.key("name");
                d.name(name);
                d.close();
            }),
            ExprKind::SuperMember(name) => self.super_member(false, span, |d| d.identifier(name, None)),
            ExprKind::SuperIndex(index) => self.super_member(true, span, |d| d.expression(index)),
            ExprKind::Chain(inner) => {
                self.open("ChainExpression", span);
                self.key("expression");
                self.expression(inner);
                self.close();
            }
            ExprKind::Optional(_) => self.out.push_str("\"?. fuera de su sitio\""),
            ExprKind::Sequence(items) => {
                self.open("SequenceExpression", span);
                self.key("expressions");
                self.list(items, Self::expression);
                self.close();
            }
            ExprKind::Yield(argument) => {
                self.open("YieldExpression", span);
                self.key("argument");
                self.optional(argument.as_deref(), Self::expression);
                self.flag("delegate", false);
                self.close();
            }
            ExprKind::YieldStar(argument) => {
                self.open("YieldExpression", span);
                self.key("argument");
                self.expression(argument);
                self.flag("delegate", true);
                self.close();
            }
            ExprKind::Await(argument) => self.argument("AwaitExpression", argument, span),
            ExprKind::NewTarget => {
                self.open("new.target", span);
                self.close();
            }
            ExprKind::ImportMeta => {
                self.open("import.meta", span);
                self.close();
            }
            ExprKind::ImportCall(source, options) => {
                self.open("ImportExpression", span);
                self.key("options");
                self.optional(options.as_deref(), Self::expression);
                self.key("source");
                self.expression(source);
                self.close();
            }
        }
    }
}

fn unary_text(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Neg => "-",
        UnaryOp::Plus => "+",
        UnaryOp::Not => "!",
        UnaryOp::BitNot => "~",
        UnaryOp::Typeof => "typeof",
        UnaryOp::Void => "void",
        UnaryOp::Delete => "delete",
    }
}

fn logical_text(op: LogicalOp) -> &'static str {
    match op {
        LogicalOp::And => "&&",
        LogicalOp::Or => "||",
        LogicalOp::Nullish => "??",
    }
}

fn binary_text(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Rem => "%",
        BinaryOp::Exp => "**",
        BinaryOp::Shl => "<<",
        BinaryOp::Shr => ">>",
        BinaryOp::UShr => ">>>",
        BinaryOp::BitAnd => "&",
        BinaryOp::BitOr => "|",
        BinaryOp::BitXor => "^",
        BinaryOp::Eq => "==",
        BinaryOp::Ne => "!=",
        BinaryOp::StrictEq => "===",
        BinaryOp::StrictNe => "!==",
        BinaryOp::Lt => "<",
        BinaryOp::Le => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Ge => ">=",
        BinaryOp::In => "in",
        BinaryOp::InstanceOf => "instanceof",
    }
}
