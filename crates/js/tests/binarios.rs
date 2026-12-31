//! Los octetos que se cruzan entre el programa y quien lo ejecuta.

use faro_js::{Context, ElementType, Object};

fn eval(ctx: &mut Context, source: &str) -> String {
    match ctx.eval(source) {
        Ok(value) => value.to_std_string(ctx).unwrap(),
        Err(error) => ctx.describe(&error),
    }
}

fn object(ctx: &mut Context, source: &str) -> Object {
    ctx.eval(source).unwrap().as_object().cloned().unwrap()
}

#[test]
fn los_octetos_de_un_vec_no_se_copian() {
    let mut ctx = Context::new();
    let bytes = vec![7; 4096];
    let address = bytes.as_ptr();
    let pixels = ctx.new_uint8_clamped_array(bytes);
    assert_eq!(pixels.byte_view().unwrap().bytes().as_ptr(), address);

    ctx.global().set(&mut ctx, "pixels", pixels.clone()).unwrap();
    assert_eq!(eval(&mut ctx, "pixels[0] = 300; pixels.constructor.name + pixels.length"), "Uint8ClampedArray4096");
    assert_eq!(pixels.byte_view().unwrap().bytes()[..2], [255, 7]);

    let buffer = pixels.byte_view().unwrap().buffer().clone();
    let bytes = buffer.detach_array_buffer().unwrap();
    assert_eq!((bytes.as_ptr(), bytes.len()), (address, 4096));
    assert_eq!(eval(&mut ctx, "pixels.length + ' ' + pixels.buffer.detached"), "0 true");
    assert!(buffer.detach_array_buffer().is_none());
}

#[test]
fn la_vista_es_la_parte_que_abarca_cada_objeto() {
    let mut ctx = Context::new();
    ctx.eval("var b = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]).buffer").unwrap();
    for (source, bytes, offset) in [
        ("b", &[1, 2, 3, 4, 5, 6, 7, 8][..], 0),
        ("new Uint8Array(b, 2, 3)", &[3, 4, 5], 2),
        ("new Uint16Array(b, 4)", &[5, 6, 7, 8], 4),
        ("new DataView(b, 1, 2)", &[2, 3], 1),
        ("new Uint8Array(b, 8)", &[], 8),
    ] {
        let view = object(&mut ctx, source).byte_view().unwrap();
        assert_eq!((&*view.bytes(), view.byte_offset(), view.len()), (bytes, offset, bytes.len()), "{source}");
        assert!(!view.is_shared() && !view.is_detached() && view.is_empty() == bytes.is_empty());
    }
    for source in
        ["[]", "({ length: 1, 0: 1 })", "Uint8Array", "Uint8Array.prototype", "new Proxy(new Uint8Array(1), {})"]
    {
        assert!(object(&mut ctx, source).byte_view().is_none(), "{source}");
    }
    assert!(object(&mut ctx, "new Uint8Array(new SharedArrayBuffer(2))").byte_view().unwrap().is_shared());
}

#[test]
fn una_vista_guardada_sigue_al_bufer() {
    let mut ctx = Context::new();
    let array = object(&mut ctx, "var b = new ArrayBuffer(4, { maxByteLength: 8 }); var u = new Uint8Array(b); u");
    let fixed = object(&mut ctx, "new Uint8Array(b, 0, 4)").byte_view().unwrap();
    let view = array.byte_view().unwrap();
    for (size, whole, part) in [(8, 8, 4), (3, 3, 0), (0, 0, 0), (4, 4, 4)] {
        eval(&mut ctx, &format!("b.resize({size})"));
        assert_eq!((view.len(), fixed.len()), (whole, part), "{size}");
    }
    view.bytes_mut().fill(9);
    assert_eq!(eval(&mut ctx, "u.join()"), "9,9,9,9");
    eval(&mut ctx, "b.transfer()");
    assert!(view.is_detached() && view.bytes().is_empty() && view.bytes_mut().is_empty());
}

#[test]
fn de_cada_tipo_se_puede_hacer_uno() {
    let mut ctx = Context::new();
    for element in ElementType::ALL {
        let array = ctx.new_typed_array(element, vec![0; 17]);
        assert_eq!(array.element_type(), Some(element));
        ctx.global().set(&mut ctx, "a", array).unwrap();
        let expected = format!("{} {} 17", element.array_name(), 17 / element.size());
        assert_eq!(eval(&mut ctx, "a.constructor.name + ' ' + a.length + ' ' + a.buffer.byteLength"), expected);
    }
}

#[test]
fn los_octetos_cuentan_para_el_tope_de_memoria() {
    let mut ctx = Context::new();
    ctx.set_memory_limit(16 << 20);
    let failed = "RangeError: Array buffer allocation failed";
    for source in [
        "new ArrayBuffer(2 ** 25)",
        "new Float64Array(2 ** 22)",
        "new Uint8Array({ length: 2 ** 25 })",
        "new Float64Array(new Uint8Array(2 ** 22))",
        "new ArrayBuffer(8, { maxByteLength: 2 ** 30 }).resize(2 ** 25)",
        "new ArrayBuffer(8).transfer(2 ** 25)",
    ] {
        assert_eq!(eval(&mut ctx, source), failed, "{source}");
        ctx.collect_garbage();
    }
    // Lo que se suelta se recupera.
    assert_eq!(eval(&mut ctx, "for (var i = 0; i < 200; i++) new Uint8Array(2 ** 20); i"), "200");
    // Una clave por elemento ocuparía mucho más que el array.
    assert_eq!(eval(&mut ctx, "Object.keys(new Uint8Array(2 ** 20))"), "RangeError: Invalid array length");
    assert!(ctx.memory_used() < 40 << 20, "{}", ctx.memory_used());

    // Y acumular los que sí caben acaba con el programa, como acumular cualquier otra cosa.
    for source in [
        "kept.push(new Uint8Array(2 ** 20))",
        "kept.push(new Uint8Array(2 ** 20).slice())",
        "kept.push(new ArrayBuffer(9))",
    ] {
        let mut ctx = Context::new();
        ctx.set_memory_limit(16 << 20);
        let result = eval(&mut ctx, &format!("const kept = []; for (;;) {source}"));
        assert!(result == "RangeError: Array buffer allocation failed" || ctx.was_stopped(), "{source}: {result}");
        assert!(ctx.memory_used() < 40 << 20, "{source}: {}", ctx.memory_used());
    }
}

#[test]
fn ningun_metodo_pide_memoria_sin_medida() {
    for source in [
        "new Uint8Array((function* () { for (;;) yield 1; })())",
        "Uint8Array.from((function* () { for (;;) yield 1; })())",
        "new Uint8Array(big).set(Array.from(big))",
        "[...big, ...big, ...big]",
        "Array.from(big, x => ({ x }))",
        "big.join('separador')",
        "big.toHex() + big.toBase64() + String(big)",
        "Object.entries(big)",
        "JSON.stringify(big)",
        "Object.getOwnPropertyDescriptors(big)",
        "structured = big.map(x => x).filter(x => true).toSorted((a, b) => a - b).with(0, 1)",
        "Math.max.apply(null, big)",
        "[].concat(Object.defineProperty(big, Symbol.isConcatSpreadable, { value: true }), big)",
        "const all = []; for (const pair of big.entries()) all.push(pair)",
    ] {
        let mut ctx = Context::new();
        ctx.set_memory_limit(16 << 20);
        // Puede acabar bien, con un error o parado: lo que no puede es ocupar mucho más que su tope.
        eval(&mut ctx, &format!("var big = new Uint8Array(2 ** 20); {source}"));
        assert!(ctx.memory_used() < 40 << 20, "{source}: {} MB", ctx.memory_used() >> 20);
    }
}
