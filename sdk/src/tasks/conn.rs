//! Connections and listeners.

use super::*;

/// How much a connection may hold unread before the client stops reading it.
const UNREAD_MAX: usize = 256 << 10;

/// Why a connection or a listener closed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Closed {
    /// What went wrong. `None` if either end closed it normally.
    pub error: Option<String>,
    /// The code and reason a WebSocket was closed with.
    pub close: Option<WsClose>,
}

impl std::fmt::Display for Closed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&self.error, &self.close) {
            (Some(error), _) => f.write_str(error),
            (None, Some(close)) => write!(f, "closed ({}): {}", close.code, close.reason),
            (None, None) => f.write_str("closed"),
        }
    }
}

impl std::error::Error for Closed {}

/// The state of one connection or listener.
#[derive(Default)]
pub(super) struct Wire {
    /// Its [`Event::Opened`], until taken.
    opened: Option<Event>,
    /// What it received and nobody has read.
    inbox: VecDeque<Event>,
    /// The size of what is in `inbox`.
    unread: usize,
    /// The client was told to stop reading it.
    paused: bool,
    closed: Option<Closed>,
    /// Its [`Conn`] was dropped, so what still arrives is ignored.
    dropped: bool,
    waiting: Vec<Waker>,
    pub(super) bluetooth: BtWire,
}

/// What `event` counts for in [`Wire::unread`].
fn size(event: &Event) -> usize {
    let data = match event {
        Event::Received { data, .. } | Event::Datagram { data, .. } => data.len(),
        _ => 0,
    };
    data + size_of::<Event>()
}

impl Wire {
    fn wake(&mut self) {
        for waker in self.waiting.drain(..) {
            waker.wake();
        }
    }

    fn pop(&mut self) -> Option<Event> {
        let next = self.inbox.pop_front()?;
        self.unread -= size(&next);
        Some(next)
    }

    pub(super) fn closed(&self) -> Option<&Closed> {
        self.closed.as_ref()
    }
}

impl Io {
    /// Delivers `event` to its connection. Returns it if there is none.
    pub(super) fn on_wire(&mut self, event: Event) -> Option<Event> {
        let id = match &event {
            Event::Opened { id, .. }
            | Event::Received { id, .. }
            | Event::Datagram { id, .. }
            | Event::Bluetooth { id, .. }
            | Event::Closed { id, .. } => *id,
            Event::Accepted { listener, .. } => *listener,
            _ => return Some(event),
        };
        let Some(wire) = self.wires.get(&id).cloned() else {
            return Some(event);
        };
        let mut wire = wire.borrow_mut();
        match event {
            Event::Closed { error, close, .. } => {
                self.wires.remove(&id);
                let closed = Closed { error, close };
                wire.bluetooth.close(&closed);
                wire.closed = Some(closed);
                if id & ACCEPTED_ID == 0 {
                    self.network.free(&mut self.out);
                }
            }
            Event::Accepted { id, .. } => {
                let dropped = wire.dropped;
                let accepted = Wire {
                    dropped,
                    ..Wire::default()
                };
                self.wires.insert(id, Rc::new(RefCell::new(accepted)));
                match dropped {
                    true => self.out.push(Command::Close { id }),
                    false => {
                        wire.unread += size(&event);
                        wire.inbox.push_back(event);
                    }
                }
            }
            _ if wire.dropped => {}
            Event::Opened { .. } => wire.opened = Some(event),
            Event::Bluetooth { event, .. } => wire.bluetooth.take(event),
            // Like a socket whose buffer is full.
            Event::Datagram { .. } if wire.unread > UNREAD_MAX => {}
            event => {
                wire.unread += size(&event);
                if wire.unread > UNREAD_MAX && !wire.paused {
                    if let Event::Received { id, .. } = event {
                        wire.paused = true;
                        self.out.push(Command::Pause { id, on: true });
                    }
                }
                wire.inbox.push_back(event);
            }
        }
        wire.wake();
        None
    }
}

/// An open connection. Dropping it closes it, after sending what is queued.
///
/// Every method takes `&self`, so tasks can share one in an [`Rc`].
pub struct Conn {
    id: u64,
    pub(super) io: Rc<RefCell<Io>>,
    pub(super) wire: Rc<RefCell<Wire>>,
    /// The server's response, for a WebSocket or an HTTP request.
    pub answer: Option<Answer>,
    /// The SHA-256 of the server's certificate, in hex.
    pub certificate: Option<String>,
}

impl Conn {
    pub(super) fn opening(io: &Rc<RefCell<Io>>, command: impl FnOnce(u64) -> Command) -> Self {
        let wire = Rc::default();
        let mut waits = io.borrow_mut();
        let id = waits.id();
        waits.wires.insert(id, Rc::clone(&wire));
        waits.ask(command(id));
        drop(waits);
        Self {
            id,
            io: Rc::clone(io),
            wire,
            answer: None,
            certificate: None,
        }
    }

    pub(super) async fn opened(mut self) -> Result<Self, Closed> {
        let opened = self.next(|wire| wire.opened.take()).await?;
        if let Event::Opened {
            answer,
            certificate,
            ..
        } = opened
        {
            self.answer = answer;
            self.certificate = certificate;
        }
        Ok(self)
    }

    /// Waits until `take` returns `Some`, or until the connection closes.
    pub(super) async fn next<T>(
        &self,
        mut take: impl FnMut(&mut Wire) -> Option<T>,
    ) -> Result<T, Closed> {
        std::future::poll_fn(|cx| {
            let mut wire = self.wire.borrow_mut();
            if let Some(found) = take(&mut wire) {
                return Poll::Ready(Ok(found));
            }
            if let Some(closed) = &wire.closed {
                return Poll::Ready(Err(closed.clone()));
            }
            park(&mut wire.waiting, cx.waker());
            Poll::Pending
        })
        .await
    }

    /// Its id, for [`Cx::send`].
    pub fn id(&self) -> u64 {
        self.id
    }

    pub(super) fn push(&self, command: Command) {
        if self.wire.borrow().closed.is_none() {
            self.io.borrow_mut().out.push(command);
        }
    }

    /// Sends text or bytes. This never waits: the client queues it.
    ///
    /// If the queue is full or `data` is over [`NET_BODY_MAX`], the connection
    /// closes, and [`recv`](Self::recv) returns the error.
    pub fn send(&self, data: impl Into<Data>) {
        let (id, data) = (self.id, data.into());
        self.push(Command::Send { id, data });
    }

    /// Waits for the next message or chunk of bytes.
    ///
    /// It returns [`Closed`] once the connection has closed and everything
    /// received has been read. If you read slowly, the client reads the
    /// connection slowly too, so nothing is lost and memory stays bounded.
    pub async fn recv(&self) -> Result<Data, Closed> {
        let next = self.next(Wire::pop).await?;
        self.resume();
        match next {
            Event::Received { data, .. } => Ok(data),
            _ => unreachable!("a connection only receives"),
        }
    }

    /// Has the client read it again, once enough was taken from it.
    fn resume(&self) {
        let mut wire = self.wire.borrow_mut();
        if wire.paused && wire.unread <= UNREAD_MAX / 2 {
            wire.paused = false;
            drop(wire);
            self.push(Command::Pause {
                id: self.id,
                on: false,
            });
        }
    }

    /// Waits until the connection closes.
    ///
    /// Read it meanwhile. The client doesn't notice the far end closing while
    /// a lot is unread.
    pub async fn closed(&self) -> Closed {
        match self.next(|_| None::<()>).await {
            Err(closed) => closed,
            Ok(()) => unreachable!("nothing was looked for"),
        }
    }
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conn")
            .field("id", &self.id)
            .field("closed", &self.wire.borrow().closed)
            .finish_non_exhaustive()
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        let mut wire = self.wire.borrow_mut();
        wire.dropped = true;
        let mut io = self.io.borrow_mut();
        for event in std::mem::take(&mut wire.inbox) {
            // A connection accepted but never taken from the listener. If it
            // isn't in the map, it has closed.
            if let Event::Accepted { id, .. } = event {
                if let Some(accepted) = io.wires.get(&id) {
                    accepted.borrow_mut().dropped = true;
                    io.out.push(Command::Close { id });
                }
            }
        }
        let unsent = |c: &Command| matches!(c, Command::Open { id, .. } | Command::Listen { id, .. } if *id == self.id);
        if io.network.withdraw(unsent) {
            io.wires.remove(&self.id);
        } else if wire.closed.is_none() {
            io.out.push(Command::Close { id: self.id });
        }
    }
}

/// A TCP listener. Dropping it stops listening; connections it accepted stay
/// open.
#[derive(Debug)]
pub struct Listener(pub(super) Conn);

/// A connection from a [`Listener`].
#[derive(Debug)]
#[non_exhaustive]
pub struct Accepted {
    pub conn: Conn,
    /// The address that connected (`address:port`).
    pub from: String,
    /// The WebSocket subprotocol agreed on.
    pub protocol: Option<String>,
}

impl Listener {
    /// Waits for the next connection.
    pub async fn accept(&self) -> Result<Accepted, Closed> {
        loop {
            let Event::Accepted {
                id, from, protocol, ..
            } = self.0.next(Wire::pop).await?
            else {
                unreachable!("a TCP listener only accepts");
            };
            // If it isn't in the map, it closed before it was taken.
            let wire = self.0.io.borrow().wires.get(&id).cloned();
            if let Some(wire) = wire {
                let conn = Conn {
                    id,
                    io: Rc::clone(&self.0.io),
                    wire,
                    answer: None,
                    certificate: None,
                };
                return Ok(Accepted {
                    conn,
                    from,
                    protocol,
                });
            }
        }
    }
}

/// A UDP listener. Dropping it stops listening.
#[derive(Debug)]
pub struct Datagrams(pub(super) Conn);

impl Datagrams {
    /// Waits for the next datagram. Returns the sender (`address:port`) and
    /// the data.
    ///
    /// If you read slowly, datagrams are dropped, as with any UDP socket.
    pub async fn recv(&self) -> Result<(String, Data), Closed> {
        let next = self.0.next(Wire::pop).await?;
        match next {
            Event::Datagram { from, data, .. } => Ok((from, data)),
            _ => unreachable!("a UDP listener only hears datagrams"),
        }
    }

    /// Sends a datagram to `to`, which must have sent one to this listener.
    pub fn send_to(&self, to: &str, data: impl Into<Data>) {
        let (id, to, data) = (self.0.id, to.to_owned(), data.into());
        self.0.push(Command::SendTo { id, to, data });
    }
}
