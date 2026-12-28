//! Connected Bluetooth devices.

use super::*;

/// How many unread changes a [`Watch`] keeps.
const CHANGES_MAX: usize = 1024;

/// What tasks wait for from a Bluetooth device.
#[derive(Default)]
pub(super) struct BtWire {
    offers: Option<Vec<BtCharacteristic>>,
    /// Reads and writes without an answer yet, in order.
    asked: VecDeque<(Ask, Rc<RefCell<Slot<Event>>>)>,
    watches: Vec<(BtId, Rc<RefCell<Changes>>)>,
}

#[derive(Debug, PartialEq, Eq)]
enum Ask {
    Read(BtId),
    Write(BtId),
}

/// What a [`Watch`] received.
#[derive(Debug, Default)]
struct Changes {
    values: VecDeque<Data>,
    /// Why it ended.
    ended: Option<String>,
    waiting: Vec<Waker>,
}

impl Changes {
    fn wake(&mut self) {
        for waker in self.waiting.drain(..) {
            waker.wake();
        }
    }
}

/// `at` with full-length UUIDs, which is how the client reports changes.
fn whole(at: &BtId) -> BtId {
    let uuid = |s: &str| bt_uuid(s).unwrap_or_else(|| s.to_owned());
    BtId::new(uuid(&at.service), uuid(&at.characteristic))
}

impl BtWire {
    pub(super) fn take(&mut self, event: BtEvent) {
        let ask = match &event {
            BtEvent::Offers(offers) => {
                self.offers = Some(offers.clone());
                return;
            }
            BtEvent::Read { at, .. } => Ask::Read(whole(at)),
            BtEvent::Written { at, .. } => Ask::Write(whole(at)),
            BtEvent::Unwatched { at, error } => {
                let at = whole(at);
                self.end_watches(|watched| *watched == at, error);
                return;
            }
            BtEvent::Changed { at, value } => {
                let at = whole(at);
                for (_, changes) in self.watches.iter().filter(|(w, _)| *w == at) {
                    let mut changes = changes.borrow_mut();
                    if changes.values.len() == CHANGES_MAX {
                        changes.values.pop_front();
                    }
                    changes.values.push_back(value.clone());
                    changes.wake();
                }
                return;
            }
        };
        if let Some(at) = self.asked.iter().position(|(a, _)| *a == ask) {
            if let Some((_, slot)) = self.asked.remove(at) {
                Slot::fill(&slot, Event::Bluetooth { id: 0, event });
            }
        }
    }

    pub(super) fn close(&mut self, why: &Closed) {
        let why = why.to_string();
        for (ask, slot) in self.asked.drain(..) {
            let event = match ask {
                Ask::Read(at) => BtEvent::Read {
                    at,
                    value: Err(why.clone()),
                },
                Ask::Write(at) => BtEvent::Written {
                    at,
                    error: Some(why.clone()),
                },
            };
            Slot::fill(&slot, Event::Bluetooth { id: 0, event });
        }
        self.end_watches(|_| true, &why);
    }

    fn end_watches(&mut self, which: impl Fn(&BtId) -> bool, why: &str) {
        for (_, changes) in self.watches.extract_if(.., |(at, _)| which(at)) {
            let mut changes = changes.borrow_mut();
            changes.ended = Some(why.to_owned());
            changes.wake();
        }
    }
}

/// A connected Bluetooth device. Dropping it disconnects.
///
/// Every method takes `&self`, so tasks can share one in an [`Rc`].
#[derive(Debug)]
pub struct BtConn {
    conn: Conn,
    /// The characteristics of the services your manifest names.
    pub offers: Vec<BtCharacteristic>,
}

impl BtConn {
    pub(super) async fn offered(conn: Conn) -> Result<Self, Closed> {
        let offers = conn.next(|wire| wire.bluetooth.offers.take()).await?;
        Ok(Self { conn, offers })
    }

    fn ask<T>(&self, ask: Ask, request: BtRequest, read: fn(Event) -> T) -> Asked<T> {
        let slot = Rc::default();
        let mut wire = self.conn.wire.borrow_mut();
        let asked = &mut wire.bluetooth.asked;
        asked.push_back((ask, Rc::clone(&slot)));
        if let Some(closed) = wire.closed().cloned() {
            wire.bluetooth.close(&closed);
        }
        drop(wire);
        self.push(request);
        Asked { slot, read }
    }

    fn push(&self, request: BtRequest) {
        let id = self.conn.id();
        self.conn.push(Command::Bluetooth { id, request });
    }

    /// Reads a characteristic.
    pub fn read(&self, at: BtId) -> Asked<Result<Data, Error>> {
        let ask = Ask::Read(whole(&at));
        self.ask(ask, BtRequest::Read(at), |event| match event {
            Event::Bluetooth {
                event: BtEvent::Read { value, .. },
                ..
            } => value.map_err(Error),
            _ => unreachable!("keyed by its answer"),
        })
    }

    /// Writes a characteristic, and waits for the device to confirm it.
    pub fn write(&self, at: BtId, value: impl Into<Data>) -> Asked<Result<(), Error>> {
        self.written(at, value.into(), false)
    }

    /// Writes a characteristic without confirmation, which is faster.
    /// Awaiting it only waits until the value is sent.
    pub fn write_silent(&self, at: BtId, value: impl Into<Data>) -> Asked<Result<(), Error>> {
        self.written(at, value.into(), true)
    }

    fn written(&self, at: BtId, value: Data, silent: bool) -> Asked<Result<(), Error>> {
        let ask = Ask::Write(whole(&at));
        let request = BtRequest::Write { at, value, silent };
        self.ask(ask, request, |event| match event {
            Event::Bluetooth {
                event: BtEvent::Written { error, .. },
                ..
            } => error.map_or(Ok(()), |e| Err(Error(e))),
            _ => unreachable!("keyed by its answer"),
        })
    }

    /// Subscribes to a characteristic. Read the changes with
    /// [`Watch::next`].
    pub fn watch(&self, at: BtId) -> Watch<'_> {
        let at = whole(&at);
        let changes: Rc<RefCell<Changes>> = Rc::default();
        let mut wire = self.conn.wire.borrow_mut();
        let first = !wire.bluetooth.watches.iter().any(|(w, _)| *w == at);
        let entry = (at.clone(), Rc::clone(&changes));
        wire.bluetooth.watches.push(entry);
        if let Some(closed) = wire.closed().cloned() {
            wire.bluetooth.close(&closed);
        }
        drop(wire);
        if first {
            let at = at.clone();
            self.push(BtRequest::Watch { at, on: true });
        }
        Watch {
            device: self,
            at,
            changes,
        }
    }

    /// Waits until the device disconnects, goes out of reach or is switched
    /// off.
    pub async fn closed(&self) -> Closed {
        self.conn.closed().await
    }
}

/// A subscription to a characteristic. Dropping it unsubscribes.
#[derive(Debug)]
pub struct Watch<'a> {
    device: &'a BtConn,
    at: BtId,
    changes: Rc<RefCell<Changes>>,
}

impl Watch<'_> {
    /// Waits for the next change.
    ///
    /// It returns an error when the device disconnects or can't be
    /// subscribed to. The latest 1024 changes are kept until read; older ones
    /// are dropped.
    pub async fn next(&mut self) -> Result<Data, Error> {
        std::future::poll_fn(|cx| {
            let mut changes = self.changes.borrow_mut();
            if let Some(value) = changes.values.pop_front() {
                return Poll::Ready(Ok(value));
            }
            if let Some(why) = &changes.ended {
                return Poll::Ready(Err(Error(why.clone())));
            }
            park(&mut changes.waiting, cx.waker());
            Poll::Pending
        })
        .await
    }
}

impl Drop for Watch<'_> {
    fn drop(&mut self) {
        let mut wire = self.device.conn.wire.borrow_mut();
        let watches = &mut wire.bluetooth.watches;
        let Some(at) = watches
            .iter()
            .position(|(_, c)| Rc::ptr_eq(c, &self.changes))
        else {
            return;
        };
        watches.remove(at);
        let last = !watches.iter().any(|(w, _)| *w == self.at);
        drop(wire);
        if last {
            let at = self.at.clone();
            self.device.push(BtRequest::Watch { at, on: false });
        }
    }
}
