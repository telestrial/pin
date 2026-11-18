//! What a client may ask of the Curator, and how it is answered.
//!
//! The Curator is a server and the frontend one of its clients — a different frontend, a
//! CLI, or a test is another. So the API is defined HERE, once, and the transports (Tauri on
//! desktop, wasm in a tab) carry its JSON without knowing what is in it: adding a command
//! adds a variant below and changes neither transport.
//!
//! A COMMAND says what the person did — a verb, the ids of what it is about, and bytes only
//! when the person supplied them. Never "here is the new record": the server's rules live
//! here, not in each client. A command carries an id the client chose, so a long one can be
//! followed and a resend is the same act rather than a second one.
//!
//! A READ returns an assembled shape, never raw records, so the storage behind it can
//! change without any client changing.
//!
//! Every answer is a value. An error has a kind a client can act on without parsing a
//! message; only a transport that could not deliver the request fails some other way.
//!
//! The clock is the transport's to supply, as it is everywhere in this crate
//! (`SystemTime::now()` panics in a browser). A client never sends a time.

use serde::{Deserialize, Serialize};

use crate::GestureContext;

/// A command: what the person did.
///
/// Every variant has braces, even with no fields: serde refuses an unknown field only on a
/// struct variant, and a unit variant would take `{"name":"mark-restored","at":…}` without
/// complaint — a client sending what the server ignores, unseen.
#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(
    tag = "name",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Command {
    /// The doc now holds this identity's state: the restore has put back what the snapshot
    /// held, or found there was nothing to put back. Settings read as not loaded, and no
    /// settings command writes, until this has been said.
    MarkRestored {},
}

/// A command and the id the client chose for it.
#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub id: String,
    pub command: Command,
}

/// A read: what the client wants to know.
#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "read", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Read {
    /// This identity's settings, assembled.
    Settings,
}

/// What kind of failure an error is, for a client to act on.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorKind {
    /// The request did not read as one: unknown command, missing field, not JSON.
    Invalid,
    /// The doc does not hold this identity's state yet. Retry once it does; never treat
    /// it as empty.
    NotLoaded,
    /// Anything else, with what went wrong in the message.
    Failed,
}

/// An error, as it crosses to a client.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub kind: ErrorKind,
    pub message: String,
}

impl ApiError {
    fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// One change a command makes to the doc. A value is written exactly as given — a settings
/// record is already sealed by the time it is planned.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Write {
    Put {
        collection: String,
        rkey: String,
        value: String,
    },
    Delete {
        collection: String,
        rkey: String,
    },
}

/// What a command does: what it answers, and what it writes to get there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub ok: serde_json::Value,
    pub writes: Vec<Write>,
}

/// Whether a command needs this identity's settings to plan. One that does is refused as
/// not loaded until the doc holds them: a change planned against settings not yet put
/// back would be written over them.
pub fn needs_settings(command: &Command) -> bool {
    match command {
        Command::MarkRestored {} => false,
    }
}

/// What a command does, given this identity's settings when it needs them.
///
/// PURE, so a command's rules are written once: the Curator applies the plan to its doc,
/// and the integration tier's fake applies the same plan to its own.
pub fn plan(
    _app_key: &[u8; 32],
    command: &Command,
    _settings: Option<&crate::settings::Settings>,
    now: &str,
) -> Result<Planned, ApiError> {
    match command {
        Command::MarkRestored {} => Ok(Planned {
            ok: serde_json::Value::Null,
            writes: vec![Write::Put {
                collection: pin_derive::RESTORED_COLLECTION.into(),
                rkey: pin_derive::SELF_RKEY.into(),
                value: serde_json::to_string(&crate::settings::AtRecord { at: now.into() })
                    .expect("a timestamp serializes"),
            }],
        }),
    }
}

/// Run a command. Answers `{"id", "ok"}` or `{"id", "error"}` as JSON; `id` is absent only
/// when the request did not read far enough to have one.
pub async fn call(ctx: &GestureContext, request: &str, now: &str) -> String {
    let call: Call = match parse_call(request) {
        Ok(call) => call,
        Err((id, e)) => return answer(id, Err(e)),
    };
    let outcome = run(ctx, &call.command, now).await;
    if let Err(e) = &outcome {
        log::warn!(
            "curator call {}: {:?}: {}",
            call.id,
            call.command,
            e.message
        );
    }
    answer(Some(call.id), outcome)
}

/// A call parsed, or why not — with its id when the request got that far, so the client
/// can still match the answer to what it sent.
fn parse_call(request: &str) -> Result<Call, (Option<String>, ApiError)> {
    serde_json::from_str(request).map_err(|e| {
        let id = serde_json::from_str::<serde_json::Value>(request)
            .ok()
            .and_then(|v| v.get("id").and_then(|id| id.as_str()).map(String::from));
        (id, ApiError::new(ErrorKind::Invalid, e.to_string()))
    })
}

async fn run(
    ctx: &GestureContext,
    command: &Command,
    now: &str,
) -> Result<serde_json::Value, ApiError> {
    let settings = if needs_settings(command) {
        Some(loaded_settings(ctx).await?)
    } else {
        None
    };
    let planned = plan(&ctx.app_key, command, settings.as_ref(), now)?;
    for write in planned.writes {
        match write {
            Write::Put {
                collection,
                rkey,
                value,
            } => {
                crate::write_record(
                    &ctx.doc,
                    ctx.author_id,
                    &collection,
                    &rkey,
                    value.into_bytes(),
                )
                .await
            }
            Write::Delete { collection, rkey } => {
                crate::delete_record(&ctx.doc, ctx.author_id, &collection, &rkey).await
            }
        }
        .map_err(|e| ApiError::new(ErrorKind::Failed, e))?;
    }
    Ok(planned.ok)
}

/// This identity's settings, or the error a client is told when they are not to be had.
async fn loaded_settings(ctx: &GestureContext) -> Result<crate::settings::Settings, ApiError> {
    match crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key).await {
        Ok(Some(settings)) => Ok(settings),
        Ok(None) => Err(not_loaded()),
        Err(e) => Err(ApiError::new(ErrorKind::Failed, e)),
    }
}

fn not_loaded() -> ApiError {
    ApiError::new(
        ErrorKind::NotLoaded,
        "this doc does not hold this identity's settings yet",
    )
}

/// A command planned against records handed in rather than read from a doc: the plan and
/// the answer it gives, as JSON `{"answer", "writes"}`. For a caller with no doc of its own
/// — the integration tier's fake — so it runs the Curator's rules rather than a copy.
/// `entries` are the settings records it holds, and `restored` whether its doc is marked.
pub fn plan_over(
    app_key: &[u8; 32],
    request: &str,
    entries: Vec<crate::settings::Entry>,
    restored: bool,
    now: &str,
) -> String {
    let (id, outcome) = match parse_call(request) {
        Err((id, e)) => (id, Err(e)),
        Ok(call) => {
            let settings = if !needs_settings(&call.command) {
                Ok(None)
            } else if !restored {
                Err(not_loaded())
            } else {
                crate::settings::assemble(app_key, entries)
                    .map(Some)
                    .map_err(|e| ApiError::new(ErrorKind::Failed, e))
            };
            (
                Some(call.id),
                settings.and_then(|s| plan(app_key, &call.command, s.as_ref(), now)),
            )
        }
    };
    let (ok, writes) = match outcome {
        Ok(p) => (Ok(p.ok), p.writes),
        Err(e) => (Err(e), Vec::new()),
    };
    serde_json::json!({
        "answer": serde_json::from_str::<serde_json::Value>(&answer(id, ok))
            .expect("an answer is JSON"),
        "writes": writes,
    })
    .to_string()
}

/// A read answered over records handed in, for the same caller as `plan_over`.
pub fn read_over(
    app_key: &[u8; 32],
    request: &str,
    entries: Vec<crate::settings::Entry>,
    restored: bool,
) -> String {
    let outcome = match serde_json::from_str::<Read>(request) {
        Err(e) => Err(ApiError::new(ErrorKind::Invalid, e.to_string())),
        Ok(Read::Settings) if !restored => Err(not_loaded()),
        Ok(Read::Settings) => crate::settings::assemble(app_key, entries)
            .map_err(|e| ApiError::new(ErrorKind::Failed, e))
            .and_then(|s| {
                serde_json::to_value(s).map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))
            }),
    };
    answer(None, outcome)
}

/// Answer a read. `{"ok"}` or `{"error"}` as JSON.
pub async fn read(ctx: &GestureContext, request: &str) -> String {
    let outcome = match serde_json::from_str::<Read>(request) {
        Err(e) => Err(ApiError::new(ErrorKind::Invalid, e.to_string())),
        Ok(Read::Settings) => loaded_settings(ctx).await.and_then(|settings| {
            serde_json::to_value(settings)
                .map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))
        }),
    };
    answer(None, outcome)
}

/// The collections a read depends on, so a client can read again when one changes.
pub fn read_collections(read: &Read) -> Vec<&'static str> {
    match read {
        Read::Settings => {
            let mut c = pin_derive::SETTINGS_COLLECTIONS.to_vec();
            c.push(pin_derive::RESTORED_COLLECTION);
            c
        }
    }
}

fn answer(id: Option<String>, outcome: Result<serde_json::Value, ApiError>) -> String {
    let mut out = serde_json::Map::new();
    if let Some(id) = id {
        out.insert("id".into(), id.into());
    }
    match outcome {
        Ok(v) => out.insert("ok".into(), v),
        Err(e) => out.insert(
            "error".into(),
            serde_json::to_value(e).expect("an error serializes"),
        ),
    };
    serde_json::Value::Object(out).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testnet::{Identity, World};

    const NOW: &str = "2026-11-17T00:00:00.000Z";

    fn ctx(me: &Identity) -> GestureContext {
        GestureContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            app_key: me.app_key,
            asks: crate::Asks::default(),
        }
    }

    fn json(s: &str) -> serde_json::Value {
        serde_json::from_str(s).expect("answer is JSON")
    }

    #[test]
    fn a_command_reads_by_its_kebab_name() {
        let call: Call = serde_json::from_str(r#"{"id":"c1","command":{"name":"mark-restored"}}"#)
            .expect("parse");
        assert_eq!(call.command, Command::MarkRestored {});
        assert!(
            serde_json::from_str::<Call>(r#"{"id":"c1","command":{"name":"no-such"}}"#).is_err()
        );
        assert!(
            serde_json::from_str::<Call>(
                r#"{"id":"c1","command":{"name":"mark-restored","at":"x"}}"#
            )
            .is_err(),
            "a client never sends a time, and a field nobody reads is refused"
        );
    }

    #[tokio::test]
    async fn settings_read_not_loaded_until_marked_restored() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let c = ctx(&me);

        let before = json(&read(&c, r#"{"read":"settings"}"#).await);
        assert_eq!(before["error"]["kind"], "not-loaded");
        assert!(before.get("ok").is_none());

        let done = json(&call(&c, r#"{"id":"c1","command":{"name":"mark-restored"}}"#, NOW).await);
        assert_eq!(done["id"], "c1");
        assert!(done["ok"].is_null() && done.get("error").is_none());

        let after = json(&read(&c, r#"{"read":"settings"}"#).await);
        assert_eq!(after["ok"]["watches"], serde_json::json!([]));
        assert_eq!(after["ok"]["profile"], serde_json::Value::Null);
    }

    #[tokio::test]
    async fn a_request_that_does_not_read_answers_invalid() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let c = ctx(&me);

        let bad = json(&call(&c, r#"{"id":"c9","command":{"name":"no-such"}}"#, NOW).await);
        assert_eq!(
            bad["id"], "c9",
            "the id still comes back, so the client can match it"
        );
        assert_eq!(bad["error"]["kind"], "invalid");

        let garbage = json(&call(&c, "not json", NOW).await);
        assert!(garbage.get("id").is_none());
        assert_eq!(garbage["error"]["kind"], "invalid");

        let unread = json(&read(&c, r#"{"read":"nothing"}"#).await);
        assert_eq!(unread["error"]["kind"], "invalid");
    }

    #[tokio::test]
    async fn a_plan_over_handed_records_writes_what_the_curator_writes() {
        // The fake's route and the Curator's must be one rule: the record the doc ends up
        // holding is the record the plan says to write.
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let request = r#"{"id":"c1","command":{"name":"mark-restored"}}"#;
        call(&ctx(&me), request, NOW).await;
        let held = crate::read_record(
            &me.doc,
            &me.blobs,
            me.author_id,
            pin_derive::RESTORED_COLLECTION,
            pin_derive::SELF_RKEY,
        )
        .await
        .expect("read")
        .expect("written");

        let planned = json(&plan_over(&me.app_key, request, Vec::new(), false, NOW));
        assert_eq!(planned["answer"]["id"], "c1");
        assert!(planned["answer"]["ok"].is_null());
        assert_eq!(planned["writes"][0]["op"], "put");
        assert_eq!(
            planned["writes"][0]["collection"],
            pin_derive::RESTORED_COLLECTION
        );
        assert_eq!(planned["writes"][0]["rkey"], pin_derive::SELF_RKEY);
        assert_eq!(
            planned["writes"][0]["value"]
                .as_str()
                .expect("value")
                .as_bytes(),
            held.as_slice()
        );
    }

    #[test]
    fn a_read_over_handed_records_is_not_loaded_until_restored() {
        let key = [3u8; 32];
        let watch = crate::settings::Entry {
            collection: pin_derive::WATCH_COLLECTION.into(),
            rkey: "aaaaaaaaaaaaaaaa".into(),
            value: pin_crypto::encrypt(
                &pin_derive::settings_key(&key),
                br#"{"channelKey":"K","author":"did:dht:x","at":"t"}"#,
            )
            .expect("seal"),
        };
        let before = json(&read_over(
            &key,
            r#"{"read":"settings"}"#,
            vec![watch.clone()],
            false,
        ));
        assert_eq!(before["error"]["kind"], "not-loaded");
        let after = json(&read_over(
            &key,
            r#"{"read":"settings"}"#,
            vec![watch],
            true,
        ));
        assert_eq!(after["ok"]["watches"][0]["channelID"], "aaaaaaaaaaaaaaaa");
        let bad = json(&read_over(&key, r#"{"read":"nothing"}"#, Vec::new(), true));
        assert_eq!(bad["error"]["kind"], "invalid");
    }

    #[test]
    fn a_settings_read_depends_on_every_settings_collection_and_the_marker() {
        let got = read_collections(&Read::Settings);
        for c in pin_derive::SETTINGS_COLLECTIONS {
            assert!(got.contains(&c), "{c}");
        }
        assert!(got.contains(&pin_derive::RESTORED_COLLECTION));
    }
}
