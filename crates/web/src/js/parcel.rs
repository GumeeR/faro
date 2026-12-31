//! Lo que pasa de un documento a otro, o de un hilo a otro: una copia que no es de ningún montón.
//!
//! La parte de JavaScript (`prelude/clone.js`) convierte un valor en una lista seguida de valores sencillos, y al otro lado hace lo contrario. Aquí
//! solo se saca esa lista del montón y se vuelve a meter en otro.

use faro_js::{Context, JsResult, JsString, Object, Reservation, Value};

use super::exception;

/// Uno de los valores sencillos.
#[derive(Clone, Debug, PartialEq)]
enum Atom {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    /// Un texto en el que todas las unidades caben en un octeto. También los octetos de un búfer.
    Narrow(Box<[u8]>),
    Wide(Box<[u16]>),
}

/// Un valor copiado, que se puede mandar a cualquier parte.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Parcel(Vec<Atom>);

impl Parcel {
    /// Saca una lista de valores sencillos de su montón.
    pub fn pack(ctx: &mut Context, list: &Value) -> JsResult<Parcel> {
        let Some(list) = list.as_object() else { return Ok(Parcel::default()) };
        let length = list.get(ctx, "length")?.to_uint32(ctx)?;
        let mut atoms = Vec::new();
        for index in 0..length {
            atoms.push(match list.get(ctx, index)? {
                Value::Undefined => Atom::Undefined,
                Value::Null => Atom::Null,
                Value::Bool(value) => Atom::Bool(value),
                value => match value.as_number() {
                    Some(number) => Atom::Number(number),
                    None => {
                        let text = value.to_js_string(ctx)?;
                        let units = text.view().units();
                        if units.clone().all(|unit| unit < 256) {
                            Atom::Narrow(units.map(|unit| unit as u8).collect())
                        } else {
                            Atom::Wide(units.collect())
                        }
                    }
                },
            });
        }
        Ok(Parcel(atoms))
    }

    /// Lo que ocupa.
    pub fn size(&self) -> usize {
        let inside = |atom: &Atom| match atom {
            Atom::Narrow(bytes) => bytes.len(),
            Atom::Wide(units) => units.len() * 2,
            _ => 0,
        };
        self.0.len() * size_of::<Atom>() + self.0.iter().map(inside).sum::<usize>()
    }

    /// Escrito como octetos, para guardarlo.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.size());
        let sized = |out: &mut Vec<u8>, kind: u8, len: usize| {
            out.push(kind);
            out.extend_from_slice(&(len as u32).to_le_bytes());
        };
        for atom in &self.0 {
            match atom {
                Atom::Undefined => out.push(0),
                Atom::Null => out.push(1),
                Atom::Bool(false) => out.push(2),
                Atom::Bool(true) => out.push(3),
                // Los números pequeños son casi todos.
                Atom::Number(value)
                    if (0.0..256.0).contains(value) && value.fract() == 0.0 && value.is_sign_positive() =>
                {
                    out.extend([4, *value as u8]);
                }
                Atom::Number(value) => {
                    out.push(5);
                    out.extend_from_slice(&value.to_le_bytes());
                }
                Atom::Narrow(bytes) if bytes.len() < 256 => {
                    out.extend([6, bytes.len() as u8]);
                    out.extend_from_slice(bytes);
                }
                Atom::Narrow(bytes) => {
                    sized(&mut out, 7, bytes.len());
                    out.extend_from_slice(bytes);
                }
                Atom::Wide(units) => {
                    sized(&mut out, 8, units.len());
                    out.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
                }
            }
        }
        out
    }

    /// Lo contrario. Nada si no son octetos de una copia.
    pub fn from_bytes(mut bytes: &[u8]) -> Option<Parcel> {
        fn take<'a>(bytes: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
            let (head, rest) = bytes.split_at_checked(len)?;
            *bytes = rest;
            Some(head)
        }
        let long = |bytes: &mut &[u8]| Some(u32::from_le_bytes(take(bytes, 4)?.try_into().ok()?) as usize);
        let mut atoms = Vec::new();
        while let Some(kind) = take(&mut bytes, 1) {
            atoms.push(match kind[0] {
                0 => Atom::Undefined,
                1 => Atom::Null,
                2 => Atom::Bool(false),
                3 => Atom::Bool(true),
                4 => Atom::Number(take(&mut bytes, 1)?[0].into()),
                5 => Atom::Number(f64::from_le_bytes(take(&mut bytes, 8)?.try_into().ok()?)),
                6 => {
                    let len = take(&mut bytes, 1)?[0].into();
                    Atom::Narrow(take(&mut bytes, len)?.into())
                }
                7 => {
                    let len = long(&mut bytes)?;
                    Atom::Narrow(take(&mut bytes, len)?.into())
                }
                8 => {
                    let len = long(&mut bytes)?.checked_mul(2)?;
                    let units = take(&mut bytes, len)?.as_chunks::<2>().0.iter();
                    Atom::Wide(units.map(|unit| u16::from_le_bytes(*unit)).collect())
                }
                _ => return None,
            });
        }
        Some(Parcel(atoms))
    }

    /// La lista, en el montón y el mundo de `ctx`.
    pub fn unpack(self, ctx: &mut Context) -> Object {
        let values = self.0.into_iter().map(|atom| match atom {
            Atom::Undefined => Value::Undefined,
            Atom::Null => Value::Null,
            Atom::Bool(value) => value.into(),
            Atom::Number(value) => value.into(),
            Atom::Narrow(bytes) => JsString::from_latin1(&bytes).into(),
            Atom::Wide(units) => JsString::from_utf16(&units).into(),
        });
        let values = values.collect();
        ctx.new_array(values)
    }
}

/// Una copia que espera en este mismo hilo. Cuenta como memoria de la página: si no, mandar mensajes sin parar la llenaría toda.
pub(super) struct Waiting {
    parcel: Parcel,
    _hold: Reservation,
}

impl Waiting {
    pub fn pack(ctx: &mut Context, list: &Value) -> JsResult<Waiting> {
        let parcel = Parcel::pack(ctx, list)?;
        Waiting::new(ctx, parcel)
    }

    pub fn new(ctx: &mut Context, parcel: Parcel) -> JsResult<Waiting> {
        match ctx.reserve_memory(parcel.size()) {
            Some(hold) => Ok(Waiting { parcel, _hold: hold }),
            None => Err(exception(ctx, "DataCloneError", "Data cannot be cloned, out of memory.")),
        }
    }

    pub fn unpack(self, ctx: &mut Context) -> Object {
        self.parcel.unpack(ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn de_ida_y_vuelta_por_octetos() {
        let text = |len: usize| Atom::Narrow(vec![200; len].into());
        let atoms = vec![
            Atom::Undefined,
            Atom::Null,
            Atom::Bool(true),
            Atom::Bool(false),
            Atom::Number(-0.0),
            Atom::Number(255.0),
            Atom::Number(256.0),
            Atom::Number(1.5),
            text(0),
            text(255),
            text(256),
            Atom::Wide([0xD800, 65].into()),
        ];
        let parcel = Parcel(atoms);
        let bytes = parcel.to_bytes();
        let back = Parcel::from_bytes(&bytes).expect("se entiende");
        assert_eq!(parcel, back);
        assert!(matches!(back.0[4], Atom::Number(zero) if zero.is_sign_negative()));
        // Cortado por cualquier parte no hace nada raro.
        for end in 0..bytes.len() {
            let _ = Parcel::from_bytes(&bytes[..end]);
        }
        assert_eq!(Parcel::from_bytes(&[9]), None);
        assert_eq!(Parcel::from_bytes(&[8, 255, 255, 255, 255]), None);
    }
}
