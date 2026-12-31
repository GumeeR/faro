//! Cuándo se duerme cada pestaña.

use faro_window::{is_short_of_memory, release_memory};

use super::*;

/// Lo que se espera desde que se deja de mirar una.
const PATIENCE: Duration = Duration::from_secs(5 * 60);
/// Las que pueden seguir despiertas sin que nadie las mire. Las demás no esperan tanto: así, con cien abiertas, se gasta como con unas pocas.
const MAX_AWAKE: usize = 3;
const SHORT: Duration = Duration::from_secs(30);
/// Cuando al equipo le falta memoria se duermen casi todas.
const SHORTEST: Duration = Duration::from_secs(5);
/// Cada cuánto se vuelve a pedir a la que no ha podido.
const AGAIN: Duration = Duration::from_secs(60);
/// Cada cuánto se mira.
const PACE: Duration = Duration::from_secs(5);
/// Dónde se guardan los sitios que no se duermen nunca.
const OWNER: &str = "faro:pestañas";

/// Una pestaña despierta que nadie mira: desde hace cuánto, y desde hace cuánto se le pidió que se durmiera.
type Hidden = (u64, Duration, Option<Duration>);

/// A cuáles hay que pedírselo.
fn sleepy(mut hidden: Vec<Hidden>, is_short_of_memory: bool) -> Vec<u64> {
    hidden.sort_by_key(|(_, since, _)| *since);
    let is_time = |place: usize, since: Duration| {
        let wait = match place {
            _ if is_short_of_memory => SHORTEST,
            place if place < MAX_AWAKE => PATIENCE,
            _ => SHORT,
        };
        since >= wait
    };
    let all = hidden.iter().enumerate();
    let due =
        all.filter(|(place, (_, since, asked))| is_time(*place, *since) && asked.is_none_or(|asked| asked >= AGAIN));
    due.map(|(_, (id, ..))| *id).collect()
}

impl Browser {
    /// Duerme a las que toque.
    pub(super) fn lull(&mut self, now: Instant) {
        if now < self.last_lull + PACE {
            return;
        }
        self.last_lull = now;
        // Hasta ahora podía quedar algo de ellas en otros hilos.
        if std::mem::take(&mut self.has_left) {
            release_memory();
        }
        let hidden = self.tabs.iter().filter(|tab| tab.id != self.active && tab.nap.is_none());
        let hidden = hidden.filter(|tab| !self.is_sleepless(&tab.state.url) && !self.is_asking(tab.id));
        let since = |at: Instant| now.saturating_duration_since(at);
        let hidden: Vec<Hidden> = hidden.map(|tab| (tab.id, since(tab.hidden_since), tab.asked.map(since))).collect();
        if hidden.is_empty() {
            return;
        }
        for id in sleepy(hidden, is_short_of_memory()) {
            self.ask_to_sleep(id, now);
        }
    }

    pub(super) fn ask_to_sleep(&mut self, id: u64, now: Instant) {
        if let Some(tab) = self.side_mut(id) {
            tab.asked = Some(now);
            tab.tell(Command::Sleep);
        }
    }

    /// Está esperando que le contesten.
    fn is_asking(&self, id: u64) -> bool {
        self.dialogs.iter().any(|(owner, ..)| *owner == id)
    }

    /// Si está dormida, la despierta.
    pub(super) fn wake(&mut self, window: &Window, id: u64) {
        let view = self.view(window, Part::Page);
        let (shared, reporter) = (self.shared.clone(), self.reporter(window, id));
        let Some(side) = self.side_mut(id) else { return };
        let Some(nap) = side.nap.take() else { return };
        side.asked = None;
        side.state.is_loading = true;
        side.line = spawn(Start::Again(nap), view, true, shared, reporter);
    }

    /// Un sitio que la persona no quiere que se duerma.
    pub(super) fn is_sleepless(&self, url: &str) -> bool {
        let host = crate::text::shown_host(url);
        !host.is_empty() && self.shared.profile().storage(OWNER).iter().any(|(name, _)| *name == host)
    }

    pub(super) fn toggle_sleepless(&mut self, host: &str) {
        let mut profile = self.shared.profile();
        let mut all = profile.storage(OWNER);
        let count = all.len();
        all.retain(|(name, _)| name != host);
        let is_new = all.len() == count;
        if is_new {
            all.push((host.to_owned(), String::new()));
        }
        profile.set_storage(OWNER, all);
        drop(profile);
        let text = if is_new {
            "Las pestañas de este sitio no se dormirán"
        } else {
            "Las pestañas de este sitio se dormirán"
        };
        self.call("faroUI.showNotice", &[Arg::Text(&format!("{text}: {host}"))]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(id: u64, seconds: u64) -> Hidden {
        (id, Duration::from_secs(seconds), None)
    }

    #[test]
    fn se_duermen_las_que_llevan_mas_tiempo_sin_mirarse() {
        assert!(sleepy(vec![at(1, 200), at(2, 20)], false).is_empty(), "son pocas y es pronto");
        assert_eq!(sleepy(vec![at(1, 400), at(2, 20)], false), [1]);
    }

    #[test]
    fn con_muchas_abiertas_no_se_espera_tanto() {
        let many: Vec<Hidden> = (0..20).map(|i| at(i, 40 + i)).collect();
        assert_eq!(sleepy(many, false), (MAX_AWAKE as u64..20).collect::<Vec<_>>());
        assert!(sleepy((0..20).map(|i| at(i, 10)).collect(), false).is_empty(), "acaban de abrirse");
    }

    #[test]
    fn si_falta_memoria_casi_todas_y_ya() {
        assert_eq!(sleepy(vec![at(1, 6), at(2, 1)], true), [1]);
    }

    #[test]
    fn a_la_que_no_ha_podido_se_la_deja_en_paz_un_rato() {
        let asked = |seconds| (1, Duration::from_secs(900), Some(Duration::from_secs(seconds)));
        assert!(sleepy(vec![asked(10)], false).is_empty());
        assert_eq!(sleepy(vec![asked(61)], false), [1]);
    }
}
