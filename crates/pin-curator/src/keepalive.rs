//! Keep this identity's pkarr locators alive — every owned channel's, and the
//! settings snapshot's.
//!
//! A locator is a signed pointer on the Mainline DHT saying "the current version of
//! this thing is that Sia object". DHT records are not permanent — they age off unless
//! somebody republishes them — so a channel published in an earlier session quietly
//! stops resolving for its subscribers, which is the same as disappearing.
//!
//! The settings locator ages off the same way. It was published only when settings
//! CHANGED, so an identity that stopped changing its settings stopped being findable by
//! its own devices — the pointer most needed for recovery was the one nothing
//! republished.
//!
//! IT IS NO LONGER WHAT RECOVERY RESTS ON, and this is the place to say so, because a
//! loop whose comment overstates what its failure costs is how a lapse gets treated as a
//! catastrophe. Since the snapshot object began carrying a tag saying what it is, a
//! device holding nothing but the recovery phrase finds it by walking its OWN Sia scope,
//! with no pointer of any kind. What this buys is speed: the walk costs what the account
//! has ever done, where the pointer costs one resolve. So the scope is the FLOOR and this
//! is the ACCELERANT — worth a signed packet a cadence to keep alive, and survivable when
//! it lapses, where it used to be a lockout.
//!
//! It ran as a React effect until now, and fire-once: it republished on mount and then
//! never again, so an instance left running for a day republished at hour zero and let
//! the record expire under it. The comment on that effect described exactly the failure
//! it wasn't preventing. Hence a loop with a cadence, in the Curator, where "still
//! running with nobody watching" is the whole point.
//!
//! What it does NOT do is learn its own pointer from the network. Resolving first could
//! read back a stale value from a lagging relay, and re-signing THAT with a fresh
//! timestamp would bury the real current pointer — a keep-alive that can corrupt what
//! it's keeping. The author's own pointer is in their publish state, which is why that
//! record had to stop being device-local before this loop could exist.
//!
//! No Sia session: republishing re-signs a pointer that already names its object. The
//! bytes aren't touched, so nothing here needs to reach Sia at all.

use std::time::Duration;

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};
use pin_derive::{published_channel_rkey, PUBLISHED_SETTINGS_RKEY, SETTINGS_POINTER_PREFIX};

use crate::read_settings;

/// Everything a pass needs, gathered by whichever engine is running it.
pub struct KeepAliveContext {
    pub doc: Doc,
    pub blobs: Store,
    pub author_id: AuthorId,
    /// The Sia AppKey: the settings key (who do I own) and the publish-state key
    /// (what did I publish) both derive from it.
    pub app_key: [u8; 32],
}

/// What one pass did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct KeepAliveOutcome {
    /// Channels whose locator was re-signed and republished.
    pub refreshed: usize,
    /// Owned channels with nothing published yet (or no publish state on this
    /// identity's doc). Ordinary: a commit establishes the pointer.
    pub unknown: usize,
    /// Channels whose republish failed. The next pass retries — which is the point of
    /// there being a next pass.
    pub failed: usize,
    /// Channels whose TALLIES pointer was re-signed — the floor copy of their counts.
    pub tallies_refreshed: usize,
    /// Channels whose tallies republish failed. Retried next pass, like the rest.
    pub tallies_failed: usize,
    /// Channels whose conversations pointer was re-signed.
    pub conversations_refreshed: usize,
    /// Channels whose conversations republish failed. Retried next pass, like the rest.
    pub conversations_failed: usize,
    /// Channels whose member-tree pointer was re-signed.
    pub members_refreshed: usize,
    /// Channels whose member-tree republish failed. Retried next pass, like the rest.
    pub members_failed: usize,
    /// What happened to the settings locator, reported separately from the channel
    /// counts: "3 refreshed" would otherwise say nothing about whether the one pointer
    /// that recovers a whole account is still alive.
    pub settings: SettingsLocator,
}

/// The settings locator's fate on one pass.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SettingsLocator {
    /// No snapshot pointer in publish state — nothing has been mirrored yet, or this
    /// instance's doc hasn't synced one. Ordinary on a fresh identity, and NOT a
    /// failure: there is genuinely nothing to keep alive.
    ///
    /// Worth watching anyway, for the reason `2d694fc` earned: this read and the
    /// snapshot's write have to agree on one rkey, and when they did not, every pass
    /// reported exactly this in a log line nobody read.
    #[default]
    Unknown,
    Refreshed,
    Failed,
}

/// One pass: republish the current pointer for every owned channel we know one for.
///
/// Never gives up the whole pass for one channel — a channel that fails is counted and
/// left for the next pass, because one unreachable relay must not stop the rest of an
/// identity's channels from staying findable.
pub async fn keep_alive_once(ctx: &KeepAliveContext) -> Result<KeepAliveOutcome, String> {
    let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key).await?;
    let published_key = pin_derive::published_key(&ctx.app_key);
    let mut outcome = KeepAliveOutcome::default();

    for owned in &settings.my_channels {
        let Some(k) = pin_crypto::channel_key_from_base64(&owned.channel_key) else {
            // A key we can't decode can't derive the locators it would republish to.
            continue;
        };

        // The manifest pointer. Losing this one is the loud failure: the channel stops
        // resolving at all.
        let rkey = published_channel_rkey(&owned.channel_id);
        match read_published_url(ctx, &published_key, &rkey).await {
            None => outcome.unknown += 1,
            Some(url) => match pin_channel::republish_pointer(&k, &url).await {
                Ok(()) => outcome.refreshed += 1,
                Err(_) => outcome.failed += 1,
            },
        }

        // The tallies pointer, handled independently of the manifest's rather than
        // after it: a channel can have published one and not the other, and skipping
        // this because the manifest pointer is missing would let counts age off for a
        // reason that has nothing to do with them. Losing it is the quiet failure —
        // the channel still resolves, it just stops showing counts to anyone reading
        // from the floor. Most channels have no tallies at all, which is why there is
        // no "unknown" tally: nothing to keep alive is the common case, not a gap.
        let tallies_rkey = pin_derive::published_engagement_rkey(&owned.channel_id);
        if let Some(url) = read_published_url(ctx, &published_key, &tallies_rkey).await {
            match pin_channel::republish_tallies_pointer(&k, &url).await {
                Ok(()) => outcome.tallies_refreshed += 1,
                Err(_) => outcome.tallies_failed += 1,
            }
        }

        // And the conversations pointer, on the same terms and for the same reason. Its own
        // record, so a channel with counts and no comments keeps one alive and not the other.
        let conversation_rkey = pin_derive::published_conversation_rkey(&owned.channel_id);
        if let Some(url) = read_published_url(ctx, &published_key, &conversation_rkey).await {
            match pin_channel::republish_conversations_pointer(&k, &url).await {
                Ok(()) => outcome.conversations_refreshed += 1,
                Err(_) => outcome.conversations_failed += 1,
            }
        }

        // And the member tree's, for a channel anyone has been seated in. Losing this one
        // strands members rather than readers: a member who cannot find the tree cannot
        // learn the current content key, and reads nothing published after it last moved.
        let members_rkey = pin_derive::published_members_rkey(&owned.channel_id);
        if let Some(url) = read_published_url(ctx, &published_key, &members_rkey).await {
            match pin_channel::point_members(&k, &url).await {
                Ok(()) => outcome.members_refreshed += 1,
                Err(_) => outcome.members_failed += 1,
            }
        }
    }

    // The settings locator, republished from the same publish state and by the same
    // rule: re-sign the pointer we know, never one read back off the network. An
    // accelerant rather than the floor — see this module's note — so a pass that cannot
    // reach a relay costs a slower boot somewhere and never an unreachable account.
    if let Some(url) = read_published_url(ctx, &published_key, PUBLISHED_SETTINGS_RKEY).await {
        let seed = pin_derive::settings_locator_seed(&ctx.app_key);
        let records = pin_pkarr::chunk_txt(SETTINGS_POINTER_PREFIX, &url);
        outcome.settings = match pin_pkarr::publish(&seed, &records).await {
            Ok(()) => SettingsLocator::Refreshed,
            Err(_) => SettingsLocator::Failed,
        };
    }

    Ok(outcome)
}

/// The Sia URL a pointer currently names, or `None` when we don't know — no record, or
/// one we can't open. Not knowing is survivable (skip this pointer); guessing would not
/// be.
pub(crate) async fn read_published_url(
    ctx: &KeepAliveContext,
    published_key: &[u8; 32],
    rkey: &str,
) -> Option<String> {
    crate::read_published(&ctx.doc, &ctx.blobs, ctx.author_id, published_key, rkey)
        .await
        .and_then(|p| p.url)
}

/// Pass, wait, repeat — forever. Returned rather than spawned, for the same reason the
/// pull loop is: the caller owns the executor, and that placement is the one genuine
/// difference between running this natively and running it in a tab.
pub async fn run_keep_alive_loop(
    ctx: KeepAliveContext,
    cadence: Duration,
    on_pass: impl Fn(Result<KeepAliveOutcome, String>),
) -> ! {
    // Beside the passes, in the same task: putting back other people's packets that reads
    // found absent (`crate::held`) — keeping pointers alive from the copies this identity
    // holds, where a pass keeps alive the ones it signs.
    let lane = crate::held::run_reput_lane(ctx.doc.clone(), ctx.blobs.clone(), ctx.author_id);
    let passes = async {
        loop {
            let outcome = keep_alive_once(&ctx).await;
            on_pass(outcome);
            n0_future::time::sleep(cadence).await;
        }
    };
    n0_future::future::race(lane, passes).await
}

// The publish-state record's contract with the frontend is tested beside the type it
// decodes into, in lib.rs.
