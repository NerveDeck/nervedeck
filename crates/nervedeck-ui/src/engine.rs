//! The window's only way to the engine.

use std::future::Future;

use futures::channel::oneshot;
use gpui_kit::{App, Global};
use nervedeck_api::{Outcome, Request};
use serde::de::DeserializeOwned;

type Then = Box<dyn FnOnce(Outcome) + Send>;

/// Passes a request on. A function, so that a test can answer in the engine's place.
struct Engine(Box<dyn Fn(Request, Then)>);

impl Global for Engine {}

pub fn connect(cx: &mut App, send: impl Fn(Request, Then) + 'static) {
    cx.set_global(Engine(Box::new(send)));
}

/// Sent by this call, not by the first `await`: the engine gets requests in the order they were made.
pub fn ask<T: DeserializeOwned>(request: Request, cx: &App) -> impl Future<Output = Result<T, String>> + 'static {
    let (tx, answer) = oneshot::channel();
    (cx.global::<Engine>().0)(request, Box::new(move |outcome| drop(tx.send(outcome))));
    async move {
        let answer = answer.await.map_err(|_| "NerveDeck has ended.".to_owned())??;
        serde_json::from_value(answer).map_err(|e| format!("NerveDeck gave an answer this window can't read: {e}"))
    }
}
