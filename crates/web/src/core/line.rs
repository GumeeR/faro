//! La red, tal como la usa un documento: qué se ha pedido en su nombre y qué ha llegado.

use super::*;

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
    wake: Arc<dyn Fn() + Send + Sync>,
    pub(super) last_id: u64,
    /// Peticiones sin contestar.
    pub(super) waiting: usize,
    /// Las que ha pedido un guion, y con qué se cortan. Reciben cada trozo en cuanto llega, y no retrasan el suceso `load`.
    background: HashMap<u64, Canceller>,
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

    pub(super) fn send(&mut self, order: Order, is_background: bool) -> u64 {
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
        Some((id, arrival))
    }
}
