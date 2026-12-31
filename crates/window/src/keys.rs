//! Teclas físicas de macOS y su nombre en la web.

/// Nombre de `KeyboardEvent.code` y, para las que no escriben, el de `KeyboardEvent.key`.
///
/// Los números son los `kVK_*` de Carbon, que no dependen de la distribución: 0 es la tecla que está a la derecha del
/// bloqueo de mayúsculas, escriba `a` o `q`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn from_key_code(code: u16) -> (&'static str, Option<&'static str>) {
    let named = |code, key| (code, Some(key));
    match code {
        0 => ("KeyA", None),
        1 => ("KeyS", None),
        2 => ("KeyD", None),
        3 => ("KeyF", None),
        4 => ("KeyH", None),
        5 => ("KeyG", None),
        6 => ("KeyZ", None),
        7 => ("KeyX", None),
        8 => ("KeyC", None),
        9 => ("KeyV", None),
        10 => ("IntlBackslash", None),
        11 => ("KeyB", None),
        12 => ("KeyQ", None),
        13 => ("KeyW", None),
        14 => ("KeyE", None),
        15 => ("KeyR", None),
        16 => ("KeyY", None),
        17 => ("KeyT", None),
        18 => ("Digit1", None),
        19 => ("Digit2", None),
        20 => ("Digit3", None),
        21 => ("Digit4", None),
        22 => ("Digit6", None),
        23 => ("Digit5", None),
        24 => ("Equal", None),
        25 => ("Digit9", None),
        26 => ("Digit7", None),
        27 => ("Minus", None),
        28 => ("Digit8", None),
        29 => ("Digit0", None),
        30 => ("BracketRight", None),
        31 => ("KeyO", None),
        32 => ("KeyU", None),
        33 => ("BracketLeft", None),
        34 => ("KeyI", None),
        35 => ("KeyP", None),
        36 => named("Enter", "Enter"),
        37 => ("KeyL", None),
        38 => ("KeyJ", None),
        39 => ("Quote", None),
        40 => ("KeyK", None),
        41 => ("Semicolon", None),
        42 => ("Backslash", None),
        43 => ("Comma", None),
        44 => ("Slash", None),
        45 => ("KeyN", None),
        46 => ("KeyM", None),
        47 => ("Period", None),
        48 => named("Tab", "Tab"),
        49 => ("Space", None),
        50 => ("Backquote", None),
        51 => named("Backspace", "Backspace"),
        53 => named("Escape", "Escape"),
        54 => named("MetaRight", "Meta"),
        55 => named("MetaLeft", "Meta"),
        56 => named("ShiftLeft", "Shift"),
        57 => named("CapsLock", "CapsLock"),
        58 => named("AltLeft", "Alt"),
        59 => named("ControlLeft", "Control"),
        60 => named("ShiftRight", "Shift"),
        61 => named("AltRight", "Alt"),
        62 => named("ControlRight", "Control"),
        63 => named("Fn", "Fn"),
        65 => ("NumpadDecimal", None),
        67 => ("NumpadMultiply", None),
        69 => ("NumpadAdd", None),
        71 => named("NumLock", "Clear"),
        75 => ("NumpadDivide", None),
        76 => named("NumpadEnter", "Enter"),
        78 => ("NumpadSubtract", None),
        81 => ("NumpadEqual", None),
        82 => ("Numpad0", None),
        83 => ("Numpad1", None),
        84 => ("Numpad2", None),
        85 => ("Numpad3", None),
        86 => ("Numpad4", None),
        87 => ("Numpad5", None),
        88 => ("Numpad6", None),
        89 => ("Numpad7", None),
        91 => ("Numpad8", None),
        92 => ("Numpad9", None),
        96 => named("F5", "F5"),
        97 => named("F6", "F6"),
        98 => named("F7", "F7"),
        99 => named("F3", "F3"),
        100 => named("F8", "F8"),
        101 => named("F9", "F9"),
        103 => named("F11", "F11"),
        109 => named("F10", "F10"),
        111 => named("F12", "F12"),
        114 => named("Insert", "Insert"),
        115 => named("Home", "Home"),
        116 => named("PageUp", "PageUp"),
        117 => named("Delete", "Delete"),
        118 => named("F4", "F4"),
        119 => named("End", "End"),
        120 => named("F2", "F2"),
        121 => named("PageDown", "PageDown"),
        122 => named("F1", "F1"),
        123 => named("ArrowLeft", "ArrowLeft"),
        124 => named("ArrowRight", "ArrowRight"),
        125 => named("ArrowDown", "ArrowDown"),
        126 => named("ArrowUp", "ArrowUp"),
        _ => ("", None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn ningun_codigo_se_repite() {
        let mut seen = HashMap::new();
        for code in 0..=u16::MAX {
            let (name, _) = from_key_code(code);
            if !name.is_empty() {
                assert_eq!(seen.insert(name, code), None, "«{name}» aparece dos veces");
            }
        }
        for letter in 'A'..='Z' {
            assert!(seen.contains_key(format!("Key{letter}").as_str()), "falta la {letter}");
        }
        for digit in 0..=9 {
            assert!(seen.contains_key(format!("Digit{digit}").as_str()), "falta el {digit}");
            assert!(seen.contains_key(format!("Numpad{digit}").as_str()), "falta el {digit} del teclado numérico");
        }
        for f in 1..=12 {
            assert!(seen.contains_key(format!("F{f}").as_str()), "falta F{f}");
        }
    }
}
