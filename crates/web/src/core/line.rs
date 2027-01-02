//! La red, tal como la usa un documento: qué se ha pedido en su nombre y qué ha llegado.

use super::*;

/// Algo que ha hecho la propia página. Lo que hay detrás de su dirección solo lo saben sus guiones.
pub(crate) struct Blob {
    pub order: Order,
    pub reply: Reply,
    /// La lleva un elemento: se mira cuando acabe lo que se está ejecutando, y no antes, aunque la página vaya a liberar la dirección.
    pub is_later: bool,
}

/// Lo que comunica una página con quien le trae las cosas.
pub(crate) struct Line {
    pub(super) network: Rc<dyn Network>,
    /// La dirección en nombre de la que se pide todo.
    pub page: Url,
    /// La de la pestaña, si esto es un marco.
    pub top: Option<Url>,
    /// Su origen no es el de su dirección, sino uno que no comparte con nadie.
    pub is_opaque: bool,
    pub(super) sender: Sender<(u64, Arrival)>,
    pub(super) receiver: Receiver<(u64, Arrival)>,
    pub(super) wake: Arc<dyn Fn() + Send + Sync>,
    pub(super) last_id: u64,
    /// Peticiones sin contestar.
    pub(super) waiting: usize,
    /// Las que ha pedido un guion, y con qué se cortan. Reciben cada trozo en cuanto llega, y no retrasan el suceso `load`.
    background: HashMap<u64, Canceller>,
    /// Algo de lo pedido no ha salido, o se ha contestado con otra cosa, porque no quiere quien lo decide.
    pub has_stopped: bool,
    /// Las direcciones `blob:` que hay que preguntar a los guiones.
    pub(super) blobs: Vec<Blob>,
}

impl Line {
    pub fn new(network: Rc<dyn Network>, page: Url, wake: Arc<dyn Fn() + Send + Sync>) -> Line {
        let (sender, receiver) = channel();
        Line {
            network,
            page,
            top: None,
            is_opaque: false,
            sender,
            receiver,
            wake,
            last_id: 0,
            waiting: 0,
            background: HashMap::default(),
            has_stopped: false,
            blobs: Vec::new(),
        }
    }

    /// Pide algo y devuelve el número con el que llegará.
    pub fn start(&mut self, url: Url, purpose: Purpose) -> u64 {
        self.send(self.order(url, purpose), false)
    }

    /// Una petición en nombre de la página.
    pub(super) fn order(&self, url: Url, purpose: Purpose) -> Order {
        let (top, is_opaque) = (self.top.clone(), self.is_opaque);
        Order { top, is_opaque, ..Order::get(url, purpose, self.page.clone()) }
    }

    /// Pide algo que va a contestar la propia página.
    pub(super) fn ask(&mut self, order: Order, is_later: bool) -> u64 {
        self.last_id += 1;
        self.waiting += 1;
        let reply = Reply::new(self.last_id, self.sender.clone(), self.wake.clone());
        self.blobs.push(Blob { order, reply, is_later });
        if !is_later {
            // Aquí no se puede preguntar a los guiones: hay que volver.
            (self.wake)();
        }
        self.last_id
    }

    pub(super) fn send(&mut self, order: Order, is_background: bool) -> u64 {
        if order.url.scheme() == "blob" && !is_background {
            return self.ask(order, false);
        }
        self.last_id += 1;
        let mut reply = Reply::new(self.last_id, self.sender.clone(), self.wake.clone());
        if is_background {
            self.background.insert(self.last_id, reply.canceller().clone());
            reply = reply.eager();
        } else {
            self.waiting += 1;
        }
        self.network.start(order, reply);
        self.last_id
    }

    /// Deja a medias una de las que ha pedido un guion.
    pub(super) fn abort(&self, id: u64) {
        if let Some(canceller) = self.background.get(&id) {
            canceller.cancel();
        }
    }

    /// El documento se va. Nadie quiere ya lo que esté llegando para sus guiones: se corta en cuanto llegue algo más.
    pub(super) fn hang_up(&mut self) {
        (self.sender, self.receiver) = channel();
    }

    /// La dirección con la que se pide: cambia con la del documento, salvo en los que no tienen una propia.
    pub(super) fn page_of<'a>(&'a self, url: &'a Url) -> &'a Url {
        if url.scheme() == "about" { &self.page } else { url }
    }

    pub(super) fn receive(&mut self) -> Option<(u64, Arrival)> {
        let (id, arrival) = self.receiver.try_recv().ok()?;
        if arrival.is_last() && self.background.remove(&id).is_none() {
            self.waiting -= 1;
        }
        self.has_stopped |= match &arrival {
            Arrival::Whole(Ok(answer)) | Arrival::Begun(answer) => answer.is_substitute,
            Arrival::Whole(Err(why)) | Arrival::Over(Err(why)) => why.is_stopped,
            Arrival::More(_) | Arrival::Over(Ok(())) => false,
        };
        Some((id, arrival))
    }
}
