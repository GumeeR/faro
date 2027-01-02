//! Dónde no quiere la persona que se bloqueen los anuncios.

use faro_filter::Choice;

use super::Profile;

/// Con qué nombre se guarda, entre lo de las páginas. Ninguna puede llamarse así.
const OWNER: &str = "faro:anuncios";
/// Lo que se apunta cuando no se bloquea en ningún sitio.
const EVERYWHERE: &str = "*";

impl Profile {
    /// Lo que ha elegido.
    pub fn shield(&self) -> Choice {
        let mut trusted: std::collections::HashSet<String> =
            self.storage(OWNER).into_iter().map(|(name, _)| name).collect();
        Choice { is_off: trusted.remove(EVERYWHERE), trusted }
    }

    pub fn set_shield(&mut self, choice: &Choice) {
        let mut names: Vec<&str> = choice.trusted.iter().map(String::as_str).collect();
        names.extend(choice.is_off.then_some(EVERYWHERE));
        names.sort_unstable();
        self.set_storage(OWNER, names.into_iter().map(|name| (name.to_owned(), String::new())).collect());
    }
}
