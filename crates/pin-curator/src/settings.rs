//! This identity's settings, written as one command.
//!
//! The frontend holds settings while the user edits them and hands the whole record here.
//! The Curator checks it reads as settings, seals it under the settings key, writes
//! `settings/self`, then ASKS the two loops that read it: the identity publisher, whose
//! directory carries the profile, the advertised channels and the follows, and the
//! engagement pass, which reads anybody newly followed. Neither waits to notice a doc write.
//!
//! A start finishes what a crash left: the identity loop's first pass assembles the
//! directory from whatever `settings/self` holds and publishes it if its fingerprint moved,
//! and the engagement loop's first pass crawls.

use crate::{write_record, GestureContext, SettingsView, SETTINGS_COLLECTION, SETTINGS_RKEY};

/// What `settings/self` holds for `json`: the record sealed under this identity's settings
/// key. Refused when it does not read as settings, so nothing the Curator cannot read back
/// is ever written over what it can.
pub fn settings_value(app_key: &[u8; 32], json: &str) -> Result<Vec<u8>, String> {
    // An object first: serde reads a struct from an array too, positionally.
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("settings: {e}"))?;
    if !value.is_object() {
        return Err("settings: not an object".into());
    }
    serde_json::from_value::<SettingsView>(value).map_err(|e| format!("settings: {e}"))?;
    let key = pin_derive::settings_key(app_key);
    Ok(pin_crypto::encrypt_settings(&key, json.as_bytes())?.into_bytes())
}

/// Write this identity's settings and ask the directory and the engagement pass to run now.
pub async fn write_settings(ctx: &GestureContext, json: &str) -> Result<(), String> {
    let value = settings_value(&ctx.app_key, json)?;
    write_record(
        &ctx.doc,
        ctx.author_id,
        SETTINGS_COLLECTION,
        SETTINGS_RKEY,
        value,
    )
    .await?;
    ctx.asks.publish_directory();
    ctx.asks.engage();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testnet::{Identity, World};

    const SETTINGS: &str = r#"{"version":1,"myChannels":[],"subscriptions":[],"handleFollows":["did:dht:x"],"updatedAt":"2026-10-18T00:00:00.000Z"}"#;

    #[tokio::test]
    async fn written_settings_read_back_and_ask_both_loops() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let asks = crate::Asks::default();
        let ctx = GestureContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            app_key: me.app_key,
            asks: asks.clone(),
        };
        write_settings(&ctx, SETTINGS).await.expect("write");

        let read = crate::read_settings(&me.doc, &me.blobs, me.author_id, &me.app_key)
            .await
            .expect("read back");
        assert_eq!(read.handle_follows, vec!["did:dht:x".to_string()]);

        let asked = |a: crate::Asked| async move {
            tokio::time::timeout(std::time::Duration::from_millis(100), a.wait())
                .await
                .is_ok()
        };
        assert!(
            asked(asks.identity_asked()).await,
            "the directory was asked"
        );
        assert!(
            asked(asks.engagement_asked()).await,
            "the engagement pass was asked"
        );
        assert!(
            !asked(asks.deliver_asked()).await,
            "delivery has nothing to do with settings"
        );
    }

    #[test]
    fn what_does_not_read_as_settings_is_refused() {
        assert!(settings_value(&[1u8; 32], "not json").is_err());
        assert!(settings_value(&[1u8; 32], "[]").is_err());
        assert!(settings_value(&[1u8; 32], r#"{"myChannels":"no"}"#).is_err());
        assert!(settings_value(&[1u8; 32], SETTINGS).is_ok());
    }
}
