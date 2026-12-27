//! A phone without a screen, for `scripts/e2e`: it connects like the NerveDeck app and prints what the
//! host sends, one JSON object per line.
//!
//!   fake-phone key                     a new key: `{ "private", "public" }`
//!   fake-phone <ws url> <key> <pc key> [name]
//!       connects as the phone with that private key (hex) and that name. `pc key` is the host's own key
//!       file, which a phone knows that was paired or has scanned the code, or `-`: it asks to be paired
//!       then and prints the code it shows as `pending`, and `refused` when it isn't let in.
//!
//! Every line on stdin is a command (`{ "cmd", "params" }`) and is answered by a line with `answer` or
//! `error`; the end of stdin ends it.

use nervedeck_link_client::noise::StaticKey;
use nervedeck_link_client::protocol::Layer;
use nervedeck_link_client::{Announce, ConnectOptions, Link, WsSocket};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "key") {
        let key = StaticKey::generate();
        println!("{}", json!({ "private": key.private_hex(), "public": key.public_b64() }));
        return;
    }
    let (Some(url), Some(key), Some(pc_key)) = (args.first(), args.get(1), args.get(2)) else { panic!("usage: fake-phone key | <ws url> <key> <the host's key file> [name]") };
    let name = args.get(3);
    let mut opts = ConnectOptions::new(name.map_or("Fake phone", |name| name), StaticKey::from_hex(key).expect("a key in hex"));
    opts.phone_id = Some(name.map_or("fake-phone-0001".into(), |name| format!("fake-phone-{}", name.to_lowercase().replace(' ', "-"))));
    if pc_key != "-" {
        let pc = std::fs::read_to_string(pc_key).expect("the host's key file");
        opts.pinned_pc_key = Some(StaticKey::from_hex(pc.trim()).expect("the host's key in hex").public_b64());
    }
    opts.on_pending = Some(Box::new(|code| println!("{}", json!({ "pending": true, "code": code }))));
    opts.announce = Some(Announce { layers: Some(vec![Layer::Deck, Layer::Theme]), deck_view: true, binary: true, icon_atlas: true, push: true, have: Vec::new() });

    let socket = WsSocket::connect(url).await.expect("connect");
    let link = match Link::connect(socket, opts).await {
        Ok(link) => link,
        Err(e) => return println!("{}", json!({ "refused": format!("{e:?}") })),
    };
    println!("{}", json!({ "connected": true }));
    let (mut events, mut assets) = (link.events(), link.assets());
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    loop {
        tokio::select! {
            Ok(e) = events.recv() => println!("{}", json!({ "event": e.event, "payload": e.payload })),
            Ok(a) = assets.recv() => println!("{}", json!({ "asset": a.name, "bytes": a.bytes.len() })),
            line = lines.next_line() => {
                let Ok(Some(line)) = line else { break };
                let c: Value = serde_json::from_str(&line).expect("a command in JSON");
                match link.call_named(c["cmd"].as_str().unwrap_or_default(), c["params"].clone()).await {
                    Ok(v) => println!("{}", json!({ "answer": v })),
                    Err(e) => println!("{}", json!({ "error": e.to_string() })),
                }
            }
            () = link.closed() => {
                println!("{}", json!({ "closed": true }));
                break;
            }
        }
    }
}
