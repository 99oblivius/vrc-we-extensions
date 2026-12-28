//! The manifest.

use vrc_we_sdk::{
    from_cargo, Action, Condition, Field, Manifest, Method, Namespace, Page, Param, Shape, Signal,
};

use crate::icons;
use crate::motion::{
    HANDLE_MAX, PATH_MAX, RAMP_RANGE, STEP_KEYS, STEP_REACH, STEP_SECONDS, STEP_TURN,
};
use crate::{NAME_MAX, PAGE, PLAY_ENDED, POSE_FIELDS, POSITIONS, ROOT, SLIDERS, TOGGLES, TRACKS};

pub(crate) fn build() -> Manifest {
    Manifest {
        namespace: Some(Namespace {
            name: "CAMERA".into(),
            fields: fields(),
            methods: methods(),
            signals: vec![Signal::new(PLAY_ENDED, "Play ended")],
        }),
        osc_read: vec![ROOT.into()],
        osc_write: vec![ROOT.into()],
        pages: vec![Page::new(PAGE, "Camera")],
        actions: vec![
            Action::call("Capture", "capture"),
            Action::call("Capture after delay", "capture_delayed"),
            Action::call("Close the camera", "close"),
            Action::set("Set a camera setting"),
            Action::call("Go to position (same world)", "fly_to"),
            Action::call("Play track", "fly_path"),
            Action::call("Stop playing", "stop"),
            Action::call("Add keyframe", "add_key"),
            Action::call("Move (camera axes)", "move_local"),
            Action::call("Move (world axes)", "move_world"),
            Action::call("Turn (camera axes)", "turn_local"),
            Action::call("Turn (world axes)", "turn_world"),
        ],
        conditions: vec![Condition::new("Camera mode", "mode")],
        icons: icons::icons(),
        docs: include_str!("docs.md").into(),
        ..from_cargo!()
    }
}

/// The pose and the mode are shared with contacts, since VRChat reports them.
/// Settings aren't: they hold what was last set on this client.
fn fields() -> Vec<Field> {
    let field =
        |name: &str, shape, summary: &str| Field::new(name, shape).writable().summary(summary);
    let mut fields: Vec<Field> = POSE_FIELDS
        .iter()
        .zip(POSE_SUMMARIES)
        .map(|(name, summary)| field(name, Shape::number(), summary).shared())
        .collect();
    let modes = Shape::between(0.0, 6.0);
    fields.push(field("mode", modes, "Camera mode, 0 Off through 6 Drone").shared());
    fields.extend(SLIDERS.iter().map(|(name, _, _, min, max, _, summary)| {
        field(name, Shape::between(*min, *max), summary)
    }));
    fields.extend(
        TOGGLES
            .iter()
            .map(|(name, _, _, _, summary)| field(name, Shape::Bool, summary)),
    );
    fields
}

/// Contacts can call all of these except the ones that read or edit the
/// library.
fn methods() -> Vec<Method> {
    let by = |method: Method, axes: [&str; 3], limit: f64, moves: [&str; 3]| {
        let method = axes.into_iter().fold(method, |method, axis| {
            method.param(Param::new(axis, Shape::between(-limit, limit)))
        });
        moves.into_iter().fold(method, Method::moves).contacts()
    };
    let (moves, turns) = (["dx", "dy", "dz"], ["dpitch", "dyaw", "droll"]);
    let (at, facing) = (["x", "y", "z"], ["pitch", "yaw", "roll"]);
    let method = |name: &str, summary: &str| Method::new(name).summary(summary);
    let flight = |method: Method| {
        let method = method.coroutine().contacts();
        POSE_FIELDS.into_iter().fold(method, Method::moves)
    };
    // A name is at most NAME_MAX characters of up to 4 bytes each.
    let name = || Param::new("name", Shape::text(NAME_MAX * 4));
    let seconds = Param::new("seconds", Shape::between(0.0, STEP_SECONDS));
    vec![
        by(
            method("move_local", "Moves along the camera's own axes"),
            moves,
            10.0,
            at,
        ),
        by(
            method("move_world", "Moves along the world's axes"),
            moves,
            10.0,
            at,
        ),
        by(
            method("turn_local", "Turns about the camera's own axes"),
            turns,
            180.0,
            facing,
        ),
        by(
            method("turn_world", "Turns about the world's axes"),
            turns,
            180.0,
            facing,
        ),
        method("capture", "Takes a photo").contacts(),
        method("capture_delayed", "Takes a photo after a delay").contacts(),
        method("close", "Closes the camera").contacts(),
        flight(method("fly_path", "Flies along a track"))
            .param(Param::new("steps", path_shape()).options(TRACKS)),
        flight(method("fly_to", "Flies to a saved position over seconds"))
            .param(Param::new("pose", pose_shape()).options(POSITIONS))
            .param(seconds),
        method("track", "A saved track's steps, by name")
            .param(name())
            .returns(path_shape()),
        method("position", "A saved position's pose, by name")
            .param(name())
            .returns(pose_shape()),
        method("stop", "Stops every play").contacts(),
        method("add_key", "Adds the camera's pose to the chosen track"),
    ]
}

fn record(keys: &[&str], shapes: Vec<Shape>) -> Shape {
    let keys = keys.iter().map(|key| (*key).to_owned());
    Shape::Record(keys.zip(shapes).collect())
}

fn pose_shape() -> Shape {
    record(&POSE_FIELDS, vec![Shape::number(); 6])
}

/// The shape of a path, whose steps have the keys [`STEP_KEYS`].
fn path_shape() -> Shape {
    let around = |limit: f64| Shape::between(-limit, limit);
    let handle = Shape::between(0.0, HANDLE_MAX);
    let ramp = Shape::between(RAMP_RANGE.0, RAMP_RANGE.1);
    let mut step = vec![around(STEP_REACH); 3];
    step.extend(vec![around(STEP_TURN); 3]);
    step.push(Shape::between(0.0, STEP_SECONDS));
    step.extend([handle.clone(), handle, ramp.clone(), ramp]);
    Shape::list(record(&STEP_KEYS, step), PATH_MAX)
}

/// The pose fields' summaries, in [`POSE_FIELDS`] order.
const POSE_SUMMARIES: [&str; 6] = [
    "Position on the world's x axis",
    "Position on the world's y axis",
    "Position on the world's z axis",
    "Pitch, in degrees",
    "Yaw, in degrees",
    "Roll, in degrees",
];
