#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(session: &mut DesignSession, method: &str, params: Value) -> Value {
    session
        .request(method, params)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}

#[test]
fn detached_route_preview_uses_captured_revision_without_modifying_live_board() {
    let mut session = DesignSession::default();
    call(&mut session, "document.new", json!({"kind":"pcb"}));
    call(
        &mut session,
        "board.outline",
        json!({"w":20_000_000,"h":15_000_000}),
    );
    let before = call(&mut session, "document.get", json!({}));
    let params = json!({"document_id":before["id"],"expected_revision":before["revision"],
        "start":{"x":-3_000_000,"y":0},"end":{"x":3_000_000,"y":0},
        "width":200_000,"net":"CLK","preview":true});
    let expected = call(&mut session, "board.route", params.clone());
    assert_eq!(expected["routed"], true, "{expected}");
    let preview = session.prepare_route_preview(params.clone()).unwrap();
    let mut commit = params.clone();
    commit["preview"] = json!(false);
    assert!(session.prepare_route_preview(commit).is_err());
    call(
        &mut session,
        "object.add",
        json!({"object":{"id":"block","type":"pad",
        "net":"GND","x":0,"y":0,"w":1_000_000,"h":1_000_000,"layer":"Top Layer"}}),
    );
    let after = call(&mut session, "document.get", json!({}));
    let late = std::thread::spawn(move || preview.run())
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(late, expected);
    assert!(session.prepare_route_preview(params).is_err());
    assert_eq!(call(&mut session, "document.get", json!({})), after);
}
