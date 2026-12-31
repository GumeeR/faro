//! Los vídeos que se dejan fuera del dibujo para que los ponga el sistema por debajo.

use std::any::Any;
use std::sync::Arc;

use faro_base::{Affine, Color, Rect};
use faro_gfx::{Filter, Layer, Sampling, Surface};
use faro_paint::{Builder, ClipId, DisplayList, Draw, Film, Group, Paint, Rasterizer, Shape, SpaceId};

/// Un vídeo de un solo color.
struct Plain(Color, bool);

impl Film for Plain {
    fn size(&self) -> (u32, u32) {
        (8, 8)
    }
    fn bitmap(&self) -> Option<Arc<Surface>> {
        let mut surface = Surface::new(8, 8);
        surface.fill(self.0);
        Some(Arc::new(surface))
    }
    fn can_float(&self) -> bool {
        self.1
    }
    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync> {
        self
    }
}

const WHERE: Rect = Rect::new(10.0, 10.0, 20.0, 20.0);
const RED: Color = Color::rgb(1.0, 0.0, 0.0);

fn film(target: Rect) -> Draw {
    Draw::Film { film: Arc::new(Plain(RED, true)), target, sampling: Sampling::Smooth, is_floating: false }
}

fn fill(rect: Rect, color: Color) -> Draw {
    Draw::Fill(Shape::Rect(rect), Paint::Color(color))
}

/// Una página blanca con lo que se diga encima, y los vídeos ya fuera.
fn page(more: impl FnOnce(&mut Builder)) -> DisplayList {
    let mut builder = Builder::new();
    builder.add(SpaceId::default(), ClipId::default(), fill(Rect::new(0.0, 0.0, 60.0, 60.0), Color::WHITE));
    more(&mut builder);
    let mut list = builder.finish();
    list.float();
    list
}

fn group(change: impl FnOnce(&mut Group)) -> Group {
    let mut group = Group::default();
    change(&mut group);
    group
}

fn drawn(list: &DisplayList) -> Surface {
    let mut surface = Surface::new(60, 60);
    Rasterizer::new().draw(list, &mut surface, 1.0);
    surface
}

#[test]
fn el_video_deja_un_hueco_y_lo_de_encima_se_conserva() {
    let list = page(|b| {
        b.add(SpaceId::default(), ClipId::default(), film(WHERE));
        b.add(SpaceId::default(), ClipId::default(), fill(Rect::new(12.0, 12.0, 4.0, 4.0), Color::BLACK));
    });
    let places: Vec<Rect> = list.floating().map(|(_, rect)| rect).collect();
    assert_eq!(places, [WHERE]);
    let surface = drawn(&list);
    assert_eq!(surface.pixel(25, 25), Some([0, 0, 0, 0]), "el hueco");
    assert_eq!(surface.pixel(13, 13), Some([0, 0, 0, 255]), "lo que va encima");
    assert_eq!(surface.pixel(40, 40), Some([255; 4]), "lo de fuera");
}

#[test]
fn el_hueco_tiene_la_forma_del_recorte() {
    let list = page(|b| {
        let round = Shape::rounded(WHERE, [(8.0, 8.0); 4]);
        let clip = b.clip(ClipId::default(), SpaceId::default(), round);
        b.add(SpaceId::default(), clip, film(WHERE));
    });
    let surface = drawn(&list);
    assert_eq!(surface.pixel(10, 10), Some([255; 4]), "la esquina redonda");
    assert_eq!(surface.pixel(20, 20), Some([0; 4]));
}

#[test]
fn los_que_se_mezclan_se_giran_o_se_tapan_se_dibujan() {
    let faded = page(|b| {
        b.begin(SpaceId::default(), ClipId::default(), group(|g| g.layer = Layer { opacity: 0.5, ..Layer::default() }));
        b.add(SpaceId::default(), ClipId::default(), film(WHERE));
        b.end();
    });
    assert_eq!(faded.floating().count(), 0);
    let [r, g, _, a] = drawn(&faded).pixel(20, 20).expect("está dentro");
    assert!(r == 255 && (126..=129).contains(&g) && a == 255, "medio rojo");
    let turned = page(|b| {
        let space = b.space(Affine::rotate(0.2));
        b.add(space, ClipId::default(), film(WHERE));
    });
    let over = page(|b| {
        b.add(SpaceId::default(), ClipId::default(), film(WHERE));
        b.add(SpaceId::default(), ClipId::default(), film(Rect::new(20.0, 20.0, 20.0, 20.0)));
    });
    for list in [turned, over] {
        assert_eq!(list.floating().count(), 0);
        assert_eq!(drawn(&list).pixel(20, 25), Some([255, 0, 0, 255]));
    }
}

#[test]
fn otro_fotograma_solo_cambia_lo_que_deja_ver_a_traves() {
    let glass = Rect::new(12.0, 12.0, 6.0, 6.0);
    let make = |has_glass: bool| {
        page(|b| {
            b.add(SpaceId::default(), ClipId::default(), film(WHERE));
            if has_glass {
                let backdrop = Some((Arc::from([Filter::Blur { x: 1.0, y: 1.0 }]), Shape::Rect(glass)));
                b.begin(SpaceId::default(), ClipId::default(), group(|g| g.backdrop = backdrop));
                b.end();
            }
        })
    };
    assert_eq!(make(false).changes_since(&make(false)), None);
    let area = make(true).changes_since(&make(true)).expect("el cristal cambia");
    assert!(area.contains_rect(&glass) && area.width < WHERE.width, "{area:?}");
    // Por el cristal se ve el vídeo de verdad, no el hueco.
    assert_eq!(drawn(&make(true)).pixel(15, 15), Some([255, 0, 0, 255]));
}
