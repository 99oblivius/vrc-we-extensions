use super::*;

#[derive(Default)]
struct Probe {
    said: Vec<String>,
    go: bool,
    held: Vec<Task>,
    unclaimed: Vec<Event>,
}

impl App for Probe {
    fn manifest() -> Manifest {
        unimplemented!("no test asks for it")
    }

    async fn start(_: Cx<Self>) {}

    fn event(&mut self, _: &Cx<Self>, event: Event) {
        self.unclaimed.push(event);
    }

    fn publish(&self, cx: &Cx<Self>) {
        cx.field("said", self.said.len() as f64);
    }
}

fn say(cx: &Cx<Probe>, what: impl Into<String>) {
    let what = what.into();
    cx.with(|p| p.said.push(what));
}

fn said(t: &Tasks<Probe>) -> Vec<String> {
    t.cx().with(|p| std::mem::take(&mut p.said))
}

/// Starts `work`, and what it asked right away.
fn begin<F: Future<Output = ()> + 'static>(
    t: &mut Tasks<Probe>,
    work: impl FnOnce(Cx<Probe>) -> F + 'static,
) -> Vec<Command> {
    t.cx().spawn(work).detach();
    turn(t)
}

/// An event nothing waits on, which lets tasks go on.
fn turn(t: &mut Tasks<Probe>) -> Vec<Command> {
    let mut out = t.handle(Event::WindowClosed { id: "-".into() });
    out.retain(|c| !matches!(c, Command::Field { .. }));
    out
}

fn asks(t: &mut Tasks<Probe>, event: Event) -> Vec<Command> {
    let mut out = t.handle(event);
    out.retain(|c| !matches!(c, Command::Field { .. }));
    out
}

fn timers(out: &[Command]) -> Vec<(String, u32)> {
    out.iter()
        .filter_map(|c| match c {
            Command::Timer { id, after_ms } => Some((id.clone(), *after_ms)),
            _ => None,
        })
        .collect()
}

fn fired(id: &str) -> Event {
    Event::Timer {
        id: id.into(),
        at_ms: 0,
    }
}

fn open_id(out: &[Command]) -> u64 {
    out.iter()
        .find_map(|c| match c {
            Command::Open { id, .. } | Command::Listen { id, .. } => Some(*id),
            _ => None,
        })
        .expect("a connection opens")
}

fn opened(id: u64) -> Event {
    Event::Opened {
        id,
        answer: None,
        certificate: None,
    }
}

fn closed(id: u64, error: Option<&str>) -> Event {
    Event::Closed {
        id,
        error: error.map(str::to_owned),
        close: None,
    }
}

fn received(id: u64, text: &str) -> Event {
    Event::Received {
        id,
        data: Data::Text(text.into()),
    }
}

fn tcp() -> Endpoint {
    Endpoint::tcp("h", 1)
}

#[test]
fn tasks_wait_beside_each_other_and_each_answer_goes_to_who_asked() {
    let mut t = Tasks::<Probe>::default();
    let out = begin(&mut t, |cx| async move {
        let asked = ["a", "b"].map(|u| cx.http(HttpRequest::get(u)));
        for answer in join_all(asked).await {
            say(
                &cx,
                answer.map_or_else(|e| e.to_string(), |r| r.status.to_string()),
            );
        }
        say(&cx, format!("{:?}", cx.load("k").await));
    });
    let ids: Vec<u64> = out
        .iter()
        .map(|c| match c {
            Command::Http { id, .. } => *id,
            c => panic!("{c:?}"),
        })
        .collect();
    assert_eq!(ids.len(), 2, "both are asked at the same time");
    let answer = |id, status| Event::Http {
        id,
        response: Ok(HttpResponse {
            status,
            headers: Vec::new(),
            body: Data::Text(String::new()),
            certificate: None,
        }),
    };
    assert!(asks(&mut t, answer(ids[1], 202)).is_empty());
    let out = asks(&mut t, answer(ids[0], 201));
    assert_eq!(out, [Command::Load { key: "k".into() }]);
    asks(
        &mut t,
        Event::Loaded {
            key: "k".into(),
            value: Some("v".into()),
        },
    );
    assert_eq!(said(&t), ["201", "202", "Some(\"v\")"]);
    asks(&mut t, answer(ids[0], 200));
    let unclaimed = t.cx().with(|p| p.unclaimed.len());
    assert_eq!(unclaimed, 2, "an answer nobody waits on is the app's");
}

#[test]
fn a_dropped_wait_is_cancelled_and_a_race_drops_the_loser() {
    let mut t = Tasks::<Probe>::default();
    let out = begin(&mut t, |cx| async move {
        let late = cx
            .timeout(Duration::from_millis(500), cx.http(HttpRequest::get("u")))
            .await;
        say(&cx, late.unwrap_err().to_string());
        let quick = cx.timeout(Duration::from_millis(900), cx.load("k")).await;
        say(&cx, format!("{quick:?}"));
    });
    let [(first, 500)] = &timers(&out)[..] else {
        panic!("{out:?}");
    };
    let out = asks(&mut t, fired(first));
    let [(second, 900)] = &timers(&out)[..] else {
        panic!("{out:?}");
    };
    let loaded = Event::Loaded {
        key: "k".into(),
        value: None,
    };
    let out = asks(&mut t, loaded);
    assert_eq!(out, [Command::CancelTimer { id: second.clone() }]);
    assert_eq!(said(&t), ["timed out after 500ms", "Ok(None)"]);
    asks(&mut t, fired(second));
    let turns = |e: &Event| matches!(e, Event::WindowClosed { .. });
    assert!(
        t.cx().with(|p| p.unclaimed.iter().all(turns)),
        "a timer that fired as it was cancelled is nobody's"
    );
}

#[test]
fn waits_and_loads_past_what_the_client_holds_wait_for_room() {
    let mut t = Tasks::<Probe>::default();
    let out = begin(&mut t, |cx| async move {
        let waits = (0..=TIMERS_MAX).map(|n| cx.sleep(Duration::from_millis(n as u64)));
        join_all(waits).await;
        say(&cx, "all");
    });
    let first = timers(&out);
    assert_eq!(first.len(), TIMERS_MAX);
    let last = timers(&asks(&mut t, fired(&first[0].0)));
    assert_eq!(last.len(), 1, "one that ended made room");
    for (id, _) in first[1..].iter().chain(&last) {
        asks(&mut t, fired(id));
    }
    assert_eq!(said(&t), ["all"]);

    let out = begin(&mut t, |cx| async move {
        let loads = (0..=LOADS_MAX).map(|n| cx.load(&format!("k{n}")));
        join_all(loads).await;
        say(&cx, "loaded");
    });
    assert_eq!(out.len(), LOADS_MAX);
    for n in 0..=LOADS_MAX {
        let key = format!("k{n}");
        asks(&mut t, Event::Loaded { key, value: None });
    }
    assert_eq!(said(&t), ["loaded"]);
}

#[test]
fn a_connection_reads_what_came_before_its_end_and_closes_when_dropped() {
    let mut t = Tasks::<Probe>::default();
    let read = |cx: Cx<Probe>| async move {
        match cx.open(tcp()).await {
            Ok(conn) => loop {
                match conn.recv().await {
                    Ok(Data::Text(text)) if text == "bye" => break,
                    Ok(data) => say(&cx, format!("{data:?}")),
                    Err(why) => {
                        say(&cx, why.to_string());
                        break;
                    }
                }
            },
            Err(why) => say(&cx, format!("not open: {why}")),
        }
    };
    let id = open_id(&begin(&mut t, read));
    asks(&mut t, closed(id, Some("refused")));
    assert_eq!(said(&t), ["not open: refused"]);

    let id = open_id(&begin(&mut t, read));
    asks(&mut t, opened(id));
    asks(&mut t, received(id, "one"));
    let out = asks(&mut t, closed(id, None));
    assert!(out.is_empty(), "it is closed already: {out:?}");
    assert_eq!(said(&t), ["Text(\"one\")", "closed"]);

    let id = open_id(&begin(&mut t, read));
    asks(&mut t, opened(id));
    let out = asks(&mut t, received(id, "bye"));
    assert_eq!(out, [Command::Close { id }]);
    let before = t.cx().with(|p| p.unclaimed.len());
    asks(&mut t, received(id, "late"));
    asks(&mut t, closed(id, None));
    let after = t.cx().with(|p| p.unclaimed.len());
    assert_eq!(before, after, "what comes after is dropped");
}

#[test]
fn a_task_ends_with_its_handle_even_from_inside_the_state() {
    struct Guard(Cx<Probe>);
    impl Drop for Guard {
        fn drop(&mut self) {
            say(&self.0, "ended");
        }
    }
    let mut t = Tasks::<Probe>::default();
    let task = t.cx().spawn(|cx| async move {
        let _guard = Guard(cx.clone());
        let conn = cx.open(tcp()).await;
        std::future::pending::<()>().await;
        drop(conn);
    });
    t.cx().with(|p| p.held.push(task));
    let id = open_id(&turn(&mut t));
    asks(&mut t, opened(id));
    assert!(t.cx().with(|p| !p.held[0].is_finished()));
    t.cx().with(|p| p.held.clear());
    assert!(said(&t).is_empty(), "between steps, not in the borrow");
    assert_eq!(turn(&mut t), [Command::Close { id }]);
    assert_eq!(said(&t), ["ended"]);
}

#[test]
fn a_call_is_answered_once_and_a_cancelled_one_never() {
    let mut t = Tasks::<Probe>::default();
    for call in [7, 8] {
        t.cx().answer(call, |cx| async move {
            cx.until(|p| p.go).await;
            Value::Number(call as f64)
        });
    }
    assert!(turn(&mut t).is_empty());
    assert!(asks(&mut t, Event::Cancel { id: 7 }).is_empty());
    t.cx().with(|p| p.go = true);
    let replies = [Command::Reply {
        id: 8,
        value: Value::Number(8.0),
    }];
    assert_eq!(turn(&mut t), replies);
    asks(&mut t, Event::Cancel { id: 8 });
    let last = t.cx().with(|p| p.unclaimed.pop());
    assert_eq!(last, Some(Event::Cancel { id: 8 }), "it was answered");
}

#[test]
fn the_state_changed_by_one_task_wakes_another_and_only_changes_are_published() {
    let mut t = Tasks::<Probe>::default();
    begin(&mut t, |cx| async move {
        cx.until(|p| p.said.len() == 1).await;
        say(&cx, "second");
    });
    begin(&mut t, |cx| async move { say(&cx, "first") });
    assert_eq!(said(&t), ["first", "second"]);
    let out = t.handle(Event::WindowClosed { id: "-".into() });
    let field = Command::Field {
        name: "said".into(),
        value: Value::Number(0.0),
    };
    assert_eq!(out, [field]);
    let out = t.handle(Event::WindowClosed { id: "-".into() });
    assert!(out.is_empty());
}

fn device(id: &str) -> Device {
    Device {
        id: id.into(),
        kind: DeviceKind::Bluetooth(BtFind::Name("L".into())),
        name: id.to_uppercase(),
    }
}

#[test]
fn devices_are_picked_and_each_is_read_written_and_watched_apart() {
    let mut t = Tasks::<Probe>::default();
    let out = begin(&mut t, |cx| async move {
        for device in cx.pick_devices(device("a").kind).await {
            cx.spawn(|cx| async move {
                let open = cx.open_bluetooth(&device).await.unwrap();
                let at = || BtId::new("180f", "2a19");
                let mut level = open.watch(at());
                let (read, write) = (open.read(at()), open.write(at(), [1]));
                say(
                    &cx,
                    format!("{} {:?} {:?}", device.name, write.await, read.await),
                );
                loop {
                    let level = level.next().await;
                    say(&cx, format!("{} {level:?}", device.name));
                    if level.is_err() {
                        break;
                    }
                }
                let after = open.read(at()).await;
                say(&cx, format!("{after:?}"));
            })
            .detach();
        }
    });
    let [Command::PickDevices { id, many: true, .. }] = out[..] else {
        panic!("{out:?}");
    };
    let list = vec![device("old"), device("a"), device("b")];
    asks(&mut t, Event::Devices { list });
    let devices = vec!["a".into(), "b".into()];
    let out = asks(&mut t, Event::DevicesPicked { id, devices });
    let ids: Vec<u64> = out
        .iter()
        .map(|c| match c {
            Command::Open { id, .. } => *id,
            c => panic!("{c:?}"),
        })
        .collect();
    let whole = || BtId::new(bt_uuid("180f").unwrap(), bt_uuid("2a19").unwrap());
    let event = |id, event| Event::Bluetooth { id, event };
    for id in &ids {
        asks(&mut t, opened(*id));
        let out = asks(&mut t, event(*id, BtEvent::Offers(Vec::new())));
        assert_eq!(
            out.len(),
            3,
            "watched, read and written at the same time: {out:?}"
        );
    }
    let (at, value) = (BtId::new("180f", "2a19"), Ok(Data::Bytes(vec![9])));
    asks(&mut t, event(ids[1], BtEvent::Read { at, value }));
    let (at, error) = (BtId::new("180f", "2a19"), None);
    asks(&mut t, event(ids[1], BtEvent::Written { at, error }));
    assert_eq!(said(&t), ["B Ok(()) Ok(Bytes([9]))"]);
    let (at, value) = (whole(), Data::Bytes(vec![8]));
    asks(&mut t, event(ids[1], BtEvent::Changed { at, value }));
    assert_eq!(said(&t), ["B Ok(Bytes([8]))"]);
    asks(&mut t, closed(ids[1], Some("gone")));
    assert_eq!(said(&t), ["B Err(Error(\"gone\"))", "Err(Error(\"gone\"))"]);
    asks(&mut t, closed(ids[0], Some("off")));
    let left = said(&t);
    assert_eq!(
        left[0], "A Err(Error(\"off\")) Err(Error(\"off\"))",
        "what waited ends"
    );
}

#[test]
fn a_listener_hands_out_connections_and_closes_those_nobody_took() {
    let mut t = Tasks::<Probe>::default();
    let out = begin(&mut t, |cx| async move {
        let listener = cx.listen(9, Serve::Raw).await.unwrap();
        let first = listener.accept().await.unwrap();
        say(&cx, format!("{} {:?}", first.from, first.conn.recv().await));
        cx.until(|p| p.go).await;
        drop(listener);
        say(&cx, format!("{:?}", first.conn.recv().await));
    });
    let listener = open_id(&out);
    let accepted = |n: u64| Event::Accepted {
        listener,
        id: ACCEPTED_ID | n,
        from: format!("peer{n}"),
        protocol: None,
    };
    asks(&mut t, opened(listener));
    asks(&mut t, accepted(1));
    asks(&mut t, received(ACCEPTED_ID | 1, "hi"));
    assert_eq!(said(&t), ["peer1 Ok(Text(\"hi\"))"]);
    asks(&mut t, accepted(2));
    t.cx().with(|p| p.go = true);
    let close = |id| Command::Close { id };
    assert_eq!(turn(&mut t), [close(ACCEPTED_ID | 2), close(listener)]);
    assert_eq!(asks(&mut t, accepted(3)), [close(ACCEPTED_ID | 3)]);
    asks(&mut t, received(ACCEPTED_ID | 1, "still"));
    assert_eq!(said(&t), ["Ok(Text(\"still\"))"]);

    let listener = open_id(&begin(&mut t, |cx| async move {
        let _listener = cx.listen(9, Serve::Raw).await;
        cx.until(|p| !p.go).await;
    }));
    asks(&mut t, opened(listener));
    let id = ACCEPTED_ID | 4;
    asks(
        &mut t,
        Event::Accepted {
            listener,
            id,
            from: "peer4".into(),
            protocol: None,
        },
    );
    asks(&mut t, closed(listener, Some("lost")));
    t.cx().with(|p| p.go = false);
    assert_eq!(
        turn(&mut t),
        [close(id)],
        "also when the listener went first"
    );
}

#[test]
fn a_task_gives_its_result_to_whoever_awaits_it() {
    let mut t = Tasks::<Probe>::default();
    let out = begin(&mut t, |cx| async move {
        let each = [1, 2].map(|n| {
            cx.spawn(async move |cx| {
                cx.sleep(Duration::from_millis(n)).await;
                n * 10
            })
        });
        say(&cx, format!("{:?}", join_all(each).await));
    });
    for (id, _) in timers(&out) {
        asks(&mut t, fired(&id));
    }
    assert_eq!(said(&t), ["[10, 20]"]);
}

/// Reading slowly slows the sender down instead of filling the memory.
#[test]
fn a_connection_left_unread_is_paused_and_read_again_as_it_empties() {
    let mut t = Tasks::<Probe>::default();
    let id = open_id(&begin(&mut t, |cx| async move {
        let conn = cx.open(tcp()).await.unwrap();
        cx.until(|p| p.go).await;
        while let Ok(data) = conn.recv().await {
            say(&cx, data.len().to_string());
        }
    }));
    asks(&mut t, opened(id));
    let chunk = || Event::Received {
        id,
        data: Data::Bytes(vec![0; 100 << 10]),
    };
    let pause = |on| Command::Pause { id, on };
    assert!(asks(&mut t, chunk()).is_empty());
    assert!(asks(&mut t, chunk()).is_empty());
    assert_eq!(asks(&mut t, chunk()), [pause(true)]);
    assert!(asks(&mut t, chunk()).is_empty(), "told once");
    t.cx().with(|p| p.go = true);
    assert_eq!(turn(&mut t), [pause(false)]);
    assert_eq!(said(&t).len(), 4, "nothing is lost");
}

/// A task woken often for one thing doesn't pile up in what else it waits on.
#[test]
fn a_wait_polled_again_and_again_is_kept_once() {
    let mut t = Tasks::<Probe>::default();
    let id = open_id(&begin(&mut t, |cx| async move {
        let conn = cx.open(tcp()).await.unwrap();
        let read = async { while conn.recv().await.is_ok() {} };
        race(read, cx.until(|p| p.go)).await;
    }));
    asks(&mut t, opened(id));
    for _ in 0..100 {
        asks(&mut t, received(id, "x"));
    }
    assert_eq!(t.cx().0.until.borrow().len(), 1);
}

#[test]
fn requests_and_connections_past_the_limit_wait_for_one_to_end() {
    let mut t = Tasks::<Probe>::default();
    let out = begin(&mut t, |cx| async move {
        let first = cx.spawn(async |cx| cx.open(tcp()).await);
        let requests =
            (0..NET_OPEN_MAX).map(|n| cx.http(HttpRequest::get(format!("https://a/{n}"))));
        let answers = join_all(requests).await;
        say(&cx, format!("{} answers", answers.len()));
        drop(first);
    });
    let sent = |out: &[Command]| -> Vec<u64> {
        let ids = out.iter().filter_map(|c| match c {
            Command::Http { id, .. } | Command::Open { id, .. } => Some(*id),
            _ => None,
        });
        ids.collect()
    };
    let mut open = sent(&out);
    assert_eq!(open.len(), NET_OPEN_MAX, "the one past them waits");
    let mut answered = 0;
    while let Some(id) = open.pop() {
        answered += 1;
        let response = Err("x".to_owned());
        open.extend(sent(&asks(&mut t, Event::Http { id, response })));
    }
    assert_eq!(answered, NET_OPEN_MAX + 1);
}

#[test]
fn a_connection_dropped_before_its_turn_is_never_opened() {
    let mut t = Tasks::<Probe>::default();
    let out = begin(&mut t, |cx| async move {
        let held: Vec<Task<_>> = (0..NET_OPEN_MAX)
            .map(|_| cx.spawn(async |cx| cx.open(tcp()).await))
            .collect();
        cx.sleep(Duration::ZERO).await;
        drop(cx.spawn(async |cx| cx.open(tcp()).await));
        let waits = cx.spawn(async |cx| cx.open(tcp()).await);
        cx.sleep(Duration::ZERO).await;
        drop(waits);
        cx.sleep(Duration::ZERO).await;
        cx.with(|p| p.go = true);
        drop(held);
    });
    let mut out = out;
    let mut opens = 0;
    while let Some((id, _)) = timers(&out).pop() {
        opens += out
            .iter()
            .filter(|c| matches!(c, Command::Open { .. }))
            .count();
        out = asks(&mut t, fired(&id));
    }
    assert_eq!(opens, NET_OPEN_MAX);
    let closes = out.iter().filter(|c| matches!(c, Command::Close { .. }));
    assert_eq!(closes.count(), NET_OPEN_MAX, "those that opened close");
}

#[test]
fn a_window_is_sent_when_it_changes_and_again_once_the_person_closed_it() {
    let mut t = Tasks::<Probe>::default();
    let show = |t: &mut Tasks<Probe>, text: &'static str| {
        begin(t, move |cx| async move { cx.window("w", "Window", text) })
    };
    assert_eq!(show(&mut t, "a").len(), 1);
    assert!(show(&mut t, "a").is_empty(), "the same");
    assert_eq!(show(&mut t, "b").len(), 1);
    t.handle(Event::WindowClosed { id: "w".into() });
    assert_eq!(show(&mut t, "b").len(), 1, "it opens again");
}
