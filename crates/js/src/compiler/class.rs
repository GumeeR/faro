//! Clases.
//!
//! Una clase abre un ámbito con su nombre, sus nombres privados y algunas variables ocultas: las claves calculadas de los
//! campos y los métodos privados de instancia, que se evalúan una vez pero se usan con cada objeto que se crea.
//!
//! Los campos y métodos privados de las instancias se juntan en una función oculta, que llama el constructor. Con los
//! miembros estáticos se hace otra, que se ejecuta una vez al final con la clase como `this`.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use faro_js_syntax::ast::*;

use super::declared::{field_key, private_method, private_name};
use super::emit::Compiler;
use super::literal::{method_name, needs_home};
use super::pattern::static_name;
use super::resolve::{Analysis, NodeKey, Part};
use super::{CompileError, Result, compile_function};
use crate::code::{Body, Field, FieldKey, MethodKind, NO_REG, Op, Reg, Template, Tree};
use crate::memory::TreeReservation;
use crate::symbol::SymbolKind;
use crate::{JsString, Symbol, Value};

/// Registros de la clase que se está definiendo.
#[derive(Clone, Copy)]
struct ClassRegisters {
    class: Reg,
    prototype: Reg,
}

impl Compiler<'_> {
    /// Define una clase y deja su constructor en `dst`. `inferred` es el nombre que toma si no tiene.
    pub(super) fn class(&mut self, class: &Class, inferred: Option<&str>, dst: Reg) -> Result {
        self.check_depth()?;
        // Una clase es siempre código estricto, también en la expresión de `extends` y en las claves calculadas.
        let was_strict = std::mem::replace(&mut self.strict, true);
        self.skip_start();
        let start = self.here();
        let registers = {
            let first = self.alloc_many(2)?;
            ClassRegisters { class: first, prototype: first + 1 }
        };
        self.enter(NodeKey::new(class, Part::Class))?;
        let parent = match &class.superclass {
            Some(e) => {
                let parent = self.alloc()?;
                self.expr(e, parent)?;
                parent
            }
            None => NO_REG,
        };
        self.private_names(class)?;
        let name = JsString::new(class.name.as_deref().or(inferred).unwrap_or(""));
        let index = self.constructor(class, name)?;
        let parent_span = class.superclass.as_ref().map_or(class.span, |e| e.span);
        self.emit_unplaced(Op::NewClass { dst: registers.class, parent, index }, parent_span);
        self.members(class, registers)?;
        if let Some(name) = &class.name {
            self.init_name(name, registers.class);
        }
        self.run_static(class, registers)?;
        self.leave();
        if !was_strict {
            self.mark_strict(start);
        }
        self.strict = was_strict;
        self.copy(dst, registers.class);
        Ok(())
    }

    /// Crea un símbolo por cada nombre privado que declara la clase.
    fn private_names(&mut self, class: &Class) -> Result {
        let mut seen: Vec<&Name> = Vec::new();
        for member in &class.members {
            let Some(PropertyName::Private(name)) = member.kind.key() else { continue };
            // `get #x` y `set #x` comparten nombre.
            if seen.contains(&name) {
                continue;
            }
            seen.push(name);
            let private = private_name(name);
            // Usar un método con un objeto de otra clase da un error que dice de quién es.
            let is_field = matches!(member.kind, ClassMemberKind::Field(..));
            let owner = class.name.as_deref().unwrap_or("anonymous");
            let text = match (is_field, member.is_static) {
                // De las clases del anfitrión se dice lo mismo que de las que están escritas en Rust.
                _ if self.source.is_shared.get() => format!("{private}\n"),
                (true, _) => private.to_string(),
                (false, true) => format!("{private}\nclass {owner}"),
                (false, false) => format!("{private}\nan instance of class {owner}"),
            };
            let text = if self.source.is_shared.get() {
                self.constant(Value::Symbol(Symbol::with_kind(Some(JsString::new(&text)), SymbolKind::Private)))
            } else {
                self.name_constant(&text)
            };
            let dst = self.alloc()?;
            self.emit(Op::NewPrivateName { dst, name: text });
            self.init_name(&private, dst);
            self.release(dst);
        }
        Ok(())
    }

    /// Prepara el constructor, escrito o no, y devuelve su puesto en la tabla de funciones.
    fn constructor(&mut self, class: &Class, name: JsString) -> Result<u16> {
        let is_derived = class.superclass.is_some();
        let has_fields = class.members.iter().any(|m| !m.is_static && is_field(m));
        let template = match &class.constructor {
            Some(function) => self.function_template(function, name)?,
            None => Template {
                name,
                length: 0,
                kind: if is_derived { FunctionKind::DerivedConstructor } else { FunctionKind::Constructor },
                ..self.synthetic_template(Body::DefaultConstructor(is_derived), Rc::default(), class.span)
            },
        };
        // `toString()` devuelve la clase entera, no solo el constructor.
        let index = self.add_function(Template { span: class.span, has_fields, ..template });
        u16::try_from(index).map_err(|_| CompileError::TooLarge)
    }

    /// Función que no está escrita en el programa.
    fn synthetic_template(&self, body: Body, analysis: Rc<Analysis>, span: Span) -> Template {
        let tree = Tree::Whole { body, analysis, _memory: TreeReservation::new(0) };
        Template {
            name: JsString::empty(),
            length: 0,
            kind: FunctionKind::Method,
            is_async: false,
            is_generator: false,
            span,
            source: self.source.clone(),
            scope: self.scope.clone(),
            tree: RefCell::new(Some(tree)),
            code: OnceCell::new(),
            has_fields: false,
        }
    }

    /// Define los métodos y evalúa las claves de los campos, en el orden en que están escritos.
    fn members(&mut self, class: &Class, registers: ClassRegisters) -> Result {
        let mut fields = Vec::new();
        for (i, member) in class.members.iter().enumerate() {
            let mark = self.mark();
            let home = if member.is_static { registers.class } else { registers.prototype };
            if let Some(PropertyName::Computed(key)) = member.kind.key() {
                self.begin_with(key);
            }
            match &member.kind {
                ClassMemberKind::Method(name, f) => {
                    self.class_method(ClassMethod { kind: MethodKind::ClassMethod, home, name, function: f, index: i })?
                }
                ClassMemberKind::Getter(name, f) => {
                    self.class_method(ClassMethod { kind: MethodKind::ClassGetter, home, name, function: f, index: i })?
                }
                ClassMemberKind::Setter(name, f) => {
                    self.class_method(ClassMethod { kind: MethodKind::ClassSetter, home, name, function: f, index: i })?
                }
                ClassMemberKind::Field(name @ PropertyName::Computed(_), _) => {
                    let key = self.alloc()?;
                    self.property_key(name, key)?;
                    self.init_name(&field_key(i), key);
                }
                ClassMemberKind::Field(..) | ClassMemberKind::StaticBlock(_) => {}
            }
            if !member.is_static {
                fields.extend(self.field(i, member));
            }
            self.release(mark);
        }
        if !fields.is_empty() {
            methods_first(&mut fields);
            let func = self.initializer(fields, "<instance_members_initializer>", class, registers.prototype)?;
            self.emit(Op::SetFields { class: registers.class, func });
            self.release(func);
        }
        Ok(())
    }

    fn class_method(&mut self, method: ClassMethod<'_>) -> Result {
        let ClassMethod { kind, home, name, function, index } = method;
        let PropertyName::Private(private) = name else { return self.method(kind, home, name, function) };
        // Los métodos privados no son propiedades: cada objeto los recibe al crearse.
        let func = self.alloc()?;
        let text = method_name(kind, &JsString::new(&private_name(private)));
        self.make_function(function, text, func)?;
        if needs_home(function) {
            self.emit(Op::SetHome { func, home });
        }
        self.init_name(&private_method(index), func);
        Ok(())
    }

    /// Lo que un miembro obliga a hacer con cada instancia, o con la clase si es estático.
    fn field(&self, index: usize, member: &ClassMember) -> Option<Field> {
        let private = |kind, name: &PropertyName| match name {
            PropertyName::Private(name) => Some(Field::PrivateMethod(kind, private_name(name), private_method(index))),
            _ => None,
        };
        match &member.kind {
            ClassMemberKind::Method(name, _) => private(MethodKind::ClassMethod, name),
            ClassMemberKind::Getter(name, _) => private(MethodKind::ClassGetter, name),
            ClassMemberKind::Setter(name, _) => private(MethodKind::ClassSetter, name),
            ClassMemberKind::Field(name, value) => {
                let key = match (name, static_name(name)) {
                    (PropertyName::Private(name), _) => FieldKey::Private(private_name(name)),
                    (_, Some(text)) => FieldKey::Static(self.env.heap.key(&text)),
                    (_, None) => FieldKey::Computed(field_key(index)),
                };
                Some(Field::Value(key, value.clone()))
            }
            ClassMemberKind::StaticBlock(function) => Some(Field::Block(function.clone())),
        }
    }

    /// Ejecuta los campos estáticos y los bloques `static`.
    fn run_static(&mut self, class: &Class, registers: ClassRegisters) -> Result {
        let members = class.members.iter().enumerate().filter(|(_, member)| member.is_static);
        let mut steps: Vec<Field> = members.filter_map(|(i, member)| self.field(i, member)).collect();
        if steps.is_empty() {
            return Ok(());
        }
        methods_first(&mut steps);
        let func = self.initializer(steps, "<static_initializer>", class, registers.class)?;
        let this = self.alloc()?;
        self.copy(this, registers.class);
        self.emit_for(Op::Call { dst: func, func, argc: 0 }, class.span);
        self.release(func);
        Ok(())
    }

    /// Crea la función que hace esos pasos y devuelve su registro.
    fn initializer(&mut self, steps: Vec<Field>, name: &str, class: &Class, home: Reg) -> Result<Reg> {
        let uses_home = steps.iter().any(|step| match step {
            Field::Value(_, Some(function)) | Field::Block(function) => needs_home(function),
            _ => false,
        });
        let template = self.synthetic_template(Body::Fields(steps.into()), self.analysis.clone(), class.span);
        let template = Template { name: JsString::new(name), ..template };
        // Sus trozos no se pueden volver a sacar del texto por separado, así que no se espera a que se llame: el árbol no se soltaría hasta entonces, y el
        // bytecode ocupa menos.
        compile_function(self.env, &template)?;
        let index = self.add_function(template);
        let func = self.alloc()?;
        self.emit(Op::MakeFunction { dst: func, index });
        if uses_home {
            self.emit(Op::SetHome { func, home });
        }
        Ok(func)
    }
}

/// Método que se está definiendo.
struct ClassMethod<'e> {
    kind: MethodKind,
    /// Registro con el objeto en el que está definido.
    home: Reg,
    name: &'e PropertyName,
    function: &'e Rc<Function>,
    /// Puesto entre los miembros de la clase.
    index: usize,
}

/// Los métodos privados existen antes de que se evalúe el valor de ningún campo.
fn methods_first(steps: &mut [Field]) {
    steps.sort_by_key(|step| !matches!(step, Field::PrivateMethod(..)));
}

/// Verdadero si hay algo que hacer con cada instancia por culpa de este miembro.
fn is_field(member: &ClassMember) -> bool {
    matches!(member.kind, ClassMemberKind::Field(..)) || matches!(member.kind.key(), Some(PropertyName::Private(_)))
}

/// Acceso a la clave de un miembro.
pub(super) trait MemberKey {
    /// La clave, si la tiene.
    fn key(&self) -> Option<&PropertyName>;
}

impl MemberKey for ClassMemberKind {
    fn key(&self) -> Option<&PropertyName> {
        match self {
            ClassMemberKind::Method(key, _)
            | ClassMemberKind::Getter(key, _)
            | ClassMemberKind::Setter(key, _)
            | ClassMemberKind::Field(key, _) => Some(key),
            ClassMemberKind::StaticBlock(_) => None,
        }
    }
}
