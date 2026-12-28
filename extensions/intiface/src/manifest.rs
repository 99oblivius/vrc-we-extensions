//! The manifest.

use vrc_we_sdk::{
    from_cargo, Action, Condition, Field, Icon, Manifest, Method, Namespace, NetGrant, Page, Param,
    Shape,
};

use crate::page::LOGO;
use crate::{PAGE, SECONDS_MAX};

/// Intiface's logo in one color. The client draws it in the theme's color.
const LOGO_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="106 291 500 500"><defs><mask id="gap" maskUnits="userSpaceOnUse" x="106" y="291" width="500" height="500"><path d="M106 291h500v500H106z" fill="#fff"/><path d="M201,443c28-14,57-22,75-22c36,0,51,23,51,49c0,22-9,55-18,86l-22,74c25-6,42-11,66-18c8,10,14,26,16,39c-31,22-78,40-107,40c-35,0-52-18-52-44c0-17,3-29,12-60c10-33,28-77,44-113c-16,4-29,8-43,12C215,474,205,456,201,443z" fill="#000" stroke="#000" stroke-width="50"/></mask></defs><path d="M201,443c28-14,57-22,75-22c36,0,51,23,51,49c0,22-9,55-18,86l-22,74c25-6,42-11,66-18c8,10,14,26,16,39c-31,22-78,40-107,40c-35,0-52-18-52-44c0-17,3-29,12-60c10-33,28-77,44-113c-16,4-29,8-43,12C215,474,205,456,201,443zM264,343c6-30,27-44,56-44c30,0,51,9,45,38c-6,29-27,45-56,45C280,382,258,372,264,343z"/><path mask="url(#gap)" d="M426,453c-5,18-9,40-11,61c25,0,53,0,77,1c-1,16-8,45-14,61c-28-1-49-1-73-3l-13,76c-15,83-58,138-171,153c-9-14-15-41-14-61c31-11,62-17,92-15c11-35,19-71,25-103l9-54c-22,1-39,3-67,2c1-11,7-45,10-55c20-1,42-1,67-1c7-73,50-133,155-143c13,14,20,40,18,65C490,447,462,453,426,453z"/></svg>"##;

pub(crate) fn build() -> Manifest {
    let unit = Shape::between(0.0, 1.0);
    let field =
        |name: &str, shape, summary: &str| Field::new(name, shape).shared().summary(summary);
    Manifest {
        namespace: Some(
            Namespace::new("INTIFACE")
                .field(field(
                    "connected",
                    Shape::Bool,
                    "Whether the server is connected",
                ))
                .field(field(
                    "devices",
                    Shape::number(),
                    "How many devices the server has connected",
                ))
                .field(field(
                    "level",
                    unit.clone(),
                    "The strongest vibration running, 0 to 1",
                ))
                .method(
                    Method::new("vibrate")
                        .param(Param::new("intensity", unit))
                        .param(Param::new("seconds", Shape::between(0.0, SECONDS_MAX)))
                        .param(Param::new("device", Shape::text(256)).optional())
                        .returns(Shape::Bool)
                        .coroutine()
                        .contacts()
                        .summary("Vibrates the named device, or all, for seconds"),
                )
                .method(
                    Method::new("stop")
                        .returns(Shape::Bool)
                        .contacts()
                        .summary("Stops every device"),
                ),
        ),
        pages: vec![Page::new(PAGE, "Intiface")],
        actions: vec![
            Action::call("Vibrate", "vibrate"),
            Action::call("Stop all devices", "stop"),
        ],
        conditions: vec![
            Condition::new("Connected", "connected"),
            Condition::new("Connected devices", "devices"),
        ],
        network: vec![NetGrant::loopback(12345)],
        icons: vec![Icon::new(LOGO, LOGO_SVG)],
        status: true,
        docs: include_str!("docs.md").into(),
        ..from_cargo!()
    }
}
