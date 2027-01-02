//! Lo que `save` guarda y `restore` recupera, y el lienzo que lo usa.

use super::*;

#[derive(Clone)]
pub(super) struct State {
    pub(super) transform: Affine,
    pub(super) clip: Option<Clip>,
    pub(super) fill: Ink,
    pub(super) stroke: Ink,
    pub(super) line: Stroke,
    pub(super) alpha: f32,
    pub(super) blend: BlendMode,
    pub(super) shadow_color: Color,
    pub(super) shadow_blur: f32,
    pub(super) shadow_offset: Point,
    pub(super) font: Option<CanvasFont>,
    pub(super) align: &'static str,
    pub(super) baseline: &'static str,
    pub(super) direction: &'static str,
    pub(super) letter_spacing: (f32, Rc<str>),
    pub(super) word_spacing: (f32, Rc<str>),
    pub(super) kerning: &'static str,
    /// `fontStretch` y `fontVariantCaps`: al poner `font` toman lo que diga.
    pub(super) stretch: &'static str,
    pub(super) caps: &'static str,
    pub(super) rendering: &'static str,
    pub(super) lang: Rc<str>,
    pub(super) filters: Vec<Filter>,
    pub(super) filter: Rc<str>,
    pub(super) is_smooth: bool,
    pub(super) quality: &'static str,
}

impl Default for State {
    fn default() -> State {
        State {
            transform: Affine::IDENTITY,
            clip: None,
            fill: Ink::Color(Color::BLACK),
            stroke: Ink::Color(Color::BLACK),
            line: Stroke { miter_limit: 10.0, ..Stroke::new(1.0) },
            alpha: 1.0,
            blend: BlendMode::SourceOver,
            shadow_color: Color::TRANSPARENT,
            shadow_blur: 0.0,
            shadow_offset: Point::new(0.0, 0.0),
            font: None,
            align: "start",
            baseline: "alphabetic",
            direction: "inherit",
            letter_spacing: (0.0, "0px".into()),
            word_spacing: (0.0, "0px".into()),
            kerning: "auto",
            stretch: "normal",
            caps: "normal",
            rendering: "auto",
            lang: "inherit".into(),
            filters: Vec::new(),
            filter: "none".into(),
            is_smooth: true,
            quality: "low",
        }
    }
}

impl State {
    pub(super) fn sampling(&self) -> Sampling {
        match (self.is_smooth, self.quality) {
            (false, _) => Sampling::Nearest,
            (true, "low") => Sampling::Bilinear,
            _ => Sampling::Smooth,
        }
    }

    pub(super) fn shadow(&self) -> Option<Shadow> {
        let has = !self.shadow_color.is_transparent()
            && (self.shadow_blur > 0.0 || self.shadow_offset != Point::new(0.0, 0.0));
        has.then(|| Shadow {
            offset: self.shadow_offset,
            sigma: self.shadow_blur / 2.0,
            spread: 0.0,
            color: self.shadow_color,
            only: true,
        })
    }
}

/// Si lo que se dibuja en un contexto hay que llevarlo a otro sitio.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Link {
    None,
    Idle,
    /// Se mandará al acabar lo que se está ejecutando.
    Due,
}

/// El contexto de un lienzo.
pub(super) struct Context2D {
    pub(super) element: Held,
    /// Lo que da `canvas`: el elemento, o el `OffscreenCanvas` que lo lleva dentro.
    pub(super) owner: Object,
    /// Lo que se dibuje hay que mandárselo al lienzo de una página, y si ya está pedido.
    pub(super) link: Cell<Link>,
    pub(super) sheet: Rc<RefCell<Sheet>>,
    pub(super) epoch: Cell<u32>,
    pub(super) state: RefCell<State>,
    pub(super) saved: RefCell<Vec<State>>,
    pub(super) pen: RefCell<Pen>,
}

impl Trace for Context2D {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.element.trace(tracer);
        self.owner.trace(tracer);
        for state in self.saved.borrow().iter().chain([&*self.state.borrow()]) {
            for ink in [&state.fill, &state.stroke] {
                if let Some(object) = ink.object() {
                    object.trace(tracer);
                }
            }
        }
    }
}

impl NativeData for Context2D {
    fn class_name(&self) -> &'static str {
        "CanvasRenderingContext2D"
    }
}

impl HasPen for Context2D {
    const NAME: &'static str = "CanvasRenderingContext2D";
    fn pen(&self, work: impl FnOnce(&mut Pen)) {
        self.fresh();
        let mut pen = self.pen.borrow_mut();
        pen.enter(self.state.borrow().transform);
        work(&mut pen);
    }
}

impl Context2D {
    /// Si han cambiado las medidas del lienzo, todo vuelve al principio.
    pub(super) fn fresh(&self) {
        let epoch = self.sheet.borrow().epoch;
        if self.epoch.replace(epoch) != epoch {
            self.reset();
        }
    }

    pub(super) fn reset(&self) {
        *self.state.borrow_mut() = State::default();
        self.saved.borrow_mut().clear();
        *self.pen.borrow_mut() = Pen::default();
    }

    pub(super) fn read<T>(&self, work: impl FnOnce(&State) -> T) -> T {
        self.fresh();
        work(&self.state.borrow())
    }

    pub(super) fn change(&self, work: impl FnOnce(&mut State)) {
        self.fresh();
        work(&mut self.state.borrow_mut());
    }

    /// Dibuja con el recorte, la transparencia, la mezcla, la sombra y los filtros del estado.
    pub(super) fn draw(&self, ctx: &mut Context, work: impl Fn(&mut Canvas<'_>, &State)) {
        self.fresh();
        let state = self.state.borrow();
        if state.transform.invert().is_none() {
            return;
        }
        {
            let mut sheet = self.sheet.borrow_mut();
            let mut canvas = Canvas::new(sheet.surface_mut());
            if let Some(clip) = &state.clip {
                canvas.set_clip(clip.clone());
            }
            let mut pass = |filters: Vec<Filter>| {
                canvas.save();
                let has_layer = !filters.is_empty();
                if has_layer {
                    canvas.push_layer(&Layer { opacity: state.alpha, blend: state.blend, filters });
                } else {
                    canvas.set_opacity(state.alpha);
                    canvas.set_blend(state.blend);
                }
                canvas.set_transform(state.transform);
                work(&mut canvas, &state);
                if has_layer {
                    canvas.pop_layer();
                }
                canvas.restore();
            };
            // La sombra va aparte: si lo de encima es translúcido, se ve debajo.
            if let Some(shadow) = state.shadow() {
                pass(state.filters.iter().cloned().chain([Filter::Shadow(shadow)]).collect());
            }
            pass(state.filters.clone());
        }
        self.changed(ctx);
    }

    /// Se ha dibujado algo.
    pub(super) fn changed(&self, ctx: &mut Context) {
        let world = world(ctx);
        match self.element.node_in(&world) {
            Some(node) => world.core.borrow_mut().canvas_changed(node),
            // Está en otro documento, o lo estaba.
            None => self.element.with(ctx, |ctx, node| super::world(ctx).core.borrow_mut().canvas_changed(node)),
        }
        if self.link.get() == Link::Idle {
            self.link.set(Link::Due);
            let owner = self.owner.clone();
            world.queue(move |ctx| super::world(ctx).hook(ctx, "canvasDrawn", &[owner.into()]).map(drop));
        }
    }

    /// Hace algo con el trazado actual, o con el de un `Path2D`, en las coordenadas de ahora.
    pub(super) fn with_path<T>(&self, given: Option<&Object>, work: impl FnOnce(&Path) -> T) -> T {
        self.fresh();
        if let Some(path) = given.and_then(|o| o.data::<Path2D>()) {
            return work(&path.0.borrow().path);
        }
        let mut pen = self.pen.borrow_mut();
        pen.enter(self.state.borrow().transform);
        work(&pen.path)
    }

    /// El estilo del que cuelga lo que se le ponga en `font`: el del lienzo, si se ve.
    pub(super) fn style(&self, world: &World, core: &mut Core) -> Arc<ComputedStyle> {
        let style = self.element.node_in(world).and_then(|node| core.style_of(node));
        style.unwrap_or_else(|| Arc::new(ComputedStyle::initial().clone()))
    }

    pub(super) fn font(&self, core: &mut Core) -> CanvasFont {
        if let Some(font) = &self.state.borrow().font {
            return font.clone();
        }
        let fonts = core.fonts.clone();
        let parent = Arc::new(ComputedStyle::initial().clone());
        core.probe().font(&fonts, &parent, "10px sans-serif").expect("es una fuente válida")
    }
}
