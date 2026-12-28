#![doc = include_str!("../GUIDE.md")]

mod bluetooth;
mod conn;

pub use bluetooth::*;
pub use conn::*;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::{pin, Pin};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use crate::*;

/// An extension written with async tasks.
///
/// The value itself is the extension's state. Tasks reach it through [`Cx`].
/// Wrap it in [`Tasks`] to export it:
/// `vrc_we_sdk::export!(Tasks<MyExtension>)`.
pub trait App: Default + 'static {
    /// What the extension is and what it may use.
    fn manifest() -> Manifest;

    /// The first task. It runs when the client starts the extension.
    fn start(cx: Cx<Self>) -> impl Future<Output = ()> + 'static;

    /// Handles an event that no task was waiting for: a button press, a
    /// field a script wrote, a method a script called.
    ///
    /// The state is borrowed as `self` here, so [`Cx::with`] panics. Use
    /// `self`, or do the work in a task.
    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        let _ = (cx, event);
    }

    /// Publishes the state: fields, pages and the status line.
    ///
    /// It runs after every event, once the tasks have run as far as they can.
    /// [`Cx::field`], [`Cx::page`], [`Cx::status`], [`Cx::options`],
    /// [`Cx::window`] and [`Cx::modal`] send only what changed, so it can set
    /// everything each time. The other methods send every time, so call them
    /// from `event` or a task.
    fn publish(&self, cx: &Cx<Self>) {
        let _ = cx;
    }
}

/// Runs an [`App`] as an [`Extension`].
///
/// Tests use it directly: create one with `default()`, pass events to
/// [`handle`](Extension::handle), and check the commands it returns.
pub struct Tasks<A: App>(Cx<A>);

impl<A: App> Tasks<A> {
    /// The context, to read the state in a test.
    pub fn cx(&self) -> &Cx<A> {
        &self.0
    }
}

impl<A: App> Default for Tasks<A> {
    fn default() -> Self {
        Self(Cx(Rc::new(Core {
            state: RefCell::new(A::default()),
            touched: Cell::new(false),
            until: RefCell::default(),
            io: Rc::default(),
            tasks: Rc::default(),
            calls: RefCell::default(),
            next_task: Cell::new(0),
            ready: Arc::default(),
        })))
    }
}

impl<A: App> Extension for Tasks<A> {
    fn manifest(&self) -> Manifest {
        A::manifest()
    }

    fn handle(&mut self, event: Event) -> Vec<Command> {
        let cx = &self.0;
        let unclaimed = match event {
            Event::Start => {
                cx.spawn(A::start).detach();
                None
            }
            Event::Cancel { id } => match cx.0.calls.borrow_mut().remove(&id) {
                Some(_) => None,
                None => Some(Event::Cancel { id }),
            },
            event => cx.0.io.borrow_mut().claim(event),
        };
        if let Some(event) = unclaimed {
            cx.with(|app| app.event(cx, event));
        }
        loop {
            cx.0.run();
            cx.0.state.borrow().publish(cx);
            if cx.0.idle() {
                break;
            }
        }
        let out = std::mem::take(&mut cx.0.io.borrow_mut().out);
        out
    }
}

impl<A: App> Drop for Tasks<A> {
    /// The tasks hold a `Cx`, which holds the tasks.
    fn drop(&mut self) {
        self.0 .0.calls.take();
        let running = self.0 .0.tasks.running.take();
        drop(running);
    }
}

struct Core<A> {
    state: RefCell<A>,
    /// Set by [`Cx::with`]: the conditions in `until` have to be checked again.
    touched: Cell<bool>,
    until: RefCell<Vec<Waker>>,
    io: Rc<RefCell<Io>>,
    tasks: Rc<Spawned>,
    /// The tasks answering calls, by call id.
    calls: RefCell<HashMap<u64, Task>>,
    next_task: Cell<u64>,
    ready: Arc<Mutex<VecDeque<u64>>>,
}

/// The tasks that haven't finished.
#[derive(Default)]
struct Spawned {
    running: RefCell<HashMap<u64, Running>>,
    /// Tasks whose handle was dropped. They are removed between polls: the
    /// drop may have happened while the state was borrowed, and dropping the
    /// task's future may need the state.
    stopped: RefCell<Vec<u64>>,
}

struct Running {
    /// None while it is being polled.
    future: Option<Pin<Box<dyn Future<Output = ()>>>>,
    /// The same one for every poll, so that [`park`] recognises it.
    waker: Waker,
}

impl<A> Core<A> {
    fn idle(&self) -> bool {
        self.tasks.stopped.borrow().is_empty() && self.queue().is_empty()
    }

    fn queue(&self) -> std::sync::MutexGuard<'_, VecDeque<u64>> {
        self.ready.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Polls until no task can make progress.
    fn run(&self) {
        loop {
            let stopped = self.tasks.stopped.borrow_mut().pop();
            if let Some(id) = stopped {
                let ended = self.tasks.running.borrow_mut().remove(&id);
                drop(ended);
                continue;
            }
            let next = self.queue().pop_front();
            if let Some(id) = next {
                self.step(id);
                continue;
            }
            if !self.touched.replace(false) {
                return;
            }
            for waker in self.until.take() {
                waker.wake();
            }
        }
    }

    fn step(&self, id: u64) {
        let running = &self.tasks.running;
        let taken = running
            .borrow_mut()
            .get_mut(&id)
            .and_then(|task| Some((task.future.take()?, task.waker.clone())));
        let Some((mut future, waker)) = taken else {
            return;
        };
        match future.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(()) => {
                drop(future);
                running.borrow_mut().remove(&id);
            }
            Poll::Pending => {
                if let Some(task) = running.borrow_mut().get_mut(&id) {
                    task.future = Some(future);
                }
            }
        }
    }
}

struct Ready {
    id: u64,
    queue: Arc<Mutex<VecDeque<u64>>>,
}

impl Wake for Ready {
    fn wake(self: Arc<Self>) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if !queue.contains(&self.id) {
            queue.push_back(self.id);
        }
    }
}

/// Adds `waker` to `parked`, unless it is there already.
fn park(parked: &mut Vec<Waker>, waker: &Waker) {
    if !parked.iter().any(|w| w.will_wake(waker)) {
        parked.push(waker.clone());
    }
}

/// A handle to a spawned task. Await it for the task's result.
///
/// Dropping the handle cancels the task. Keep it for as long as the task
/// should run, or call [`detach`](Self::detach).
#[must_use = "dropping a task cancels it: keep the handle or call `detach`"]
pub struct Task<T = ()> {
    id: u64,
    tasks: Rc<Spawned>,
    result: Rc<RefCell<Slot<T>>>,
    detached: bool,
}

impl<T> Task<T> {
    /// Lets the task run to its end without a handle.
    pub fn detach(mut self) {
        self.detached = true;
    }

    pub fn is_finished(&self) -> bool {
        !self.tasks.running.borrow().contains_key(&self.id)
    }
}

impl<T> Future for Task<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        Slot::poll(&self.result, cx)
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        if !self.detached && !self.is_finished() {
            self.tasks.stopped.borrow_mut().push(self.id);
        }
    }
}

impl<T> std::fmt::Debug for Task<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Task")
            .field("id", &self.id)
            .field("finished", &self.is_finished())
            .finish()
    }
}

/// What tasks use to reach the state, the client and each other.
///
/// Cloning it is cheap, and every clone refers to the same extension.
pub struct Cx<A>(Rc<Core<A>>);

impl<A> std::fmt::Debug for Cx<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cx").finish_non_exhaustive()
    }
}

impl<A> Clone for Cx<A> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<A: 'static> Cx<A> {
    /// Borrows the state to read or change it.
    ///
    /// # Panics
    ///
    /// If the state is borrowed already: inside another `with`, inside
    /// [`App::event`] or [`App::publish`], or in a `Drop` that runs there.
    pub fn with<T>(&self, f: impl FnOnce(&mut A) -> T) -> T {
        let mut state = self.0.state.try_borrow_mut().expect(
            "the state is borrowed already: `Cx::with` was called inside `with`, `event` or `publish`",
        );
        self.0.touched.set(true);
        f(&mut state)
    }

    /// Waits until `condition` is true of the state.
    pub async fn until(&self, mut condition: impl FnMut(&A) -> bool) {
        self.until_some(|state| condition(state).then_some(()))
            .await;
    }

    /// Waits until `find` returns `Some`, and returns what is in it.
    pub async fn until_some<T>(&self, mut find: impl FnMut(&A) -> Option<T>) -> T {
        std::future::poll_fn(|poll| match find(&self.0.state.borrow()) {
            Some(found) => Poll::Ready(found),
            None => {
                park(&mut self.0.until.borrow_mut(), poll.waker());
                Poll::Pending
            }
        })
        .await
    }

    /// Runs `task` alongside the others.
    ///
    /// Await the handle for the task's result. Dropping it cancels the task.
    pub fn spawn<F>(&self, task: impl FnOnce(Cx<A>) -> F) -> Task<F::Output>
    where
        F: Future + 'static,
    {
        let id = self.0.next_task.get();
        self.0.next_task.set(id + 1);
        let result: Rc<RefCell<Slot<F::Output>>> = Rc::default();
        let (work, done) = (task(self.clone()), Rc::clone(&result));
        let running = Running {
            future: Some(Box::pin(async move { Slot::fill(&done, work.await) })),
            waker: Waker::from(Arc::new(Ready {
                id,
                queue: Arc::clone(&self.0.ready),
            })),
        };
        self.0.tasks.running.borrow_mut().insert(id, running);
        self.0.queue().push_back(id);
        Task {
            id,
            tasks: Rc::clone(&self.0.tasks),
            result,
            detached: false,
        }
    }

    /// Runs `task` and replies to call `call` ([`Event::Call`]) with its
    /// result.
    ///
    /// The task is cancelled when the caller stops waiting
    /// ([`Event::Cancel`]). To undo something when that happens, do it in the
    /// `Drop` of a value the task holds.
    pub fn answer<F>(&self, call: u64, task: impl FnOnce(Cx<A>) -> F)
    where
        F: Future<Output = Value> + 'static,
    {
        let task = self.spawn(|cx| {
            let answer = task(cx.clone());
            async move {
                cx.reply(call, answer.await);
                let done = cx.0.calls.borrow_mut().remove(&call);
                drop(done);
            }
        });
        self.0.calls.borrow_mut().insert(call, task);
    }

    /// Replies to call `call` ([`Event::Call`]).
    pub fn reply(&self, call: u64, value: impl Into<Value>) {
        let value = value.into();
        self.send(Command::Reply { id: call, value });
    }

    /// Answers [`Event::Resolve`] `id` with the item's data, or `None` if the
    /// item is gone.
    pub fn resolved(&self, id: u64, data: impl Into<Value>) {
        let data = data.into();
        self.send(Command::Resolved { id, data });
    }

    /// Answers [`Event::Import`] `id` with the item the data was saved as, or
    /// `None` if you refused it.
    pub fn imported(&self, id: u64, item: Option<Item>) {
        self.send(Command::Imported { id, item });
    }

    /// Sends any [`Command`].
    ///
    /// Use it for commands that have no method here. The answer to a request
    /// sent this way goes to [`App::event`].
    pub fn send(&self, command: Command) {
        self.0.io.borrow_mut().out.push(command);
    }

    /// Returns an unused id, for a command that needs one.
    pub fn id(&self) -> u64 {
        self.0.io.borrow_mut().id()
    }

    /// Sets a field of the namespace. Does nothing if the value is the same.
    pub fn field(&self, name: &str, value: impl Into<Value>) {
        let value = value.into();
        let io = &mut *self.0.io.borrow_mut();
        if io.fields.get(name) != Some(&value) {
            io.fields.insert(name.to_owned(), value.clone());
            let name = name.to_owned();
            io.out.push(Command::Field { name, value });
        }
    }

    /// Shows `view` on a page. Does nothing if the view is the same.
    pub fn page(&self, page: &str, view: impl Into<Node>) {
        let view = view.into();
        let io = &mut *self.0.io.borrow_mut();
        if io.pages.get(page) != Some(&view) {
            io.pages.insert(page.to_owned(), view.clone());
            let page = page.to_owned();
            io.out.push(Command::Page { page, view });
        }
    }

    /// Sets the line in the client's status bar, or removes it. Does nothing
    /// if it is the same.
    pub fn status(&self, status: Option<Status>) {
        let io = &mut *self.0.io.borrow_mut();
        if io.status != status {
            io.status = status.clone();
            io.out.push(Command::Status(status));
        }
    }

    /// Sets the items of a list that actions pick from ([`Param::options`]).
    /// Does nothing if they are the same.
    pub fn options(&self, list: &str, items: Vec<Item>) {
        let io = &mut *self.0.io.borrow_mut();
        if io.lists.get(list) != Some(&items) {
            io.lists.insert(list.to_owned(), items.clone());
            let list = list.to_owned();
            io.out.push(Command::Options { list, items });
        }
    }

    /// Opens a window, or changes the one open as `id`. Does nothing if it
    /// shows the same already.
    ///
    /// When the user closes it, [`App::event`] gets [`Event::WindowClosed`],
    /// and the next call opens it again. An extension has one window at a time.
    pub fn window(&self, id: &str, title: &str, view: impl Into<Node>) {
        let shown = (title.to_owned(), view.into());
        let io = &mut *self.0.io.borrow_mut();
        if io.windows.get(id) != Some(&shown) {
            io.windows.insert(id.to_owned(), shown.clone());
            let (id, (title, view)) = (id.to_owned(), shown);
            io.out.push(Command::Window { id, title, view });
        }
    }

    /// Closes a window. Does nothing if it isn't open.
    pub fn close_window(&self, id: &str) {
        let io = &mut *self.0.io.borrow_mut();
        if io.windows.remove(id).is_some() {
            io.out.push(Command::CloseWindow { id: id.to_owned() });
        }
    }

    /// Opens a modal over the main window, or changes the one open as `id`.
    /// Does nothing if it shows the same already.
    ///
    /// When the user closes it, [`App::event`] gets [`Event::ModalClosed`],
    /// and the next call opens it again.
    pub fn modal(&self, id: &str, title: &str, view: impl Into<Node>) {
        let shown = (title.to_owned(), view.into());
        let io = &mut *self.0.io.borrow_mut();
        if io.modals.get(id) != Some(&shown) {
            io.modals.insert(id.to_owned(), shown.clone());
            let (id, (title, view)) = (id.to_owned(), shown);
            io.out.push(Command::Modal { id, title, view });
        }
    }

    /// Closes a modal. Does nothing if it isn't open.
    pub fn close_modal(&self, id: &str) {
        let io = &mut *self.0.io.borrow_mut();
        if io.modals.remove(id).is_some() {
            io.out.push(Command::CloseModal { id: id.to_owned() });
        }
    }

    /// Moves one part of a view without sending the view again
    /// ([`Command::Mark`]).
    pub fn mark(&self, view: &str, id: &str, mark: Mark) {
        let (view, id) = (view.to_owned(), id.to_owned());
        self.send(Command::Mark { view, id, mark });
    }

    /// Shows a notification: a [`Notification`], or a text for one with only a
    /// title.
    pub fn notify(&self, notification: impl Into<Notification>) {
        let Notification {
            title,
            body,
            seconds,
            buttons,
        } = notification.into();
        self.send(Command::Notify {
            title,
            body,
            seconds,
            buttons,
        });
    }

    /// Writes a line to the extension's log, to see what it is doing.
    ///
    /// It shows in the terminal the client was started from, and in the
    /// extension's details in **Settings → Extensions**. The client keeps the
    /// latest lines in memory only, and skips some if there are too many, so a
    /// loop that logs can't slow it down.
    pub fn log(&self, text: impl std::fmt::Display) {
        let mut text = text.to_string();
        text.truncate(cut_to(&text, LOG_TEXT_MAX).len());
        self.send(Command::Log { text });
    }

    /// Sends an OSC message with one argument to VRChat.
    ///
    /// For more arguments, use [`osc_message`](Self::osc_message). For an
    /// avatar parameter, [`parameter`](Self::parameter) is shorter.
    pub fn osc(&self, addr: &str, arg: impl Into<OscArg>) {
        self.osc_message(OscMessage::new(addr, arg));
    }

    /// Sends an OSC message to VRChat.
    pub fn osc_message(&self, message: OscMessage) {
        self.send(Command::Osc(message));
    }

    /// Sets a parameter of the avatar, by its name
    /// (`/avatar/parameters/<name>`).
    pub fn parameter(&self, name: &str, value: impl Into<OscArg>) {
        self.osc(&format!("{OSC_PARAMETERS}{name}"), value);
    }

    /// Fires a signal of the namespace.
    pub fn signal(&self, name: &str, value: impl Into<Value>) {
        let (name, value) = (name.to_owned(), value.into());
        self.send(Command::Signal { name, value });
    }

    fn ask<T>(&self, key: Key, command: Command, read: fn(Event) -> T) -> Asked<T> {
        let mut io = self.0.io.borrow_mut();
        let slot = io.wait(key);
        io.ask(command);
        Asked { slot, read }
    }

    fn timer(&self, after: Duration) -> (String, Asked<Duration>) {
        let id = format!("{TIMER}{}", self.id());
        let command = Command::Timer {
            id: id.clone(),
            after_ms: u32::try_from(after.as_millis()).unwrap_or(u32::MAX),
        };
        let asked = self.ask(Key::Timer(id.clone()), command, |event| match event {
            Event::Timer { at_ms, .. } => Duration::from_millis(at_ms),
            _ => unreachable!("keyed by its answer"),
        });
        (id, asked)
    }

    /// Waits for `duration`.
    ///
    /// Timers run on the client's tick ([`TICK_HZ`] times a second), so it
    /// ends on the first tick after that. Dropping it cancels the timer. An
    /// extension has [`TIMERS_MAX`] timers; one more starts once another ends.
    pub fn sleep(&self, duration: Duration) -> Sleep {
        let (id, answer) = self.timer(duration);
        Sleep {
            answer,
            io: Rc::clone(&self.0.io),
            id,
        }
    }

    /// Waits for the client's next tick and returns the time on its clock.
    ///
    /// Compare two of these times to know how much passed. Use it to move
    /// something smoothly.
    pub async fn tick(&self) -> Duration {
        self.timer(Duration::ZERO).1.await
    }

    /// Runs `work` for at most `limit`. If time runs out, `work` is dropped
    /// and this returns an error.
    pub async fn timeout<T>(
        &self,
        limit: Duration,
        work: impl Future<Output = T>,
    ) -> Result<T, Error> {
        match race(work, self.sleep(limit)).await {
            Either::First(done) => Ok(done),
            Either::Second(()) => Err(Error(format!("timed out after {limit:?}"))),
        }
    }

    /// Sends an HTTP request and returns the whole response.
    ///
    /// A status such as 404 is still a response. For a response that
    /// is long or never ends, open an [`Endpoint::Http`] instead.
    ///
    /// Send as many as you need. [`NET_OPEN_MAX`] requests and connections are
    /// open at a time, and the others follow as those finish.
    pub fn http(&self, request: HttpRequest) -> Asked<Result<HttpResponse, Error>> {
        let id = self.id();
        let command = Command::Http {
            id,
            method: request.method,
            url: request.url,
            headers: request.headers,
            body: request.body,
            certificate: request.certificate,
        };
        self.ask(Key::Http(id), command, |event| match event {
            Event::Http { response, .. } => response.map_err(Error),
            _ => unreachable!("keyed by its answer"),
        })
    }

    /// Stores `value` under `key`. It is kept when the client restarts.
    ///
    /// A key is at most 64 letters, digits and `_`, and doesn't start with a
    /// digit ([`is_store_key`]).
    pub fn store(&self, key: &str, value: impl Into<String>) {
        let (key, value) = (key.to_owned(), value.into());
        self.send(Command::Store { key, value });
    }

    /// Reads what [`store`](Self::store) keeps under `key`.
    pub fn load(&self, key: &str) -> Asked<Option<String>> {
        let key = key.to_owned();
        let command = Command::Load { key: key.clone() };
        self.ask(Key::Load(key), command, |event| match event {
            Event::Loaded { value, .. } => value,
            _ => unreachable!("keyed by its answer"),
        })
    }

    /// Removes what is stored under `key`.
    pub fn unstore(&self, key: &str) {
        let key = key.to_owned();
        self.send(Command::Unstore { key });
    }

    /// Stores a secret in the system keyring. The manifest declares `slot`.
    pub fn store_secret(&self, slot: &str, value: impl Into<String>) {
        let (slot, value) = (slot.to_owned(), value.into());
        self.send(Command::StoreSecret { slot, value });
    }

    /// Reads a secret. It is `None` when nothing is stored, and also when the
    /// keyring can't be read, so don't treat `None` as deleted.
    pub fn load_secret(&self, slot: &str) -> Asked<Option<String>> {
        let slot = slot.to_owned();
        let command = Command::LoadSecret { slot: slot.clone() };
        self.ask(Key::Secret(slot), command, |event| match event {
            Event::SecretLoaded { value, .. } => value,
            _ => unreachable!("keyed by its answer"),
        })
    }

    /// Removes a secret.
    pub fn unstore_secret(&self, slot: &str) {
        let slot = slot.to_owned();
        self.send(Command::UnstoreSecret { slot });
    }

    /// Asks the user for a file. It is `None` if they cancel.
    pub fn pick_file(
        &self,
        filter: Option<FileFilter>,
    ) -> Asked<Result<Option<PickedFile>, Error>> {
        let id = self.id();
        let command = Command::PickFile { id, filter };
        self.ask(Key::File(id), command, |event| match event {
            Event::Picked { error: Some(e), .. } => Err(Error(e)),
            Event::Picked { file, .. } => Ok(file),
            _ => unreachable!("keyed by its answer"),
        })
    }

    /// Asks the user where to save `data`, suggesting `name`.
    pub fn save_file(&self, name: &str, data: impl Into<Data>) -> Asked<Result<(), Error>> {
        let (id, name, data) = (self.id(), name.to_owned(), data.into());
        let command = Command::SaveFile { id, name, data };
        self.ask(Key::Saved(id), command, |event| match event {
            Event::Saved { ok: true, .. } => Ok(()),
            Event::Saved { error, .. } => Err(Error(error.unwrap_or_default())),
            _ => unreachable!("keyed by its answer"),
        })
    }

    /// Calls `method` on a contact's copy of this extension
    /// ([`Command::Fire`]). It returns [`Value::None`] if the call can't
    /// reach them.
    pub fn fire(&self, contact: &Contact, method: &str, args: Vec<Value>) -> Asked<Value> {
        let id = self.id();
        let command = Command::Fire {
            id,
            contact: contact.id.clone(),
            method: method.to_owned(),
            args,
        };
        self.ask(Key::Fired(id), command, |event| match event {
            Event::Fired { value, .. } => value,
            _ => unreachable!("keyed by its answer"),
        })
    }

    /// Every device the user has picked, oldest first. They are remembered
    /// between runs, and may be switched off or out of reach.
    ///
    /// The list is empty until the client sends it, just after the start.
    /// [`App::event`] gets [`Event::Devices`] then and whenever it changes.
    pub fn devices(&self) -> Vec<Device> {
        self.0.io.borrow().devices.clone()
    }

    /// Shows the device picker and returns the device picked, or `None`. The
    /// manifest has a grant for `kind`.
    pub async fn pick_device(&self, kind: DeviceKind) -> Option<Device> {
        self.pick(kind, false).await.pop()
    }

    /// Shows the device picker and returns the devices picked, which may be
    /// none. Devices picked earlier stay picked ([`devices`](Self::devices)
    /// lists them all).
    pub async fn pick_devices(&self, kind: DeviceKind) -> Vec<Device> {
        self.pick(kind, true).await
    }

    async fn pick(&self, kind: DeviceKind, many: bool) -> Vec<Device> {
        let id = self.id();
        let command = Command::PickDevices { id, kind, many };
        let picked = self.ask(Key::Devices(id), command, |event| match event {
            Event::DevicesPicked { devices, .. } => devices,
            _ => unreachable!("keyed by its answer"),
        });
        let picked = picked.await;
        let mut devices = self.devices();
        devices.retain(|d| picked.contains(&d.id));
        devices
    }

    /// Finds the current address of a network device. This takes up to 5
    /// seconds, and is needed once per run before connecting to it.
    pub fn locate(&self, device: &Device) -> Asked<Result<DeviceAt, Error>> {
        let device = device.id.clone();
        let command = Command::LocateDevice {
            device: device.clone(),
        };
        self.ask(Key::Located(device), command, |event| match event {
            Event::DeviceLocated { at, .. } => at.map_err(Error),
            _ => unreachable!("keyed by its answer"),
        })
    }

    /// Removes a device from those picked. Open connections to it stay open.
    pub fn forget(&self, device: &Device) {
        let device = device.id.clone();
        self.send(Command::ForgetDevice { device });
    }

    /// Opens a connection.
    ///
    /// If [`NET_OPEN_MAX`] requests and connections are open, this waits until
    /// one is done.
    pub async fn open(&self, to: Endpoint) -> Result<Conn, Error> {
        let conn = Conn::opening(&self.0.io, |id| Command::Open { id, to });
        Ok(conn.opened().await?)
    }

    /// Connects to a Bluetooth device, looking for it for up to 15 seconds.
    pub async fn open_bluetooth(&self, device: &Device) -> Result<BtConn, Error> {
        let device = device.id.clone();
        let conn = self.open(Endpoint::Bluetooth { device }).await?;
        Ok(BtConn::offered(conn).await?)
    }

    /// Listens for TCP connections on `port`.
    pub async fn listen(&self, port: u16, serve: Serve) -> Result<Listener, Error> {
        let listen = |id| Command::Listen {
            id,
            proto: Proto::Tcp,
            port,
            serve,
        };
        let conn = Conn::opening(&self.0.io, listen).opened().await?;
        Ok(Listener(conn))
    }

    /// Listens for UDP datagrams on `port`.
    pub async fn listen_udp(&self, port: u16) -> Result<Datagrams, Error> {
        let listen = |id| Command::Listen {
            id,
            proto: Proto::Udp,
            port,
            serve: Serve::Raw,
        };
        let conn = Conn::opening(&self.0.io, listen).opened().await?;
        Ok(Datagrams(conn))
    }
}

/// Why something failed, in words.
///
/// Every fallible method here returns it, so `?` works between them. It
/// converts from text for errors of your own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(why: String) -> Self {
        Self(why)
    }
}

impl From<&str> for Error {
    fn from(why: &str) -> Self {
        Self(why.to_owned())
    }
}

impl From<Closed> for Error {
    fn from(closed: Closed) -> Self {
        Self(closed.to_string())
    }
}

/// An HTTP request for [`Cx::http`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, Header)>,
    pub body: Option<Data>,
    /// The only certificate to accept ([`NetGrant::self_signed`]).
    pub certificate: Option<String>,
}

impl HttpRequest {
    pub fn new(method: &str, url: impl Into<String>) -> Self {
        Self {
            method: method.to_owned(),
            url: url.into(),
            headers: Vec::new(),
            body: None,
            certificate: None,
        }
    }

    pub fn get(url: impl Into<String>) -> Self {
        Self::new("GET", url)
    }

    pub fn post(url: impl Into<String>) -> Self {
        Self::new("POST", url)
    }

    /// Adds a header: text, or [`Header::Secret`] for one the client fills in
    /// from the keyring.
    pub fn header(mut self, name: &str, value: impl Into<Header>) -> Self {
        self.headers.push((name.to_owned(), value.into()));
        self
    }

    /// Sets the body and its `Content-Type`.
    pub fn body(self, content_type: &str, body: impl Into<Data>) -> Self {
        let mut request = self.header("Content-Type", content_type);
        request.body = Some(body.into());
        request
    }
}

/// A notification for [`Cx::notify`]. A `&str` or `String` converts to one with
/// only a title.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Notification {
    pub title: String,
    pub body: String,
    pub seconds: u32,
    pub buttons: Vec<NotifyButton>,
}

impl Notification {
    /// One that stays up for 5 seconds.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: String::new(),
            seconds: 5,
            buttons: Vec::new(),
        }
    }

    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = body.into();
        self
    }

    pub fn seconds(mut self, seconds: u32) -> Self {
        self.seconds = seconds;
        self
    }

    /// Adds a button. A press arrives as [`Event::Ui`] with an empty page and
    /// this id.
    pub fn button(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.buttons.push(NotifyButton {
            id: id.into(),
            label: label.into(),
        });
        self
    }
}

impl From<&str> for Notification {
    fn from(title: &str) -> Self {
        Self::new(title)
    }
}

impl From<String> for Notification {
    fn from(title: String) -> Self {
        Self::new(title)
    }
}

/// The answer to a request. Await it.
///
/// The request was sent when the method was called, so several requests made
/// before the first `await` run at the same time. Dropping this ignores the
/// answer; it doesn't undo the request.
#[must_use = "await it for the answer"]
pub struct Asked<T> {
    slot: Rc<RefCell<Slot<Event>>>,
    read: fn(Event) -> T,
}

impl<T> Future for Asked<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        Slot::poll(&self.slot, cx).map(self.read)
    }
}

impl<T> std::fmt::Debug for Asked<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asked").finish_non_exhaustive()
    }
}

/// Holds one value until the task waiting for it takes it.
struct Slot<T> {
    value: Option<T>,
    waker: Option<Waker>,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self {
            value: None,
            waker: None,
        }
    }
}

impl<T> Slot<T> {
    fn fill(slot: &RefCell<Self>, value: T) {
        let mut slot = slot.borrow_mut();
        slot.value = Some(value);
        if let Some(waker) = slot.waker.take() {
            waker.wake();
        }
    }

    fn poll(slot: &RefCell<Self>, cx: &mut Context<'_>) -> Poll<T> {
        let mut slot = slot.borrow_mut();
        match slot.value.take() {
            Some(value) => Poll::Ready(value),
            None => {
                slot.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// A running timer ([`Cx::sleep`]). Dropping it cancels the timer.
#[must_use = "await it: dropping it cancels the timer"]
pub struct Sleep {
    answer: Asked<Duration>,
    io: Rc<RefCell<Io>>,
    id: String,
}

impl Future for Sleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        Pin::new(&mut self.answer).poll(cx).map(|_| ())
    }
}

impl std::fmt::Debug for Sleep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sleep").finish_non_exhaustive()
    }
}

impl Drop for Sleep {
    fn drop(&mut self) {
        self.io.borrow_mut().cancel_timer(&self.id);
    }
}

/// The prefix of the ids of [`Cx`]'s own timers.
const TIMER: &str = "task-";

/// Identifies the answer to a request. The client answers requests with the
/// same key in the order they were made.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Timer(String),
    Load(String),
    Secret(String),
    Http(u64),
    File(u64),
    Saved(u64),
    Devices(u64),
    Located(String),
    Fired(u64),
}

impl Key {
    fn of(event: &Event) -> Option<Self> {
        Some(match event {
            Event::Timer { id, .. } => Self::Timer(id.clone()),
            Event::Loaded { key, .. } => Self::Load(key.clone()),
            Event::SecretLoaded { slot, .. } => Self::Secret(slot.clone()),
            Event::Http { id, .. } => Self::Http(*id),
            Event::Picked { id, .. } => Self::File(*id),
            Event::Saved { id, .. } => Self::Saved(*id),
            Event::DevicesPicked { id, .. } => Self::Devices(*id),
            Event::DeviceLocated { device, .. } => Self::Located(device.clone()),
            Event::Fired { id, .. } => Self::Fired(*id),
            _ => return None,
        })
    }
}

/// Queues commands past the number the client accepts at the same time. It would drop
/// them.
#[derive(Default)]
struct Room {
    used: usize,
    waiting: VecDeque<Command>,
}

impl Room {
    fn take(&mut self, max: usize, command: Command, out: &mut Vec<Command>) {
        if self.used < max {
            self.used += 1;
            out.push(command);
        } else {
            self.waiting.push_back(command);
        }
    }

    /// Removes a command that still waits. Returns whether there was one.
    fn withdraw(&mut self, held: impl FnMut(&Command) -> bool) -> bool {
        let at = self.waiting.iter().position(held);
        at.and_then(|at| self.waiting.remove(at)).is_some()
    }

    fn free(&mut self, out: &mut Vec<Command>) {
        match self.waiting.pop_front() {
            Some(command) => out.push(command),
            None => self.used -= 1,
        }
    }
}

/// The commands to send, and who waits for each answer.
#[derive(Default)]
struct Io {
    out: Vec<Command>,
    last_id: u64,
    slots: HashMap<Key, VecDeque<Rc<RefCell<Slot<Event>>>>>,
    timers: Room,
    loads: Room,
    /// Requests, connections and listeners, those accepted aside.
    network: Room,
    /// Connections and listeners, until the client says they are closed.
    wires: HashMap<u64, Rc<RefCell<Wire>>>,
    devices: Vec<Device>,
    fields: HashMap<String, Value>,
    pages: HashMap<String, Node>,
    status: Option<Status>,
    lists: HashMap<String, Vec<Item>>,
    /// What each open window shows: its title and view.
    windows: HashMap<String, (String, Node)>,
    modals: HashMap<String, (String, Node)>,
}

impl Io {
    fn id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    fn wait(&mut self, key: Key) -> Rc<RefCell<Slot<Event>>> {
        let slot = Rc::default();
        let slots = self.slots.entry(key).or_default();
        slots.push_back(Rc::clone(&slot));
        slot
    }

    fn ask(&mut self, command: Command) {
        match command {
            Command::Timer { .. } => self.timers.take(TIMERS_MAX, command, &mut self.out),
            Command::Load { .. } => self.loads.take(LOADS_MAX, command, &mut self.out),
            Command::Http { .. }
            | Command::LocateDevice { .. }
            | Command::Open { .. }
            | Command::Listen { .. } => {
                self.network.take(NET_OPEN_MAX, command, &mut self.out);
            }
            command => self.out.push(command),
        }
    }

    /// Delivers `event` to the task waiting for it. Returns it if there is
    /// none.
    fn claim(&mut self, event: Event) -> Option<Event> {
        match &event {
            Event::Devices { list } => self.devices = list.clone(),
            Event::WindowClosed { id } => drop(self.windows.remove(id)),
            Event::ModalClosed { id } => drop(self.modals.remove(id)),
            _ => {}
        }
        let Some(key) = Key::of(&event) else {
            return self.on_wire(event);
        };
        let Some(slots) = self.slots.get_mut(&key) else {
            // A sleep dropped just as its timer fired.
            let ours = matches!(&key, Key::Timer(id) if id.starts_with(TIMER));
            return (!ours).then_some(event);
        };
        let slot = slots.pop_front();
        if slots.is_empty() {
            self.slots.remove(&key);
        }
        match key {
            Key::Timer(_) => self.timers.free(&mut self.out),
            Key::Load(_) => self.loads.free(&mut self.out),
            Key::Http(_) | Key::Located(_) => self.network.free(&mut self.out),
            _ => {}
        }
        if let Some(slot) = slot {
            Slot::fill(&slot, event);
        }
        None
    }

    /// Cancels timer `id`, unless it has fired.
    fn cancel_timer(&mut self, id: &str) {
        if self.slots.remove(&Key::Timer(id.to_owned())).is_none() {
            return;
        }
        let held = |c: &Command| matches!(c, Command::Timer { id: held, .. } if held == id);
        if self.timers.withdraw(held) {
            return;
        }
        self.out.push(Command::CancelTimer { id: id.to_owned() });
        self.timers.free(&mut self.out);
    }
}

/// Which future [`race`] saw finish first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Either<A, B> {
    First(A),
    Second(B),
}

/// Waits for the first of two futures to finish, and drops the other. If both
/// are ready, `first` wins.
pub async fn race<A, B>(
    first: impl Future<Output = A>,
    second: impl Future<Output = B>,
) -> Either<A, B> {
    let (mut first, mut second) = (pin!(first), pin!(second));
    std::future::poll_fn(|cx| {
        if let Poll::Ready(a) = first.as_mut().poll(cx) {
            return Poll::Ready(Either::First(a));
        }
        second.as_mut().poll(cx).map(Either::Second)
    })
    .await
}

/// Runs futures at the same time and returns their results in order.
pub async fn join_all<F: Future>(work: impl IntoIterator<Item = F>) -> Vec<F::Output> {
    let mut work: Vec<_> = work.into_iter().map(|f| (Box::pin(f), None)).collect();
    std::future::poll_fn(|cx| {
        let mut left = false;
        for (task, done) in &mut work {
            if done.is_none() {
                match task.as_mut().poll(cx) {
                    Poll::Ready(value) => *done = Some(value),
                    Poll::Pending => left = true,
                }
            }
        }
        if left {
            return Poll::Pending;
        }
        Poll::Ready(
            work.iter_mut()
                .filter_map(|(_, done)| done.take())
                .collect(),
        )
    })
    .await
}

#[cfg(test)]
mod tests;
