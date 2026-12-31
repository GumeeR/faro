//! La opacidad de una imagen con pérdidas, que va aparte y sin perder nada (trozo `ALPH`).

use faro_base::Image;

use super::lossless;
use crate::{Error, Result};

/// Pone en la imagen la opacidad que hay en `data`, para las primeras `rows` filas.
pub(super) fn apply(data: &[u8], image: &mut Image, rows: usize) -> Result<()> {
    let (&head, body) = data.split_first().ok_or(Error::Truncated)?;
    let (width, height) = (image.width() as usize, image.height() as usize);
    let mut values = match head & 3 {
        0 => body.get(..width * height).ok_or(Error::Truncated)?.to_vec(),
        1 => lossless::decode_alpha(body, image.width(), image.height())?,
        _ => return Err(Error::Invalid("compresión de la opacidad de WebP")),
    };
    undo_filter(head >> 2 & 3, &mut values, width);
    let pixels = image.data_mut().as_chunks_mut::<4>().0;
    for (pixel, &alpha) in pixels.iter_mut().zip(&values).take(rows * width) {
        pixel[3] = alpha;
    }
    Ok(())
}

/// Deshace la predicción de cada valor con sus vecinos.
fn undo_filter(kind: u8, values: &mut [u8], width: usize) {
    if kind == 0 {
        return;
    }
    for y in 0..values.len() / width {
        let (above, row) = values.split_at_mut(y * width);
        let above = above.get(above.len().wrapping_sub(width)..).unwrap_or(&[]);
        for x in 0..width {
            let prediction = match (x, y, kind) {
                (0, 0, _) => 0,
                (_, 0, _) => row[x - 1],
                (0, _, _) | (_, _, 2) => above[x],
                (_, _, 1) => row[x - 1],
                _ => {
                    let gradient = i16::from(row[x - 1]) + i16::from(above[x]) - i16::from(above[x - 1]);
                    gradient.clamp(0, 255) as u8
                }
            };
            row[x] = row[x].wrapping_add(prediction);
        }
    }
}
