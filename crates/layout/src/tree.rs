//! El árbol de cajas: lo que la maquetación entrega a quien pinta, a quien pregunta por la geometría y a quien mueve el ratón.

use std::ops::{Index, IndexMut, Range};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use faro_base::hash::HashSet;
use faro_base::{Lu, Point, Rect, Sides, Size};
use faro_css::values::{
    BorderStyle, Color, Contain, Display, HorizontalSide, Image, Matrix4, NoneOr, Overflow, PositionScheme,
    TransformBox, combined_matrix,
};
use faro_css::{ComputedStyle, PseudoElement};
use faro_dom::{Document, NodeId, NodeMap};
use faro_font::{Font, Glyph};

use crate::anchored::{self, Anchored};
use crate::block::Letter;
use crate::engine::{Edge, Memo, StaticPosition};
use crate::grid::{Lent, TrackList};
use crate::input::{NaturalSize, StyleSource};
use crate::offsets::TextOffsets;
use crate::places::Places;
use crate::scroll::{ScrollOffsets, on_pixel};
use crate::trim::Trim;
use crate::{overflow, stacking};

/// Identifica una caja dentro de su [`LayoutTree`]. Solo significa algo en el árbol del que salió.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct BoxId(pub(crate) u32);

impl BoxId {
    /// Posición en el árbol, para guardar datos propios en un `Vec` paralelo.
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Resultado de maquetar un documento.
///
/// # Coordenadas
///
/// Todo va en píxeles de CSS y en ejes físicos: la x crece hacia la derecha y la y hacia abajo, también con textos de derecha a
/// izquierda. El rectángulo de una caja es el de su **borde**, y su origen se mide desde la esquina superior izquierda de la caja de
/// borde de su [contenedor](Self::container): el antepasado más cercano que no es una caja en línea. Recolocar una rama entera es
/// cambiar un solo origen.
///
/// `position: relative` ya está sumado. **No** está sumado lo que cambia sin volver a maquetar: el desplazamiento de las cajas con barra
/// ([`ScrollOffsets`](crate::ScrollOffsets)), el de `position: sticky` ([`sticky_offset`](Self::sticky_offset)) y las transformaciones
/// ([`transform`](Self::transform)).
///
/// # Orden
///
/// Un hijo está en la posición que le toca por el documento, también si es flotante o está posicionado. Qué se pinta encima de qué lo
/// dice [`StackingTree`](crate::StackingTree).
#[derive(Debug)]
pub struct LayoutTree {
    pub(crate) boxes: Vec<LayoutBox>,
    pub(crate) of_node: NodeMap<Vec<BoxId>>,
    /// Distinto en cada árbol, para lo que se guarda fuera de él.
    pub(crate) serial: u64,
    /// Lo que se preguntó de cada caja que se puede rehacer sola. Ver [`again`](crate::again).
    pub(crate) memos: Vec<Option<Box<Memo>>>,
    /// En algún sitio se escribe el valor de un contador.
    pub(crate) is_numbered: bool,
    /// Algún elemento sin caja ha cambiado uno.
    pub(crate) has_loose_counts: bool,
    /// Los elementos que tienen o han tenido `display: contents`: las cajas de lo que llevan dentro están donde estaría la suya.
    pub(crate) contents: HashSet<NodeId>,
    /// A alguna caja se le ha pedido que recorte sus líneas.
    pub(crate) has_trims: bool,
    /// Los puntos de la pantalla que hay en cada píxel.
    scale: f32,
    /// Las cajas fuera del flujo, en orden, cada una con su bloque contenedor.
    pub(crate) adrift: Vec<(BoxId, BoxId)>,
    /// Las cajas `sticky`, en orden.
    pub(crate) pegged: Vec<BoxId>,
    /// Alguna caja puede ser contenedor de consultas.
    pub(crate) has_query_boxes: bool,
    /// Las cajas que se han vuelto a colocar, de las que falta saber hasta dónde llega lo que llevan dentro.
    pub(crate) stale: Vec<BoxId>,
    /// Lo que el contenedor de cada caja sabe de ella desde la última vez que la colocó entre otros bloques. Ver [`Letter`].
    pub(crate) letters: Vec<Option<Letter>>,
    /// Las cajas ancladas a otra, en orden, si hay alguna.
    pub(crate) anchored: Vec<Anchored>,
    /// Las que faltan por colocar mientras se colocan. Lo que ocupaban antes no cuenta.
    pub(crate) waiting: Vec<BoxId>,
}

/// Las cajas a las que se les ha cambiado el estilo sin moverlas. Ver [`LayoutTree::refresh_styles`].
#[derive(Clone, Default, Debug)]
pub struct Restyled {
    /// Cuáles son.
    pub boxes: Vec<BoxId>,
    /// Alguna puede haber cambiado de capa: hay que volver a hacer el [`StackingTree`](crate::StackingTree).
    pub is_reordered: bool,
    /// Alguna se transforma de otra manera.
    pub is_turned: bool,
    /// Alguna se ve en otro sitio, o deja ver otra parte de lo que lleva.
    pub is_moved: bool,
}

/// Lo que se sabe de una caja y de lo que lleva dentro con solo mirar los estilos.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Traits {
    /// Ver [`Engine::follows_height`](crate::engine::Engine::follows_height).
    pub follows_height: bool,
    /// Su ancho depende del alto de su contenedor por un porcentaje: una imagen con `height: 100%`, o quien la contenga con otro.
    pub passes_height: bool,
    /// Le puede cambiar algo el alto de su bloque contenedor.
    pub minds_height: bool,
}

/// Pseudoelementos que tienen algo que ver con las cajas.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Pseudo {
    /// `::before`.
    Before,
    /// `::after`.
    After,
    /// `::marker`.
    Marker,
    /// `::first-line`. No tiene caja: cambia el estilo del texto de la primera línea.
    FirstLine,
    /// `::first-letter`.
    FirstLetter,
    /// `::placeholder`.
    Placeholder,
    /// `::backdrop`.
    Backdrop,
    /// `::file-selector-button`.
    FileButton,
    /// Un trozo de un campo de fecha.
    Date(DatePiece),
}

/// Los trozos de los que está hecho un campo de fecha o de hora. No los pide ninguna norma, pero todos los navegadores tienen los mismos, y muchas
/// páginas les cambian el aspecto con sus nombres de WebKit. Van en el mismo orden que [`PseudoElement::DATE_PARTS`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DatePiece {
    /// Lo de dentro del campo: las partes a un lado y el botón al otro.
    Frame,
    /// El hueco de las partes, que se estira.
    Edit,
    /// Las partes, una detrás de otra.
    Fields,
    /// Lo que se escribe entre dos partes.
    Text,
    /// El botón que abre el calendario.
    Button,
    /// Día.
    Day,
    /// Mes.
    Month,
    /// Año.
    Year,
    /// Semana.
    Week,
    /// Hora.
    Hour,
    /// Minuto.
    Minute,
    /// Segundo.
    Second,
    /// Milésimas.
    Milli,
    /// Mitad del día.
    Meridiem,
}

impl DatePiece {
    /// El nombre de su pseudoelemento.
    pub fn name(self) -> &'static str {
        PseudoElement::DATE_PARTS[self as usize]
    }
}

/// De dónde sale una caja.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    /// La raíz del árbol: la ventana, o lo que es lo mismo, el bloque contenedor inicial. Lleva el nodo del documento.
    Viewport(NodeId),
    /// Un elemento.
    Element(NodeId),
    /// Un pseudoelemento, con el elemento al que pertenece.
    Pseudo(NodeId, Pseudo),
    /// Un nodo de texto.
    Text(NodeId),
    /// Texto que no está en el documento: el de `content`, o el valor de un campo de formulario. Lleva el elemento.
    Generated(NodeId),
    /// Una caja que pide la norma y que no corresponde a nada: pertenece al contenedor en el que está.
    Anonymous,
}

impl Source {
    /// A quién ponen estilo las reglas que valen para la caja: un elemento, o uno de sus pseudoelementos.
    pub fn styled(self) -> Option<(NodeId, Option<PseudoElement>)> {
        match self {
            Source::Element(node) => Some((node, None)),
            Source::Pseudo(node, which) => Some((node, Some(PseudoElement::from(which)))),
            _ => None,
        }
    }
}

/// Qué clase de caja es.
#[derive(Clone, Debug)]
pub enum BoxKind {
    /// Contiene bloques o líneas, nunca las dos cosas.
    Block,
    /// Caja en línea, como la de un `<span>`. No tiene rectángulo propio: sus trozos están en las [líneas](LayoutBox::lines) de su
    /// contenedor.
    Inline,
    /// Texto. Sus trozos también están en las líneas de su contenedor.
    Text(Box<TextData>),
    /// `<br>`.
    LineBreak,
    /// `<wbr>`: un sitio donde la línea se puede cortar.
    WordBreak,
    /// Contenedor flexible.
    Flex,
    /// Rejilla.
    Grid,
    /// Tabla, con sus títulos. Los hijos son títulos, columnas y grupos de filas.
    Table(Box<TableData>),
    /// `<caption>`.
    TableCaption,
    /// `<colgroup>`.
    TableColumnGroup,
    /// `<col>`.
    TableColumn,
    /// `<tbody>`, `<thead>` y `<tfoot>`.
    TableRowGroup,
    /// `<tr>`.
    TableRow,
    /// `<td>` y `<th>`.
    TableCell(CellSpan),
    /// Contenido que se dibuja por su cuenta: una imagen, un lienzo, una casilla.
    Replaced(Replaced),
    /// Viñeta dibujada de una lista (`disc`, `circle`…). Las que son texto son un bloque con su línea.
    Marker(MarkerShape),
}

/// Lo que se dibuja en una caja sin contenido propio.
#[derive(Clone, PartialEq, Debug)]
pub struct Replaced {
    /// Qué es.
    pub kind: ReplacedKind,
    /// Medidas naturales del contenido. Con ellas y la caja de contenido se aplica `object-fit`.
    pub natural: NaturalSize,
    /// La imagen, si sale de la hoja de estilos (`content`, `list-style-image`) y no del documento.
    pub image: Option<Arc<Image>>,
}

/// Clases de contenido reemplazado.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReplacedKind {
    /// `<img>`, `<input type=image>` o `content: url()`.
    Image,
    /// `<canvas>`.
    Canvas,
    /// `<svg>` dentro del documento.
    Svg,
    /// `<video>`.
    Video,
    /// `<iframe>`, `<object>` o `<embed>`.
    Frame,
    /// Casilla de verificación.
    Checkbox,
    /// Botón de opción.
    Radio,
    /// Deslizador.
    Range,
    /// `<progress>`.
    Progress,
    /// `<meter>`.
    Meter,
    /// Selector de color.
    ColorWell,
    /// El dibujo del botón que abre un calendario.
    Calendar,
    /// Lo mismo en un campo de hora.
    Clock,
}

/// Viñetas que se dibujan en vez de escribirse.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MarkerShape {
    /// Disco lleno.
    Disc,
    /// Circunferencia.
    Circle,
    /// Cuadrado.
    Square,
    /// Triángulo de un `<summary>` cerrado.
    DisclosureClosed,
    /// Triángulo de un `<summary>` abierto.
    DisclosureOpen,
}

/// El texto de una caja, tal como se ve.
#[derive(Clone, Debug)]
pub struct TextData {
    /// Después de juntar espacios y aplicar `text-transform`.
    pub text: Arc<str>,
    /// Con qué parte del nodo del documento se corresponde cada parte de `text`.
    pub offsets: TextOffsets,
    /// Empezaba por un espacio que se ha juntado con el último de una caja que no se parte. La línea se puede cortar aquí.
    pub(crate) starts_with_break: bool,
}

/// Filas y columnas que ocupa una celda.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CellSpan {
    /// Primera fila, contando desde cero en toda la tabla.
    pub row: u32,
    /// Primera columna.
    pub column: u32,
    /// Cuántas filas.
    pub rows: u32,
    /// Cuántas columnas.
    pub columns: u32,
}

/// Lo que tiene de especial una tabla.
#[derive(Clone, Debug, Default)]
pub struct TableData {
    /// La tabla sin sus títulos, en coordenadas de la caja: es lo que llevan el fondo y el borde.
    pub grid: Rect<Lu>,
    /// Bordes ya resueltos si `border-collapse` es `collapse`, en coordenadas de la caja y en el orden en que se pintan. Entonces ni la
    /// tabla ni sus celdas pintan los suyos.
    pub collapsed: Vec<BorderStrip>,
}

/// Un tramo recto de borde colapsado.
#[derive(Clone, Debug)]
pub struct BorderStrip {
    /// Lo que ocupa, con su grosor.
    pub rect: Rect<Lu>,
    /// Es una raya horizontal: su grosor es la altura.
    pub horizontal: bool,
    /// Estilo de línea.
    pub style: BorderStyle,
    /// Color, sin resolver todavía `currentColor`.
    pub color: Color,
    /// Caja de la que sale, para resolver `currentColor`.
    pub owner: BoxId,
}

/// Reparto en columnas (`column-count`, `column-width`).
///
/// El contenido está colocado como si fuera una sola columna muy alta, y sus cajas tienen las coordenadas de esa columna. Cada trozo
/// dice qué parte de ella se ve y cuánto hay que moverla para llevarla a su sitio.
#[derive(Clone, Debug, Default)]
pub struct Columns {
    /// Los trozos, en orden de lectura. Todo en coordenadas de la caja.
    pub slices: Vec<ColumnSlice>,
    /// Dónde va cada raya de `column-rule`.
    pub rules: Vec<Rect<Lu>>,
}

/// Una columna.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ColumnSlice {
    /// Parte de la columna continua que se ve aquí.
    pub flow: Rect<Lu>,
    /// Lo que hay que sumar a la posición continua para obtener la real.
    pub shift: Point<Lu>,
    /// Altura de la columna. Lo que sigue en la siguiente llega hasta aquí abajo aunque el corte haya quedado antes.
    pub height: Lu,
}

/// Lo que hace falta para mover una caja `sticky` sin volver a maquetar.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sticky {
    /// Distancia mínima a cada lado de la zona visible. `None` en los lados que son `auto`.
    pub insets: Sides<Option<Lu>>,
    /// Hasta dónde se puede mover su caja de borde sin salirse de su bloque contenedor, en las coordenadas de la caja desde la que se mide su
    /// posición. Si es una caja en línea, desde la que contiene todas sus líneas.
    pub limits: Rect<Lu>,
}

/// Una caja del árbol.
#[derive(Clone, Debug)]
pub struct LayoutBox {
    /// De dónde sale.
    pub source: Source,
    /// Qué es.
    pub kind: BoxKind,
    /// Su estilo. Las anónimas llevan uno heredado de su contenedor.
    pub style: Arc<ComputedStyle>,
    pub(crate) parent: Option<BoxId>,
    pub(crate) children: Vec<BoxId>,
    /// Alguna de sus hijas se coloca en una línea.
    pub(crate) has_inline: bool,
    /// Se coloca en una línea, junto a otras cosas, como una letra más.
    pub inline_level: bool,
    /// Viñeta de lista que cuelga fuera de su elemento: la coloca el bloque, y no está en el flujo.
    pub is_marker: bool,
    /// La `<legend>` que un `<fieldset>` lleva sobre su borde. La coloca él, y no está en el flujo.
    pub is_legend: bool,
    /// Es un `<fieldset>`.
    pub(crate) is_fieldset: bool,
    /// Lo que la leyenda de un `<fieldset>` sobresale de su borde superior, y que se suma a él: el borde se dibuja a media altura.
    pub(crate) legend_excess: Lu,
    /// Es un trozo de una caja en línea que un bloque ha partido: viene de otro anterior, y sigue en otro. En esos lados no lleva borde.
    pub continues: (bool, bool),
    /// Es un bloque que estaba dentro de una caja en línea y la ha partido.
    pub(crate) splits_inline: bool,
    /// La caja en línea que ha partido, o la de más adentro si son varias: el trozo que tiene delante.
    pub(crate) enclosing: Option<BoxId>,
    /// Cuánto la mueve su `position: relative`. Su sitio en el flujo es el que tendría sin esto.
    pub(crate) offset: Point<Lu>,
    /// Cuánto la mueven las cajas en línea que ha partido.
    pub(crate) carried: Point<Lu>,
    /// Es un bloque en el que no hay nada: sus márgenes se han juntado a través de él.
    pub(crate) is_collapsed: bool,
    /// Es una caja en línea y contiene una caja atómica u otra en línea con márgenes, con letras de otra altura o fuera de la línea base.
    pub(crate) is_uneven: bool,
    /// Su elemento cambia algún contador.
    pub(crate) counts: bool,
    /// Antes de sacarla del flujo su `display` era de línea. Decide dónde queda si no se le dice: junto al texto que tiene delante o debajo.
    pub(crate) was_inline: bool,
    /// Lado al que flota. `None` si no flota, aunque `float` diga otra cosa: no vale para posicionados ni para elementos flexibles.
    pub float: Option<HorizontalSide>,
    /// `overflow` horizontal y vertical que usa de verdad. El de `<html>` o `<body>` pasa a la ventana, y ellos se quedan en `visible`.
    pub overflow: [Overflow; 2],
    /// Con `width: auto` se ajusta a su contenido aunque sea un bloque, como los botones y las tablas.
    pub shrinks: bool,
    /// Lo que le toca del borde compartido en una tabla con `border-collapse: collapse`, en lugar del de su estilo.
    pub collapsed_border: Option<Sides<Lu>>,
    /// Medida automática de la caja de contenido de un control de formulario: la de un campo sale de `size`, no de lo que tiene escrito.
    pub(crate) auto_size: Size<Option<Lu>>,
    /// Dónde va el contenido si sobra altura: centrado en los botones, y lo que diga `align-content` en los demás bloques.
    pub(crate) content_edge: Edge,
    /// Va ahí aunque no quepa y se salga por arriba: el texto de un campo, y lo que diga `unsafe`. Lo demás se queda arriba, donde se puede llegar.
    pub(crate) content_spills: bool,
    /// Qué se ve en él, si es un campo de una línea. Aunque su estilo diga `overflow: clip`, lo de dentro se mueve para que se vea el cursor.
    pub(crate) field: Option<FieldText>,
    /// Por dónde le ha pedido quien la contiene que recorte sus líneas.
    pub(crate) trimmed: Trim,
    /// Lo que el texto de una lista desplegable se separa del borde. No es relleno: `getComputedStyle` no lo ve.
    pub(crate) content_indent: Lu,
    /// Caja de borde. Ver las [coordenadas](LayoutTree#coordenadas).
    pub rect: Rect<Lu>,
    /// Márgenes usados. Los `auto` ya tienen su valor.
    pub margin: Sides<Lu>,
    /// Anchos de borde usados.
    pub border: Sides<Lu>,
    /// Rellenos usados.
    pub padding: Sides<Lu>,
    /// En un bloque que contiene bloques, donde empezaría lo siguiente después del último margen, desde su borde de arriba.
    pub(crate) flow_end: Option<Lu>,
    /// Lo que ocupan las pistas de una rejilla, haya algo en ellas o no.
    pub(crate) grid_area: Option<Rect<Lu>>,
    /// Las columnas y las filas de una rejilla.
    pub grid_tracks: Option<Box<(TrackList, TrackList)>>,
    /// Las pistas que usa de la rejilla que la contiene. Se las da ella.
    pub(crate) lent: Option<Arc<Lent>>,
    /// Líneas de texto, si contiene líneas. En coordenadas de su caja de borde.
    pub lines: Vec<Line>,
    /// En qué parte de las líneas está cada caja.
    pub(crate) places: Places,
    /// Todo lo que se puede llegar a ver desplazando su contenido, medido desde la esquina de su caja de relleno, que siempre queda
    /// dentro. Lo tienen todas las cajas, también las que no recortan: `scrollWidth` pregunta por cualquiera.
    pub scrollable: Rect<Lu>,
    /// Todo lo que ocupa con lo que lleva dentro y no ha recortado, aunque se salga, en las coordenadas de su caja de borde. Fuera de aquí no hay
    /// nada suyo que pintar ni que pulsar, sin contar sombras ni contornos, salvo lo que está colocado respecto a otra caja de más arriba.
    pub extent: Rect<Lu>,
    /// Si su contenido va en columnas.
    pub columns: Option<Box<Columns>>,
    /// Lo que ha tenido que bajar un bloque por los flotantes: por `clear`, o porque no cabía a su lado.
    pub(crate) pushed: Lu,
    /// Si es `position: sticky`.
    pub sticky: Option<Box<Sticky>>,
    pub(crate) traits: Traits,
    /// Dónde habría quedado, si está fuera del flujo.
    pub(crate) resting: Option<Box<StaticPosition>>,
    /// Lo que se ve de ella y de lo que lleva dentro, para saber hasta dónde se puede desplazar quien la contiene.
    pub(crate) seen: Rect<Lu>,
}

/// Lo que se ve en un campo de una línea.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FieldText {
    /// Lo escrito, o nada.
    Value,
    /// Lo escrito, y se está escribiendo en él: no se recorta con puntos suspensivos.
    Typing,
    /// El texto de ejemplo.
    Hint,
}

/// Una línea de texto.
#[derive(Clone, Debug, Default)]
pub struct Line {
    /// La caja de línea: a lo ancho, lo que deja libre el contenedor y los flotantes; a lo alto, su altura de línea.
    pub rect: Rect<Lu>,
    /// Altura de la línea base.
    pub baseline: Lu,
    /// Dónde empieza lo que hay en ella y cuánto ocupa a lo ancho, con sus márgenes y sin los espacios que cuelgan al final.
    pub filled: (Lu, Lu),
    /// Acaba en espacios que cuelgan.
    pub(crate) hangs: bool,
    /// Lo que contiene, **de izquierda a derecha** tal como se ve. Cada caja en línea va delante de lo que lleva dentro.
    pub items: Vec<LineItem>,
    /// Lo que tapan los puntos suspensivos de `text-overflow`, tal como habría quedado. No se pinta, pero cuenta para `scrollWidth` y para
    /// `getClientRects`, y así saben las páginas que hay texto que no se ve.
    pub concealed: Vec<LineItem>,
}

impl Line {
    /// Los estilos de lo que no se pinta con el de su caja.
    pub(crate) fn styles_mut(&mut self) -> impl Iterator<Item = &mut Arc<ComputedStyle>> {
        self.items.iter_mut().chain(&mut self.concealed).filter_map(|item| match item {
            LineItem::Text(text) => text.style.as_mut(),
            _ => None,
        })
    }

    /// Mueve la línea con todo lo que contiene, menos las cajas atómicas, que tienen su propia posición.
    pub(crate) fn translate(&mut self, by: Point<Lu>) {
        self.rect = self.rect.translate(by);
        self.baseline += by.y;
        self.filled.0 += by.x;
        for item in self.items.iter_mut().chain(&mut self.concealed) {
            match item {
                LineItem::Text(text) => {
                    text.rect = text.rect.translate(by);
                    text.baseline += by.y;
                }
                LineItem::Inline(fragment) => fragment.rect = fragment.rect.translate(by),
                LineItem::Atomic(_) => {}
            }
        }
    }
}

/// Algo colocado en una línea.
#[derive(Clone, Debug)]
pub enum LineItem {
    /// Un trozo de texto.
    Text(TextFragment),
    /// El trozo de una caja en línea que cae en esta línea.
    Inline(InlineFragment),
    /// Una caja que se coloca como si fuera una letra: `inline-block`, una imagen… Su posición está en su [`LayoutBox`].
    Atomic(BoxId),
}

/// Trozo de una caja en línea.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct InlineFragment {
    /// La caja.
    pub id: BoxId,
    /// Su borde, en coordenadas del contenedor de la línea.
    pub rect: Rect<Lu>,
    /// Lleva el borde y el relleno de la izquierda. Una caja partida entre dos líneas solo los tiene en sus extremos.
    pub has_left: bool,
    /// Lleva el borde y el relleno de la derecha.
    pub has_right: bool,
    /// Cuántos de los elementos que siguen en la línea están dentro de ella.
    pub inside: u32,
}

/// Por qué está ahí un trozo de texto.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TextRole {
    /// Es texto del documento o generado.
    #[default]
    Content,
    /// El guion que se añade al partir una palabra.
    Hyphen,
    /// Los puntos suspensivos de `text-overflow` o de `-webkit-line-clamp`.
    Ellipsis,
}

/// Trozo de texto en una línea, todo él en un solo sentido.
#[derive(Clone, Debug)]
pub struct TextFragment {
    /// La caja de texto. Su padre dice qué decoraciones le tocan.
    pub id: BoxId,
    /// Lo que ocupa: a lo ancho, sus letras; a lo alto, lo que sube y baja la fuente principal. Es lo que dan `getClientRects` y la
    /// selección, y no depende de `line-height`. En coordenadas del contenedor de la línea.
    pub rect: Rect<Lu>,
    /// Altura de la línea base.
    pub baseline: Lu,
    /// Qué parte de [`TextData::text`] es, en bytes. Vacío si no es del documento.
    pub range: Range<u32>,
    /// Si se lee de derecha a izquierda.
    pub rtl: bool,
    /// Por qué está.
    pub role: TextRole,
    /// Los glifos, en el orden en que se ven. El lápiz empieza en el borde izquierdo de `rect`.
    pub runs: Vec<GlyphRun>,
    /// Estilo con el que se pinta, si `::first-line` le da otro que no es el de su caja.
    pub style: Option<Arc<ComputedStyle>>,
}

/// Glifos seguidos de una misma fuente.
#[derive(Clone)]
pub struct GlyphRun {
    /// Fuente, ya con su tamaño.
    pub font: Arc<Font>,
    /// Glifos de izquierda a derecha. Los avances ya incluyen `letter-spacing`, `word-spacing` y el justificado, y los `cluster` son bytes de
    /// [`TextData::text`].
    pub glyphs: Vec<Glyph>,
}

impl std::fmt::Debug for GlyphRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlyphRun").field("size", &self.font.size()).field("glyphs", &self.glyphs.len()).finish()
    }
}

impl LayoutBox {
    /// Una caja sin medidas ni sitio.
    pub fn new(source: Source, kind: BoxKind, style: Arc<ComputedStyle>) -> LayoutBox {
        LayoutBox {
            source,
            kind,
            style,
            parent: None,
            children: Vec::new(),
            has_inline: false,
            counts: false,
            inline_level: false,
            is_marker: false,
            is_legend: false,
            is_fieldset: false,
            legend_excess: Lu::ZERO,
            continues: (false, false),
            splits_inline: false,
            enclosing: None,
            offset: Point::default(),
            carried: Point::default(),
            is_collapsed: false,
            is_uneven: false,
            was_inline: false,
            float: None,
            overflow: [Overflow::Visible; 2],
            shrinks: false,
            flow_end: None,
            grid_area: None,
            grid_tracks: None,
            lent: None,
            collapsed_border: None,
            auto_size: Size::new(None, None),
            content_edge: Edge::Start,
            content_spills: false,
            field: None,
            trimmed: Trim::default(),
            content_indent: Lu::ZERO,
            rect: Rect::default(),
            margin: Sides::default(),
            border: Sides::default(),
            padding: Sides::default(),
            lines: Vec::new(),
            places: Places::default(),
            scrollable: Rect::default(),
            extent: Rect::default(),
            columns: None,
            pushed: Lu::ZERO,
            sticky: None,
            traits: Traits::default(),
            resting: None,
            seen: Rect::default(),
        }
    }

    /// Es un `<fieldset>`.
    pub fn is_fieldset(&self) -> bool {
        self.is_fieldset
    }

    /// Lo que la leyenda de un `<fieldset>` sobresale de su borde superior. `border.top` lo incluye.
    pub fn legend_excess(&self) -> Lu {
        self.legend_excess
    }

    /// Una viñeta que cuelga fuera o una leyenda: está entre los hijos, pero no en el flujo.
    pub(crate) fn is_apart(&self) -> bool {
        self.is_marker || self.is_legend
    }

    /// Caja en la que está dentro del árbol. No siempre es la que decide su posición.
    pub fn parent(&self) -> Option<BoxId> {
        self.parent
    }

    /// Cajas que contiene, en el orden del documento.
    pub fn children(&self) -> &[BoxId] {
        &self.children
    }

    /// Es la ventana, o cuelga directamente de ella: el elemento raíz y lo que está en la capa superior.
    pub(crate) fn is_topmost(&self) -> bool {
        self.parent.is_none_or(|p| p == BoxId(0))
    }

    /// Está hecha de trozos repartidos por las líneas de su contenedor y no tiene rectángulo propio.
    pub fn is_fragmented(&self) -> bool {
        matches!(self.kind, BoxKind::Inline | BoxKind::Text(_) | BoxKind::LineBreak | BoxKind::WordBreak)
    }

    /// Su `position`. Los textos llevan el estilo de su elemento, pero nunca están posicionados.
    pub fn position(&self) -> PositionScheme {
        if matches!(self.kind, BoxKind::Text(_)) { PositionScheme::Static } else { *self.style.position() }
    }

    /// `position` no es `static`.
    pub fn is_positioned(&self) -> bool {
        self.position() != PositionScheme::Static
    }

    /// `position: absolute` o `fixed`.
    pub fn is_out_of_flow(&self) -> bool {
        self.position().is_out_of_flow()
    }

    /// Se puede desplazar su contenido, aunque sea solo desde un programa.
    pub fn is_scroll_container(&self) -> bool {
        self.overflow.iter().any(|o| o.is_scrollable())
    }

    /// Lo de dentro se puede mover, aunque para la maquetación no cuente como caja con barra.
    pub fn can_scroll(&self) -> bool {
        self.field.is_some() || self.is_scroll_container()
    }

    /// Recorta lo que se sale de ella, por lo menos en un eje.
    pub fn clips(&self) -> bool {
        self.overflow.iter().any(|o| *o != Overflow::Visible) || self.style.contain().contains(Contain::PAINT)
    }

    /// Le afectan las transformaciones: no a las cajas en línea ni a las columnas de las tablas (CSS Transforms 1 §3).
    pub fn is_transformable(&self) -> bool {
        !self.is_fragmented() && !matches!(self.kind, BoxKind::TableColumn | BoxKind::TableColumnGroup)
    }

    /// Tiene alguna transformación.
    pub fn is_transformed(&self) -> bool {
        let s = &*self.style;
        self.is_transformable()
            && !(s.transform().is_empty()
                && s.translate().is_keyword()
                && s.rotate().is_keyword()
                && s.scale().is_keyword())
    }

    /// Es el bloque contenedor de todos sus descendientes posicionados, también de los fijos (CSS Transforms 1 §3, Filter Effects 1 §5).
    pub fn contains_fixed(&self) -> bool {
        let s = &*self.style;
        let is_filtered = !s.filter().is_empty() || !s.backdrop_filter().is_empty();
        s.contains_fixed() && (is_filtered || self.is_transformable())
    }

    /// Es el bloque contenedor de sus descendientes con `position: absolute`.
    pub fn contains_absolute(&self) -> bool {
        self.is_positioned() || self.contains_fixed()
    }

    /// La caja de borde en sus propias coordenadas: el origen está en la esquina.
    pub fn border_box(&self) -> Rect<Lu> {
        Rect::from_parts(Point::default(), self.rect.size())
    }

    /// La caja de relleno en sus propias coordenadas.
    pub fn padding_box(&self) -> Rect<Lu> {
        self.border_box().inset(self.border)
    }

    /// Por dónde se ve lo que se desplaza en ella, en sus propias coordenadas: la caja de relleno. En un campo de una línea es menos: a lo ancho,
    /// su contenido, y a lo alto, la línea.
    pub fn view_box(&self) -> Rect<Lu> {
        let all = self.padding_box();
        let Some(field) = self.field else { return all };
        let content = self.content_box();
        let tall = self.lines.first().map_or(all, |line| match (field, line.items.first()) {
            // El texto de ejemplo no mide lo que la línea: se apoya en ella y tiene su propia altura.
            (FieldText::Hint, Some(LineItem::Text(text))) => text.rect,
            _ => line.rect,
        });
        let (top, bottom) = (all.y.max(tall.y), all.bottom().min(tall.bottom()));
        Rect::new(content.x, top, content.width, (bottom - top).non_negative())
    }

    /// La caja de contenido en sus propias coordenadas.
    pub fn content_box(&self) -> Rect<Lu> {
        self.padding_box().inset(self.padding)
    }

    /// Donde van el fondo y el borde, en sus propias coordenadas. En una tabla con título no es toda la caja.
    pub fn decorated_box(&self) -> Rect<Lu> {
        if let BoxKind::Table(table) = &self.kind { table.grid } else { self.border_box() }
    }
}

impl LayoutTree {
    /// Un identificador cualquiera, para pruebas que no miran el árbol.
    #[cfg(test)]
    pub(crate) fn any_id() -> BoxId {
        BoxId(0)
    }

    /// Un árbol con una sola caja, la de la ventana.
    pub fn new(document: NodeId, viewport: Size<Lu>, style: Arc<ComputedStyle>) -> LayoutTree {
        let mut root = LayoutBox::new(Source::Viewport(document), BoxKind::Block, style);
        root.rect = Rect::from_parts(Point::default(), viewport);
        root.scrollable = root.rect;
        root.overflow = [Overflow::Auto; 2];
        LayoutTree::of(root)
    }

    /// Un árbol cuya raíz es esa caja.
    pub(crate) fn of(root: LayoutBox) -> LayoutTree {
        LayoutTree {
            boxes: vec![root],
            of_node: NodeMap::new(),
            serial: next_serial(),
            memos: Vec::new(),
            is_numbered: false,
            has_loose_counts: false,
            contents: HashSet::default(),
            has_trims: false,
            scale: 1.0,
            adrift: Vec::new(),
            pegged: Vec::new(),
            has_query_boxes: false,
            stale: Vec::new(),
            letters: Vec::new(),
            anchored: Vec::new(),
            waiting: Vec::new(),
        }
    }

    /// Lo que se deja en el sitio de un árbol mientras otro trabaja con él.
    pub(crate) fn nothing() -> LayoutTree {
        LayoutTree {
            boxes: Vec::new(),
            of_node: NodeMap::new(),
            serial: 0,
            memos: Vec::new(),
            is_numbered: false,
            has_loose_counts: false,
            contents: HashSet::default(),
            has_trims: false,
            scale: 1.0,
            adrift: Vec::new(),
            pegged: Vec::new(),
            has_query_boxes: false,
            stale: Vec::new(),
            letters: Vec::new(),
            anchored: Vec::new(),
            waiting: Vec::new(),
        }
    }

    /// Ya no es el mismo árbol para lo que se guarda fuera de él.
    pub(crate) fn renew(&mut self) {
        self.serial = next_serial();
    }

    /// La caja de la ventana, de la que cuelgan todas.
    pub fn root(&self) -> BoxId {
        BoxId(0)
    }

    /// Alguna caja puede ser contenedor de consultas.
    pub fn has_query_boxes(&self) -> bool {
        self.has_query_boxes
    }

    /// Cuántas cajas hay.
    pub fn len(&self) -> usize {
        self.boxes.len()
    }

    /// Verdadero si el documento no genera ninguna caja.
    pub fn is_empty(&self) -> bool {
        self.boxes.len() == 1
    }

    /// Todas las cajas. Un padre va siempre antes que sus hijos.
    pub fn ids(&self) -> impl DoubleEndedIterator<Item = BoxId> + use<> {
        (0..self.boxes.len() as u32).map(BoxId)
    }

    /// Olvida los elementos que ya no existen.
    pub fn forget_freed(&mut self, is_alive: impl Fn(&NodeId) -> bool) {
        self.contents.retain(is_alive);
    }

    /// Cambia los estilos de las cajas de `changed` por los de ahora, sin mover nada. Solo vale si lo que ha cambiado no influye en las medidas: un
    /// color, un `z-index`. Tienen que estar todos los elementos a los que les ha cambiado, ellos o alguno de sus pseudoelementos.
    pub fn refresh_styles(&mut self, document: &Document, styles: &dyn StyleSource, changed: &[NodeId]) -> Restyled {
        let mut done = Restyled::default();
        if changed.is_empty() {
            return done;
        }
        // Las cajas de sus pseudoelementos y las de su texto están dentro de la suya, menos en estos casos.
        let is_backdrop = |id: &BoxId| matches!(self[*id].source, Source::Pseudo(_, Pseudo::Backdrop));
        let has_backdrops = self[self.root()].children.iter().any(is_backdrop);
        // Lo de dentro de un dibujo tampoco tiene caja, pero no se la ha dejado a nadie.
        let is_contents = |style: &Arc<ComputedStyle>| *style.display() == Display::Contents;
        let is_apart = |node: NodeId| {
            has_backdrops && styles.pseudo(node, Pseudo::Backdrop).is_some()
                || !self.contents.is_empty() && styles.style(node).is_some_and(is_contents)
        };
        if changed.len() > self.boxes.len() / 8 || changed.iter().any(|node| is_apart(*node)) {
            for id in self.ids() {
                let own = self.own_style(id, document, styles).filter(|own| !Arc::ptr_eq(own, self.base_style(id)));
                if let Some(own) = own {
                    self.restyle(id, own, document, styles, &mut done);
                }
            }
        } else {
            let root = document.document_element(document.root());
            for node in changed {
                // La ventana hereda del elemento raíz.
                let viewport = (root == Some(*node)).then_some(self.root());
                let own: Vec<BoxId> = viewport.into_iter().chain(self.boxes_of(*node).iter().copied()).collect();
                for id in own {
                    if let Some(own) = self.own_style(id, document, styles) {
                        self.restyle(id, own, document, styles, &mut done);
                    }
                }
            }
        }
        if !self.stale.is_empty() {
            overflow::finish_stale(self);
        }
        done
    }

    /// El estilo que le toca a una caja, si no lo saca de la que la contiene.
    fn own_style(&self, id: BoxId, document: &Document, styles: &dyn StyleSource) -> Option<Arc<ComputedStyle>> {
        match self[id].source {
            Source::Element(node) => styles.style(node).cloned(),
            Source::Pseudo(node, which) => styles.pseudo(node, which).cloned(),
            Source::Text(node) => document.flat_parent(node).and_then(|parent| styles.style(parent)).cloned(),
            Source::Viewport(node) => {
                let root = document.document_element(node).and_then(|root| styles.style(root));
                root.map(|style| Arc::new(ComputedStyle::inheriting(style)))
            }
            Source::Generated(_) | Source::Anonymous => None,
        }
    }

    /// Cambia el estilo de una caja y el de las de dentro que no son de otro elemento.
    fn restyle(
        &mut self,
        id: BoxId,
        new: Arc<ComputedStyle>,
        document: &Document,
        styles: &dyn StyleSource,
        done: &mut Restyled,
    ) {
        let (place, matrix) = (stacking::rank(self, id), self.transform(id));
        let port = self.port(id);
        let before = self.base_style(id).clone();
        // Lo generado dentro de una caja anclada comparte su estilo de antes de colocarla.
        let base = new.clone();
        let new = anchored::restyled(self, id, new);
        self[id].style = new;
        done.boxes.push(id);
        let is_turned = self.transform(id) != matrix;
        done.is_moved |= is_turned || self.port(id) != port;
        done.is_reordered |= stacking::rank(self, id) != place;
        if is_turned {
            done.is_turned = true;
            // No mueve a las demás, pero puede cambiar hasta dónde se desplaza lo que la contiene.
            self.stale.extend(overflow::target(self, id));
        }
        let b = &mut self[id];
        for line in &mut b.lines {
            // Los puntos suspensivos se pintan con el de la caja en la que están las líneas.
            line.styles_mut().for_each(|style| *style = b.style.clone());
        }
        for i in 0..self[id].children.len() {
            let child = self[id].children[i];
            if matches!(self[child].source, Source::Element(_)) {
                continue;
            }
            let new = self.own_style(child, document, styles).unwrap_or_else(|| {
                // Lo generado sin reglas propias comparte el de la caja que lo contiene; lo anónimo lo hereda.
                let is_shared = Arc::ptr_eq(&self[child].style, &before);
                if is_shared { base.clone() } else { Arc::new(ComputedStyle::inheriting(&base)) }
            });
            self.restyle(child, new, document, styles, done);
        }
    }

    /// Añade una caja como última hija de otra.
    pub fn push(&mut self, parent: BoxId, mut child: LayoutBox) -> BoxId {
        let id = BoxId(u32::try_from(self.boxes.len()).expect("caben 2^32 cajas"));
        child.parent = Some(parent);
        if let Source::Element(node) | Source::Text(node) = child.source {
            match self.of_node.get_mut(node) {
                Some(list) => list.push(id),
                None => {
                    self.of_node.insert(node, vec![id]);
                }
            }
        }
        self.boxes.push(child);
        self[parent].children.push(id);
        self[parent].has_inline |= self[id].inline_level;
        id
    }

    /// Los elementos que se ven como una sola pieza, como una imagen, o que la tienen dentro.
    pub fn replaced_elements(&self) -> impl Iterator<Item = NodeId> {
        self.boxes.iter().filter_map(|b| match (&b.kind, b.source) {
            (BoxKind::Replaced(_), Source::Element(node)) => Some(node),
            _ => None,
        })
    }

    /// Las cajas de un nodo, en orden. Casi siempre hay una; varias si un bloque parte una caja en línea, y ninguna con `display: none`
    /// o `display: contents`.
    pub fn boxes_of(&self, node: NodeId) -> &[BoxId] {
        self.of_node.get(node).map_or(&[], Vec::as_slice)
    }

    /// La primera caja de un nodo.
    pub fn box_of(&self, node: NodeId) -> Option<BoxId> {
        self.boxes_of(node).first().copied()
    }

    /// El nodo del que sale una caja; en las anónimas, el de la más cercana que las contiene.
    pub fn node_of(&self, id: BoxId) -> NodeId {
        let mut at = id;
        loop {
            match self[at].source {
                Source::Viewport(node)
                | Source::Element(node)
                | Source::Pseudo(node, _)
                | Source::Text(node)
                | Source::Generated(node) => return node,
                Source::Anonymous => at = self[at].parent.unwrap_or(self.root()),
            }
        }
    }

    /// Los antepasados de una caja, del más cercano a la raíz.
    pub fn ancestors(&self, id: BoxId) -> impl Iterator<Item = BoxId> + '_ {
        std::iter::successors(self[id].parent, |a| self[*a].parent)
    }

    /// Las cajas en línea que ha partido un bloque, de dentro afuera. Para la página siguen siendo sus antepasados: se mueve, se apila y se
    /// transparenta con ellas.
    pub fn enclosing_inlines(&self, id: BoxId) -> impl Iterator<Item = BoxId> + '_ {
        std::iter::successors(self[id].enclosing, |inline| self[*inline].parent.filter(|p| self[*p].is_fragmented()))
    }

    /// Los antepasados de una caja según el documento, con las cajas en línea que ha partido.
    pub fn flow_ancestors(&self, id: BoxId) -> impl Iterator<Item = BoxId> + '_ {
        std::iter::successors(self[id].enclosing.or(self[id].parent), |a| self[*a].enclosing.or(self[*a].parent))
    }

    /// La caja desde la que se mide su posición: el antepasado más cercano que no está hecho de trozos. `None` en la raíz.
    pub fn container(&self, id: BoxId) -> Option<BoxId> {
        self.ancestors(id).find(|a| !self[*a].is_fragmented())
    }

    /// Todos los trozos en los que han partido una caja en línea los bloques que tiene dentro. El primero la representa.
    pub(crate) fn pieces_of(&self, inline: BoxId) -> &[BoxId] {
        if self[inline].continues == (false, false) {
            return &[];
        }
        let all = self.boxes_of(self.node_of(inline));
        let container = self.whole_container(inline);
        let is_beside = |piece: &BoxId| self.whole_container(*piece) == container;
        if all.first().is_none_or(is_beside) && all.last().is_none_or(is_beside) {
            return all;
        }
        // Se está rehaciendo una parte y la caja se ha mudado: hasta que se rehaga el sitio que ha dejado, también está allí.
        let at = all.partition_point(|piece| *piece < inline);
        let from = all[..at].iter().rposition(|piece| !is_beside(piece)).map_or(0, |last| last + 1);
        let to = all[at..].iter().position(|piece| !is_beside(piece)).map_or(all.len(), |first| at + first);
        &all[from..to]
    }

    /// La caja que contiene todas las líneas de una caja en línea, aunque un bloque la haya partido.
    pub(crate) fn whole_container(&self, inline: BoxId) -> Option<BoxId> {
        let lines = self.container(inline)?;
        if self[inline].continues == (false, false) { Some(lines) } else { self[lines].parent }
    }

    /// El bloque contenedor: el que decide su posición, sus porcentajes y qué recortes y desplazamientos le afectan. Puede ser una caja en
    /// línea posicionada. `None` en la raíz.
    pub fn containing_block(&self, id: BoxId) -> Option<BoxId> {
        let found = match self[id].position() {
            PositionScheme::Fixed => self.flow_ancestors(id).find(|a| self[*a].contains_fixed()).or(Some(self.root())),
            PositionScheme::Absolute => {
                self.flow_ancestors(id).find(|a| self[*a].contains_absolute()).or(Some(self.root()))
            }
            _ => self.container(id),
        };
        let found = found.filter(|_| id != self.root())?;
        Some(self.pieces_of(found).first().copied().unwrap_or(found))
    }

    /// La caja con barra más cercana que desplaza a esta, siguiendo los bloques contenedores: un hijo absoluto se escapa de una caja con
    /// barra que no sea su contenedor.
    pub fn scroller(&self, id: BoxId) -> Option<BoxId> {
        std::iter::successors(self.containing_block(id), |b| self.containing_block(*b))
            .find(|b| self[*b].is_scroll_container())
    }

    /// Posición de la esquina de su caja de borde en el documento, sin desplazamientos ni transformaciones.
    pub fn position(&self, id: BoxId) -> Point<Lu> {
        self.position_in(id, self.root())
    }

    /// Lo mismo, desde la esquina de la caja de borde de un antepasado que no sea una caja en línea.
    pub fn position_in(&self, id: BoxId, ancestor: BoxId) -> Point<Lu> {
        let mut at = Some(id).filter(|i| !self[*i].is_fragmented()).or_else(|| self.container(id));
        let mut sum = Point::default();
        while let Some(b) = at.filter(|b| *b != ancestor) {
            sum = sum + self[b].rect.origin();
            at = self.container(b);
        }
        sum
    }

    /// Lo que ocupa una caja en su contenedor sin contar lo que la mueve su propio `position: relative`.
    pub(crate) fn resting_rect(&self, id: BoxId) -> Rect<Lu> {
        self[id].rect.translate(-self[id].offset)
    }

    /// Cuántos puntos de la pantalla hay en cada píxel de la página. De eso depende hasta dónde se puede desplazar cada caja.
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
    }

    /// Valores que puede tomar el desplazamiento de una caja: el menor y el mayor de cada eje. Con texto de derecha a izquierda los hay negativos.
    ///
    /// Lo que hay y lo que se ve se cuentan en puntos enteros de la pantalla, como en Chromium. Así, al llegar al final, `scrollTop` más
    /// `clientHeight` dan `scrollHeight`, que es en lo que se fijan las páginas que cargan más al acabarse una lista.
    pub fn scroll_range(&self, id: BoxId) -> (Point<Lu>, Point<Lu>) {
        let b = &self[id];
        let on_pixel = |x: Lu, y: Lu| on_pixel(Point::new(x, y), self.scale);
        let view = on_pixel(b.padding_box().width, b.padding_box().height);
        let (start, end) =
            (on_pixel(b.scrollable.x, b.scrollable.y), on_pixel(b.scrollable.right(), b.scrollable.bottom()));
        let axis = |start: Lu, end: Lu, size: Lu, scrolls: bool| {
            if scrolls { (start.min(Lu::ZERO), (end - size).max(Lu::ZERO)) } else { (Lu::ZERO, Lu::ZERO) }
        };
        let (x0, x1) = axis(start.x, end.x, view.x, b.overflow[0].is_scrollable() || b.field.is_some());
        let (y0, y1) = axis(start.y, end.y, view.y, b.overflow[1].is_scrollable());
        (Point::new(x0, y0), Point::new(x1, y1))
    }

    /// Desplazamiento de una caja con barra, ajustado a lo que hoy es posible.
    pub fn scroll_offset(&self, id: BoxId, scroll: &ScrollOffsets) -> Point<Lu> {
        if self[id].can_scroll() { self.possible(id, scroll.get(self.node_of(id))) } else { Point::default() }
    }

    /// Lo mismo, sin redondear: por dónde la lleva la persona.
    pub fn exact_offset(&self, id: BoxId, scroll: &ScrollOffsets) -> Point<Lu> {
        if self[id].can_scroll() { self.possible(id, scroll.exact(self.node_of(id))) } else { Point::default() }
    }

    fn possible(&self, id: BoxId, wanted: Point<Lu>) -> Point<Lu> {
        let (min, max) = self.scroll_range(id);
        Point::new(wanted.x.clamp(min.x, max.x), wanted.y.clamp(min.y, max.y))
    }

    /// Transformación propia de una caja, en las coordenadas de su caja de borde y con el origen ya aplicado. `None` si no tiene.
    pub fn transform(&self, id: BoxId) -> Option<Matrix4> {
        let b = &self[id];
        if !b.is_transformed() {
            return None;
        }
        let s = &*b.style;
        let reference = match s.transform_box() {
            TransformBox::ContentBox | TransformBox::FillBox => b.content_box(),
            _ => b.border_box(),
        }
        .to_f32();
        let m = combined_matrix(s.translate(), s.rotate(), s.scale(), s.transform(), reference.size());
        let origin = s.transform_origin();
        let x = f64::from(reference.x + origin.x.resolve(reference.width));
        let y = f64::from(reference.y + origin.y.resolve(reference.height));
        Some(around(&m, x, y, origin.z.0.into()))
    }

    /// Perspectiva que una caja impone a sus hijas transformadas, en las coordenadas de su caja de borde.
    pub fn perspective(&self, id: BoxId) -> Option<Matrix4> {
        let b = &self[id];
        let NoneOr::Value(distance) = b.style.perspective() else { return None };
        if !b.is_transformable() {
            return None;
        }
        let (size, origin) = (b.border_box().to_f32().size(), b.style.perspective_origin());
        let (x, y) = (origin.x.resolve(size.width), origin.y.resolve(size.height));
        Some(around(&Matrix4::perspective(distance.0.into()), x.into(), y.into(), 0.0))
    }
}

/// `m` aplicada alrededor de un punto.
fn around(m: &Matrix4, x: f64, y: f64, z: f64) -> Matrix4 {
    Matrix4::translate(x, y, z).then_inner(m).then_inner(&Matrix4::translate(-x, -y, -z))
}

fn next_serial() -> u64 {
    static TREES: AtomicU64 = AtomicU64::new(1);
    TREES.fetch_add(1, Ordering::Relaxed)
}

impl Index<BoxId> for LayoutTree {
    type Output = LayoutBox;
    fn index(&self, id: BoxId) -> &LayoutBox {
        &self.boxes[id.index()]
    }
}

impl IndexMut<BoxId> for LayoutTree {
    fn index_mut(&mut self, id: BoxId) -> &mut LayoutBox {
        &mut self.boxes[id.index()]
    }
}
