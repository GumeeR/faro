//! Lo que el pintado pregunta a quien lo llama.

use std::ops::Range;
use std::sync::Arc;

use faro_base::{Color, Size};
use faro_css::values::Url;
use faro_dom::{Document, Name, NodeId, names};
use faro_layout::{BoxId, DatePiece};
use faro_svg::Effects;

use crate::list::Picture;
use crate::moves::Motion;

/// Lo que hay que pintar y no está en el árbol de cajas: imágenes, lienzos, el estado de los controles, la selección…
///
/// Todos los métodos tienen una respuesta por omisión, para que quien no tenga nada que decir no escriba nada.
pub trait PaintSource {
    /// La imagen de un `url()` de la hoja de estilos. `None` si no ha llegado o no se entiende.
    fn image(&self, url: &Url) -> Option<Picture> {
        let _ = url;
        None
    }

    /// Lo que se ve en un elemento reemplazado: `<img>`, `<canvas>`, `<video>`, `<iframe>` o un `<svg>` del documento. `size` es lo que mide su
    /// caja de contenido.
    fn content(&self, node: NodeId, size: Size) -> Option<Picture> {
        let _ = (node, size);
        None
    }

    /// Los efectos que un elemento toma de un SVG con `url(#…)`, resueltos con [`resolve_effects`](crate::resolve_effects).
    fn effects(&self, node: NodeId) -> Option<Arc<Effects>> {
        let _ = node;
        None
    }

    /// El estado de un control de formulario. `None` si está como lo describe el documento ([`Control::from_document`]).
    fn control(&self, node: NodeId) -> Option<Control> {
        let _ = node;
        None
    }

    /// Los subtítulos que hay que escribir encima de un `<video>`.
    fn caption(&self, node: NodeId) -> Option<&str> {
        let _ = node;
        None
    }

    /// Los controles de un `<video>` o de un `<audio>`, si hay que enseñarlos.
    fn media(&self, node: NodeId) -> Option<MediaBar> {
        let _ = node;
        None
    }

    /// Qué bytes de un nodo de texto, contados en el documento, están seleccionados.
    fn selected(&self, node: NodeId) -> Option<Range<u32>> {
        let _ = node;
        None
    }

    /// Qué bytes de un nodo de texto se están componiendo, contados como en [`selected`](PaintSource::selected).
    fn composing(&self, node: NodeId) -> Option<Range<u32>> {
        let _ = node;
        None
    }

    /// Cómo se mueve sola una caja, si quien enseñe el dibujo la puede mover sin volver a preguntar. Tiene que estar ya como dice a esta
    /// [hora](PaintSource::hour).
    fn motion(&self, id: BoxId) -> Option<Arc<dyn Motion>> {
        let _ = id;
        None
    }

    /// La hora de la página, en milisegundos.
    fn hour(&self) -> f64 {
        0.0
    }

    /// La página prefiere el esquema oscuro.
    fn prefers_dark(&self) -> bool {
        false
    }
}

/// Sin imágenes, sin selección y con los controles como están en el documento.
impl PaintSource for () {}

/// Cómo están los controles de un vídeo. Los tiempos van en segundos.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct MediaBar {
    /// Por dónde va.
    pub position: f64,
    /// Lo que dura, o 0 si no se sabe.
    pub duration: f64,
    /// Hasta dónde se puede ver sin esperar.
    pub buffered: f64,
    /// Lo que suena, de 0 a 1.
    pub volume: f32,
    /// Está parado.
    pub is_paused: bool,
    /// Se ha quitado el sonido.
    pub is_muted: bool,
    /// Es un `<audio>`: la barra es todo lo que se ve.
    pub is_sound: bool,
    /// Si está a pantalla completa. Sin nada, no lleva el botón.
    pub screen: Option<bool>,
}

/// Cómo está un control de formulario.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Control {
    /// Casilla marcada u opción elegida.
    pub is_checked: bool,
    /// Casilla ni marcada ni sin marcar.
    pub is_indeterminate: bool,
    /// No se puede usar.
    pub is_disabled: bool,
    /// Tiene el ratón encima.
    pub is_hovered: bool,
    /// Se está pulsando.
    pub is_active: bool,
    /// Tiene el teclado.
    pub is_focused: bool,
    /// Lo lleno que está un deslizador, una barra de progreso o un medidor, de 0 a 1. `None` si una barra no sabe cuánto le queda.
    pub fraction: Option<f32>,
    /// En qué zona está un medidor.
    pub level: Level,
    /// El color elegido en un selector.
    pub color: Option<Color>,
    /// Dónde van las marcas de un deslizador, de 0 a 1.
    pub marks: Vec<f32>,
    /// Tiene sugerencias, y una flecha para abrirlas.
    pub has_list: bool,
    /// En qué parte de un campo de fecha está el teclado.
    pub piece: Option<DatePiece>,
}

impl Control {
    /// Cómo está un control según sus atributos, antes de que nadie lo toque.
    pub fn from_document(document: &Document, node: NodeId) -> Control {
        let Some(element) = document.element(node) else { return Control::default() };
        let has = |name: Name| element.attr(&name).is_some();
        let number =
            |name: Name| element.attr(&name).and_then(|v| v.trim_ascii().parse::<f64>().ok()).filter(|v| v.is_finite());
        let mut control = Control {
            is_checked: has(names::CHECKED),
            is_disabled: has(names::DISABLED) || is_in_disabled_fieldset(document, node),
            ..Control::default()
        };
        let min = number(names::MIN).unwrap_or(0.0);
        match *element.local_name() {
            names::PROGRESS => {
                let max = number(names::MAX).filter(|max| *max > 0.0).unwrap_or(1.0);
                control.fraction = number(names::VALUE).map(|value| (value / max).clamp(0.0, 1.0) as f32);
            }
            names::METER => {
                let max = number(names::MAX).unwrap_or(1.0).max(min);
                let value = number(names::VALUE).unwrap_or(0.0).clamp(min, max);
                let low = number(names::LOW).unwrap_or(min).clamp(min, max);
                let high = number(names::HIGH).unwrap_or(max).clamp(low, max);
                let optimum = number(names::OPTIMUM).unwrap_or((min + max) / 2.0).clamp(min, max);
                control.fraction = Some(if max > min { ((value - min) / (max - min)) as f32 } else { 0.0 });
                control.level = level(value, low, high, optimum);
            }
            names::INPUT => match element.attr(&names::TYPE).unwrap_or("").to_ascii_lowercase().as_str() {
                "range" => {
                    let max = number(names::MAX).unwrap_or(100.0);
                    let value = number(names::VALUE).unwrap_or(min + (max - min) / 2.0);
                    control.fraction =
                        Some(if max > min { ((value - min) / (max - min)).clamp(0.0, 1.0) as f32 } else { 0.0 });
                }
                "color" => {
                    let hex = element.attr(&names::VALUE).and_then(|v| v.strip_prefix('#')).filter(|v| v.len() == 6);
                    control.color = hex.and_then(|v| u32::from_str_radix(v, 16).ok()).map(Color::from_hex);
                }
                _ => {}
            },
            _ => {}
        }
        control
    }
}

/// Dentro de un `<fieldset disabled>`, salvo en su primera leyenda.
fn is_in_disabled_fieldset(document: &Document, node: NodeId) -> bool {
    let mut child = node;
    document.ancestors(node).any(|parent| {
        let from = std::mem::replace(&mut child, parent);
        document.is_html(parent, &names::FIELDSET)
            && document.attr(parent, &names::DISABLED).is_some()
            && document.children(parent).find(|c| document.is_html(*c, &names::LEGEND)) != Some(from)
    })
}

/// Lo bueno que es un valor: depende de en qué zona esté y de en cuál esté el mejor (HTML §4.10.14).
fn level(value: f64, low: f64, high: f64, optimum: f64) -> Level {
    let zone = |v: f64| {
        if v < low {
            0i32
        } else if v > high {
            2
        } else {
            1
        }
    };
    match (zone(value) - zone(optimum)).abs() {
        0 => Level::Good,
        1 => Level::Fair,
        _ => Level::Poor,
    }
}

/// Zona de un `<meter>`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Level {
    /// Bien.
    #[default]
    Good,
    /// Regular.
    Fair,
    /// Mal.
    Poor,
}
