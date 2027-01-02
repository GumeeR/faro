//! La barra de controles de un `<video controls>` o un `<audio controls>`.

use std::sync::Arc;

use faro_base::{Color, FillRule, Path, Point, Rect, Size};
use faro_css::ComputedStyle;
use faro_font::Direction;
use faro_layout::font_request;

use super::borders::line_of;
use super::text::Run;
use super::{Painter, Place};
use crate::list::{Draw, Paint, Shape};
use crate::source::MediaBar;

/// Lo que mide la barra de alto.
const HEIGHT: f32 = 40.0;

/// Una parte de la barra que se puede tocar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MediaPart {
    /// Reproducir y parar.
    Play,
    /// Por dónde va.
    Timeline,
    /// Quitar y poner el sonido.
    Mute,
    /// Cuánto suena.
    Volume,
    /// Entrar en la pantalla completa y salir.
    Screen,
}

/// Dónde está cada parte, contando desde la esquina del contenido. Lo que no cabe no está.
struct Parts {
    bar: Rect,
    play: Rect,
    clock: Option<Rect>,
    timeline: Option<Rect>,
    mute: Option<Rect>,
    volume: Option<Rect>,
    screen: Option<Rect>,
}

impl Parts {
    /// Con `has_screen` lleva el botón de la pantalla completa.
    fn new(size: Size, has_screen: bool) -> Parts {
        let height = HEIGHT.min(size.height);
        let bar = Rect::new(0.0, size.height - height, size.width, height);
        let part = |x: f32, width: f32| Rect::new(x, bar.y, width, height);
        let (mut left, mut right) = (4.0 + 36.0, size.width - 8.0);
        let play = part(4.0, 36.0);
        let mut take = |least: f32, width: f32| {
            (size.width >= least).then(|| {
                right -= width;
                part(right, width)
            })
        };
        let screen = if has_screen { take(160.0, 34.0) } else { None };
        // Al disco de la raya le hace falta sitio a los lados.
        let volume = take(360.0, 72.0).map(|rect| Rect::new(rect.x + 8.0, rect.y, 56.0, rect.height));
        let mute = take(120.0, 34.0);
        let clock = (size.width >= 220.0).then(|| part(left, 96.0));
        left += clock.map_or(4.0, |clock| clock.width);
        let timeline = (right - left >= 40.0).then(|| part(left + 6.0, right - left - 12.0));
        Parts { bar, play, clock, timeline, mute, volume, screen }
    }
}

/// Qué parte de los controles hay en un punto, y a qué altura de ella, de 0 a 1. `size` es lo que mide el contenido, y `has_screen`, si llevan el botón de la
/// pantalla completa.
pub fn media_part_at(size: Size, has_screen: bool, at: Point) -> Option<(MediaPart, f32)> {
    let parts = Parts::new(size, has_screen);
    let all = [
        (MediaPart::Play, Some(parts.play)),
        (MediaPart::Timeline, parts.timeline),
        (MediaPart::Mute, parts.mute),
        (MediaPart::Volume, parts.volume),
        (MediaPart::Screen, parts.screen),
    ];
    all.into_iter().find_map(|(part, rect)| {
        rect.filter(|rect| rect.contains(at))?;
        Some((part, media_along(size, has_screen, part, at.x).unwrap_or(0.0)))
    })
}

/// Por dónde de una parte cae una posición horizontal, de 0 a 1, aunque se salga: es para arrastrar.
pub fn media_along(size: Size, has_screen: bool, part: MediaPart, x: f32) -> Option<f32> {
    let parts = Parts::new(size, has_screen);
    let rect = match part {
        MediaPart::Play => Some(parts.play),
        MediaPart::Timeline => parts.timeline,
        MediaPart::Mute => parts.mute,
        MediaPart::Volume => parts.volume,
        MediaPart::Screen => parts.screen,
    }?;
    Some(((x - rect.x) / rect.width).clamp(0.0, 1.0))
}

/// Un tiempo como lo escriben los reproductores: `1:05`, `1:02:03`.
fn clock(seconds: f64) -> String {
    let all = if seconds.is_finite() { seconds.max(0.0) as u64 } else { 0 };
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

fn polygon(points: &[(f32, f32)]) -> Path {
    let mut path = Path::new();
    for (i, (x, y)) in points.iter().enumerate() {
        if i == 0 { path.move_to(Point::new(*x, *y)) } else { path.line_to(Point::new(*x, *y)) }
    }
    path.close();
    path
}

impl Painter<'_> {
    /// Dibuja los controles encima de lo que se ve.
    pub(super) fn media_bar(&mut self, bar: &MediaBar, area: Rect, style: &ComputedStyle, place: &Place) {
        let parts = Parts::new(area.size(), bar.screen.is_some());
        let ink = if bar.is_sound { Color::from_hex(0x202124) } else { Color::WHITE };
        let back = parts.bar.translate(area.origin());
        if bar.is_sound {
            let radius = back.height / 2.0;
            self.fill(place, Shape::rounded(back, [(radius, radius); 4]), Color::from_hex(0xf1f3f4));
        } else {
            self.fill(place, Shape::Rect(back), Color::BLACK.with_alpha(0.6));
        }
        let at = |rect: Rect| rect.translate(area.origin());
        self.play_mark(at(parts.play).center(), bar.is_paused, ink, place);
        if let Some(rect) = parts.clock {
            let length = if bar.duration > 0.0 { clock(bar.duration) } else { "-:--".to_owned() };
            self.media_text(&format!("{} / {length}", clock(bar.position)), at(rect), 13.0, (ink, None), style, place);
        }
        if let Some(rect) = parts.timeline {
            let share = |seconds: f64| if bar.duration > 0.0 { (seconds / bar.duration) as f32 } else { 0.0 };
            self.media_track(at(rect), share(bar.position), share(bar.buffered), ink, place);
        }
        if let Some(rect) = parts.mute {
            self.speaker_mark(at(rect).center(), bar.is_muted || bar.volume <= 0.0, ink, place);
        }
        if let Some(rect) = parts.volume {
            self.media_track(at(rect), if bar.is_muted { 0.0 } else { bar.volume }, 0.0, ink, place);
        }
        if let Some((rect, is_full)) = parts.screen.zip(bar.screen) {
            self.screen_mark(at(rect).center(), is_full, ink, place);
        }
    }

    /// Una raya con lo que ya ha pasado, lo que ya se tiene y un disco donde se está.
    fn media_track(&mut self, rect: Rect, share: f32, ready: f32, ink: Color, place: &Place) {
        let line = |share: f32| {
            let y = (rect.y + rect.height / 2.0 - 2.0).round();
            let width = rect.width * share.clamp(0.0, 1.0);
            Shape::rounded(Rect::new(rect.x, y, width, 4.0), [(2.0, 2.0); 4])
        };
        self.fill(place, line(1.0), ink.with_alpha(0.25));
        if ready > 0.0 {
            self.fill(place, line(ready), ink.with_alpha(0.3));
        }
        if share > 0.0 {
            self.fill(place, line(share), ink);
        }
        let center = Point::new(rect.x + rect.width * share.clamp(0.0, 1.0), rect.y + rect.height / 2.0);
        self.fill(place, Shape::Path(Arc::new(Path::ellipse(center, 6.0, 6.0)), FillRule::NonZero), ink);
    }

    fn play_mark(&mut self, c: Point, is_paused: bool, ink: Color, place: &Place) {
        if is_paused {
            let path = polygon(&[(c.x - 5.0, c.y - 7.0), (c.x + 7.0, c.y), (c.x - 5.0, c.y + 7.0)]);
            self.fill(place, Shape::Path(Arc::new(path), FillRule::NonZero), ink);
        } else {
            for x in [c.x - 6.0, c.x + 2.0] {
                self.fill(place, Shape::Rect(Rect::new(x, c.y - 7.0, 4.0, 14.0)), ink);
            }
        }
    }

    fn speaker_mark(&mut self, c: Point, is_off: bool, ink: Color, place: &Place) {
        let horn = [(-9.0, -3.0), (-5.0, -3.0), (0.0, -8.0), (0.0, 8.0), (-5.0, 3.0), (-9.0, 3.0)];
        let path = polygon(&horn.map(|(x, y)| (c.x + x, c.y + y)));
        self.fill(place, Shape::Path(Arc::new(path), FillRule::NonZero), ink);
        let clip = self.cut_clip(place);
        let mut line = |points: [(f32, f32); 3]| {
            let mut path = Path::new();
            let [a, b, d] = points.map(|(x, y)| Point::new(c.x + x, c.y + y));
            path.move_to(a);
            path.quad_to(b, d);
            self.out.add(place.space, clip, Draw::Stroke(Arc::new(path), line_of(1.8), Paint::Color(ink)));
        };
        if is_off {
            line([(3.0, -4.0), (7.0, 0.0), (11.0, 4.0)]);
            line([(11.0, -4.0), (7.0, 0.0), (3.0, 4.0)]);
        } else {
            line([(3.0, -4.0), (7.0, 0.0), (3.0, 4.0)]);
            line([(6.0, -8.0), (13.0, 0.0), (6.0, 8.0)]);
        }
    }

    /// Cuatro esquinas: hacia fuera para entrar y hacia dentro para salir.
    fn screen_mark(&mut self, c: Point, is_full: bool, ink: Color, place: &Place) {
        /// Lo que mide cada lado de una esquina, y lo que hay del centro a donde se doblan.
        const SIDE: f32 = 4.5;
        let (bend, side) = if is_full { (2.5, SIDE) } else { (7.0, -SIDE) };
        let clip = self.cut_clip(place);
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let mut path = Path::new();
            path.move_to(Point::new(c.x + x * (bend + side), c.y + y * bend));
            path.line_to(Point::new(c.x + x * bend, c.y + y * bend));
            path.line_to(Point::new(c.x + x * bend, c.y + y * (bend + side)));
            self.out.add(place.space, clip, Draw::Stroke(Arc::new(path), line_of(2.0), Paint::Color(ink)));
        }
    }

    /// Los subtítulos, abajo y centrados. Miden una veinteava parte del alto, como en WebVTT §7.
    pub(super) fn caption(&mut self, text: &str, area: Rect, has_bar: bool, style: &ComputedStyle, place: &Place) {
        let size = (area.height * 0.05).max(10.0);
        let line = (size * 1.4).round();
        let mut y = area.bottom() - (if has_bar { HEIGHT } else { 0.0 }) - size * 0.6;
        for text in text.lines().rev().take(6) {
            y -= line;
            let rect = Rect::new(area.x, y, area.width, line);
            self.media_text(text, rect, size, (Color::WHITE, Some(Color::BLACK.with_alpha(0.8))), style, place);
        }
    }

    /// Una línea centrada en un rectángulo, con su color y, si lo lleva, el de detrás.
    fn media_text(
        &mut self,
        text: &str,
        rect: Rect,
        size: f32,
        (ink, back): (Color, Option<Color>),
        style: &ComputedStyle,
        place: &Place,
    ) {
        let mut request = font_request(style);
        request.size = size;
        let shaped = self.scene.fonts.shape(&request, text, 0..text.len(), Direction::LeftToRight);
        let width: f32 = shaped.iter().flat_map(|run| &run.glyphs).map(|glyph| glyph.advance).sum();
        let mut x = rect.x + ((rect.width - width) / 2.0).max(0.0);
        if let Some(back) = back.filter(|_| width > 0.0) {
            let edge = size * 0.3;
            self.fill(place, Shape::Rect(Rect::new(x - edge, rect.y, width + 2.0 * edge, rect.height)), back);
        }
        let y = (rect.y + rect.height / 2.0 + size * 0.35).round();
        let mut runs = Vec::new();
        for run in &shaped {
            let mut glyphs = Vec::with_capacity(run.glyphs.len());
            for glyph in &run.glyphs {
                glyphs.push((glyph.id, Point::new(x + glyph.x, y + glyph.y)));
                x += glyph.advance;
            }
            runs.push(Run { font: run.font.clone(), glyphs: glyphs.into() });
        }
        self.glyphs(&runs, ink, true, place);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_tiempo_se_escribe_como_en_todas_partes() {
        assert_eq!([clock(0.0), clock(65.9), clock(3723.0), clock(f64::NAN)], ["0:00", "1:05", "1:02:03", "0:00"]);
    }

    #[test]
    fn las_partes_no_se_pisan() {
        for (width, has_screen) in
            [40.0, 130.0, 170.0, 230.0, 300.0, 640.0].into_iter().flat_map(|w| [(w, false), (w, true)])
        {
            let parts = Parts::new(Size::new(width, 200.0), has_screen);
            let all = [Some(parts.play), parts.clock, parts.timeline, parts.mute, parts.volume, parts.screen];
            let mut end = 0.0;
            for rect in all.into_iter().flatten() {
                assert!(rect.x >= end && rect.right() <= width, "{width}: {rect:?}");
                end = rect.right();
            }
        }
        let size = Size::new(640.0, 200.0);
        let part_at = |has_screen, x, y| media_part_at(size, has_screen, Point::new(x, y)).map(|found| found.0);
        assert_eq!((part_at(true, 20.0, 180.0), part_at(true, 20.0, 100.0)), (Some(MediaPart::Play), None));
        assert_eq!(
            (part_at(true, 615.0, 180.0), part_at(false, 615.0, 180.0)),
            (Some(MediaPart::Screen), Some(MediaPart::Volume))
        );
        assert_eq!(media_along(size, true, MediaPart::Timeline, 9999.0), Some(1.0));
    }
}
