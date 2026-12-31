//! Trazados con la sintaxis de SVG: `path("M0 0h10")` y el atributo `d`.

use faro_base::{Path, PathCmd, Point};

use super::{Animate, Blend, CssWriter, Magnify, ToCss};

/// Orden de un trazado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathCommand {
    /// `M`: levanta el lápiz.
    MoveTo,
    /// `L`: recta.
    LineTo,
    /// `H`: recta horizontal.
    Horizontal,
    /// `V`: recta vertical.
    Vertical,
    /// `C`: curva cúbica.
    Cubic,
    /// `S`: curva cúbica que sale recta de la anterior.
    SmoothCubic,
    /// `Q`: curva cuadrática.
    Quadratic,
    /// `T`: curva cuadrática que sale recta de la anterior.
    SmoothQuadratic,
    /// `A`: arco de elipse.
    Arc,
    /// `Z`: vuelve al principio.
    Close,
}

impl PathCommand {
    fn from_letter(letter: u8) -> Option<PathCommand> {
        Some(match letter.to_ascii_uppercase() {
            b'M' => PathCommand::MoveTo,
            b'L' => PathCommand::LineTo,
            b'H' => PathCommand::Horizontal,
            b'V' => PathCommand::Vertical,
            b'C' => PathCommand::Cubic,
            b'S' => PathCommand::SmoothCubic,
            b'Q' => PathCommand::Quadratic,
            b'T' => PathCommand::SmoothQuadratic,
            b'A' => PathCommand::Arc,
            b'Z' => PathCommand::Close,
            _ => return None,
        })
    }

    const fn letter(self) -> char {
        match self {
            PathCommand::MoveTo => 'M',
            PathCommand::LineTo => 'L',
            PathCommand::Horizontal => 'H',
            PathCommand::Vertical => 'V',
            PathCommand::Cubic => 'C',
            PathCommand::SmoothCubic => 'S',
            PathCommand::Quadratic => 'Q',
            PathCommand::SmoothQuadratic => 'T',
            PathCommand::Arc => 'A',
            PathCommand::Close => 'Z',
        }
    }

    /// Números que lleva detrás.
    const fn arity(self) -> usize {
        match self {
            PathCommand::MoveTo | PathCommand::LineTo | PathCommand::SmoothQuadratic => 2,
            PathCommand::Horizontal | PathCommand::Vertical => 1,
            PathCommand::Cubic => 6,
            PathCommand::SmoothCubic | PathCommand::Quadratic => 4,
            PathCommand::Arc => 7,
            PathCommand::Close => 0,
        }
    }
}

/// Un tramo: la orden y sus números.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathSegment {
    /// La orden.
    pub command: PathCommand,
    /// Las coordenadas son relativas al punto anterior.
    pub relative: bool,
    args: [f32; 7],
}

impl PathSegment {
    /// Con coordenadas absolutas. Los números que falten valen cero.
    pub(super) fn absolute(command: PathCommand, numbers: &[f32]) -> PathSegment {
        let mut args = [0.0; 7];
        args.iter_mut().zip(numbers).for_each(|(arg, number)| *arg = *number);
        PathSegment { command, relative: false, args }
    }

    /// Los números, en el orden en que se escriben.
    pub fn args(&self) -> &[f32] {
        &self.args[..self.command.arity()]
    }
}

/// Datos de un trazado, como se escribieron.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PathData {
    segments: Vec<PathSegment>,
}

impl PathData {
    /// Lee un trazado. Si tiene un error devuelve lo que hay delante de él y `false`: SVG pinta esa parte, y CSS lo descarta.
    ///
    /// ```
    /// use faro_css::values::{PathData, ToCss};
    ///
    /// let (datos, completo) = PathData::parse("m0 0l10-5z");
    /// assert!(completo);
    /// assert_eq!(datos.to_css_string(), "\"m 0 0 l 10 -5 Z\"");
    /// ```
    pub fn parse(text: &str) -> (PathData, bool) {
        let mut reader = Reader { bytes: text.as_bytes(), at: 0 };
        let mut segments = Vec::new();
        let complete = reader.read(&mut segments).is_some();
        (PathData { segments }, complete)
    }

    pub(super) fn from_segments(segments: Vec<PathSegment>) -> PathData {
        PathData { segments }
    }

    /// Los tramos.
    pub fn segments(&self) -> &[PathSegment] {
        &self.segments
    }

    /// El mismo trazado con todas las coordenadas absolutas.
    #[must_use]
    pub fn to_absolute(&self) -> PathData {
        let (mut at, mut start) = (Point::default(), Point::default());
        let segments = self.segments.iter().map(|segment| {
            let mut out = PathSegment { relative: false, ..*segment };
            if segment.relative {
                match segment.command {
                    PathCommand::Horizontal => out.args[0] += at.x,
                    PathCommand::Vertical => out.args[0] += at.y,
                    // En un arco solo el punto final es una coordenada.
                    PathCommand::Arc => {
                        out.args[5] += at.x;
                        out.args[6] += at.y;
                    }
                    command => {
                        for (i, arg) in out.args[..command.arity()].iter_mut().enumerate() {
                            *arg += if i % 2 == 0 { at.x } else { at.y };
                        }
                    }
                }
            }
            match (out.command, out.args()) {
                (PathCommand::Horizontal, [x]) => at.x = *x,
                (PathCommand::Vertical, [y]) => at.y = *y,
                (PathCommand::Close, _) => at = start,
                (_, [.., x, y]) => at = Point::new(*x, *y),
                _ => {}
            }
            if out.command == PathCommand::MoveTo {
                start = at;
            }
            out
        });
        PathData { segments: segments.collect() }
    }

    /// El trazado que se dibuja.
    pub fn to_path(&self) -> Path {
        self.to_path_with_ends().0
    }

    /// El trazado que se dibuja, y cuántas órdenes suyas hay hasta el final de cada tramo: un arco se dibuja con varias curvas, pero los marcadores
    /// de SVG solo van donde acaba.
    pub fn to_path_with_ends(&self) -> (Path, Vec<usize>) {
        let mut path = Path::new();
        let mut ends = Vec::with_capacity(self.segments.len());
        let mut at = Point::default();
        // Punto de control de la curva anterior, que `S` y `T` reflejan. Cada una solo mira a las de su grado.
        let (mut cubic, mut quadratic) = (None, None);
        for segment in &self.to_absolute().segments {
            let point = |i: usize| Point::new(segment.args[i], segment.args[i + 1]);
            let reflect =
                |control: Option<Point>| control.map_or(at, |c| Point::new(2.0 * at.x - c.x, 2.0 * at.y - c.y));
            let (mut next_cubic, mut next_quadratic) = (None, None);
            match segment.command {
                PathCommand::MoveTo => path.move_to(point(0)),
                PathCommand::LineTo => path.line_to(point(0)),
                PathCommand::Horizontal => path.line_to(Point::new(segment.args[0], at.y)),
                PathCommand::Vertical => path.line_to(Point::new(at.x, segment.args[0])),
                PathCommand::Cubic => {
                    path.cubic_to(point(0), point(2), point(4));
                    next_cubic = Some(point(2));
                }
                PathCommand::SmoothCubic => {
                    path.cubic_to(reflect(cubic), point(0), point(2));
                    next_cubic = Some(point(0));
                }
                PathCommand::Quadratic => {
                    path.quad_to(point(0), point(2));
                    next_quadratic = Some(point(0));
                }
                PathCommand::SmoothQuadratic => {
                    let control = reflect(quadratic);
                    path.quad_to(control, point(0));
                    next_quadratic = Some(control);
                }
                PathCommand::Arc => {
                    let [rx, ry, rotation, large, sweep, ..] = segment.args;
                    path.svg_arc_to(rx, ry, rotation.to_radians(), large != 0.0, sweep != 0.0, point(5));
                }
                PathCommand::Close => path.close(),
            }
            (cubic, quadratic) = (next_cubic, next_quadratic);
            at = path.current().unwrap_or(at);
            ends.push(path.cmds().len());
        }
        (path, ends)
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')) {
            self.at += 1;
        }
    }

    /// Espacios con una coma en medio como mucho.
    fn separator(&mut self) -> bool {
        self.space();
        let comma = self.peek() == Some(b',');
        if comma {
            self.at += 1;
            self.space();
        }
        comma
    }

    /// `None` si algo no encaja; lo leído hasta ahí queda en `out`.
    fn read(&mut self, out: &mut Vec<PathSegment>) -> Option<()> {
        self.space();
        while let Some(letter) = self.peek() {
            let command = PathCommand::from_letter(letter)?;
            if out.is_empty() && command != PathCommand::MoveTo {
                return None;
            }
            self.at += 1;
            let mut command = command;
            let relative = letter.is_ascii_lowercase();
            if command == PathCommand::Close {
                out.push(PathSegment { command, relative: false, args: [0.0; 7] });
                self.space();
                continue;
            }
            self.space();
            loop {
                let mut args = [0.0; 7];
                for (i, arg) in args.iter_mut().take(command.arity()).enumerate() {
                    if i > 0 {
                        self.separator();
                    }
                    let is_flag = command == PathCommand::Arc && matches!(i, 3 | 4);
                    *arg = if is_flag { self.flag()? } else { self.number()? };
                }
                out.push(PathSegment { command, relative, args });
                // Las parejas que sobran tras un `M` son rectas.
                if command == PathCommand::MoveTo {
                    command = PathCommand::LineTo;
                }
                let comma = self.separator();
                if !matches!(self.peek(), Some(b'0'..=b'9' | b'+' | b'-' | b'.')) {
                    if comma {
                        return None;
                    }
                    break;
                }
            }
        }
        (!out.is_empty()).then_some(())
    }

    /// `0` o `1`, que no necesitan separador: `a1 1 0 0110 10` son dos banderas y un 10.
    fn flag(&mut self) -> Option<f32> {
        let flag = match self.peek()? {
            b'0' => 0.0,
            b'1' => 1.0,
            _ => return None,
        };
        self.at += 1;
        Some(flag)
    }

    fn number(&mut self) -> Option<f32> {
        let start = self.at;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.at += 1;
        }
        let digits = |r: &mut Self| {
            let from = r.at;
            while matches!(r.peek(), Some(b'0'..=b'9')) {
                r.at += 1;
            }
            r.at > from
        };
        let whole = digits(self);
        let mut fraction = false;
        if self.peek() == Some(b'.') {
            self.at += 1;
            fraction = digits(self);
        }
        if !whole && !fraction {
            return None;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let before = self.at;
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if !digits(self) {
                self.at = before;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).ok()?;
        text.parse::<f32>().ok().filter(|v| v.is_finite())
    }
}

impl ToCss for PathData {
    fn to_css(&self, w: &mut CssWriter) {
        w.char('"');
        for (i, segment) in self.segments.iter().enumerate() {
            if i > 0 {
                w.char(' ');
            }
            let letter = segment.command.letter();
            w.char(if segment.relative { letter.to_ascii_lowercase() } else { letter });
            for arg in segment.args() {
                w.char(' ');
                w.number(f64::from(*arg));
            }
        }
        w.char('"');
    }
}

impl Magnify for PathData {
    fn magnify(&mut self, factor: f32) {
        for segment in &mut self.segments {
            let args = &mut segment.args;
            // De un arco, en medio están su giro y las dos banderas.
            for range in if segment.command == PathCommand::Arc { [0..2, 5..7] } else { [0..7, 0..0] } {
                args[range].iter_mut().for_each(|arg| *arg *= factor);
            }
        }
    }
}

impl Animate for PathData {
    /// Solo entre trazados con las mismas órdenes.
    fn animate(&self, to: &PathData, blend: Blend) -> Option<PathData> {
        let (from, to) = (self.to_absolute(), to.to_absolute());
        if from.segments.len() != to.segments.len() {
            return None;
        }
        let segments = from.segments.iter().zip(&to.segments).map(|(a, b)| {
            (a.command == b.command).then_some(())?;
            let mut args: [f32; 7] = std::array::from_fn(|i| a.args[i].animate(&b.args[i], blend).unwrap_or(a.args[i]));
            if a.command == PathCommand::Arc {
                // Las banderas no tienen término medio: en cuanto una se enciende, está encendida.
                for flag in &mut args[3..5] {
                    *flag = if *flag == 0.0 { 0.0 } else { 1.0 };
                }
            }
            Some(PathSegment { args, ..*a })
        });
        segments.collect::<Option<Vec<_>>>().map(|segments| PathData { segments })
    }
}

/// Convierte un trazado ya hecho en datos, con todas las curvas explícitas.
impl From<&Path> for PathData {
    fn from(path: &Path) -> PathData {
        let segment = |command, points: &[Point]| {
            let mut args = [0.0; 7];
            for (pair, p) in args.as_chunks_mut().0.iter_mut().zip(points) {
                *pair = [p.x, p.y];
            }
            PathSegment { command, relative: false, args }
        };
        let segments = path.cmds().iter().map(|cmd| match *cmd {
            PathCmd::MoveTo(p) => segment(PathCommand::MoveTo, &[p]),
            PathCmd::LineTo(p) => segment(PathCommand::LineTo, &[p]),
            PathCmd::QuadTo(c, p) => segment(PathCommand::Quadratic, &[c, p]),
            PathCmd::CubicTo(c1, c2, p) => segment(PathCommand::Cubic, &[c1, c2, p]),
            PathCmd::Close => segment(PathCommand::Close, &[]),
        });
        PathData { segments: segments.collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn css(text: &str) -> (String, bool) {
        let (data, complete) = PathData::parse(text);
        (data.to_css_string(), complete)
    }

    #[test]
    fn escrituras_compactas() {
        for (text, expected) in [
            ("M0 0L10 10", "\"M 0 0 L 10 10\""),
            ("M1.5.5-3-4", "\"M 1.5 0.5 L -3 -4\""),
            ("m1,2 3,4", "\"m 1 2 l 3 4\""),
            ("M0 0a1 1 0 0110 10", "\"M 0 0 a 1 1 0 0 1 10 10\""),
            ("M1e1 1E-1", "\"M 10 0.1\""),
            (" M 0 , 0 z m 5 5", "\"M 0 0 Z m 5 5\""),
        ] {
            assert_eq!(css(text), (expected.to_owned(), true), "{text}");
        }
    }

    #[test]
    fn con_un_error_se_queda_lo_anterior() {
        for (text, expected) in [
            ("", "\"\""),
            ("L0 0", "\"\""),
            ("M0 0 L", "\"M 0 0\""),
            ("M0 0 L1 1 x", "\"M 0 0 L 1 1\""),
            ("M0 0,", "\"M 0 0\""),
            ("M0 0 L 1 2 3", "\"M 0 0 L 1 2\""),
            ("M0 0 a1 1 0 2 0 1 1", "\"M 0 0\""),
            ("M0,,0", "\"\""),
        ] {
            assert_eq!(css(text), (expected.to_owned(), false), "{text}");
        }
    }

    #[test]
    fn a_absoluto_y_a_trazado() {
        let (data, _) = PathData::parse("m0 0c1 2 3 4 5 6s7 8 9 10q1 2 3 4t5 6a1 2 3 0 1 5 6zh3");
        assert_eq!(
            data.to_absolute().to_css_string(),
            "\"M 0 0 C 1 2 3 4 5 6 S 12 14 14 16 Q 15 18 17 20 T 22 26 A 1 2 3 0 1 27 32 Z H 3\""
        );
        let (smooth, _) = PathData::parse("M0 0Q5 5 10 0T20 0");
        assert_eq!(PathData::from(&smooth.to_path()).to_css_string(), "\"M 0 0 Q 5 5 10 0 Q 15 -5 20 0\"");
    }

    #[test]
    fn basura_aleatoria() {
        faro_base::rng::check("trazados", 2000, |rng| {
            let letters = b"MmLlHhVvCcSsQqTtAaZz0123456789.,-+e  x";
            let text: String = (0..rng.below(40)).map(|_| *rng.pick(letters) as char).collect();
            let (data, complete) = PathData::parse(&text);
            data.to_path();
            if complete {
                let again = data.to_css_string();
                assert_eq!(css(again.trim_matches('"')), (again.clone(), true), "{text}");
            }
        });
    }
}
