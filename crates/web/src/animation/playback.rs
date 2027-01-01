//! El mando de una animación: en marcha, en pausa, hacia atrás, acabada… (Web Animations 1 §4.5).
//!
//! Una animación en marcha no guarda por dónde va, sino a qué hora empezó. Si está parada es al revés: guarda por dónde va. Empezar y parar no pasa
//! en el momento de pedirlo, sino en el siguiente fotograma, y así todas las que se ponen juntas van a la vez.

/// Una promesa vista desde aquí. JavaScript hace la de verdad cuando alguien la pide.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Promise {
    /// Cambia cada vez que una promesa sustituye a otra.
    pub turn: u32,
    pub is_kept: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pending {
    Play,
    Pause,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PlayState {
    Idle,
    Running,
    Paused,
    Finished,
}

/// Por qué no se puede hacer lo que se pide.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Refusal {
    /// Quitarle el instante a una animación que tiene uno.
    NoTime,
    /// Acabar algo que no acaba nunca.
    EndlessFinish,
    /// Acabar algo que no avanza.
    StillFinish,
    /// Ir hacia atrás desde el final de algo que no acaba nunca.
    EndlessReverse,
    /// Dar la vuelta sin reloj.
    NoTimeline,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Playback {
    /// La hora a la que empezó.
    start: Option<f64>,
    /// Por dónde va, si está parada.
    hold: Option<f64>,
    rate: f64,
    /// La velocidad que tendrá cuando se haga lo pendiente.
    next_rate: Option<f64>,
    pending: Option<Pending>,
    /// Por dónde iba la última vez que se miró.
    previous: Option<f64>,
    pub ready: Promise,
    pub finished: Promise,
    /// Ha llegado al final y falta decirlo.
    is_finishing: bool,
    pub has_timeline: bool,
}

impl Default for Playback {
    fn default() -> Playback {
        Playback {
            start: None,
            hold: None,
            rate: 1.0,
            next_rate: None,
            pending: None,
            previous: None,
            ready: Promise { turn: 0, is_kept: true },
            finished: Promise { turn: 0, is_kept: false },
            is_finishing: false,
            has_timeline: true,
        }
    }
}

impl Promise {
    fn renew(&mut self, is_kept: bool) {
        *self = Promise { turn: self.turn.wrapping_add(1), is_kept };
    }
}

/// `now` es siempre la hora del documento, y `end`, el instante en el que acaba el efecto.
impl Playback {
    fn clock(&self, now: f64) -> Option<f64> {
        self.has_timeline.then_some(now)
    }

    fn running_time(&self, now: f64) -> Option<f64> {
        Some((self.clock(now)? - self.start?) * self.rate)
    }

    /// Por dónde va.
    pub fn time(&self, now: f64) -> Option<f64> {
        self.hold.or_else(|| self.running_time(now))
    }

    pub fn start_time(&self) -> Option<f64> {
        self.start
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }

    /// La velocidad a la que va, o a la que va a ir enseguida.
    fn effective_rate(&self) -> f64 {
        self.next_rate.unwrap_or(self.rate)
    }

    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Va por el mismo sitio que otro a cualquier hora.
    pub fn goes_like(&self, other: &Playback) -> bool {
        let course = |p: &Playback| (p.start, p.hold, p.rate, p.pending, p.has_timeline);
        course(self) == course(other)
    }

    pub fn state(&self, now: f64, end: f64) -> PlayState {
        let time = self.time(now);
        if time.is_none() && self.start.is_none() && self.pending.is_none() {
            return PlayState::Idle;
        }
        if self.pending == Some(Pending::Pause) || (self.start.is_none() && self.pending != Some(Pending::Play)) {
            return PlayState::Paused;
        }
        let rate = self.effective_rate();
        match time {
            Some(time) if (rate > 0.0 && time >= end) || (rate < 0.0 && time <= 0.0) => PlayState::Finished,
            _ => PlayState::Running,
        }
    }

    /// La hora a la que pasará por un instante, si va hacia él sin que nadie la toque.
    pub fn when(&self, time: f64) -> Option<f64> {
        let moves = self.pending.is_none() && self.hold.is_none() && self.rate != 0.0 && self.has_timeline;
        self.start.filter(|_| moves).map(|start| start + time / self.rate)
    }

    fn apply_rate(&mut self) {
        if let Some(rate) = self.next_rate.take() {
            self.rate = rate;
        }
    }

    fn forget_pending(&mut self) {
        self.pending = None;
        self.apply_rate();
    }

    fn seek(&mut self, now: f64, time: Option<f64>) -> Result<(), Refusal> {
        let Some(time) = time else {
            return if self.time(now).is_some() { Err(Refusal::NoTime) } else { Ok(()) };
        };
        match self.clock(now) {
            Some(clock) if self.hold.is_none() && self.start.is_some() && self.rate != 0.0 => {
                self.start = Some(clock - time / self.rate);
            }
            _ => self.hold = Some(time),
        }
        if !self.has_timeline {
            self.start = None;
        }
        self.previous = None;
        Ok(())
    }

    /// `currentTime = …`
    pub fn set_time(&mut self, now: f64, end: f64, time: Option<f64>) -> Result<(), Refusal> {
        self.seek(now, time)?;
        if self.pending == Some(Pending::Pause) {
            self.hold = time;
            self.start = None;
            self.forget_pending();
            self.ready.is_kept = true;
        }
        self.update_finished(now, end, true, false);
        Ok(())
    }

    /// `startTime = …`
    pub fn set_start(&mut self, now: f64, end: f64, start: Option<f64>) {
        if !self.has_timeline && start.is_some() {
            self.hold = None;
        }
        let before = self.time(now);
        self.apply_rate();
        self.start = start;
        match start {
            Some(_) if self.rate != 0.0 => self.hold = None,
            Some(_) => {}
            None => self.hold = before,
        }
        if self.pending.is_some() {
            self.pending = None;
            self.ready.is_kept = true;
        }
        self.update_finished(now, end, true, false);
    }

    /// `play()`. Con `rewinds`, lo que ha acabado vuelve a empezar.
    pub fn play(&mut self, now: f64, end: f64, rewinds: bool) -> Result<(), Refusal> {
        let was_pausing = self.pending == Some(Pending::Pause);
        let (rate, time) = (self.effective_rate(), self.time(now));
        let mut seek = None;
        if rate >= 0.0 && (time.is_none() || (rewinds && time.is_some_and(|t| t < 0.0 || t >= end))) {
            seek = Some(0.0);
        } else if rate < 0.0 && (time.is_none() || (rewinds && time.is_some_and(|t| t <= 0.0 || t > end))) {
            if end.is_infinite() {
                return Err(Refusal::EndlessReverse);
            }
            seek = Some(end);
        }
        if seek.is_some() {
            self.hold = seek;
        }
        if self.hold.is_some() {
            self.start = None;
        }
        let was_pending = self.pending.take().is_some();
        if self.hold.is_none() && !was_pausing && self.next_rate.is_none() {
            // Ya estaba en marcha. Si además esperaba al siguiente fotograma, que siga esperando.
            self.pending = was_pending.then_some(Pending::Play);
            return Ok(());
        }
        if !was_pending {
            self.ready.renew(false);
        }
        self.pending = Some(Pending::Play);
        self.update_finished(now, end, false, false);
        Ok(())
    }

    /// `pause()`
    pub fn pause(&mut self, now: f64, end: f64) -> Result<(), Refusal> {
        if self.pending == Some(Pending::Pause) || self.state(now, end) == PlayState::Paused {
            return Ok(());
        }
        if self.time(now).is_none() {
            if self.effective_rate() >= 0.0 {
                self.hold = Some(0.0);
            } else if end.is_infinite() {
                return Err(Refusal::EndlessReverse);
            } else {
                self.hold = Some(end);
            }
        }
        if self.pending.take().is_none() {
            self.ready.renew(false);
        }
        self.pending = Some(Pending::Pause);
        self.update_finished(now, end, false, false);
        Ok(())
    }

    /// `finish()`. Devuelve si hay que avisar de que ha acabado.
    pub fn finish(&mut self, now: f64, end: f64) -> Result<bool, Refusal> {
        let rate = self.effective_rate();
        if rate == 0.0 {
            return Err(Refusal::StillFinish);
        }
        if rate > 0.0 && end.is_infinite() {
            return Err(Refusal::EndlessFinish);
        }
        self.apply_rate();
        let limit = if rate > 0.0 { end } else { 0.0 };
        self.seek(now, Some(limit))?;
        if let (None, Some(clock)) = (self.start, self.clock(now)) {
            self.start = Some(clock - limit / self.rate);
        }
        if self.pending.is_some() && self.start.is_some() {
            if self.pending == Some(Pending::Pause) {
                self.hold = None;
            }
            self.pending = None;
            self.ready.is_kept = true;
        }
        Ok(self.update_finished(now, end, true, true))
    }

    /// `reverse()`
    pub fn reverse(&mut self, now: f64, end: f64) -> Result<(), Refusal> {
        if !self.has_timeline {
            return Err(Refusal::NoTimeline);
        }
        let before = self.next_rate;
        self.next_rate = Some(-self.effective_rate());
        let result = self.play(now, end, true);
        if result.is_err() {
            self.next_rate = before;
        }
        result
    }

    /// `updatePlaybackRate()`: cambia de velocidad sin dar un salto.
    pub fn change_rate(&mut self, now: f64, end: f64, rate: f64) -> Result<(), Refusal> {
        let state = self.state(now, end);
        self.next_rate = Some(rate);
        if self.pending.is_some() {
            return Ok(());
        }
        match state {
            PlayState::Idle | PlayState::Paused => self.apply_rate(),
            PlayState::Finished => {
                let time = self.running_time(now);
                self.start = match (self.clock(now), time) {
                    (Some(clock), Some(time)) if rate != 0.0 => Some(clock - time / rate),
                    (clock, _) => clock,
                };
                self.apply_rate();
                self.update_finished(now, end, false, false);
            }
            PlayState::Running => return self.play(now, end, false),
        }
        Ok(())
    }

    /// `playbackRate = …`
    pub fn set_rate(&mut self, now: f64, end: f64, rate: f64) {
        self.next_rate = None;
        let time = self.time(now);
        self.rate = rate;
        if time.is_some() {
            // Un instante que se conoce siempre se puede volver a poner.
            let _ = self.set_time(now, end, time);
        }
    }

    /// `cancel()`. Devuelve si estaba haciendo algo.
    pub fn cancel(&mut self, now: f64, end: f64) -> bool {
        let was_alive = self.state(now, end) != PlayState::Idle;
        if was_alive {
            if self.pending.is_some() {
                self.forget_pending();
                self.ready.renew(true);
            }
            self.finished.renew(false);
        }
        (self.start, self.hold, self.previous, self.is_finishing) = (None, None, None, false);
        was_alive
    }

    /// Hace lo que esperaba al siguiente fotograma. Devuelve si había algo.
    pub fn get_ready(&mut self, now: f64, end: f64) -> bool {
        let Some(clock) = self.clock(now) else { return false };
        match self.pending.take() {
            None => return false,
            Some(Pending::Play) => {
                if let Some(hold) = self.hold {
                    self.apply_rate();
                    if self.rate == 0.0 {
                        self.start = Some(clock);
                    } else {
                        self.start = Some(clock - hold / self.rate);
                        self.hold = None;
                    }
                } else if let Some(start) = self.start {
                    let time = (clock - start) * self.rate;
                    self.apply_rate();
                    if self.rate == 0.0 {
                        (self.start, self.hold) = (Some(clock), Some(time));
                    } else {
                        self.start = Some(clock - time / self.rate);
                    }
                }
            }
            Some(Pending::Pause) => {
                if self.hold.is_none() {
                    self.hold = self.running_time(now);
                }
                self.apply_rate();
                self.start = None;
            }
        }
        self.ready.is_kept = true;
        self.update_finished(now, end, false, false);
        true
    }

    /// Mira si ha llegado al final o si ha dejado de estar en él. Devuelve si hay que avisar ya de que ha acabado; si `is_urgent` es falso, se
    /// deja para [`conclude`](Self::conclude).
    pub fn update_finished(&mut self, now: f64, end: f64, did_seek: bool, is_urgent: bool) -> bool {
        let free = if did_seek { self.time(now) } else { self.running_time(now) };
        if let (Some(free), Some(start), None) = (free, self.start, self.pending) {
            let previous = self.previous;
            if self.rate > 0.0 && free >= end {
                self.hold = Some(if did_seek { free } else { previous.map_or(end, |p| p.max(end)) });
            } else if self.rate < 0.0 && free <= 0.0 {
                self.hold = Some(if did_seek { free } else { previous.map_or(0.0, |p| p.min(0.0)) });
            } else if self.rate != 0.0 {
                if let (true, Some(hold), Some(clock)) = (did_seek, self.hold, self.clock(now)) {
                    self.start = Some(clock - hold / self.rate);
                } else {
                    self.start = Some(start);
                }
                self.hold = None;
            }
        }
        self.previous = self.time(now);
        let is_finished = self.state(now, end) == PlayState::Finished;
        self.is_finishing = is_finished && !self.finished.is_kept;
        if !is_finished && self.finished.is_kept {
            self.finished.renew(false);
        }
        is_urgent && self.conclude(now, end)
    }

    /// Da por acabado lo que siga al final. Devuelve si hay que avisar.
    pub fn conclude(&mut self, now: f64, end: f64) -> bool {
        let is_over = std::mem::take(&mut self.is_finishing) && self.state(now, end) == PlayState::Finished;
        if is_over {
            self.finished.is_kept = true;
        }
        is_over
    }
}
