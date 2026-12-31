//! El código máquina y el intérprete tienen que decir lo mismo: programas al azar que se ejecutan con los dos.
//!
//! Los programas terminan siempre y están llenos de lo que el traductor trata aparte: números que cambian de clase, arrays con huecos, objetos de formas distintas
//! en el mismo sitio, prototipos que cambian a media vuelta, excepciones que salen de llamadas… Cada uno se ejecuta en el intérprete y traducido desde el
//! principio, a los pocos usos y a los sesenta. Se comparan lo que escribe y los objetos que quedan vivos al final: una cuenta de dueños mal llevada se nota ahí.
//!
//! `PROGRAMAS=20000` prueba más, y con `SAL=7` son otros. El que falle se repite con `SEMILLA=…` (y la misma `SAL`), y con `VER=1` se escribe. Con
//! `GUARDAR=carpeta` se dejan allí los programas y lo que da el intérprete, para compararlos con otro motor.

#[allow(dead_code)]
mod comun;

use std::path::Path;

use comun::{Settings, record};
use faro_base::Rng;
use faro_js::{Context, Script, set_native_threshold};

const PROLOGUE: &str = include_str!("diferencial/prologo.js");
/// Funciones de cada programa. Cada una solo llama a las anteriores, y a sí misma con un tope.
const FUNCTIONS: usize = 4;

/// Escribe un programa.
struct Writer<'a> {
    rng: &'a mut Rng,
    code: String,
    /// Variables que se pueden leer y escribir.
    vars: Vec<String>,
    /// Las que solo se leen: los contadores de los bucles, que tienen que acabar.
    fixed: Vec<String>,
    /// Funciones que ya existen.
    functions: usize,
    next: usize,
    loops: usize,
    depth: usize,
    /// Solo cuentas con números: así se llega más lejos por el camino rápido.
    is_numeric: bool,
    /// `await` y `yield` valen aquí.
    can_await: bool,
    can_yield: bool,
    /// Sin modo estricto: valen `with`, `arguments` enlazado y `this` sin objeto.
    is_sloppy: bool,
    /// Etiquetas de los bucles que rodean a lo que se escribe.
    labels: Vec<String>,
}

impl Writer<'_> {
    fn name(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}{}", self.next)
    }

    fn line(&mut self, text: &str) {
        self.code.push_str(text);
        self.code.push('\n');
    }

    fn pick(&mut self, options: &[&str]) -> String {
        (*self.rng.pick(options)).to_owned()
    }

    fn var(&mut self) -> String {
        self.rng.pick(&self.vars).clone()
    }

    fn any_var(&mut self) -> String {
        match (self.fixed.is_empty(), self.vars.is_empty()) {
            (true, true) => self.number(),
            (false, true) => self.rng.pick(&self.fixed).clone(),
            (false, false) if self.rng.chance(0.35) => self.rng.pick(&self.fixed).clone(),
            _ => self.var(),
        }
    }

    fn number(&mut self) -> String {
        const EDGES: &[&str] = &[
            "0",
            "1",
            "2",
            "3",
            "-1",
            "7",
            "31",
            "32",
            "33",
            "100",
            "255",
            "4095",
            "4096",
            "-4095",
            "-4096",
            "32767",
            "-32768",
            "65536",
            "2147483647",
            "(-2147483648)",
            "2147483648",
            "4294967295",
            "4294967296",
            "0.5",
            "-0.5",
            "1.5",
            "(-0)",
            "NaN",
            "Infinity",
            "(-Infinity)",
            "1e10",
            "9007199254740991",
            "1e300",
            "0.1",
        ];
        if self.rng.chance(0.4) { self.rng.between(-9, 40).to_string() } else { self.pick(EDGES) }
    }

    /// Un índice: casi siempre bueno.
    fn index(&mut self) -> String {
        let var = self.any_var();
        match self.rng.below(12) {
            0..=3 => format!("({var} & {})", self.rng.pick(&[1, 3, 7, 15])),
            4..=5 if !self.fixed.is_empty() => self.rng.pick(&self.fixed).clone(),
            6 => self.pick(&["-1", "0.5", "(-0)", "'1'", "1e9", "'length'", "2147483648", "4294967295", "NaN", "2.0"]),
            7 => format!("({} / 2)", self.any_var()),
            8 if !self.is_numeric => var,
            _ => self.rng.below(9).to_string(),
        }
    }

    fn array(&mut self) -> String {
        if self.rng.chance(0.3) {
            format!("typed[{}]", self.rng.below(13))
        } else {
            format!("arrays[{}]", self.rng.below(10))
        }
    }

    /// Un array o algo que se le parece, que puede cambiar de una vuelta a otra.
    fn list(&mut self) -> String {
        match self.rng.below(5) {
            0 => format!("typed[{} % 13 >>> 0]", self.any_var()),
            1 => format!("arrays[({} & 7) + {}]", self.any_var(), self.rng.below(3)),
            2 => "list".to_owned(),
            _ => self.array(),
        }
    }

    fn object(&mut self) -> String {
        match self.rng.below(4) {
            0 => format!("objects[{}]", self.rng.below(17)),
            1 => format!("objects[({} & 7) + {}]", self.any_var(), self.rng.below(9)),
            2 => "here".to_owned(),
            _ => format!("objects[{} & 3]", self.any_var()),
        }
    }

    fn key(&mut self) -> String {
        self.pick(&["x", "x", "x", "y", "y", "z", "inherited", "n", "twice", "length", "missing"])
    }

    fn args(&mut self) -> String {
        let count = self.rng.below(6);
        (0..count).map(|_| self.expr(1)).collect::<Vec<_>>().join(", ")
    }

    /// Una expresión que da algo comparable con `==` a `true` o `false`.
    fn test(&mut self, depth: usize) -> String {
        let (a, b) = (self.expr(depth), self.expr(depth));
        match self.rng.below(12) {
            0..=6 => {
                let op = self.pick(&["<", "<=", ">", ">=", "==", "!=", "===", "!=="]);
                format!("({a} {op} {b})")
            }
            7 => format!("!({a} {} {b})", self.pick(&["<", "<=", ">", ">="])),
            8 => format!("!{a}"),
            9 => format!(
                "({a} {} {})",
                self.pick(&["===", "!==", "==", "!="]),
                self.pick(&["undefined", "null", "true", "''", "0", "'5'"])
            ),
            10 => format!("({a} && {b})"),
            _ => a,
        }
    }

    fn expr(&mut self, depth: usize) -> String {
        if depth == 0 || self.rng.chance(0.25) {
            return match self.rng.below(if self.is_numeric { 7 } else { 9 }) {
                0..=4 => self.any_var(),
                5 | 6 => self.number(),
                7 => format!("odd[{}]", self.rng.below(20)),
                _ => self.pick(&[
                    "undefined",
                    "null",
                    "true",
                    "false",
                    "'a'",
                    "''",
                    "'12'",
                    "list",
                    "here",
                    "tricky",
                    "7n",
                    "loose",
                    "tight",
                    "globalThis.loose",
                    "typeof this",
                ]),
            };
        }
        let next = depth - 1;
        let text = match self.rng.below(if self.is_numeric { 15 } else { 27 }) {
            0..=2 => format!("({} {} {})", self.expr(next), self.pick(&["+", "-", "*"]), self.expr(next)),
            3 => format!("({} {} {})", self.expr(next), self.pick(&["/", "%", "%"]), self.expr(next)),
            4 | 5 => {
                let op = self.pick(&["&", "|", "^", "<<", ">>", ">>>"]);
                let right = if self.rng.chance(0.5) { self.number() } else { self.expr(next) };
                format!("({} {op} {right})", self.expr(next))
            }
            6 => format!("({}{})", self.pick(&["- ", "~", "+", "- - "]), self.expr(next)),
            7 if !self.vars.is_empty() => {
                let var = self.var();
                self.pick(&["(V++)", "(V--)", "(++V)", "(--V)"]).replace('V', &var)
            }
            8 | 9 => format!("({} ? {} : {})", self.test(next), self.expr(next), self.expr(next)),
            10 | 11 => format!("{}[{}]", self.list(), self.index()),
            12 => format!("{}.length", self.list()),
            13 => format!(
                "Math.{}({})",
                self.pick(&["abs", "floor", "sqrt", "max", "min", "round", "imul", "trunc"]),
                self.expr(next)
            ),
            14 if self.functions > 0 => format!("f{}({})", self.rng.below(self.functions), self.args()),
            14 => self.any_var(),
            15 | 16 => format!("{}.{}", self.object(), self.key()),
            17 => self.test(next),
            18 => format!("({} {} {})", self.expr(next), self.pick(&["&&", "||", "??"]), self.expr(next)),
            19 => format!("typeof {}", self.expr(next)),
            20 => {
                let object = self.object();
                format!("({object}.m ? {object}.m({}) : {})", self.args(), self.expr(next))
            }
            21 => format!("new {}({})", self.pick(&["Base", "Derived", "Old"]), self.args()),
            22 => self
                .pick(&[
                    "[cut(V), cut(W)]",
                    "{ x: V, y: W }",
                    "{ y: V, x: W, z: 1 }",
                    "`${V}`",
                    "{ ...here, x: V }",
                    "[...list, cut(V)]",
                ])
                .replace('V', &self.any_var())
                .replace('W', &self.any_var()),
            23 => format!("({}?.{} {} {})", self.object(), self.key(), self.pick(&["+", "??", "-"]), self.expr(next)),
            24 => format!("({} in {})", self.pick(&["'x'", "'inherited'", "0", "2"]), self.object()),
            25 => format!("({} instanceof {})", self.expr(next), self.pick(&["Base", "Old", "Array"])),
            _ if self.can_await => format!("(await {})", self.expr(next)),
            _ if self.can_yield => format!("(yield {})", self.expr(next)),
            _ => format!("Base.s({})", self.expr(next)),
        };
        if text.starts_with('{') { format!("({text})") } else { text }
    }

    /// Una expresión para otra función: ahí no valen el `await` ni el `yield` de esta.
    fn inner_expr(&mut self) -> String {
        let outside = (self.can_await, self.can_yield);
        (self.can_await, self.can_yield) = (false, false);
        let value = self.expr(1);
        (self.can_await, self.can_yield) = outside;
        value
    }

    fn block(&mut self, size: usize) {
        let vars = self.vars.len();
        let fixed = self.fixed.len();
        self.depth += 1;
        for _ in 0..1 + self.rng.below(size) {
            self.statement();
        }
        self.depth -= 1;
        self.vars.truncate(vars);
        self.fixed.truncate(fixed);
    }

    /// El cuerpo de un bucle. Al final se acortan los textos, que si no se doblarían en cada vuelta.
    fn body(&mut self, counter: &str) {
        self.loops += 1;
        let fixed = self.fixed.len();
        self.fixed.push(counter.to_owned());
        self.block(5);
        self.fixed.truncate(fixed);
        for var in self.vars.clone() {
            self.line(&format!("if (typeof {var} === 'string' && {var}.length > 30) {var} = {var}.length;"));
        }
        self.loops -= 1;
    }

    fn assign(&mut self) {
        let var = self.var();
        let text = match self.rng.below(8) {
            0..=3 => format!("{var} = {};", self.expr(2)),
            4 | 5 => {
                let op = self.pick(&["+", "-", "*", "&", "|", "^", "<<", ">>", ">>>", "%", "/"]);
                format!("{var} {op}= {};", self.expr(1))
            }
            6 => format!("{var}{};", self.pick(&["++", "--"])),
            _ => format!("{var} = {};", self.any_var()),
        };
        self.line(&text);
    }

    fn statement(&mut self) {
        let is_deep = self.depth > 4;
        match self.rng.below(42) {
            0..=6 => self.assign(),
            7 | 8 => {
                let (list, mut at, value) = (self.list(), self.index(), self.expr(1));
                if !at.contains('&') && at.len() > 1 {
                    // Escribir muy lejos dejaría arrays de miles de millones de huecos, y recorrerlos no acabaría nunca.
                    at = format!("near({list}, {at})");
                }
                let op = self.pick(&["=", "=", "=", "+=", "-="]);
                // En modo estricto, escribir en lo congelado lanza: a veces se deja que salga.
                let text =
                    if op == "=" { format!("{list}[{at}] = cut({value});") } else { format!("{list}[{at}] {op} 1;") };
                self.careful(&text, 0.8);
            }
            9 | 10 => {
                let (object, key, value) = (self.object(), self.key(), self.expr(1));
                let key = if key == "length" { "y".to_owned() } else { key };
                self.careful(&format!("{object}.{key} = cut({value});"), 0.8);
            }
            11 | 12 if !is_deep => {
                let test = self.test(1);
                self.line(&format!("if ({test}) {{"));
                self.block(3);
                if self.rng.chance(0.5) {
                    self.line("} else {");
                    self.block(3);
                }
                self.line("}");
            }
            13..=16 if !is_deep && self.loops < 3 => self.counting(),
            17 if !is_deep && self.loops < 3 => self.walking(),
            18 | 19 if !is_deep => self.trying(),
            20 if !is_deep => {
                let value = self.expr(1);
                self.line(&format!("switch ({value}) {{"));
                for _ in 0..1 + self.rng.below(3) {
                    let case = self.number();
                    self.line(&format!("case {case}: {{"));
                    self.block(2);
                    let end = self.pick(&["break;", "", ""]);
                    self.line(&format!("}} {end}"));
                }
                self.line("default: {");
                self.block(2);
                self.line("} }");
            }
            21 => {
                let (name, value) = (self.name("v"), self.expr(2));
                self.line(&format!("let {name} = {value};"));
                self.vars.push(name);
            }
            22 if self.loops > 0 => {
                let (test, how) = (self.test(1), self.pick(&["break", "continue"]));
                self.line(&format!("if ({test}) {how};"));
            }
            23 if self.rng.chance(0.4) => {
                let (test, value) = (self.test(1), self.expr(1));
                self.line(&format!("if ({test}) return {value};"));
            }
            24 if self.rng.chance(0.4) => {
                let (test, value) = (self.test(1), self.expr(1));
                self.line(&format!("if ({test}) throw {value};"));
            }
            25 => {
                let (list, value) = (format!("arrays[{}]", self.rng.below(8)), self.expr(1));
                let text = match self.rng.below(7) {
                    0 | 1 => format!("if ({list}.length < 60) {list}.push(cut({value}));"),
                    2 => format!("{list}.pop();"),
                    3 => format!("{list}.shift();"),
                    4 => format!("{list}.length = {};", self.rng.below(12)),
                    5 => format!("delete {list}[{}];", self.rng.below(6)),
                    _ => format!("if ({list}.length < 60) {list}[{list}.length] = cut({value});"),
                };
                self.careful(&text, 0.5);
            }
            26 => {
                // Una función que captura variables y las cambia.
                let (name, var, value) = (self.name("g"), self.var(), self.inner_expr());
                self.line(&format!("const {name} = (q) => {{ {var} = cut({value}); return q; }};"));
                let (target, arg) = (self.var(), self.expr(1));
                self.line(&format!("{target} = {name}({arg});"));
            }
            27 => {
                let (a, b, list) = (self.var(), self.var(), self.list());
                let text = match self.rng.below(4) {
                    0 => format!("[{a}, {b}] = [{b}, {a}];"),
                    1 => format!("[{a} = 1, , {b}] = {list};"),
                    2 => format!("({{ x: {a}, missing: {b} = 2 }} = {});", self.object()),
                    _ => format!("[{a}, ...{b}] = iterable(3); {b} = {b}.length;"),
                };
                self.careful(&text, 0.6);
            }
            28 if self.rng.chance(0.35) => {
                let text = self.pick(&[
                    "proto.inherited = seen;",
                    "delete proto.inherited;",
                    "proto.missing = 1;",
                    "delete proto.missing;",
                    "Old.prototype.inherited = 'i';",
                    "Object.defineProperty(proto, 'inherited', { get() { return ++seen; }, set(v) { seen--; }, configurable: true });",
                    "Object.defineProperty(proto, 'inherited', { value: 3, writable: true, configurable: true });",
                    "Object.setPrototypeOf(objects[6], objects[6] === here ? null : Old.prototype);",
                    "Object.setPrototypeOf(objects[6], proto);",
                    "Old.prototype.m = function () { return 1; };",
                    "delete here.x;",
                    "here = objects[seen % 17];",
                    "list = arrays[seen % 10];",
                    "typed[11] = new Int16Array(new ArrayBuffer(seen & 14)); ",
                ]);
                self.careful(&text, 0.7);
            }
            30 => {
                let (name, op, value) =
                    (self.pick(&["loose", "tight", "loose", "tight"]), self.pick(&["=", "+=", "-="]), self.expr(1));
                self.line(&format!("{name} {op} {value}; {name} = cut({name});"));
            }
            31 if self.is_sloppy => {
                let (a, b, object, value) = (self.var(), self.any_var(), self.object(), self.expr(1));
                let text = match self.rng.below(6) {
                    0 => format!("with ({object}) {{ {a} = typeof x; y = cut({b}); }}"),
                    1 => format!("eval('{a} = cut({value})');", value = value.replace('\'', "\"")),
                    2 => format!("arguments[{}] = {value};", self.rng.below(4)),
                    3 => format!("{a} = arguments[{}];", self.rng.below(5)),
                    4 => format!("{a} = arguments.length;"),
                    _ => format!("{a} = (function () {{ return typeof this; }}).call({b});"),
                };
                self.careful(&text, 0.9);
            }
            32 if !self.labels.is_empty() => {
                let (label, how, test) =
                    (self.rng.pick(&self.labels).clone(), self.pick(&["break", "continue"]), self.test(1));
                self.line(&format!("if ({test}) {how} {label};"));
            }
            33 if self.can_yield => {
                let (var, count) = (self.var(), self.rng.below(5));
                let text = self.pick(&[
                    "V = yield* gen(N);",
                    "V = yield* iterable(N);",
                    "V = yield* [1, 'a', V];",
                    "V = yield V;",
                ]);
                self.careful(&text.replace('V', &var).replace('N', &count.to_string()), 0.5);
            }
            33 if self.can_await => {
                let var = self.var();
                let text = self.pick(&[
                    "V = await V;",
                    "for await (const q of [1, V, 2.5]) V = q;",
                    "V = await Promise.reject(V);",
                    "V = await { then(f) { f(V); } };",
                ]);
                self.careful(&text.replace('V', &var), 0.7);
            }
            34 if self.rng.chance(0.3) => {
                let text = self.pick(&[
                    "Object.freeze(list);",
                    "Object.seal(here);",
                    "Object.freeze(here);",
                    "Object.preventExtensions(here);",
                    "Object.defineProperty(here, 'x', { value: 8, writable: seen % 2 === 0, configurable: true });",
                    "Object.defineProperty(here, 'y', { get() { return seen; }, configurable: true });",
                    "Object.defineProperty(list, 1, { get() { return ++seen; }, configurable: true });",
                    "typed[11].buffer.resize(seen & 31);",
                    "typed[seen % 13].buffer.transfer();",
                    "delete globalThis.loose; globalThis.loose = seen;",
                    "Object.defineProperty(globalThis, 'loose', { get() { return seen; }, set(v) { seen++; }, configurable: true });",
                    "Object.defineProperty(globalThis, 'loose', { value: 1, writable: true, configurable: true });",
                    "arrayIterator.next = seen % 2 ? oldNext : function () { seen++; return oldNext.call(this); };",
                    "Array.prototype[1] = 'heredado'; ",
                    "delete Array.prototype[1];",
                    "objects[seen % 17] = { ['k' + (seen & 7)]: 1, x: 2 };",
                    "arrays[seen % 10] = [seen, , 0.5, 'n'];",
                    "arrays[seen % 10] = Array.from({ length: seen & 15 }, (_, i) => i);",
                ]);
                self.careful(&text, 0.9);
            }
            35 => {
                // Clases y objetos que repiten una propiedad o la crean donde ya había otra.
                let (var, value, other, object) = (self.var(), self.any_var(), self.inner_expr(), self.object());
                let text = self.pick(&[
                    "{ class C { static x() {} static x = @v; static y = cut(@w); static name = @v; } @t = Object.keys(C).join() + C.y; }",
                    "{ class C extends Echo { x = @v; #z = 1; y = cut(@w); } @t = Object.keys(new C(@o)).join(); @t = @o.x; }",
                    "@t = { x: @v, get y() { return seen; }, x: @w, y: 1, ['z']: @v }; @t = Object.keys(@t).join();",
                    "@t = { __proto__: @o, x: @v }; @t = @t.inherited;",
                    "@t = { x: @v, m() { return super.m ? 1 : this.x; } }.m();",
                ]);
                self.careful(&fill(&text, &[("@t", &var), ("@v", &value), ("@w", &other), ("@o", &object)]), 0.9);
            }
            36 | 37 if self.loops < 2 => {
                // Siempre el mismo objeto en el mismo sitio, y a media cuenta cambia algo de lo que depende.
                let (name, var, at) = (self.name("i"), self.var(), self.rng.below(12));
                let object = self.pick(&["objects[6]", "objects[7]", "objects[15]", "objects[5]"]);
                let key = self.pick(&["inherited", "inherited", "x", "missing", "m"]);
                let change = self.pick(&[
                    "proto.inherited = @i;",
                    "proto.x = 'nueva';",
                    "delete proto.inherited;",
                    "proto.missing = @i;",
                    "delete proto.missing;",
                    "Object.defineProperty(proto, 'inherited', { get() { return seen; }, configurable: true });",
                    "Object.defineProperty(proto, 'inherited', { value: 0.5, writable: true, configurable: true });",
                    "@o.@k = @i;",
                    "delete @o.@k;",
                    "Object.setPrototypeOf(@o, { inherited: 'otra', x: 4 });",
                    "Object.setPrototypeOf(@o, proto);",
                    "Object.setPrototypeOf(Object.getPrototypeOf(@o), { inherited: 2.5 });",
                    "Old.prototype.missing = 1;",
                ]);
                let text = "for (let @i = 0; @i < 14; @i++) { @t = @o.@k; if (@i === @n) { @c } if (typeof @t === 'function') @t = @i; }".replace("@c", &change);
                self.careful(
                    &fill(
                        &text,
                        &[("@i", &name), ("@t", &var), ("@o", &object), ("@k", &key), ("@n", &at.to_string())],
                    ),
                    0.9,
                );
            }
            38 if self.rng.chance(0.3) => {
                // Una variable capturada que se usa antes de tener valor.
                let (var, value) = (self.var(), self.any_var());
                self.line(&format!(
                    "{{ const set = (v) => {{ late = v; }}, get = () => late; for (let i = 0; i < 6; i++) try {{ i & 1 ? set(1) : get(); }} catch (e) {{ seen++; }} let late = 2; set({value}); {var} = get(); }}"
                ));
            }
            29 => {
                let value = self.any_var();
                self.line(&format!("if (gas % 7 === 0) out({value});"));
            }
            _ => self.assign(),
        }
    }

    /// Una sentencia que puede fallar, casi siempre vigilada.
    fn careful(&mut self, text: &str, chance: f64) {
        if self.rng.chance(chance) {
            self.line(&format!("try {{ {text} }} catch (e) {{ if (gas % 5 === 0) out(e); }}"));
        } else {
            self.line(text);
        }
    }

    fn counting(&mut self) {
        let (name, turns) = (self.name("i"), 2 + self.rng.below(if self.loops == 0 { 90 } else { 9 }));
        let head = match self.rng.below(10) {
            // Empieza en la primera instrucción de la función, si no hay nada delante.
            9 => "for (;;) {".to_owned(),
            0..=2 => format!("for (let {name} = 0; {name} < {turns}; {name}++) {{"),
            3 => format!("for (let {name} = {turns}; {name} > 0; {name}--) {{"),
            4 => format!("for (let {name} = 0; {name} < {turns}; {name} += {}) {{", self.pick(&["0.5", "1.5", "2"])),
            // Se sale de los enteros a media cuenta.
            5 => format!(
                "for (let {name} = 2147483647 - {}; {name} < 2147483647 + {}; {name}++) {{",
                turns / 2,
                turns / 2
            ),
            6 => format!(
                "for (let {name} = -2147483648 + {}; {name} > -2147483648 - {}; {name}--) {{",
                turns / 2,
                turns / 2
            ),
            7 => format!("let {name} = {turns}; while ({name}--) {{"),
            _ => format!("let {name} = 0; do {{"),
        };
        let is_do = head.ends_with("do {");
        let keeps = self.rng.chance(0.2) && head.starts_with("for (let");
        if keeps {
            // Cada vuelta tiene su propia variable, y alguien la conserva.
            self.line(&format!("const k{name} = [];"));
        }
        let label = self.rng.chance(0.3).then(|| self.name("l"));
        let head = match &label {
            // La etiqueta va pegada al bucle, detrás de la declaración si la hay.
            Some(label) => match head.split_once("; ").filter(|_| head.starts_with("let")) {
                Some((start, end)) => format!("{start}; {label}: {end}"),
                None => format!("{label}: {head}"),
            },
            None => head,
        };
        let labels = self.labels.len();
        self.labels.extend(label);
        self.line(&head);
        let is_endless = head.contains("for (;;)");
        self.line(if is_endless { "if (--gas < 0 || gas % 71 === 0) break;" } else { "if (--gas < 0) break;" });
        let name = if is_endless { "gas".to_owned() } else { name };
        if keeps {
            self.line(&format!("k{name}.push(() => {name});"));
        }
        self.body(&name);
        self.labels.truncate(labels);
        if is_do {
            self.line(&format!("}} while (++{name} < {turns});"));
        } else {
            self.line("}");
        }
        if keeps {
            let var = self.var();
            self.line(&format!("for (const k of k{name}) {var} = k();"));
        }
    }

    fn walking(&mut self) {
        let (name, count) = (self.name("e"), self.name("c"));
        let what = match self.rng.below(7) {
            0 | 1 => format!("const {name} of arrays[{}]", self.rng.below(10)),
            2 => format!("const {name} of gen({})", self.rng.below(12)),
            3 => format!("const {name} of iterable({})", self.rng.below(12)),
            4 => format!("const {name} in objects[{}]", self.rng.below(17)),
            5 => format!("const {name} of new Map([[1, 2], ['a', 3]]).values()"),
            _ => format!("const {name} of typed[{}]", self.rng.below(13)),
        };
        self.line(&format!("let {count} = 0; for ({what}) {{ if (++{count} > 30 || --gas < 0) break;"));
        let fixed = self.fixed.len();
        self.fixed.push(count);
        self.body(&name);
        self.fixed.truncate(fixed);
        self.line("}");
    }

    fn trying(&mut self) {
        self.line("try {");
        self.block(3);
        let has_catch = self.rng.chance(0.8);
        if has_catch {
            let (name, var) = (self.name("e"), self.var());
            self.line(&format!("}} catch ({name}) {{ if (typeof {name} !== 'object') {var} = {name}; else if (gas % 11 === 0) out({name});"));
            self.block(2);
        }
        if !has_catch || self.rng.chance(0.4) {
            self.line("} finally {");
            self.block(2);
        }
        self.line("}");
    }

    /// Una función entera.
    fn function(&mut self, at: usize) {
        self.vars.clear();
        self.fixed.clear();
        self.is_numeric = self.rng.chance(0.45);
        let kind = if at + 1 == FUNCTIONS { self.rng.below(6) } else { 5 };
        (self.can_await, self.can_yield) = (kind == 0, kind == 1);
        let params = self.rng.below(5);
        let names: Vec<String> = (0..params).map(|i| format!("p{i}")).collect();
        let mut head = names.clone();
        self.vars.extend(names);
        match self.rng.below(6) {
            0 => {
                head.push("...rest".to_owned());
                self.fixed.push("rest.length".to_owned());
            }
            1 if params > 0 => head[params - 1] += " = 3",
            _ => {}
        }
        let start = ["async function", "function*", "function"][kind.min(2)];
        self.line(&format!("{start} f{at}({}) {{", head.join(", ")));
        let starts_looping = self.rng.chance(0.15) && params > 0;
        if starts_looping {
            self.line("for (;;) { if (--gas < 0) break;");
            for _ in 0..1 + self.rng.below(3) {
                self.assign();
            }
            for var in self.vars.clone() {
                self.line(&format!("if ({var} === undefined) {{ {var} = 1; seen++; }}"));
            }
            self.line("if (gas % 97 === 0) break; }");
        } else if self.rng.chance(0.9) {
            self.line("if (--gas < 0) return 0;");
        }
        // De vez en cuando, más variables que registros tiene el procesador.
        let locals = if self.rng.chance(0.25) {
            let most = if self.rng.chance(0.2) { 150 } else { 20 };
            12 + self.rng.below(most)
        } else {
            self.rng.below(6)
        };
        for _ in 0..locals {
            let (name, value) = (self.name("v"), if self.rng.chance(0.6) { self.number() } else { self.expr(1) });
            self.line(&format!("let {name} = {value};"));
            self.vars.push(name);
        }
        if self.vars.is_empty() {
            self.line("let v0;");
            self.vars.push("v0".to_owned());
        }
        if self.functions > 0 && self.rng.chance(0.15) {
            let (var, args) = (self.var(), self.args());
            self.line(&format!("if (gas > 0 && gas % 4 === 0) {{ gas -= 3; {var} = f{at}({args}); }}"));
        }
        for _ in 0..3 + self.rng.below(6) {
            self.statement();
        }
        if locals > 6 {
            // Que todas sigan haciendo falta hasta el final.
            let sum = self.vars.iter().map(|v| format!("show({v}, 1)")).collect::<Vec<_>>().join(" + ',' + ");
            self.line(&format!("if (gas % 13 === 0) out({sum});"));
        }
        let value = self.expr(2);
        self.line(&format!("return {value};\n}}"));
        self.functions += 1;
    }

    fn program(rng: &mut Rng) -> String {
        let mut writer = Writer {
            rng,
            code: String::new(),
            vars: Vec::new(),
            fixed: Vec::new(),
            functions: 0,
            next: 0,
            loops: 0,
            depth: 0,
            is_numeric: false,
            can_await: false,
            can_yield: false,
            is_sloppy: false,
            labels: Vec::new(),
        };
        writer.is_sloppy = writer.rng.chance(0.4);
        writer.line("let list = arrays[0], here = objects[0];");
        for at in 0..FUNCTIONS {
            writer.function(at);
        }
        writer.line("let u = 0;");
        (writer.vars, writer.fixed) = (vec!["u".to_owned()], vec!["r".to_owned()]);
        (writer.can_await, writer.can_yield) = (false, false);
        writer.is_numeric = false;
        writer.line("for (let r = 0; r < 90; r++) {\ngas = Math.max(gas, 60);");
        for at in 0..FUNCTIONS {
            let args = writer.args();
            let every = 1 + writer.rng.below(3);
            writer.line(&format!("if (r % {every} === 0) try {{ let v = f{at}({args}); if (v && typeof v.next === 'function') {{ let k = 0; for (const x of v) {{ if (++k > 9) break; if (r < 20) out(x); }} }} else if (v instanceof Promise) v.then((x) => r % 9 || out(x), (x) => r % 9 || out(x)); else out(v); }} catch (e) {{ out(e); }}"));
        }
        writer.line("}");
        let mut code = String::from(if writer.is_sloppy { "" } else { "\"use strict\";\n" });
        code.push_str(PROLOGUE);
        code.push_str(&writer.code);
        code.push_str("setTimeout0(() => { out(seen); for (const all of [arrays, typed, objects]) for (const x of all) out(x); for (const line of log) console.log(line); });\n");
        code
    }
}

/// Cambia cada marca por lo suyo.
fn fill(text: &str, marks: &[(&str, &str)]) -> String {
    marks.iter().fold(text.to_owned(), |text, (mark, value)| text.replace(mark, value))
}

/// Ejecuta un programa y da lo que escribe y los objetos que deja vivos.
fn outcome(source: &str, uses: u32, always_collects: bool) -> String {
    set_native_threshold(uses);
    let settings = Settings { always_collects, ..Settings::default() };
    record(settings, |ctx: &mut Context, recorder| {
        let later = ctx.new_function("setTimeout0", 1, |ctx, _, args| {
            comun::later(ctx, &args[0]);
            Ok(faro_js::Value::Undefined)
        });
        ctx.global().set(ctx, "setTimeout0", later).expect("se puede");
        if let Err(error) = ctx.run_script(&Script { source, name: "programa", first_line: 1 }) {
            recorder.report(ctx, &error);
        }
        ctx.run_jobs();
        ctx.collect_garbage();
        recorder.write(&format!("vivos: {}", ctx.live_objects()));
    })
}

fn number(variable: &str, default: u64) -> u64 {
    std::env::var(variable).ok().and_then(|text| text.parse().ok()).unwrap_or(default)
}

fn first_difference(a: &str, b: &str) -> String {
    let at = a.lines().zip(b.lines()).take_while(|(a, b)| a == b).count();
    let line = |text: &str| text.lines().nth(at).unwrap_or("(nada)").to_owned();
    format!("línea {}\n  intérprete: {}\n  traducido:  {}", at + 1, line(a), line(b))
}

fn check(rng: &mut Rng) {
    let mut rng = Rng::new(rng.u64() ^ number("SAL", 0));
    let source = Writer::program(&mut rng);
    if std::env::var_os("VER").is_some() {
        println!("{source}");
    }
    // En unos cuantos, además, se recolecta a todas horas.
    let always_collects = rng.chance(0.15);
    let kept = std::env::var_os("GUARDAR").map(|folder| Path::new(&folder).join(format!("{:016x}", rng.u64())));
    let keep = |extension: &str, text: &str| {
        if let Some(name) = &kept {
            std::fs::write(name.with_extension(extension), text).expect("se puede escribir");
        }
    };
    keep("js", &source);
    // Con pocos usos se pasa de uno a otro en sitios distintos cada vez.
    let few = *rng.pick(&[1, 2, 3, 3, 5, 17]);
    let expected = outcome(&source, u32::MAX, always_collects);
    keep("txt", &expected);
    assert!(!expected.starts_with("sin capturar: SyntaxError"), "el generador se ha equivocado: {expected}");
    for uses in [0, few, 60] {
        let actual = outcome(&source, uses, always_collects);
        assert!(actual == expected, "con {uses} usos, {}", first_difference(&expected, &actual));
    }
}

/// Con `ARCHIVO=ruta` se ejecuta un programa que ya existe: recolectar a todas horas no puede cambiar lo que escribe.
#[test]
fn recolectar_no_cambia_lo_que_dice_un_programa() {
    let source = match std::env::var_os("ARCHIVO") {
        Some(path) => std::fs::read_to_string(path).expect("se puede leer"),
        None => Writer::program(&mut Rng::new(number("SAL", 7))),
    };
    let run = move || {
        let [quiet, busy] = [false, true].map(|collects| outcome(&source, u32::MAX, collects));
        if let Some(path) = std::env::var_os("RESULTADO") {
            std::fs::write(path, &quiet).expect("se puede escribir");
        }
        assert!(quiet == busy, "recolectando cambia: {}", first_difference(&quiet, &busy));
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(run).expect("cabe otro hilo").join().expect("da lo mismo");
}

#[test]
fn el_codigo_maquina_dice_lo_mismo_que_el_interprete() {
    let count = number("PROGRAMAS", 100);
    let run = move || faro_base::rng::check("programas al azar", count, check);
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(run)
        .expect("cabe otro hilo")
        .join()
        .expect("ningún programa da otra cosa");
}
