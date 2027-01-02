//! Las instrucciones.
//!
//! Miden 8 bytes, así que caben tres registros, o un registro y un número de 32 bits.

/// Número de registro.
pub(crate) type Reg = u16;

/// Registro que significa «ninguno».
pub(crate) const NO_REG: Reg = Reg::MAX;

/// Distancia de un salto corto desde la instrucción que sigue al salto, con signo: 24 bits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Near([u8; 3]);

impl Near {
    pub(crate) const LIMIT: i32 = 1 << 23;
    /// Destino sin rellenar.
    pub(crate) const ZERO: Near = Near([0; 3]);

    pub(crate) fn new(distance: i32) -> Near {
        let [a, b, c, _] = distance.to_le_bytes();
        Near([a, b, c])
    }

    #[inline(always)]
    pub(crate) fn get(self) -> i32 {
        let [a, b, c] = self.0;
        i32::from_le_bytes([0, a, b, c]) >> 8
    }
}

impl std::fmt::Debug for Near {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:+}", self.get())
    }
}

/// Instrucción. Los campos sin explicar son registros: `dst` es donde queda el resultado.
///
/// Lo que hace cada una está en comentarios corrientes: con `///`, rustfmt escribe cada campo en una línea y la lista no se puede leer.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Op {
    // ------------------------------------------------------------------ valores
    Move { dst: Reg, src: Reg },
    LoadInt { dst: Reg, value: i32 },
    LoadConst { dst: Reg, index: u32 },
    LoadUndefined { dst: Reg },
    LoadNull { dst: Reg },
    LoadBool { dst: Reg, value: bool },
    // Marca una variable como sin inicializar.
    LoadEmpty { dst: Reg },
    // Pone `undefined` en `count` registros. Una función solo lo hace con sus variables: los temporales siempre se
    // escriben antes de leerlos.
    Clear { first: Reg, count: u16 },
    // La función que se está ejecutando.
    LoadCallee { dst: Reg },
    LoadNewTarget { dst: Reg },
    // El objeto donde está definido el método que se está ejecutando, del que parte `super`.
    LoadHome { dst: Reg },
    LoadGlobalThis { dst: Reg },
    // En una función no estricta, `this` es siempre un objeto. Actúa sobre el registro 0.
    CoerceThis,

    // ------------------------------------------------------------------ variables
    // Lanza un `ReferenceError` si la variable (nombre: constante `name`) está sin inicializar.
    CheckInit { src: Reg, name: u32 },
    // Igual, para el `this` de un constructor derivado.
    CheckThis { src: Reg },
    // Entra en el ámbito `scope`, con sus huecos en su valor inicial.
    PushEnv { scope: u32 },
    // Entra en un `with`.
    PushWith { src: Reg, scope: u32 },
    // Sale de ámbitos hasta que el actual sea el de profundidad `depth`.
    PopEnv { depth: u32 },
    // Cambia el ámbito actual por una copia.
    CopyEnv,
    GetEnv { dst: Reg, depth: u16, slot: u16 },
    // Escribe; si la variable está sin inicializar, lanza un `ReferenceError`.
    SetEnv { src: Reg, depth: u16, slot: u16 },
    // Escribe el primer valor.
    InitEnv { src: Reg, depth: u16, slot: u16 },
    // Variable importada de otro módulo.
    GetImport { dst: Reg, depth: u16, index: u16 },
    // Variable global: `let` y `const` de cualquier guion, o propiedad del objeto global.
    GetGlobal { dst: Reg, cache: u32 },
    TypeofGlobal { dst: Reg, cache: u32 },
    SetGlobal { src: Reg, cache: u32 },
    // Primer valor de un `let`, `const` o `class` global.
    InitGlobal { src: Reg, cache: u32 },
    // Comprueba y crea las variables de un guion: `declarations[index]`.
    Declare { index: u32 },
    // Variable que solo se puede buscar por su nombre, porque hay un `with` o un `eval` por medio.
    GetName { dst: Reg, name: u32 },
    TypeofName { dst: Reg, name: u32 },
    // Deja en `dst` la función y en `dst + 1` el `this` con el que hay que llamarla.
    GetNameThis { dst: Reg, name: u32 },
    // Dónde está la variable antes de evaluar lo que se le va a asignar: el objeto del `with`, o `undefined`.
    ResolveName { dst: Reg, name: u32 },
    // Lee la variable que encontró `ResolveName`: `base` es lo que dio y el valor queda en `base + 1`.
    LoadName { base: Reg, name: u32 },
    // Igual, para escribirla: el valor está en `base + 1`.
    SetName { base: Reg, name: u32 },
    DeleteName { dst: Reg, name: u32 },
    // Escribe en la variable `var` que ha creado una función declarada en un bloque (anexo B), sin mirar los ámbitos que
    // hay por medio.
    SetVar { src: Reg, name: u32 },

    // ------------------------------------------------------------------ operadores
    Add { dst: Reg, a: Reg, b: Reg },
    Sub { dst: Reg, a: Reg, b: Reg },
    Mul { dst: Reg, a: Reg, b: Reg },
    Div { dst: Reg, a: Reg, b: Reg },
    Rem { dst: Reg, a: Reg, b: Reg },
    Exp { dst: Reg, a: Reg, b: Reg },
    BitAnd { dst: Reg, a: Reg, b: Reg },
    BitOr { dst: Reg, a: Reg, b: Reg },
    BitXor { dst: Reg, a: Reg, b: Reg },
    Shl { dst: Reg, a: Reg, b: Reg },
    Shr { dst: Reg, a: Reg, b: Reg },
    UShr { dst: Reg, a: Reg, b: Reg },
    // `a + value`, con el `+` de JavaScript: si `a` es un texto, concatena.
    AddInt { dst: Reg, a: Reg, value: i16 },
    SubInt { dst: Reg, a: Reg, value: i16 },
    BitAndInt { dst: Reg, a: Reg, value: i16 },
    BitOrInt { dst: Reg, a: Reg, value: i16 },
    ShlInt { dst: Reg, a: Reg, value: i16 },
    ShrInt { dst: Reg, a: Reg, value: i16 },
    UShrInt { dst: Reg, a: Reg, value: i16 },
    Inc { dst: Reg, src: Reg },
    Dec { dst: Reg, src: Reg },
    // `i++` sobre una variable, cuando nadie mira el resultado: es como acaba casi cualquier bucle.
    Bump { reg: Reg, by: i16 },
    ToNumeric { dst: Reg, src: Reg },
    ToNumber { dst: Reg, src: Reg },
    Neg { dst: Reg, src: Reg },
    BitNot { dst: Reg, src: Reg },
    Not { dst: Reg, src: Reg },
    Typeof { dst: Reg, src: Reg },
    Eq { dst: Reg, a: Reg, b: Reg },
    Ne { dst: Reg, a: Reg, b: Reg },
    StrictEq { dst: Reg, a: Reg, b: Reg },
    StrictNe { dst: Reg, a: Reg, b: Reg },
    Lt { dst: Reg, a: Reg, b: Reg },
    Le { dst: Reg, a: Reg, b: Reg },
    Gt { dst: Reg, a: Reg, b: Reg },
    Ge { dst: Reg, a: Reg, b: Reg },
    In { dst: Reg, a: Reg, b: Reg },
    InstanceOf { dst: Reg, a: Reg, b: Reg },

    // ------------------------------------------------------------------ saltos
    // Salta a la instrucción `to`.
    Jump { to: u32 },
    JumpIf { src: Reg, to: u32 },
    JumpIfNot { src: Reg, to: u32 },
    JumpNullish { src: Reg, to: u32 },
    JumpNotNullish { src: Reg, to: u32 },
    JumpUndefined { src: Reg, to: u32 },
    JumpNotUndefined { src: Reg, to: u32 },
    // Salta si la comparación da `true`.
    JumpLt { a: Reg, b: Reg, to: Near },
    JumpLe { a: Reg, b: Reg, to: Near },
    JumpGt { a: Reg, b: Reg, to: Near },
    JumpGe { a: Reg, b: Reg, to: Near },
    JumpEq { a: Reg, b: Reg, to: Near },
    JumpStrictEq { a: Reg, b: Reg, to: Near },
    // Salta si da `false`. No es lo mismo que la comparación contraria: con `NaN` las dos son falsas.
    JumpNotLt { a: Reg, b: Reg, to: Near },
    JumpNotLe { a: Reg, b: Reg, to: Near },
    JumpNotGt { a: Reg, b: Reg, to: Near },
    JumpNotGe { a: Reg, b: Reg, to: Near },
    JumpNotEq { a: Reg, b: Reg, to: Near },
    JumpNotStrictEq { a: Reg, b: Reg, to: Near },
    JumpLtInt { a: Reg, value: i16, to: Near },
    JumpNotLtInt { a: Reg, value: i16, to: Near },
    JumpGtInt { a: Reg, value: i16, to: Near },
    JumpNotGtInt { a: Reg, value: i16, to: Near },
    JumpStrictEqInt { a: Reg, value: i16, to: Near },
    JumpNotStrictEqInt { a: Reg, value: i16, to: Near },

    // ------------------------------------------------------------------ propiedades
    GetProp { dst: Reg, object: Reg, cache: u16 },
    // `.length`: la de los arrays y los textos no pasa por la caché.
    GetLength { dst: Reg, object: Reg, cache: u16 },
    SetProp { object: Reg, src: Reg, cache: u16 },
    GetElem { dst: Reg, object: Reg, key: Reg },
    SetElem { object: Reg, key: Reg, src: Reg },
    DeleteElem { dst: Reg, object: Reg, key: Reg },
    // `super[clave]`: en `base` está el objeto del método, en `base + 1` `this` y en `base + 2` la clave.
    GetSuper { dst: Reg, base: Reg },
    SetSuper { base: Reg, src: Reg },
    ToPropertyKey { dst: Reg, src: Reg },
    // Lanza un `TypeError` si se va a leer o escribir una propiedad de `undefined` o `null`. Hace falta cuando la clave se
    // convierte antes de llegar al acceso.
    CheckObject { src: Reg, key: Reg },
    // Nombre privado nuevo, con el texto de la constante `name`.
    NewPrivateName { dst: Reg, name: u32 },
    GetPrivate { dst: Reg, object: Reg, name: Reg },
    SetPrivate { object: Reg, name: Reg, src: Reg },
    HasPrivate { dst: Reg, object: Reg, name: Reg },
    // Añade un campo privado a un objeto que no lo tiene.
    AddPrivate { object: Reg, name: Reg, src: Reg },
    // Añade un método o un acceso privado.
    AddPrivateMethod { kind: MethodKind, object: Reg, name: Reg, func: Reg },

    // ------------------------------------------------------------------ literales
    NewObject { dst: Reg },
    // Objeto con las claves de `literals[literal]` y los valores de los registros que empiezan en `first`.
    NewLiteral { dst: Reg, first: Reg, literal: u16 },
    // Crea una propiedad corriente sin mirar el prototipo.
    InitProp { object: Reg, src: Reg, cache: u16 },
    InitElem { object: Reg, key: Reg, src: Reg },
    // Método, `get` o `set` de un objeto o una clase.
    InitMethod { kind: MethodKind, object: Reg, key: Reg, func: Reg },
    // `{__proto__: valor}`
    SetProto { object: Reg, src: Reg },
    // `{...origen}`
    CopyProps { object: Reg, src: Reg },
    // `{a, ...resto}`: el origen está en `base` y las `count` claves que no se copian, detrás.
    RestProps { dst: Reg, base: Reg, count: u16 },
    NewArray { dst: Reg, first: Reg, count: u16 },
    Append { array: Reg, first: Reg, count: u16 },
    AppendHole { array: Reg },
    // `...src`. En `f(a, ...src)` el error de no poder recorrerlo es otro, y lo dice `is_last_argument`.
    AppendSpread { array: Reg, src: Reg, is_last_argument: bool },
    // Une textos ya convertidos.
    Concat { dst: Reg, first: Reg, count: u16 },
    ToText { dst: Reg, src: Reg },
    // El primer argumento de una plantilla etiquetada: siempre el mismo objeto para el mismo sitio del programa.
    TemplateObject { dst: Reg, index: u32 },
    Regex { dst: Reg, index: u32 },

    // ------------------------------------------------------------------ funciones y clases
    MakeFunction { dst: Reg, index: u32 },
    // Dice en qué objeto está definido un método.
    SetHome { func: Reg, home: Reg },
    SetFunctionName { kind: MethodKind, func: Reg, key: Reg },
    // Crea el constructor en `dst` y el prototipo en `dst + 1`. `parent` es `NO_REG` si no hay `extends`.
    NewClass { dst: Reg, parent: Reg, index: u16 },
    // Función que crea los campos de cada instancia.
    SetFields { class: Reg, func: Reg },
    // La función que crea los campos de las instancias de `class`, o `undefined`.
    GetFields { dst: Reg, class: Reg },
    // Función en `func`, `this` en `func + 1` y detrás `argc` argumentos.
    Call { dst: Reg, func: Reg, argc: u16 },
    // Igual, con `this` indefinido: es la llamada más corriente y así no hace falta otra instrucción para ponerlo.
    CallPlain { dst: Reg, func: Reg, argc: u16 },
    // Igual, con los argumentos en un array en `func + 2`.
    CallArray { dst: Reg, func: Reg },
    // Igual, con `argc` argumentos y detrás de ellos lo que ha dejado `SpreadLast`, o un booleano si hay que pasar los de esta función, que no se han llegado a
    // juntar: todos, o con `true` los de `...resto`.
    CallSpread { dst: Reg, func: Reg, argc: u16 },
    // `f.apply(x, list)`, con `apply` en `func`, `f` en `func + 1` y `x` en `func + 2`. En `list` está la variable de `arguments` o de `...resto`. Si no se ha
    // llegado a crear, `f` recibe los argumentos de esta función tal como llegaron.
    CallForward { dst: Reg, func: Reg, list: Reg },
    New { dst: Reg, func: Reg, argc: u16 },
    NewArrayArgs { dst: Reg, func: Reg },
    // El constructor del que hereda la clase `class`.
    GetSuperConstructor { dst: Reg, class: Reg },
    // Como `New`, con `new.target` en `func + 1`.
    SuperCall { dst: Reg, func: Reg, argc: u16 },
    SuperCallArray { dst: Reg, func: Reg },
    // `super(...args)` con los argumentos tal como llegaron: el constructor que tiene una clase si no escribe ninguno.
    SuperCallForward { dst: Reg, func: Reg },
    // Da valor al `this` de un constructor derivado. `this` es un registro, o un ámbito si `depth` no es `NO_REG`.
    BindThis { src: Reg, this: Reg, depth: u16 },
    // Lo que devuelve un constructor derivado: salta si `src` es un objeto y lanza un `TypeError` si no es ni eso ni
    // `undefined`.
    CheckReturn { src: Reg, to: Near },
    // Llamada a algo llamado `eval`: si es el de siempre, el código ve las variables que hay aquí.
    CallEval { dst: Reg, func: Reg, argc: u16 },
    // Igual, con los argumentos en un array en `func + 2`.
    CallEvalArray { dst: Reg, func: Reg },
    Return { src: Reg },
    ReturnUndefined,
    MakeArguments { dst: Reg },
    MakeRest { dst: Reg },
    // Prepara el último argumento de una llamada, que es `...src`: deja un array del que basta con copiar los elementos.
    SpreadLast { dst: Reg, src: Reg },

    // ------------------------------------------------------------------ errores
    Throw { src: Reg },
    // Lanza `errors[index]`.
    ThrowError { index: u32 },
    // Lanza un `TypeError` si no se puede desestructurar. `name` es la constante con el nombre de la primera propiedad.
    CheckDestructure { src: Reg, name: u32 },

    // ------------------------------------------------------------------ iteración
    // Deja el iterador en `dst`, su método `next` en `dst + 1` y la posición en `dst + 2`. Con `is_loop`, un array corriente
    // se recorre sin crear el iterador: `dst` es el array y `dst + 1` queda vacío. `is_part` dice que la expresión a la que se
    // culpa no es lo que se recorre, sino el objeto del que ha salido.
    GetIterator { dst: Reg, src: Reg, is_loop: bool, is_part: bool },
    GetAsyncIterator { dst: Reg, src: Reg },
    // Avanza un iterador. Si es de los predefinidos, deja el valor en `dst` y se salta las dos instrucciones siguientes; si
    // no quedan elementos, salta a `to`. Si no lo es, prepara los registros de la instrucción siguiente, que es una llamada
    // a `next`. Detrás va un `IterResult`.
    IterNext { dst: Reg, iter: Reg, to: Near },
    // Mira lo que ha devuelto `next`: salta a `to` si ha terminado.
    IterResult { dst: Reg, result: Reg, to: Near },
    // Igual, pero sin leer el valor: para los huecos de `[, a] = lista`.
    IterSkip { result: Reg, to: Near },
    // Llama a `return` porque se deja de iterar.
    IterClose { iter: Reg },
    // Igual, pero como ya hay una excepción en marcha no importa lo que pase.
    IterCloseSilent { iter: Reg },
    // Llama a `return` y deja lo que devuelve, o `undefined` si no hay tal método. `silent` descarta los errores.
    IterReturn { dst: Reg, iter: Reg, silent: bool },
    // Lanza un `TypeError` si lo que ha devuelto `return` no es un objeto.
    CheckIterResult { src: Reg },
    // Si en `first` hay un array corriente, reparte sus primeros `count` elementos desde ese registro y salta.
    UnpackArray { first: Reg, count: u16, to: Near },
    ForIn { dst: Reg, src: Reg },
    ForInNext { dst: Reg, iter: Reg, to: Near },

    // ------------------------------------------------------------------ módulos y varios
    ImportMeta { dst: Reg },
    // `import(src)`, con las opciones en `src + 1`.
    ImportCall { dst: Reg, src: Reg },

    // ------------------------------------------------------------------ generadores y funciones asíncronas
    // Crea el generador y lo devuelve a quien ha llamado. El resto se ejecuta al pedir valores.
    StartGenerator,
    // Entrega el valor de `dst`. Si la siguiente petición es `next`, sigue en `to` con lo recibido en `dst`; si es `return`, en la
    // instrucción siguiente; si es `throw`, lanza aquí. Desde `live`, los registros ya no los necesita nadie.
    Yield { dst: Reg, live: Reg, to: Near },
    // Un paso de `yield*`. En `base`: iterador, `next`, valor recibido y forma de recibirlo (0 `next`, 1 `throw`, 2
    // `return`). Deja en `base + 4` lo que devuelve el iterador, o salta a `to` si era `return` y no hay tal método.
    Delegate { base: Reg, to: Near },
    // Mira ese resultado: si ha terminado, deja el valor en `base + 2` y salta a `to`.
    DelegateDone { base: Reg, to: Near },
    // Entrega `base + 4` (el resultado tal cual, o su valor si el generador es asíncrono) y deja en `base + 2` y `base + 3`
    // lo que se reciba.
    DelegateYield { base: Reg },
    // Espera a la promesa de `src` y deja en `dst` su valor. Desde `live`, los registros ya no los necesita nadie.
    Await { dst: Reg, src: Reg, live: Reg },
}

const _: () = assert!(size_of::<Op>() == 8);

/// Qué clase de método se define.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MethodKind {
    /// Método de un objeto literal: aparece al enumerar.
    ObjectMethod,
    ObjectGetter,
    ObjectSetter,
    /// Método de una clase: no aparece al enumerar.
    ClassMethod,
    ClassGetter,
    ClassSetter,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_saltos_cortos_conservan_el_signo() {
        for distance in [0, 1, -1, 127, -128, 40_000, -40_000, Near::LIMIT - 1, -Near::LIMIT] {
            assert_eq!(Near::new(distance).get(), distance);
        }
    }
}
