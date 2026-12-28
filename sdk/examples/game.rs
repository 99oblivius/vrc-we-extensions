//! Tells scripts how many players are in the instance (`@ROOM.players`) and who
//! the last one to join was, from VRChat's log.

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Room>);

const JOINED: &str = "[Behaviour] OnPlayerJoined ";

#[derive(Default)]
struct Room {
    players: usize,
    last: String,
}

impl App for Room {
    fn manifest() -> Manifest {
        Manifest {
            name: "room".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            namespace: Some(
                Namespace::new("ROOM")
                    .field(Field::new("players", Shape::number()))
                    .field(Field::new("last", Shape::text(64))),
            ),
            game: true,
            players: true,
            log_prefixes: vec![JOINED.into()],
            ..Manifest::default()
        }
    }

    async fn start(_: Cx<Self>) {}

    fn event(&mut self, _: &Cx<Self>, event: Event) {
        match event {
            Event::Game(game) => self.players = game.players.len(),
            // `[Behaviour] OnPlayerJoined Amy (usr_…)`
            Event::Log { line } => {
                let who = line.trim_start_matches(JOINED);
                let name = who.rsplit_once(" (usr_").map_or(who, |(name, _)| name);
                self.last = name.into();
            }
            _ => {}
        }
    }

    fn publish(&self, cx: &Cx<Self>) {
        cx.field("players", self.players);
        cx.field("last", &*self.last);
    }
}
