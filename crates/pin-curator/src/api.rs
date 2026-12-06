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

/// A command: what the person did. Tagged `verb`, because a command is one, and because a
/// channel's `name` is a field some commands carry.
///
/// Every variant has braces, even with no fields: serde refuses an unknown field only on a
/// struct variant, and a unit variant would take `{"verb":"mark-restored","at":…}` without
/// complaint — a client sending what the server ignores, unseen.
#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(
    tag = "verb",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Command {
    /// The doc now holds this identity's state: the restore has put back what the snapshot
    /// held, or found there was nothing to put back. Settings read as not loaded, and no
    /// settings command writes, until this has been said.
    MarkRestored {},
    /// Read a channel privately, by the key a link gave. Nobody is told.
    Watch {
        author: String,
        channel_key: String,
    },
    /// Stop reading a channel privately. A follow of it, if any, stands.
    Unwatch {
        #[serde(rename = "channelID")]
        channel_id: String,
    },
    /// Follow a public channel: say so in public, and read it by the key its author's
    /// directory advertises. Never a watch, so an unfollow cannot take away one made on
    /// its own.
    FollowChannel {
        author: String,
        #[serde(rename = "channelID")]
        channel_id: String,
    },
    /// Stop following a channel. A watch of it, if any, stands.
    UnfollowChannel {
        #[serde(rename = "channelID")]
        channel_id: String,
    },
    /// Follow a person: their profile feed.
    FollowPerson {
        did: String,
    },
    /// Stop following a person.
    UnfollowPerson {
        did: String,
    },
    /// Change this identity's profile text. A field left out keeps its value; a field
    /// given as empty clears it.
    EditProfile {
        #[serde(default)]
        username: Option<String>,
        #[serde(default)]
        display_name: Option<String>,
        #[serde(default)]
        bio: Option<String>,
    },
    /// Choose how the app looks, on every device of this identity.
    SetTheme {
        theme: String,
    },
    /// Whether an owned channel's posts belong on this identity's profile feed.
    SetShowOnProfile {
        #[serde(rename = "channelID")]
        channel_id: String,
        on: bool,
    },
    /// Stop offering an invitation to a members-only channel. The membership stays.
    DismissInvitation {
        #[serde(rename = "channelID")]
        channel_id: String,
        /// The seating the invitation was for, as the screen showed it. Removed and invited
        /// back is a new seating, which is offered again; naming the one seen rather than
        /// looking up the current one keeps a seating that arrived meanwhile from being
        /// dismissed unseen.
        #[serde(rename = "seatID")]
        seat_id: String,
    },

    /// Create a channel. Accepted at once, answering its `channelID`: its key is derived from
    /// the app key and this command's id (`pin_derive::created_channel_key`), so the channel
    /// is named before any byte moves and a resend names the same one. The pending loop
    /// uploads the picked images from the device that staged them, commits the manifest,
    /// then records the channel as owned, watched and — when its directory lists it —
    /// followed. Recorded only once the manifest is committed, since an owned channel is one
    /// the directory advertises. Cancellable until the commit.
    CreateChannel {
        name: String,
        #[serde(default)]
        description: String,
        visibility: String,
        show_on_profile: bool,
        #[serde(default)]
        avatar: Option<crate::pending::ImagePick>,
        #[serde(default)]
        cover: Option<crate::pending::ImagePick>,
    },

    /// Change one of this identity's channels: its name, description, whether it takes
    /// comments, its avatar and cover (`{"set": {stagedID, mimeType}}` or `"remove"`). A field
    /// left out is not touched. Accepted at once; the pending loop uploads the picked images
    /// from the device that staged them, commits the edited manifest — after any earlier edit
    /// of the same channel — renames the owned record, and frees what the images replace.
    /// Cancellable until the commit.
    EditChannel {
        #[serde(rename = "channelID")]
        channel_id: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        comments: Option<bool>,
        #[serde(default)]
        avatar: Option<crate::pending::ChannelImageChange>,
        #[serde(default)]
        cover: Option<crate::pending::ChannelImageChange>,
    },

    /// Block a person. Accepted at once; the pending loop works out what the block takes from
    /// this identity's relations with them, writes the block record — from which moment
    /// nothing of theirs is taken in — then unfollows them, withdraws likes and pin
    /// endorsements of their things, takes reposts of them down, removes them from the
    /// members-only channels in `removeFrom` and leaves theirs in `leave`. Not cancellable:
    /// a block is lifted by unblocking.
    Block {
        did: String,
        #[serde(default)]
        remove_from: Vec<String>,
        #[serde(default)]
        leave: Vec<String>,
    },
    /// Lift a block, and put back the follows, likes and reposts it took. Members removed
    /// and channels left are not put back here: that is an invitation, or a request.
    Unblock {
        did: String,
    },

    /// Seat a person in one of this identity's members-only channels and seal their
    /// invitation to the encryption key their directory publishes, as the crawl holds it.
    /// Somebody already seated is answered with the seating they have. Run while the caller
    /// waits (`members::invite`); answers the seating.
    Invite {
        #[serde(rename = "channelID")]
        channel_id: String,
        did: String,
    },
    /// Take a person out of one of this identity's members-only channels; the next tree
    /// re-keys past them. Answers how many of their seatings were standing.
    RemoveMember {
        #[serde(rename = "channelID")]
        channel_id: String,
        did: String,
    },

    /// Ask to read a private channel, signed and kept as this identity's own, which the
    /// deliver loop knocks to its author until it lands. The Curator finds the channel's key
    /// in what it holds: a watch, a membership, or the sighting a page visit recorded.
    /// Answers the signed request.
    RequestAccess {
        #[serde(rename = "channelID")]
        channel_id: String,
        author: String,
    },
    /// Take a request back: a newer signed request that says so, sent the same way.
    WithdrawRequest {
        #[serde(rename = "channelID")]
        channel_id: String,
        author: String,
    },
    /// Approve a standing request to read one of this identity's private channels: seats its
    /// asker, whose invitation then travels as any other. Answers the seating.
    ApproveRequest {
        #[serde(rename = "channelID")]
        channel_id: String,
        did: String,
    },
    /// Turn a standing request down, telling its asker in a sealed box.
    DenyRequest {
        #[serde(rename = "channelID")]
        channel_id: String,
        did: String,
    },

    /// Mute a person: their posts, comments and mentions hidden from this identity, and
    /// nothing published about it. Muting again keeps when it was first made.
    MutePerson {
        did: String,
    },
    UnmutePerson {
        did: String,
    },
    /// Mute one channel: its posts and reposts hidden, its author's comments elsewhere not.
    MuteChannel {
        #[serde(rename = "channelID")]
        channel_id: String,
    },
    UnmuteChannel {
        #[serde(rename = "channelID")]
        channel_id: String,
    },

    /// Set or clear the profile's avatar and cover: `{"set": "<staged id>"}` or `"remove"`,
    /// and a field left out is not touched. Accepted at once; the pending loop uploads the
    /// picked images from the device that staged them, points the profile at them and frees
    /// what they replace. Cancellable until the profile names them.
    SetProfileImages {
        #[serde(default)]
        avatar: Option<crate::pending::ImageChange>,
        #[serde(default)]
        cover: Option<crate::pending::ImageChange>,
    },
    /// Take one of this identity's channels down: off every screen and out of its directory
    /// at once — its settings entries, owned, watched and followed, go when the command is
    /// accepted — then marked deleted, its posts' endorsements withdrawn, reposts of them
    /// out of this identity's other channels, and its bytes and records freed, by the
    /// pending loop. It cannot be cancelled: it is unadvertised from the moment it is made.
    DeleteChannel {
        #[serde(rename = "channelID")]
        channel_id: String,
    },

    /// Take one of this identity's posts down everywhere it is: out of its channel, its own
    /// endorsements of it withdrawn, reposts of it out of this identity's other channels, and
    /// the bytes nothing else references freed. ACCEPTED here and finished by the pending
    /// loop (`crate::pending`), so the answer comes before any of it is done.
    DeletePost {
        #[serde(rename = "channelID")]
        channel_id: String,
        #[serde(rename = "publishedAt")]
        published_at: String,
    },

    /// Take one file out of one of this identity's posts, named by the share URL the post
    /// names it with: out of the post, this identity's endorsements on it withdrawn, and its
    /// bytes freed when nothing else references them. The post keeps its words, its other
    /// files and its place. ACCEPTED here and finished by the pending loop.
    RemoveFile {
        #[serde(rename = "channelID")]
        channel_id: String,
        #[serde(rename = "publishedAt")]
        published_at: String,
        url: String,
    },

    /// Say something on a post, or reply to something said on one: words, files, or both.
    /// ACCEPTED here, with the moment it was said — which with this identity is its address —
    /// and finished by the pending loop: the words and files go up from the device that
    /// staged them, then the signed record is written. Whether it is sealed and whose post it
    /// names are the Curator's to work out.
    Comment {
        on: crate::pending::CommentOn,
        /// The content hash of what it answers, as shown — as a gesture's version.
        #[serde(default)]
        version: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        facets: Vec<pin_engagement::Facet>,
        #[serde(default)]
        files: Vec<crate::pending::PostFile>,
    },

    /// Take back something this identity said: its record goes, and delivery tells whoever it
    /// reached. Its files mark stays, being the only thing that still knows what to give back.
    WithdrawComment {
        on: crate::pending::CommentOn,
        #[serde(rename = "commentID")]
        comment_id: String,
    },

    /// Like a post, one file of a post, or a comment. Signed and written at once; delivery,
    /// the directory and the fold are asked to run. Nothing is written when the held like
    /// already says the same, and a rewrite keeps when it was first made. Whose channel it is
    /// — the record's reference, carried only for a public post — is the Curator's to work
    /// out. Answers whether a record was written.
    Like {
        on: GestureOn,
        /// The content hash of what is liked, as shown (a comment's signature for a
        /// comment).
        #[serde(default)]
        version: String,
    },

    /// Take a like back: its record goes, and delivery tells whoever it reached.
    Unlike {
        on: GestureOn,
    },

    /// Publish a post — words, files, or both — to some of this identity's channels.
    /// ACCEPTED here, with the moment it was published, and finished by the pending loop:
    /// the files go up from the device that staged them, then each channel is committed to.
    /// A staged file has to be held on the device the command is made on.
    PublishPost {
        #[serde(rename = "channelIDs")]
        channel_ids: Vec<String>,
        #[serde(default)]
        body: String,
        #[serde(default)]
        facets: Option<Vec<pin_manifest::Facet>>,
        #[serde(default)]
        files: Vec<crate::pending::PostFile>,
    },

    /// Replace one of this identity's posts with a new version: the words as now typed and
    /// the files in the order they now show — a file the post already had is held, one
    /// picked for the edit is staged. The Curator works out what the old version had that
    /// the new one drops. ACCEPTED here and finished by the pending loop; the post keeps its
    /// place, and the old version shows until the new one is committed.
    EditPost {
        #[serde(rename = "channelID")]
        channel_id: String,
        #[serde(rename = "publishedAt")]
        published_at: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        facets: Option<Vec<pin_manifest::Facet>>,
        #[serde(default)]
        files: Vec<crate::pending::PostFile>,
    },

    /// Circulate a post — or, with `comment` in the target, something said under it — in one
    /// of this identity's channels. No bytes: a portal in the channel's manifest. This
    /// identity's repost endorsement stands while any of its channels carries it. ACCEPTED
    /// here and finished by the pending loop; a newer repost or unrepost of the same target
    /// in the same channel replaces this one while it is still pending.
    Repost {
        #[serde(rename = "channelID")]
        channel_id: String,
        target: pin_manifest::PortalAddress,
        /// The source channel's name, cached on the portal.
        #[serde(rename = "cachedName", default)]
        cached_name: Option<String>,
        /// The version circulated, as the screen showed it.
        #[serde(rename = "contentHash", default)]
        content_hash: Option<String>,
    },

    /// Stop circulating it in one of this identity's channels. As a repost is, accepted
    /// here, finished by the pending loop, and replaced by a newer press while pending.
    Unrepost {
        #[serde(rename = "channelID")]
        channel_id: String,
        target: pin_manifest::PortalAddress,
    },

    /// Keep something: a post, one of its files (by content hash), a comment under it, or one
    /// of the comment's files. ACCEPTED here and finished by the pending loop, which reads
    /// what the target names, mirrors its bytes into this identity's scope and records the
    /// pin; the directory pass endorses it. Pinning a post already kept brings the copy up to
    /// the version its channel shows. Cancellable until the pin is recorded.
    Pin {
        target: crate::pins::PinTarget,
    },

    /// Stop keeping something, named as `pin` names it — or, for a file saved straight to the
    /// library, by `library` and its `publishedAt`. ACCEPTED here and finished by the pending
    /// loop, after any earlier pin or unpin of the same thing; a pin of it still pending is
    /// cancelled. Not cancellable: pressing pin again undoes it.
    Unpin {
        target: crate::pins::PinTarget,
    },

    /// Keep every post of somebody else's channel as it reads now. ACCEPTED here; the pending
    /// loop reads the channel and sends a `pin` of each post not already kept, each its own
    /// pending command. Not cancellable: unpinning the channel undoes it.
    PinChannel {
        #[serde(rename = "channelID")]
        channel_id: String,
    },

    /// Stop keeping every post of a channel: the pending loop sends an `unpin` of each kept or
    /// being pinned. A file or comment of it kept on its own stays. Not cancellable.
    UnpinChannel {
        #[serde(rename = "channelID")]
        channel_id: String,
    },

    /// Keep a file the person picked in their library. ACCEPTED here, with the moment it was
    /// saved; the pending loop uploads it from the device that staged it and records it as a
    /// library pin, titled by its name. Cancellable until the pin is recorded.
    SaveToLibrary {
        #[serde(rename = "stagedID")]
        staged_id: String,
        #[serde(rename = "mimeType")]
        mime_type: String,
        #[serde(default)]
        filename: Option<String>,
    },

    /// Stop a publish that has not finished: the Curator gives back what it uploaded and
    /// drops it. A post that reaches a channel first stays published. A delete cannot be
    /// cancelled — once it has begun, the post is out of its channel — and neither can a
    /// repost, which the opposite press undoes. Cancelling something already finished
    /// changes nothing.
    Cancel {
        #[serde(rename = "commandID")]
        command_id: String,
    },

    /// Delete every object this identity holds on Sia, answering `{"deleted": n}` once a
    /// listing finds the scope empty (`crate::reset`). Runs while the caller waits, never as
    /// pending work: the caller clears the device on success, and a pending record would
    /// sit in the doc that clearing erases. An error means something is still held, and the
    /// caller clears nothing.
    ResetAccount {},
}

/// What only the device running a command can say: the staged files it holds, and which
/// store holds them. Gathered before planning, so the plan stays pure.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Local {
    /// This device's staging store (`Staging::device`), where it has one.
    pub device: Option<String>,
    /// The finished staged files it holds, among those the command names.
    pub staged: std::collections::HashSet<String>,
    /// The pending record a cancel names, as the doc holds it.
    pub pending: Option<crate::pending::Pending>,
    /// The pending reposts and unreposts a repost or unrepost replaces — the same target in
    /// the same channel — or the pending pins an unpin cancels, by command id.
    pub superseded: Vec<String>,
    /// The like a like names, as the doc holds it: what a rewrite keeps the moment of, and
    /// what an unchanged like is compared against.
    pub liked: Option<serde_json::Value>,
    /// The author of the channel a like's post is in, when that channel is public — the
    /// record's reference.
    pub reference: Option<String>,
}

/// What a gesture is made on: a post, one file of it (by content hash), or a comment (by its
/// own address).
#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GestureOn {
    #[serde(rename = "channelID")]
    pub channel_id: String,
    #[serde(rename = "publishedAt")]
    pub published_at: String,
    #[serde(default)]
    pub comment: Option<crate::pending::CommentAddress>,
    #[serde(default)]
    pub attachment: Option<String>,
}

impl GestureOn {
    pub fn target(&self) -> crate::gesture::Endorsed {
        match &self.comment {
            Some(c) => crate::gesture::Endorsed::Comment {
                actor: c.actor.clone(),
                created_at: c.created_at.clone(),
            },
            None => crate::gesture::Endorsed::Post {
                channel_id: self.channel_id.clone(),
                published_at: self.published_at.clone(),
                attachment: self.attachment.clone(),
            },
        }
    }
}

/// A command and the id the client chose for it.
#[derive(Deserialize, Debug, Clone, PartialEq)]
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
    /// Everything this identity muted and blocked (`moderation::Moderation`). Needs no
    /// settings.
    Moderation,
    /// Every seating of one of this identity's channels, removed ones included, as a screen
    /// lists them: a seating that will not read is left out.
    Roster {
        #[serde(rename = "channelID")]
        channel_id: String,
    },
    /// Every channel this identity holds a membership in: `[{channelID, membership}]`.
    Memberships,
    /// This identity's own request about one channel, and whether its author turned it
    /// down: `{request, denied}`, each null when there is none. `denied` is the `createdAt`
    /// of the request the denial answered.
    MyRequest {
        #[serde(rename = "channelID")]
        channel_id: String,
    },
    /// Who is waiting on an answer, per private channel this identity owns:
    /// `{channelID: [request]}`. Standing, not already answered, and from somebody who is not
    /// a member; people this identity follows or watches first, the rest oldest first.
    Requests,
    /// The commands accepted and not yet finished, oldest first: `[{id, verb, …the command's
    /// fields, at, lastError?}]`. What a client shows as in progress or failing, and what it
    /// hides — a post being deleted is gone from this identity's screens from the moment
    /// the command is accepted. Needs no settings: an empty list is an answer, not a
    /// guess, since nothing pending can exist before the doc is restored.
    Pending,
    /// Everything this identity keeps, oldest pinned first: each pin record as the doc holds
    /// it, with the `target` a `pin` or `unpin` names it by. A pin that will not read is left
    /// out rather than costing the rest.
    Pins,
    /// What this identity's Sia account holds: its content bytes, its allocation and its
    /// cap — what the storage meter shows. Read from Sia when asked, so it costs a walk of
    /// the account's object history; a client reads it again after work that moves bytes.
    Account,
    /// One channel this identity owns or reads: its manifest's JSON as its author wrote it,
    /// as a string, so its key order is the author's. Answered from what is held — the
    /// owned channel's own record, the pull loop's cache — unless `fresh` (a person asked to
    /// refresh) or nothing is held; then read now, caching its counts and conversations as
    /// the pull loop does. `not-found` for a channel this identity neither owns nor reads;
    /// `failed` with why otherwise, the message telling a deleted channel
    /// (`pin_channel::read_error_kind`) and a key not held for a members-only one.
    #[serde(rename_all = "camelCase")]
    Channel {
        #[serde(rename = "channelID")]
        channel_id: String,
        #[serde(default)]
        fresh: bool,
    },
    /// Every object this identity's Sia scope holds, with its slabs and, when this identity
    /// knows, what it is: `[{id, createdAt, metadata, slabs, label?}]`
    /// (`crate::slabs::LabelledObject`). Read from Sia when asked, a walk of the account's
    /// object history; what the slab inspector lays out.
    Slabs,
    /// Somebody, read now along the ladder — their own instances first, then the DHT and
    /// Sia — and recorded in the crawl's index: `{"kind":"read","record":…,"freshness":…}`,
    /// `absent` or `unreachable` (`crate::Visit`). `view` when a page landed on them, which
    /// also records the sighting (`crate::visit_person`); otherwise a read for a screen not
    /// looking at them, a name or a portal (`crate::look_up_person`).
    #[serde(rename_all = "camelCase")]
    Person {
        did: String,
        #[serde(default)]
        view: bool,
    },
    /// A channel named by its key — from a link, a directory, a repost — and its author,
    /// read now as a visit reads it and recorded as a sighting (`crate::ChannelVisit`).
    /// `view` when a page landed on it (`crate::visit_channel`); otherwise a read no page
    /// landed on, counting no view (`crate::read_channel_now`).
    #[serde(rename_all = "camelCase")]
    ChannelByKey {
        channel_key: String,
        author: String,
        #[serde(default)]
        view: bool,
    },
    /// Where putting the doc back from its snapshot stands: `{core, index, lastError?}`,
    /// each `pending`, `ready` or `unknown` (core can also be `outdated`). What a client
    /// waits on before showing this identity's state, and what says the snapshot is in a
    /// format this version does not read. Held in memory by the running Curator.
    Restore,
}

/// What a read that reaches the network reads through: the Sia session, and the endpoints
/// people's own instances are asked from.
pub struct ReadNetwork {
    pub sia: std::sync::Arc<pin_sia::Session>,
    pub readers: Option<crate::peer::ReadEndpoints>,
}

impl ReadNetwork {
    /// What a visit reads people and channels through: the crawl's network, asking people's
    /// own instances first when this device has endpoints to ask from.
    fn discover(&self, ctx: &GestureContext) -> crate::DiscoverContext<crate::net::LiveNetwork> {
        let net = crate::net::LiveNetwork::new(self.sia.clone());
        let net = match &self.readers {
            Some(readers) => net.with_peers(crate::net::PeerRoute {
                readers: readers.clone(),
                doc: ctx.doc.clone(),
                blobs: ctx.blobs.clone(),
                author_id: ctx.author_id,
            }),
            None => net,
        };
        crate::DiscoverContext {
            doc: ctx.doc.clone(),
            blobs: ctx.blobs.clone(),
            author_id: ctx.author_id,
            net,
            app_key: ctx.app_key,
            asks: ctx.asks.clone(),
        }
    }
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
    /// What the command names is not there to act on.
    NotFound,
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
    /// Write only when nothing is held there yet. A resent command is the same act, and
    /// the record it made may have moved on since — a pending command records its progress
    /// in itself — so a resend must not put it back to where it started.
    Create {
        collection: String,
        rkey: String,
        value: String,
    },
    /// Mark the pending record there cancelled, as it is when applied: the loop may have
    /// recorded progress since the command was planned, and that progress is what it gives
    /// back. Nothing when no record is held.
    Cancel {
        collection: String,
        rkey: String,
    },
}

/// What a command does: what it answers, and what it writes to get there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub ok: serde_json::Value,
    pub writes: Vec<Write>,
    /// The loops to ask once the writes have landed, so none waits to notice them.
    pub asks: Vec<Ask>,
}

/// A loop a command asks to run now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// The identity publisher: the directory carries the profile, the owned channels and
    /// the follows.
    Directory,
    /// The engagement pass, which reads anybody newly in the graph.
    Engage,
    /// The pull loop, which reads what this identity reads.
    Pull,
    /// Read this person into the crawl's index ahead of everything else: something is
    /// waiting on their directory.
    Resolve(String),
    /// The pending loop, which finishes a command accepted as `pending/`.
    Pending,
    /// The deliver loop, which knocks whoever an own act reached.
    Deliver,
}

/// What a command answers when it changed nothing.
fn unchanged() -> Planned {
    Planned {
        ok: serde_json::Value::Null,
        writes: Vec::new(),
        asks: Vec::new(),
    }
}

/// What a command answers when it wrote.
fn changed(writes: Vec<Write>, asks: Vec<Ask>) -> Planned {
    Planned {
        ok: serde_json::Value::Null,
        writes,
        asks,
    }
}

/// A settings record, sealed, to be written at `collection/rkey`.
fn put_sealed<T: Serialize>(
    app_key: &[u8; 32],
    collection: &str,
    rkey: &str,
    value: &T,
) -> Result<Write, ApiError> {
    let json =
        serde_json::to_vec(value).map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))?;
    let value = pin_crypto::encrypt(&pin_derive::settings_key(app_key), &json)
        .map_err(|e| ApiError::new(ErrorKind::Failed, e))?;
    Ok(Write::Put {
        collection: collection.into(),
        rkey: rkey.into(),
        value,
    })
}

/// What makes a channel this identity's own: owned, watched (so its own voice is in its own
/// feed), and — when its directory lists it, so public or private — followed, which is what
/// puts its author among its followers. A follow names a channel through the directory, so a
/// follow of a secret one would name nothing. Answers the channel's id beside the writes.
///
/// The one rule for it: the create-channel loop writes these, and the int tier and the sync
/// harness use them (through `pin-core`) to stand up an owned channel with no Sia.
pub fn own_channel_writes(
    app_key: &[u8; 32],
    channel_key: &[u8; 32],
    name: &str,
    visibility: &str,
    show_on_profile: bool,
    at: &str,
) -> Result<(String, Vec<Write>), ApiError> {
    use crate::settings::{FollowChannelRecord, OwnChannelRecord, WatchRecord};
    use pin_derive::{
        FOLLOW_CHANNEL_COLLECTION as FOLLOW_CHANNEL, OWN_CHANNEL_COLLECTION as OWN_CHANNEL,
        WATCH_COLLECTION as WATCH,
    };
    if !matches!(visibility, "public" | "private" | "secret") {
        return Err(invalid(format!("not a visibility: {visibility}")));
    }
    let channel_id = pin_crypto::channel_id(channel_key);
    let key = pin_crypto::channel_key_to_base64(channel_key);
    let me = crate::own_did(app_key);
    let mut writes = vec![
        put_sealed(
            app_key,
            OWN_CHANNEL,
            &channel_id,
            &OwnChannelRecord {
                channel_key: key.clone(),
                name: name.into(),
                created_at: at.into(),
                visibility: visibility.into(),
                show_on_profile,
            },
        )?,
        put_sealed(
            app_key,
            WATCH,
            &channel_id,
            &WatchRecord {
                channel_key: key,
                author: me.clone(),
                at: at.into(),
            },
        )?,
    ];
    if visibility != "secret" {
        writes.push(put_sealed(
            app_key,
            FOLLOW_CHANNEL,
            &channel_id,
            &FollowChannelRecord {
                author: me,
                at: at.into(),
            },
        )?);
    }
    Ok((channel_id, writes))
}

/// A mute, written only where none stands: muting again keeps when it was first made. Read
/// by nothing but this identity's own screens, so no loop is asked.
fn mute(collection: &str, rkey: &str, now: &str) -> Planned {
    changed(
        vec![Write::Create {
            collection: collection.into(),
            rkey: rkey.into(),
            value: crate::moderation::made(now),
        }],
        Vec::new(),
    )
}

fn delete(collection: &str, rkey: &str) -> Write {
    Write::Delete {
        collection: collection.into(),
        rkey: rkey.into(),
    }
}

/// A command accepted as pending work, for the loop to finish.
fn pending_create(id: &str, work: crate::pending::Work, now: &str) -> Planned {
    let pending = crate::pending::Pending {
        work,
        at: now.into(),
        last_error: None,
        cancelled: false,
    };
    changed(
        vec![Write::Create {
            collection: pin_derive::PENDING_COLLECTION.into(),
            rkey: pin_derive::pending_rkey(id),
            value: serde_json::to_string(&pending).expect("a pending record serializes"),
        }],
        vec![Ask::Pending],
    )
}

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorKind::Invalid, message)
}

/// The @-word a person picks, as the server keeps it: one connected token with a leading
/// `@` dropped, at most 30 characters. Unique nowhere and enforced nowhere, by design —
/// identity is the did.
pub fn normalize_username(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('@')
        .chars()
        .filter(|c| !c.is_whitespace())
        .take(30)
        .collect()
}

/// A profile field as given: absent keeps what is held, empty clears it.
fn field(given: &Option<String>, held: Option<&String>) -> Option<String> {
    match given {
        None => held.cloned(),
        Some(v) if v.is_empty() => None,
        Some(v) => Some(v.clone()),
    }
}

/// Whether a command needs this identity's settings to plan. One that does is refused as
/// not loaded until the doc holds them: a change planned against settings not yet put
/// back would be written over them.
pub fn needs_settings(command: &Command) -> bool {
    !matches!(command, Command::MarkRestored {} | Command::ResetAccount {})
}

/// What a command does, given this identity's settings when it needs them.
///
/// PURE, so a command's rules are written once: the Curator applies the plan to its doc,
/// and the integration tier's fake applies the same plan to its own.
pub fn plan(
    app_key: &[u8; 32],
    id: &str,
    command: &Command,
    settings: Option<&crate::settings::Settings>,
    local: &Local,
    now: &str,
) -> Result<Planned, ApiError> {
    use crate::settings::{
        AtRecord, DismissedRecord, FollowChannelRecord, PreferencesRecord, ProfileRecord,
        WatchRecord,
    };
    use pin_derive::{
        DISMISSED_INVITATION_COLLECTION as DISMISSED, FOLLOW_CHANNEL_COLLECTION as FOLLOW_CHANNEL,
        FOLLOW_PERSON_COLLECTION as FOLLOW_PERSON, OWN_CHANNEL_COLLECTION as OWN_CHANNEL,
        PREFERENCES_COLLECTION as PREFERENCES, PROFILE_COLLECTION as PROFILE, SELF_RKEY,
        WATCH_COLLECTION as WATCH,
    };

    let empty = crate::settings::Settings::default();
    let held = settings.unwrap_or(&empty);
    let at = || AtRecord { at: now.into() };

    match command {
        Command::MarkRestored {} => Ok(changed(
            vec![Write::Put {
                collection: pin_derive::RESTORED_COLLECTION.into(),
                rkey: SELF_RKEY.into(),
                value: serde_json::to_string(&at()).expect("a timestamp serializes"),
            }],
            Vec::new(),
        )),

        Command::Watch {
            author,
            channel_key,
        } => {
            let k = pin_crypto::channel_key_from_base64(channel_key)
                .ok_or_else(|| invalid("channelKey is not a channel key"))?;
            let channel_id = pin_crypto::channel_id(&k);
            let ok = serde_json::json!({ "channelID": channel_id });
            if held.watches.iter().any(|w| w.channel_id == channel_id) {
                return Ok(Planned { ok, ..unchanged() });
            }
            let record = WatchRecord {
                channel_key: channel_key.clone(),
                author: author.clone(),
                at: now.into(),
            };
            Ok(Planned {
                ok,
                writes: vec![put_sealed(app_key, WATCH, &channel_id, &record)?],
                asks: vec![Ask::Pull, Ask::Engage],
            })
        }

        Command::Unwatch { channel_id } => {
            if !held.watches.iter().any(|w| &w.channel_id == channel_id) {
                return Ok(unchanged());
            }
            Ok(changed(
                vec![delete(WATCH, channel_id)],
                vec![Ask::Pull, Ask::Engage],
            ))
        }

        Command::FollowChannel { author, channel_id } => {
            if held
                .followed_channels
                .iter()
                .any(|f| &f.channel_id == channel_id)
            {
                return Ok(unchanged());
            }
            let record = FollowChannelRecord {
                author: author.clone(),
                at: now.into(),
            };
            Ok(changed(
                vec![put_sealed(app_key, FOLLOW_CHANNEL, channel_id, &record)?],
                vec![
                    Ask::Directory,
                    Ask::Engage,
                    Ask::Pull,
                    Ask::Resolve(author.clone()),
                ],
            ))
        }

        Command::UnfollowChannel { channel_id } => {
            if !held
                .followed_channels
                .iter()
                .any(|f| &f.channel_id == channel_id)
            {
                return Ok(unchanged());
            }
            Ok(changed(
                vec![delete(FOLLOW_CHANNEL, channel_id)],
                vec![Ask::Directory, Ask::Engage, Ask::Pull],
            ))
        }

        Command::FollowPerson { did } => {
            if held.followed_people.iter().any(|p| &p.did == did) {
                return Ok(unchanged());
            }
            Ok(changed(
                vec![put_sealed(app_key, FOLLOW_PERSON, did, &at())?],
                vec![
                    Ask::Directory,
                    Ask::Engage,
                    Ask::Pull,
                    Ask::Resolve(did.clone()),
                ],
            ))
        }

        Command::UnfollowPerson { did } => {
            if !held.followed_people.iter().any(|p| &p.did == did) {
                return Ok(unchanged());
            }
            Ok(changed(
                vec![delete(FOLLOW_PERSON, did)],
                vec![Ask::Directory, Ask::Engage, Ask::Pull],
            ))
        }

        Command::EditProfile {
            username,
            display_name,
            bio,
        } => {
            let current = held.profile.clone().unwrap_or_default();
            let username = username.as_deref().map(normalize_username);
            let next = ProfileRecord {
                username: field(&username, current.username.as_ref()),
                display_name: field(display_name, current.display_name.as_ref()),
                bio: field(bio, current.bio.as_ref()),
                updated_at: now.into(),
                ..current.clone()
            };
            let same = held.profile.is_some()
                && next.username == current.username
                && next.display_name == current.display_name
                && next.bio == current.bio;
            if same {
                return Ok(unchanged());
            }
            Ok(changed(
                vec![put_sealed(app_key, PROFILE, SELF_RKEY, &next)?],
                vec![Ask::Directory],
            ))
        }

        Command::SetTheme { theme } => {
            if held.preferences.theme.as_deref() == Some(theme.as_str()) {
                return Ok(unchanged());
            }
            let next = PreferencesRecord {
                theme: Some(theme.clone()),
            };
            Ok(changed(
                vec![put_sealed(app_key, PREFERENCES, SELF_RKEY, &next)?],
                Vec::new(),
            ))
        }

        Command::SetShowOnProfile { channel_id, on } => {
            let Some(owned) = held
                .own_channels
                .iter()
                .find(|c| &c.channel_id == channel_id)
            else {
                return Err(ApiError::new(
                    ErrorKind::NotFound,
                    format!("{channel_id} is not a channel this identity owns"),
                ));
            };
            if owned.record.show_on_profile == *on {
                return Ok(unchanged());
            }
            let mut record = owned.record.clone();
            record.show_on_profile = *on;
            Ok(changed(
                vec![put_sealed(app_key, OWN_CHANNEL, channel_id, &record)?],
                vec![Ask::Directory],
            ))
        }

        Command::CreateChannel {
            name,
            description,
            visibility,
            show_on_profile,
            avatar,
            cover,
        } => {
            let name = name.trim();
            if name.is_empty() {
                return Err(invalid("a channel has a name"));
            }
            if !matches!(visibility.as_str(), "public" | "private" | "secret") {
                return Err(invalid(format!("not a visibility: {visibility}")));
            }
            let staged: Vec<&str> = [avatar, cover]
                .into_iter()
                .flatten()
                .map(|p| p.staged_id.as_str())
                .collect();
            if let Some(missing) = staged.iter().find(|id| !local.staged.contains(**id)) {
                return Err(ApiError::new(
                    ErrorKind::NotFound,
                    format!("no staged file {missing} on this device"),
                ));
            }
            let channel_id = pin_crypto::channel_id(&pin_derive::created_channel_key(app_key, id));
            let pending = crate::pending::Pending {
                work: crate::pending::Work::CreateChannel {
                    channel_id: channel_id.clone(),
                    name: name.into(),
                    description: description.trim().into(),
                    visibility: visibility.clone(),
                    show_on_profile: *show_on_profile,
                    avatar: avatar.clone(),
                    cover: cover.clone(),
                    created_at: now.into(),
                    device: if staged.is_empty() {
                        None
                    } else {
                        local.device.clone()
                    },
                    upload: None,
                    committed: false,
                },
                at: now.into(),
                last_error: None,
                cancelled: false,
            };
            Ok(Planned {
                ok: serde_json::json!({ "channelID": channel_id }),
                writes: vec![Write::Create {
                    collection: pin_derive::PENDING_COLLECTION.into(),
                    rkey: pin_derive::pending_rkey(id),
                    value: serde_json::to_string(&pending).expect("a pending record serializes"),
                }],
                asks: vec![Ask::Pending],
            })
        }

        Command::DeleteChannel { channel_id } => {
            let Some(owned) = held
                .own_channels
                .iter()
                .find(|c| &c.channel_id == channel_id)
            else {
                return Err(ApiError::new(
                    ErrorKind::NotFound,
                    format!("{channel_id} is not a channel this identity owns"),
                ));
            };
            let k = pin_crypto::channel_key_from_base64(&owned.record.channel_key).ok_or_else(
                || {
                    ApiError::new(
                        ErrorKind::Failed,
                        format!("{channel_id}: not a channel key"),
                    )
                },
            )?;
            let pending = crate::pending::Pending {
                work: crate::pending::Work::DeleteChannel {
                    channel_id: channel_id.clone(),
                    channel_key: crate::pending::seal_channel_key(app_key, &k)
                        .map_err(|e| ApiError::new(ErrorKind::Failed, e))?,
                    removed: None,
                },
                at: now.into(),
                last_error: None,
                cancelled: false,
            };
            let mut writes = vec![
                Write::Create {
                    collection: pin_derive::PENDING_COLLECTION.into(),
                    rkey: pin_derive::pending_rkey(id),
                    value: serde_json::to_string(&pending).expect("a pending record serializes"),
                },
                delete(OWN_CHANNEL, channel_id),
            ];
            if held.watches.iter().any(|c| &c.channel_id == channel_id) {
                writes.push(delete(WATCH, channel_id));
            }
            if held
                .followed_channels
                .iter()
                .any(|c| &c.channel_id == channel_id)
            {
                writes.push(delete(FOLLOW_CHANNEL, channel_id));
            }
            Ok(changed(
                writes,
                vec![Ask::Pending, Ask::Directory, Ask::Engage, Ask::Pull],
            ))
        }

        Command::EditChannel {
            channel_id,
            name,
            description,
            comments,
            avatar,
            cover,
        } => {
            if !held
                .own_channels
                .iter()
                .any(|c| &c.channel_id == channel_id)
            {
                return Err(ApiError::new(
                    ErrorKind::NotFound,
                    format!("{channel_id} is not a channel this identity owns"),
                ));
            }
            let name = name.as_deref().map(str::trim);
            if name == Some("") {
                return Err(invalid("a channel has a name"));
            }
            if name.is_none()
                && description.is_none()
                && comments.is_none()
                && avatar.is_none()
                && cover.is_none()
            {
                return Err(invalid("an edit changes at least one thing"));
            }
            let staged: Vec<&str> = [avatar, cover]
                .into_iter()
                .flatten()
                .filter_map(|c| match c {
                    crate::pending::ChannelImageChange::Set(pick) => Some(pick.staged_id.as_str()),
                    crate::pending::ChannelImageChange::Remove => None,
                })
                .collect();
            if let Some(missing) = staged.iter().find(|id| !local.staged.contains(**id)) {
                return Err(ApiError::new(
                    ErrorKind::NotFound,
                    format!("no staged file {missing} on this device"),
                ));
            }
            let pending = crate::pending::Pending {
                work: crate::pending::Work::EditChannel {
                    channel_id: channel_id.clone(),
                    name: name.map(str::to_string),
                    description: description.as_deref().map(|d| d.trim().to_string()),
                    comments: *comments,
                    avatar: avatar.clone(),
                    cover: cover.clone(),
                    device: if staged.is_empty() {
                        None
                    } else {
                        local.device.clone()
                    },
                    upload: None,
                    removed: None,
                    committed: false,
                },
                at: now.into(),
                last_error: None,
                cancelled: false,
            };
            Ok(changed(
                vec![Write::Create {
                    collection: pin_derive::PENDING_COLLECTION.into(),
                    rkey: pin_derive::pending_rkey(id),
                    value: serde_json::to_string(&pending).expect("a pending record serializes"),
                }],
                vec![Ask::Pending],
            ))
        }

        Command::Block {
            did,
            remove_from,
            leave,
        } => {
            crate::moderation::person(did).map_err(invalid)?;
            if did == &crate::own_did(app_key) {
                return Err(invalid("this identity cannot block itself"));
            }
            if let Some(stranger) = remove_from
                .iter()
                .find(|c| !held.own_channels.iter().any(|o| &&o.channel_id == c))
            {
                return Err(ApiError::new(
                    ErrorKind::NotFound,
                    format!("{stranger} is not a channel this identity owns"),
                ));
            }
            if let Some(stranger) = leave
                .iter()
                .find(|c| !held.watches.iter().any(|w| &&w.channel_id == c))
            {
                return Err(ApiError::new(
                    ErrorKind::NotFound,
                    format!("{stranger} is not a channel this identity reads"),
                ));
            }
            Ok(pending_create(
                id,
                crate::pending::Work::Block {
                    did: did.clone(),
                    remove_from: remove_from.clone(),
                    leave: leave.clone(),
                    undo: None,
                    done: Vec::new(),
                },
                now,
            ))
        }

        Command::Unblock { did } => {
            crate::moderation::person(did).map_err(invalid)?;
            Ok(pending_create(
                id,
                crate::pending::Work::Unblock {
                    did: did.clone(),
                    undo: None,
                    done: Vec::new(),
                },
                now,
            ))
        }

        Command::SetProfileImages { avatar, cover } => {
            if avatar.is_none() && cover.is_none() {
                return Err(invalid(
                    "a profile image save sets or clears at least one image",
                ));
            }
            let staged: Vec<&String> = [avatar, cover]
                .into_iter()
                .flatten()
                .filter_map(|c| match c {
                    crate::pending::ImageChange::Set(staged_id) => Some(staged_id),
                    crate::pending::ImageChange::Remove => None,
                })
                .collect();
            if let Some(missing) = staged.iter().find(|id| !local.staged.contains(**id)) {
                return Err(ApiError::new(
                    ErrorKind::NotFound,
                    format!("no staged file {missing} on this device"),
                ));
            }
            let pending = crate::pending::Pending {
                work: crate::pending::Work::SetProfileImages {
                    avatar: avatar.clone(),
                    cover: cover.clone(),
                    saved_at: now.into(),
                    device: (!staged.is_empty()).then(|| local.device.clone()).flatten(),
                    upload: None,
                    removed: None,
                },
                at: now.into(),
                last_error: None,
                cancelled: false,
            };
            Ok(Planned {
                ok: serde_json::json!({}),
                writes: vec![Write::Create {
                    collection: pin_derive::PENDING_COLLECTION.into(),
                    rkey: pin_derive::pending_rkey(id),
                    value: serde_json::to_string(&pending).expect("a pending record serializes"),
                }],
                asks: vec![Ask::Pending],
            })
        }

        Command::DeletePost {
            channel_id,
            published_at,
        } => {
            if !held
                .own_channels
                .iter()
                .any(|c| &c.channel_id == channel_id)
            {
                return Err(ApiError::new(
                    ErrorKind::NotFound,
                    format!("{channel_id} is not a channel this identity owns"),
                ));
            }
            let pending = crate::pending::Pending {
                work: crate::pending::Work::delete_post(channel_id, published_at),
                at: now.into(),
                last_error: None,
                cancelled: false,
            };
            Ok(changed(
                vec![Write::Create {
                    collection: pin_derive::PENDING_COLLECTION.into(),
                    rkey: pin_derive::pending_rkey(id),
                    value: serde_json::to_string(&pending).expect("a pending record serializes"),
                }],
                vec![Ask::Pending],
            ))
        }

        Command::Comment {
            on,
            version,
            body,
            facets,
            files,
        } => {
            if body.is_empty() && files.is_empty() {
                return Err(invalid("a comment is words, files, or both"));
            }
            if files.len() > pin_engagement::MAX_COMMENT_ATTACHMENTS {
                return Err(invalid(&format!(
                    "a comment can carry at most {} files",
                    pin_engagement::MAX_COMMENT_ATTACHMENTS
                )));
            }
            if files
                .iter()
                .any(|f| matches!(f, crate::pending::PostFile::Held(a) if a.content_hash.is_none()))
            {
                return Err(invalid("a held file names no content hash"));
            }
            // Signed once here, with a stand-in for each file, so what a receiver would refuse —
            // words over the limit, a mention that does not point at them — is refused now
            // rather than retried forever by the loop.
            crate::gesture::comment_writes(
                app_key,
                &crate::gesture::CommentDraft {
                    target: on.target(),
                    post: (on.channel_id.clone(), on.published_at.clone()),
                    version: version.clone(),
                    reference: None,
                    post_author: None,
                    body: body.clone(),
                    attachments: files
                        .iter()
                        .map(|_| pin_engagement::CommentAttachment {
                            url: "sia://stand-in".into(),
                            mime_type: "application/octet-stream".into(),
                            filename: None,
                            byte_size: 1,
                            content_hash: "stand-in".into(),
                        })
                        .collect(),
                    facets: facets.clone(),
                    seal_channel: None,
                    minted: Vec::new(),
                    body_object: None,
                },
                now,
            )
            .map_err(|e| invalid(&e))?;
            let device = post_files(body, files, local)?;
            let pending = crate::pending::Pending {
                work: crate::pending::Work::Comment {
                    on: on.clone(),
                    version: version.clone(),
                    body: body.clone(),
                    facets: facets.clone(),
                    files: files.clone(),
                    created_at: now.into(),
                    device,
                    upload: None,
                },
                at: now.into(),
                last_error: None,
                cancelled: false,
            };
            Ok(Planned {
                ok: serde_json::json!({ "createdAt": now }),
                writes: vec![Write::Create {
                    collection: pin_derive::PENDING_COLLECTION.into(),
                    rkey: pin_derive::pending_rkey(id),
                    value: serde_json::to_string(&pending).expect("a pending record serializes"),
                }],
                asks: vec![Ask::Pending],
            })
        }

        Command::WithdrawComment { on, comment_id } => Ok(changed(
            crate::gesture::comment_withdrawal(&on.target(), comment_id)
                .into_iter()
                .map(|(collection, rkey)| delete(collection, &rkey))
                .collect(),
            vec![Ask::Deliver, Ask::Directory, Ask::Engage],
        )),

        Command::MutePerson { did } => {
            crate::moderation::person(did).map_err(|e| invalid(&e))?;
            Ok(mute(pin_derive::MUTE_PERSON_COLLECTION, did, now))
        }
        Command::UnmutePerson { did } => {
            crate::moderation::person(did).map_err(|e| invalid(&e))?;
            Ok(changed(
                vec![delete(pin_derive::MUTE_PERSON_COLLECTION, did)],
                Vec::new(),
            ))
        }
        Command::MuteChannel { channel_id } => {
            crate::moderation::channel(channel_id).map_err(|e| invalid(&e))?;
            Ok(mute(pin_derive::MUTE_CHANNEL_COLLECTION, channel_id, now))
        }
        Command::UnmuteChannel { channel_id } => {
            crate::moderation::channel(channel_id).map_err(|e| invalid(&e))?;
            Ok(changed(
                vec![delete(pin_derive::MUTE_CHANNEL_COLLECTION, channel_id)],
                Vec::new(),
            ))
        }

        Command::Like { on, version } => {
            let target = on.target();
            let record = crate::gesture::record_for(
                app_key,
                pin_engagement::KIND_LIKE,
                &target,
                version,
                local.reference.as_deref(),
                local.liked.as_ref(),
                now,
            )
            .map_err(|e| invalid(&e))?;
            let Some(record) = record else {
                return Ok(Planned {
                    ok: serde_json::Value::Bool(false),
                    writes: Vec::new(),
                    asks: Vec::new(),
                });
            };
            Ok(Planned {
                ok: serde_json::Value::Bool(true),
                writes: vec![Write::Put {
                    collection: pin_derive::ENDORSE_COLLECTION.into(),
                    rkey: crate::gesture::endorse_rkey(pin_engagement::KIND_LIKE, &target),
                    value: serde_json::to_string(&record).expect("an endorsement serializes"),
                }],
                asks: vec![Ask::Deliver, Ask::Directory, Ask::Engage],
            })
        }

        Command::Unlike { on } => Ok(changed(
            vec![delete(
                pin_derive::ENDORSE_COLLECTION,
                &crate::gesture::endorse_rkey(pin_engagement::KIND_LIKE, &on.target()),
            )],
            vec![Ask::Deliver, Ask::Directory, Ask::Engage],
        )),

        Command::RemoveFile {
            channel_id,
            published_at,
            url,
        } => {
            if !held
                .own_channels
                .iter()
                .any(|c| &c.channel_id == channel_id)
            {
                return Err(ApiError::new(
                    ErrorKind::NotFound,
                    format!("{channel_id} is not a channel this identity owns"),
                ));
            }
            let pending = crate::pending::Pending {
                work: crate::pending::Work::RemoveFile {
                    channel_id: channel_id.clone(),
                    published_at: published_at.clone(),
                    url: url.clone(),
                    removed: None,
                },
                at: now.into(),
                last_error: None,
                cancelled: false,
            };
            Ok(changed(
                vec![Write::Create {
                    collection: pin_derive::PENDING_COLLECTION.into(),
                    rkey: pin_derive::pending_rkey(id),
                    value: serde_json::to_string(&pending).expect("a pending record serializes"),
                }],
                vec![Ask::Pending],
            ))
        }

        Command::PublishPost {
            channel_ids,
            body,
            facets,
            files,
        } => {
            if channel_ids.is_empty() {
                return Err(invalid("a post goes to at least one channel"));
            }
            if let Some(stranger) = channel_ids
                .iter()
                .find(|id| !held.own_channels.iter().any(|c| &c.channel_id == *id))
            {
                return Err(ApiError::new(
                    ErrorKind::NotFound,
                    format!("{stranger} is not a channel this identity owns"),
                ));
            }
            let device = post_files(body, files, local)?;
            let work = crate::pending::Work::PublishPost {
                channel_ids: channel_ids.clone(),
                body: body.clone(),
                facets: facets.clone().filter(|f| !f.is_empty()),
                files: files.clone(),
                published_at: now.into(),
                device,
                item: None,
            };
            let pending = crate::pending::Pending {
                work,
                at: now.into(),
                last_error: None,
                cancelled: false,
            };
            Ok(Planned {
                ok: serde_json::json!({ "publishedAt": now }),
                writes: vec![Write::Create {
                    collection: pin_derive::PENDING_COLLECTION.into(),
                    rkey: pin_derive::pending_rkey(id),
                    value: serde_json::to_string(&pending).expect("a pending record serializes"),
                }],
                asks: vec![Ask::Pending],
            })
        }

        Command::EditPost {
            channel_id,
            published_at,
            body,
            facets,
            files,
        } => {
            if !held
                .own_channels
                .iter()
                .any(|c| &c.channel_id == channel_id)
            {
                return Err(ApiError::new(
                    ErrorKind::NotFound,
                    format!("{channel_id} is not a channel this identity owns"),
                ));
            }
            let device = post_files(body, files, local)?;
            let pending = crate::pending::Pending {
                work: crate::pending::Work::EditPost {
                    channel_id: channel_id.clone(),
                    published_at: published_at.clone(),
                    body: body.clone(),
                    facets: facets.clone().filter(|f| !f.is_empty()),
                    files: files.clone(),
                    device,
                    item: None,
                    removed: None,
                },
                at: now.into(),
                last_error: None,
                cancelled: false,
            };
            Ok(changed(
                vec![Write::Create {
                    collection: pin_derive::PENDING_COLLECTION.into(),
                    rkey: pin_derive::pending_rkey(id),
                    value: serde_json::to_string(&pending).expect("a pending record serializes"),
                }],
                vec![Ask::Pending],
            ))
        }

        Command::Repost {
            channel_id,
            target,
            cached_name,
            content_hash,
        } => portal_command(
            held,
            id,
            local,
            now,
            crate::pending::Work::Repost {
                channel_id: channel_id.clone(),
                target: target.clone(),
                reposted_at: now.into(),
                cached_name: cached_name.clone(),
                content_hash: content_hash.clone(),
            },
        ),

        Command::Unrepost { channel_id, target } => portal_command(
            held,
            id,
            local,
            now,
            crate::pending::Work::Unrepost {
                channel_id: channel_id.clone(),
                target: target.clone(),
            },
        ),

        Command::Pin { target } => {
            target.pinnable().map_err(invalid)?;
            Ok(pending_create(
                id,
                crate::pending::Work::Pin {
                    target: target.clone(),
                    pinned_at: now.into(),
                    pin: None,
                    removed: None,
                },
                now,
            ))
        }

        Command::Unpin { target } => {
            let mut writes: Vec<Write> = local
                .superseded
                .iter()
                .filter(|older| older.as_str() != id)
                .map(|older| Write::Cancel {
                    collection: pin_derive::PENDING_COLLECTION.into(),
                    rkey: pin_derive::pending_rkey(older),
                })
                .collect();
            let mut planned = pending_create(
                id,
                crate::pending::Work::Unpin {
                    target: target.clone(),
                    removed: None,
                },
                now,
            );
            writes.append(&mut planned.writes);
            planned.writes = writes;
            Ok(planned)
        }

        Command::PinChannel { channel_id } | Command::UnpinChannel { channel_id } => {
            if held
                .own_channels
                .iter()
                .any(|c| &c.channel_id == channel_id)
            {
                return Err(invalid(
                    "a channel of this identity's own is kept already; delete it to let it go",
                ));
            }
            let channel_id = channel_id.clone();
            Ok(pending_create(
                id,
                match command {
                    Command::PinChannel { .. } => crate::pending::Work::PinChannel { channel_id },
                    _ => crate::pending::Work::UnpinChannel { channel_id },
                },
                now,
            ))
        }

        Command::SaveToLibrary {
            staged_id,
            mime_type,
            filename,
        } => {
            if !local.staged.contains(staged_id) {
                return Err(ApiError::new(
                    ErrorKind::NotFound,
                    format!("no staged file {staged_id} on this device"),
                ));
            }
            Ok(Planned {
                ok: serde_json::json!({ "savedAt": now }),
                ..pending_create(
                    id,
                    crate::pending::Work::SaveToLibrary {
                        file: crate::pending::PostFile::Staged {
                            staged_id: staged_id.clone(),
                            mime_type: mime_type.clone(),
                            filename: filename.clone(),
                        },
                        saved_at: now.into(),
                        device: local.device.clone(),
                        pin: None,
                    },
                    now,
                )
            })
        }

        Command::ResetAccount {} => Err(ApiError::new(
            ErrorKind::Failed,
            "reset-account runs against Sia and writes nothing to plan",
        )),
        Command::Invite { .. }
        | Command::RemoveMember { .. }
        | Command::RequestAccess { .. }
        | Command::WithdrawRequest { .. }
        | Command::ApproveRequest { .. }
        | Command::DenyRequest { .. } => Err(ApiError::new(
            ErrorKind::Failed,
            "a seating is written by a Curator, over its roster, and is nothing to plan",
        )),

        Command::Cancel { command_id } => match &local.pending {
            None => Ok(unchanged()),
            Some(held) if held.cancelled => Ok(unchanged()),
            Some(crate::pending::Pending {
                work:
                    crate::pending::Work::DeletePost { .. }
                    | crate::pending::Work::DeleteChannel { .. }
                    | crate::pending::Work::RemoveFile { .. },
                ..
            }) => Err(invalid("a delete cannot be cancelled")),
            Some(crate::pending::Pending {
                work: crate::pending::Work::Repost { .. } | crate::pending::Work::Unrepost { .. },
                ..
            }) => Err(invalid("a repost is undone by pressing it again")),
            Some(crate::pending::Pending {
                work:
                    crate::pending::Work::CreateChannel {
                        committed: true, ..
                    },
                ..
            }) => Err(invalid(
                "the channel is already published; delete it to take it down",
            )),
            Some(crate::pending::Pending {
                work:
                    crate::pending::Work::EditChannel {
                        committed: true, ..
                    },
                ..
            }) => Err(invalid("the edit is already published")),
            Some(crate::pending::Pending {
                work: crate::pending::Work::Block { .. },
                ..
            }) => Err(invalid("a block is lifted by unblocking")),
            Some(crate::pending::Pending {
                work: crate::pending::Work::Unblock { .. },
                ..
            }) => Err(invalid("an unblock is undone by blocking again")),
            Some(crate::pending::Pending {
                work: crate::pending::Work::Unpin { .. },
                ..
            }) => Err(invalid("an unpin is undone by pinning again")),
            Some(crate::pending::Pending {
                work:
                    crate::pending::Work::PinChannel { .. } | crate::pending::Work::UnpinChannel { .. },
                ..
            }) => Err(invalid("a channel's pin is undone by pressing it again")),
            Some(_) => Ok(changed(
                vec![Write::Cancel {
                    collection: pin_derive::PENDING_COLLECTION.into(),
                    rkey: pin_derive::pending_rkey(command_id),
                }],
                vec![Ask::Pending],
            )),
        },

        Command::DismissInvitation {
            channel_id,
            seat_id,
        } => {
            if held
                .dismissed_invitations
                .iter()
                .any(|d| &d.channel_id == channel_id && &d.record.seat_id == seat_id)
            {
                return Ok(unchanged());
            }
            let record = DismissedRecord {
                seat_id: seat_id.clone(),
                at: now.into(),
            };
            Ok(changed(
                vec![put_sealed(app_key, DISMISSED, channel_id, &record)?],
                Vec::new(),
            ))
        }
    }
}

/// Run a command. Answers `{"id", "ok"}` or `{"id", "error"}` as JSON; `id` is absent only
/// when the request did not read far enough to have one.
pub async fn call(ctx: &GestureContext, request: &str, now: &str) -> String {
    call_staged(ctx, None, None, request, now).await
}

/// `call` on a device with a staging store, whose staged files a command may name, and a
/// Sia session, which `reset-account` deletes through.
pub async fn call_staged(
    ctx: &GestureContext,
    staging: Option<&crate::staging::Staging>,
    sia: Option<&pin_sia::Session>,
    request: &str,
    now: &str,
) -> String {
    let call: Call = match parse_call(request) {
        Ok(call) => call,
        Err((id, e)) => return answer(id, Err(e)),
    };
    let outcome = match &call.command {
        Command::ResetAccount {} => match sia {
            Some(sia) => reset_account(sia).await,
            None => Err(no_sia()),
        },
        Command::Invite { channel_id, did } => invite(ctx, channel_id, did, now).await,
        Command::RequestAccess { channel_id, author } => {
            request_access(ctx, channel_id, author, false, now).await
        }
        Command::WithdrawRequest { channel_id, author } => {
            request_access(ctx, channel_id, author, true, now).await
        }
        Command::ApproveRequest { channel_id, did } => {
            approve_request(ctx, channel_id, did, now).await
        }
        Command::DenyRequest { channel_id, did } => deny_request(ctx, channel_id, did).await,
        Command::RemoveMember { channel_id, did } => remove_member(ctx, channel_id, did, now).await,
        command => run(ctx, staging, &call.id, command, now).await,
    };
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

async fn reset_account(scope: &impl crate::reset::Scope) -> Result<serde_json::Value, ApiError> {
    let deleted = crate::reset::wipe(scope)
        .await
        .map_err(|e| ApiError::new(ErrorKind::Failed, e))?;
    Ok(serde_json::json!({ "deleted": deleted }))
}

/// A call parsed, or why not — with its id when the request got that far, so the client
/// can still match the answer to what it sent.
///
/// An id that could not name a pending record (`pin_derive::valid_command_id`) is refused
/// for every command, so what a client may send does not depend on which command it is.
fn parse_call(request: &str) -> Result<Call, (Option<String>, ApiError)> {
    let call: Call = serde_json::from_str(request).map_err(|e| {
        let id = serde_json::from_str::<serde_json::Value>(request)
            .ok()
            .and_then(|v| v.get("id").and_then(|id| id.as_str()).map(String::from));
        (id, ApiError::new(ErrorKind::Invalid, e.to_string()))
    })?;
    if !pin_derive::valid_command_id(&call.id) {
        return Err((
            Some(call.id),
            invalid("a command id is 1-64 of A-Z a-z 0-9 _ -"),
        ));
    }
    Ok(call)
}

async fn run(
    ctx: &GestureContext,
    staging: Option<&crate::staging::Staging>,
    id: &str,
    command: &Command,
    now: &str,
) -> Result<serde_json::Value, ApiError> {
    let settings = if needs_settings(command) {
        Some(loaded_settings(ctx).await?)
    } else {
        None
    };
    let local = local_for(ctx, staging, command).await?;
    let planned = plan(&ctx.app_key, id, command, settings.as_ref(), &local, now)?;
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
            Write::Cancel { collection, rkey } => {
                match crate::read_record(&ctx.doc, &ctx.blobs, ctx.author_id, &collection, &rkey)
                    .await
                {
                    Ok(Some(raw)) => match crate::pending::cancelled_record(&raw) {
                        Some(marked) => {
                            crate::write_record(&ctx.doc, ctx.author_id, &collection, &rkey, marked)
                                .await
                        }
                        None => Err(format!("{collection}/{rkey} will not read")),
                    },
                    Ok(None) => Ok(()),
                    Err(e) => Err(e),
                }
            }
            Write::Create {
                collection,
                rkey,
                value,
            } => match crate::read_record(&ctx.doc, &ctx.blobs, ctx.author_id, &collection, &rkey)
                .await
            {
                Ok(Some(_)) => Ok(()),
                Ok(None) => {
                    crate::write_record(
                        &ctx.doc,
                        ctx.author_id,
                        &collection,
                        &rkey,
                        value.into_bytes(),
                    )
                    .await
                }
                Err(e) => Err(e),
            },
        }
        .map_err(|e| ApiError::new(ErrorKind::Failed, e))?;
    }
    for ask in planned.asks {
        match ask {
            Ask::Directory => ctx.asks.publish_directory(),
            Ask::Engage => ctx.asks.engage(),
            Ask::Pull => ctx.asks.climb(),
            Ask::Resolve(did) => ctx.asks.resolve(&did, crate::Priority::First),
            Ask::Pending => ctx.asks.finish_pending(),
            Ask::Deliver => ctx.asks.deliver(),
        }
    }
    Ok(planned.ok)
}

/// The pending commands a repost or unrepost replaces — those for the same target in the same
/// channel — and the pins an unpin cancels, of the same thing. Nothing for any other command.
pub fn superseded(command: &Command, pending: &[(String, crate::pending::Pending)]) -> Vec<String> {
    if let Command::Unpin { target } = command {
        return pending
            .iter()
            .filter(|(_, p)| {
                matches!(&p.work, crate::pending::Work::Pin { target: t, .. } if t == target)
                    && !p.cancelled
            })
            .map(|(id, _)| id.clone())
            .collect();
    }
    let (Command::Repost {
        channel_id, target, ..
    }
    | Command::Unrepost { channel_id, target }) = command
    else {
        return Vec::new();
    };
    pending
        .iter()
        .filter(|(_, p)| p.work.portal() == Some((channel_id.as_str(), target)))
        .map(|(id, _)| id.clone())
        .collect()
}

/// Accept a repost or unrepost: the pending record, replacing any still pending for the same
/// target in the same channel, so the last press is what lands.
fn portal_command(
    held: &crate::settings::Settings,
    id: &str,
    local: &Local,
    now: &str,
    work: crate::pending::Work,
) -> Result<Planned, ApiError> {
    let (channel_id, _) = work.portal().expect("a portal command");
    if !held.own_channels.iter().any(|c| c.channel_id == channel_id) {
        return Err(ApiError::new(
            ErrorKind::NotFound,
            format!("{channel_id} is not a channel this identity owns"),
        ));
    }
    let pending = crate::pending::Pending {
        work,
        at: now.into(),
        last_error: None,
        cancelled: false,
    };
    let mut writes: Vec<Write> = local
        .superseded
        .iter()
        .filter(|older| older.as_str() != id)
        .map(|older| Write::Delete {
            collection: pin_derive::PENDING_COLLECTION.into(),
            rkey: pin_derive::pending_rkey(older),
        })
        .collect();
    writes.push(Write::Create {
        collection: pin_derive::PENDING_COLLECTION.into(),
        rkey: pin_derive::pending_rkey(id),
        value: serde_json::to_string(&pending).expect("a pending record serializes"),
    });
    Ok(changed(writes, vec![Ask::Pending]))
}

/// What this device holds of what a command names.
async fn local_for(
    ctx: &GestureContext,
    staging: Option<&crate::staging::Staging>,
    command: &Command,
) -> Result<Local, ApiError> {
    let pending = match command {
        Command::Cancel { command_id } if pin_derive::valid_command_id(command_id) => {
            crate::read_record(
                &ctx.doc,
                &ctx.blobs,
                ctx.author_id,
                pin_derive::PENDING_COLLECTION,
                &pin_derive::pending_rkey(command_id),
            )
            .await
            .map_err(|e| ApiError::new(ErrorKind::Failed, e))?
            .and_then(|raw| serde_json::from_slice(&raw).ok())
        }
        _ => None,
    };
    let superseded = match command {
        Command::Repost { .. } | Command::Unrepost { .. } | Command::Unpin { .. } => superseded(
            command,
            &crate::pending::list_pending(&ctx.doc, &ctx.blobs, ctx.author_id)
                .await
                .map_err(|e| ApiError::new(ErrorKind::Failed, e))?,
        ),
        _ => Vec::new(),
    };
    let (liked, reference) = match command {
        Command::Like { on, .. } => liked_and_reference(ctx, on).await?,
        _ => (None, None),
    };
    let Some(staging) = staging else {
        return Ok(Local {
            pending,
            superseded,
            liked,
            reference,
            ..Local::default()
        });
    };
    let mut staged = std::collections::HashSet::new();
    if let Command::PublishPost { files, .. }
    | Command::EditPost { files, .. }
    | Command::Comment { files, .. } = command
    {
        for file in files {
            if let crate::pending::PostFile::Staged { staged_id, .. } = file {
                let held = staging
                    .size(staged_id)
                    .await
                    .map_err(|e| ApiError::new(ErrorKind::Failed, e))?;
                if held.is_some() {
                    staged.insert(staged_id.clone());
                }
            }
        }
    }
    if let Command::EditChannel { avatar, cover, .. } = command {
        for change in [avatar, cover].into_iter().flatten() {
            if let crate::pending::ChannelImageChange::Set(pick) = change {
                let held = staging
                    .size(&pick.staged_id)
                    .await
                    .map_err(|e| ApiError::new(ErrorKind::Failed, e))?;
                if held.is_some() {
                    staged.insert(pick.staged_id.clone());
                }
            }
        }
    }
    if let Command::CreateChannel { avatar, cover, .. } = command {
        for pick in [avatar, cover].into_iter().flatten() {
            let held = staging
                .size(&pick.staged_id)
                .await
                .map_err(|e| ApiError::new(ErrorKind::Failed, e))?;
            if held.is_some() {
                staged.insert(pick.staged_id.clone());
            }
        }
    }
    if let Command::SaveToLibrary { staged_id, .. } = command {
        if staging
            .size(staged_id)
            .await
            .map_err(|e| ApiError::new(ErrorKind::Failed, e))?
            .is_some()
        {
            staged.insert(staged_id.clone());
        }
    }
    if let Command::SetProfileImages { avatar, cover } = command {
        for change in [avatar, cover].into_iter().flatten() {
            if let crate::pending::ImageChange::Set(staged_id) = change {
                let held = staging
                    .size(staged_id)
                    .await
                    .map_err(|e| ApiError::new(ErrorKind::Failed, e))?;
                if held.is_some() {
                    staged.insert(staged_id.clone());
                }
            }
        }
    }
    Ok(Local {
        device: Some(staging.device().to_string()),
        staged,
        pending,
        superseded,
        liked,
        reference,
    })
}

/// What a like needs from the doc: the like already held on what it names, and — for a post,
/// never a comment — the author of its channel when that channel is public.
async fn liked_and_reference(
    ctx: &GestureContext,
    on: &GestureOn,
) -> Result<(Option<serde_json::Value>, Option<String>), ApiError> {
    let liked = crate::read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::ENDORSE_COLLECTION,
        &crate::gesture::endorse_rkey(pin_engagement::KIND_LIKE, &on.target()),
    )
    .await
    .map_err(|e| ApiError::new(ErrorKind::Failed, e))?
    .and_then(|raw| serde_json::from_slice(&raw).ok());
    let reference = if on.comment.is_some() {
        None
    } else {
        crate::sightings::known_channel(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            &ctx.app_key,
            &on.channel_id,
        )
        .await
        .filter(|c| c.visibility == Some(pin_manifest::ChannelVisibility::Public))
        .and_then(|c| c.author)
    };
    Ok((liked, reference))
}

/// Check a post's words and files, as a publish or an edit names them: words, files or both,
/// and every staged file held on this device. Answers the device holding the staged files —
/// they are here until they are uploaded — or `None` when there are none, so any instance
/// can upload it.
fn post_files(
    body: &str,
    files: &[crate::pending::PostFile],
    local: &Local,
) -> Result<Option<String>, ApiError> {
    if body.is_empty() && files.is_empty() {
        return Err(invalid("a post is words, files, or both"));
    }
    let staged: Vec<&String> = files
        .iter()
        .filter_map(|f| match f {
            crate::pending::PostFile::Staged { staged_id, .. } => Some(staged_id),
            crate::pending::PostFile::Held(_) => None,
        })
        .collect();
    if let Some(missing) = staged.iter().find(|id| !local.staged.contains(**id)) {
        return Err(ApiError::new(
            ErrorKind::NotFound,
            format!("no staged file {missing} on this device"),
        ));
    }
    Ok(if staged.is_empty() {
        None
    } else {
        local.device.clone()
    })
}

/// This identity's settings, or the error a client is told when they are not to be had.
async fn loaded_settings(ctx: &GestureContext) -> Result<crate::settings::Settings, ApiError> {
    match crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key).await {
        Ok(Some(settings)) => Ok(settings),
        Ok(None) => Err(not_loaded()),
        Err(e) => Err(ApiError::new(ErrorKind::Failed, e)),
    }
}

/// One of this identity's channels that has members, private or secret, by its id, with its
/// key; refused otherwise.
async fn members_only_channel(
    ctx: &GestureContext,
    channel_id: &str,
) -> Result<[u8; 32], ApiError> {
    let settings = loaded_settings(ctx).await?;
    let owned = settings
        .own_channels
        .iter()
        .find(|c| c.channel_id == channel_id)
        .ok_or_else(|| {
            ApiError::new(
                ErrorKind::NotFound,
                format!("{channel_id} is not a channel this identity owns"),
            )
        })?;
    if !matches!(owned.record.visibility.as_str(), "private" | "secret") {
        return Err(invalid("only a private or secret channel has members"));
    }
    pin_crypto::channel_key_from_base64(&owned.record.channel_key)
        .ok_or_else(|| ApiError::new(ErrorKind::Failed, "an own channel's key will not read"))
}

/// The `invite` command: the invitee's encryption key from their directory as the crawl
/// holds it, then the seating and its sealed invitation.
async fn invite(
    ctx: &GestureContext,
    channel_id: &str,
    did: &str,
    now: &str,
) -> Result<serde_json::Value, ApiError> {
    crate::moderation::person(did).map_err(|e| invalid(&e))?;
    let key = members_only_channel(ctx, channel_id).await?;
    let record = crate::discover::read_directory(&ctx.doc, &ctx.blobs, ctx.author_id, did).await;
    let enc_key: [u8; 32] = record
        .and_then(|r| r.enc_key)
        .and_then(|k| pin_crypto::b64_decode(k.as_str()))
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| {
            ApiError::new(
                ErrorKind::NotFound,
                format!("{did} publishes no encryption key"),
            )
        })?;
    let seat = crate::members::invite(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        &key,
        did,
        &enc_key,
        now,
        &ctx.asks,
    )
    .await
    .map_err(|e| ApiError::new(ErrorKind::Failed, e))?;
    serde_json::to_value(seat).map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))
}

/// The key of a channel this identity reads or looked at, by its id: from a watch, else a
/// membership, else the sighting a visit recorded. Checked against the id, so a record
/// naming another channel's key is never used.
async fn held_channel_key(ctx: &GestureContext, channel_id: &str) -> Result<[u8; 32], ApiError> {
    let settings = loaded_settings(ctx).await?;
    let mut candidates: Vec<String> = settings
        .watches
        .iter()
        .filter(|w| w.channel_id == channel_id)
        .map(|w| w.record.channel_key.clone())
        .collect();
    if let Ok(Some(raw)) = crate::read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::MEMBERSHIP_COLLECTION,
        channel_id,
    )
    .await
    {
        if let Ok(m) = serde_json::from_slice::<crate::membership::Membership>(&raw) {
            candidates.push(m.channel_key);
        }
    }
    if let Some(sighting) =
        crate::sightings::channel_sighting(&ctx.doc, &ctx.blobs, ctx.author_id, channel_id).await
    {
        candidates.push(sighting.channel_key);
    }
    candidates
        .iter()
        .filter_map(|k| pin_crypto::channel_key_from_base64(k))
        .find(|k| pin_crypto::channel_id(k) == channel_id)
        .ok_or_else(|| ApiError::new(ErrorKind::NotFound, format!("no key held for {channel_id}")))
}

/// The `request-access` and `withdraw-request` commands.
async fn request_access(
    ctx: &GestureContext,
    channel_id: &str,
    author: &str,
    withdrawn: bool,
    now: &str,
) -> Result<serde_json::Value, ApiError> {
    crate::moderation::person(author).map_err(|e| invalid(&e))?;
    let key = held_channel_key(ctx, channel_id).await?;
    let request = crate::access::request_access(
        &ctx.doc,
        ctx.author_id,
        &ctx.app_key,
        &key,
        author,
        withdrawn,
        now,
        &ctx.asks,
    )
    .await
    .map_err(|e| ApiError::new(ErrorKind::Failed, e))?;
    serde_json::to_value(request).map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))
}

/// The `approve-request` command.
async fn approve_request(
    ctx: &GestureContext,
    channel_id: &str,
    did: &str,
    now: &str,
) -> Result<serde_json::Value, ApiError> {
    crate::moderation::person(did).map_err(|e| invalid(&e))?;
    let key = members_only_channel(ctx, channel_id).await?;
    let seat = crate::access::approve(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        &key,
        did,
        now,
        &ctx.asks,
    )
    .await
    .map_err(|e| ApiError::new(ErrorKind::NotFound, e))?;
    serde_json::to_value(seat).map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))
}

/// The `deny-request` command.
async fn deny_request(
    ctx: &GestureContext,
    channel_id: &str,
    did: &str,
) -> Result<serde_json::Value, ApiError> {
    crate::moderation::person(did).map_err(|e| invalid(&e))?;
    members_only_channel(ctx, channel_id).await?;
    crate::access::deny(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        channel_id,
        did,
        &ctx.asks,
    )
    .await
    .map(|()| serde_json::Value::Null)
    .map_err(|e| ApiError::new(ErrorKind::NotFound, e))
}

/// The `remove-member` command.
async fn remove_member(
    ctx: &GestureContext,
    channel_id: &str,
    did: &str,
    now: &str,
) -> Result<serde_json::Value, ApiError> {
    crate::moderation::person(did).map_err(|e| invalid(&e))?;
    members_only_channel(ctx, channel_id).await?;
    crate::members::remove(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        channel_id,
        did,
        now,
        &ctx.asks,
    )
    .await
    .map(|n| serde_json::Value::from(n as u64))
    .map_err(|e| ApiError::new(ErrorKind::Failed, e))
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
    local: Local,
    now: &str,
) -> String {
    let (id, outcome) = match parse_call(request) {
        Err((id, e)) => (id, Err(e)),
        Ok(call) => {
            // The pending records are among the entries, unsealed, as the doc holds them.
            let pending = entries_pending(&entries);
            let settings = if !needs_settings(&call.command) {
                Ok(None)
            } else if !restored {
                Err(not_loaded())
            } else {
                crate::settings::assemble(app_key, entries)
                    .map(Some)
                    .map_err(|e| ApiError::new(ErrorKind::Failed, e))
            };
            let local = Local {
                superseded: superseded(&call.command, &pending),
                ..local
            };
            (
                Some(call.id.clone()),
                settings
                    .and_then(|s| plan(app_key, &call.id, &call.command, s.as_ref(), &local, now)),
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

/// The pending commands among records handed in, by command id.
fn entries_pending(entries: &[crate::settings::Entry]) -> Vec<(String, crate::pending::Pending)> {
    entries
        .iter()
        .filter(|e| e.collection == pin_derive::PENDING_COLLECTION)
        .filter_map(|e| {
            let id = e.rkey.strip_suffix(';')?;
            let pending = serde_json::from_str(&e.value).ok()?;
            Some((id.to_string(), pending))
        })
        .collect()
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
        Ok(Read::Settings) => crate::settings::assemble(
            app_key,
            entries
                .into_iter()
                .filter(|e| e.collection != pin_derive::PENDING_COLLECTION)
                .collect(),
        )
        .map_err(|e| ApiError::new(ErrorKind::Failed, e))
        .and_then(|s| {
            serde_json::to_value(s).map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))
        }),
        Ok(Read::Pending) => Ok(pending_view(
            entries
                .into_iter()
                .filter(|e| e.collection == pin_derive::PENDING_COLLECTION)
                .filter_map(|e| {
                    let id = e.rkey.strip_suffix(';')?.to_string();
                    serde_json::from_str(&e.value).ok().map(|p| (id, p))
                })
                .collect(),
        )),
        Ok(Read::Account)
        | Ok(Read::Channel { .. })
        | Ok(Read::Slabs)
        | Ok(Read::Person { .. })
        | Ok(Read::ChannelByKey { .. }) => Err(no_sia()),
        // A restore runs in a Curator, and records handed in have none.
        Ok(Read::Restore) => Err(ApiError::new(
            ErrorKind::Failed,
            "no restore runs over records handed in",
        )),
        Ok(Read::Roster { channel_id }) => Ok(roster_view(&entries, &channel_id)),
        Ok(Read::Memberships) => Ok(memberships_view(&entries)),
        Ok(Read::MyRequest { channel_id }) => Ok(my_request_view(&entries, &channel_id)),
        Ok(Read::Requests) if !restored => Err(not_loaded()),
        Ok(Read::Requests) => {
            let settings_entries = entries
                .iter()
                .filter(|e| pin_derive::SETTINGS_COLLECTIONS.contains(&e.collection.as_str()))
                .cloned()
                .collect();
            crate::settings::assemble(app_key, settings_entries)
                .map_err(|e| ApiError::new(ErrorKind::Failed, e))
                .map(|settings| requests_view(&settings, &entries))
        }
        Ok(Read::Moderation) => serde_json::to_value(crate::moderation::from_entries(&entries))
            .map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string())),
        Ok(Read::Pins) => {
            let key = pin_derive::pinned_key(app_key);
            Ok(crate::pins::view(
                entries
                    .into_iter()
                    .filter(|e| e.collection == pin_derive::PINNED_COLLECTION)
                    .filter_map(|e| {
                        let json = pin_crypto::decrypt(&key, &e.value).ok()?;
                        serde_json::from_slice(&json).ok()
                    })
                    .collect(),
            ))
        }
    };
    answer(None, outcome)
}

/// Every record held in `collection`, as entries: what the roster and memberships reads are
/// taken from, by the Curator and over records handed in alike. A record listed whose bytes
/// have not arrived is left out.
async fn held_records(
    ctx: &GestureContext,
    collection: &str,
) -> Result<Vec<crate::settings::Entry>, ApiError> {
    let mut out = Vec::new();
    for rkey in crate::list_rkeys(&ctx.doc, ctx.author_id, collection)
        .await
        .map_err(|e| ApiError::new(ErrorKind::Failed, e))?
    {
        let Ok(Some(raw)) =
            crate::read_record(&ctx.doc, &ctx.blobs, ctx.author_id, collection, &rkey).await
        else {
            continue;
        };
        let Ok(value) = String::from_utf8(raw) else {
            continue;
        };
        out.push(crate::settings::Entry {
            collection: collection.into(),
            rkey,
            value,
        });
    }
    Ok(out)
}

/// One channel's seatings among `entries`, those that read.
fn roster_view(entries: &[crate::settings::Entry], channel_id: &str) -> serde_json::Value {
    let prefix = pin_derive::member_rkey_prefix(channel_id);
    serde_json::Value::Array(
        entries
            .iter()
            .filter(|e| {
                e.collection == pin_derive::MEMBERS_COLLECTION && e.rkey.starts_with(&prefix)
            })
            .filter_map(|e| serde_json::from_str::<pin_channel::tree::Seat>(&e.value).ok())
            .filter_map(|seat| serde_json::to_value(seat).ok())
            .collect(),
    )
}

/// The `my-request` read, over the doc.
async fn my_request_read(
    ctx: &GestureContext,
    channel_id: &str,
) -> Result<serde_json::Value, ApiError> {
    let mut entries = held_records(ctx, pin_derive::JOIN_REQUEST_COLLECTION).await?;
    entries.extend(held_records(ctx, pin_derive::JOIN_DENIED_COLLECTION).await?);
    Ok(my_request_view(&entries, channel_id))
}

/// The `requests` read, over the doc.
async fn requests_read(ctx: &GestureContext) -> Result<serde_json::Value, ApiError> {
    let settings = loaded_settings(ctx).await?;
    let mut entries = Vec::new();
    for collection in REQUESTS_COLLECTIONS {
        entries.extend(held_records(ctx, collection).await?);
    }
    Ok(requests_view(&settings, &entries))
}

/// What the `requests` read is taken from, besides settings.
const REQUESTS_COLLECTIONS: [&str; 3] = [
    pin_derive::JOIN_INBOX_COLLECTION,
    pin_derive::JOIN_DECISION_COLLECTION,
    pin_derive::MEMBERS_COLLECTION,
];

/// This identity's own request about `channel_id` among `entries`, and the denial of it.
fn my_request_view(entries: &[crate::settings::Entry], channel_id: &str) -> serde_json::Value {
    let find = |collection: &str| {
        entries
            .iter()
            .find(|e| e.collection == collection && e.rkey == channel_id)
    };
    let request = find(pin_derive::JOIN_REQUEST_COLLECTION)
        .and_then(|e| serde_json::from_str::<serde_json::Value>(&e.value).ok())
        .unwrap_or(serde_json::Value::Null);
    let denied = find(pin_derive::JOIN_DENIED_COLLECTION)
        .map(|e| serde_json::Value::String(e.value.clone()))
        .unwrap_or(serde_json::Value::Null);
    serde_json::json!({ "request": request, "denied": denied })
}

/// Who is waiting on an answer, per private channel this identity owns.
///
/// A decision answers the request it was made for and nothing newer, so somebody turned down
/// who asks again is waiting again. Somebody already seated is not waiting, whatever their
/// request says. People this identity follows or watches come first, the rest oldest first:
/// the graph is the cheapest signal a request is from somebody real, and nothing else here
/// ranks anyone.
fn requests_view(
    settings: &crate::settings::Settings,
    entries: &[crate::settings::Entry],
) -> serde_json::Value {
    let graph: std::collections::HashSet<&str> = settings
        .followed_people
        .iter()
        .map(|p| p.did.as_str())
        .chain(
            settings
                .followed_channels
                .iter()
                .map(|c| c.record.author.as_str()),
        )
        .chain(settings.watches.iter().map(|w| w.record.author.as_str()))
        .collect();
    let inbox: Vec<pin_channel::request::Request> = entries
        .iter()
        .filter(|e| e.collection == pin_derive::JOIN_INBOX_COLLECTION)
        .filter_map(|e| serde_json::from_str(&e.value).ok())
        .collect();
    let mut out = serde_json::Map::new();
    for own in settings
        .own_channels
        .iter()
        .filter(|c| c.record.visibility == "private")
    {
        let channel_id = own.channel_id.as_str();
        let members: std::collections::HashSet<String> = match roster_view(entries, channel_id) {
            serde_json::Value::Array(seats) => seats
                .iter()
                .filter(|s| s.get("removedAt").is_none())
                .filter_map(|s| s["did"].as_str().map(String::from))
                .collect(),
            _ => Default::default(),
        };
        let answered = |actor: &str| -> Option<String> {
            let rkey = pin_derive::join_inbox_rkey(channel_id, actor);
            entries
                .iter()
                .find(|e| e.collection == pin_derive::JOIN_DECISION_COLLECTION && e.rkey == rkey)
                .and_then(|e| serde_json::from_str::<crate::access::Decision>(&e.value).ok())
                .map(|d| d.request_created_at)
        };
        let mut waiting: Vec<&pin_channel::request::Request> = inbox
            .iter()
            .filter(|r| {
                r.channel_id == channel_id
                    && !r.withdrawn
                    && !members.contains(&r.actor)
                    && answered(&r.actor).as_deref() != Some(r.created_at.as_str())
            })
            .collect();
        waiting.sort_by(|a, b| {
            graph
                .contains(b.actor.as_str())
                .cmp(&graph.contains(a.actor.as_str()))
                .then_with(|| a.created_at.cmp(&b.created_at))
        });
        out.insert(
            channel_id.to_string(),
            serde_json::to_value(waiting).unwrap_or(serde_json::Value::Null),
        );
    }
    serde_json::Value::Object(out)
}

/// The memberships among `entries`, those that read, each with its channel.
fn memberships_view(entries: &[crate::settings::Entry]) -> serde_json::Value {
    serde_json::Value::Array(
        entries
            .iter()
            .filter(|e| e.collection == pin_derive::MEMBERSHIP_COLLECTION)
            .filter_map(|e| {
                let membership: crate::membership::Membership =
                    serde_json::from_str(&e.value).ok()?;
                Some(serde_json::json!({ "channelID": e.rkey, "membership": membership }))
            })
            .collect(),
    )
}

/// Pending commands as a client reads them. What a command recorded about its own progress
/// (`removed`) is the server's, and stays out.
fn pending_view(mut pending: Vec<(String, crate::pending::Pending)>) -> serde_json::Value {
    pending.sort_by(|a, b| a.1.at.cmp(&b.1.at).then_with(|| a.0.cmp(&b.0)));
    serde_json::Value::Array(
        pending
            .into_iter()
            .map(|(id, p)| {
                let mut v = serde_json::to_value(&p.work).expect("a pending command serializes");
                let o = v.as_object_mut().expect("work is an object");
                // What a command recorded about its own progress is the server's; a client
                // is told whether a publish's upload is done, and once it is, the files it
                // made, which a row can show.
                o.remove("removed");
                o.remove("channelKey");
                o.remove("undo");
                o.remove("done");
                if matches!(p.work, crate::pending::Work::SaveToLibrary { .. }) {
                    o.insert("uploaded".into(), o.contains_key("pin").into());
                }
                o.remove("pin");
                if matches!(
                    p.work,
                    crate::pending::Work::PublishPost { .. }
                        | crate::pending::Work::EditPost { .. }
                ) {
                    o.insert("uploaded".into(), o.contains_key("item").into());
                }
                if let Some(upload) = o.remove("upload") {
                    o.insert("uploaded".into(), true.into());
                    if let Some(attachments) = upload.get("attachments").cloned() {
                        o.insert("attachments".into(), attachments);
                    }
                } else if matches!(
                    p.work,
                    crate::pending::Work::Comment { .. }
                        | crate::pending::Work::SetProfileImages { .. }
                        | crate::pending::Work::CreateChannel { .. }
                        | crate::pending::Work::EditChannel { .. }
                ) {
                    o.insert("uploaded".into(), false.into());
                }
                if let Some(attachments) = o.get("item").and_then(|i| i.get("attachments")).cloned()
                {
                    o.insert("attachments".into(), attachments);
                }
                o.remove("item");
                o.insert("id".into(), id.into());
                o.insert("at".into(), p.at.into());
                if let Some(e) = p.last_error {
                    o.insert("lastError".into(), e.into());
                }
                if p.cancelled {
                    o.insert("cancelled".into(), true.into());
                }
                v
            })
            .collect(),
    )
}

/// Answer a read. `{"ok"}` or `{"error"}` as JSON.
pub async fn read(ctx: &GestureContext, request: &str) -> String {
    read_with(ctx, None, request, "").await
}

/// `read` on a device that can reach the network, which the `account` and `channel` reads
/// need. `now` is the client's clock, for judging a channel that will not read.
pub async fn read_with(
    ctx: &GestureContext,
    net: Option<&ReadNetwork>,
    request: &str,
    now: &str,
) -> String {
    let outcome = match serde_json::from_str::<Read>(request) {
        Err(e) => Err(ApiError::new(ErrorKind::Invalid, e.to_string())),
        Ok(Read::Settings) => loaded_settings(ctx).await.and_then(|settings| {
            serde_json::to_value(settings)
                .map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))
        }),
        Ok(Read::Roster { channel_id }) => held_records(ctx, pin_derive::MEMBERS_COLLECTION)
            .await
            .map(|entries| roster_view(&entries, &channel_id)),
        Ok(Read::Memberships) => held_records(ctx, pin_derive::MEMBERSHIP_COLLECTION)
            .await
            .map(|entries| memberships_view(&entries)),
        Ok(Read::MyRequest { channel_id }) => my_request_read(ctx, &channel_id).await,
        Ok(Read::Requests) => requests_read(ctx).await,
        Ok(Read::Moderation) => {
            crate::moderation::read_moderation(&ctx.doc, &ctx.blobs, ctx.author_id)
                .await
                .map_err(|e| ApiError::new(ErrorKind::Failed, e))
                .and_then(|m| {
                    serde_json::to_value(m)
                        .map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))
                })
        }
        Ok(Read::Pending) => crate::pending::list_pending(&ctx.doc, &ctx.blobs, ctx.author_id)
            .await
            .map(pending_view)
            .map_err(|e| ApiError::new(ErrorKind::Failed, e)),
        Ok(Read::Pins) => crate::pins::read_pins(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
            .await
            .map(|held| crate::pins::view(held.pins.into_iter().map(|(_, p)| p).collect()))
            .map_err(|e| ApiError::new(ErrorKind::Failed, e)),
        Ok(Read::Restore) => restore_view(ctx),
        Ok(Read::Account) => match net {
            Some(net) => net
                .sia
                .account_snapshot()
                .await
                .map_err(|e| ApiError::new(ErrorKind::Failed, e))
                .and_then(|a| {
                    serde_json::to_value(a)
                        .map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))
                }),
            None => Err(no_sia()),
        },
        Ok(Read::Channel { channel_id, fresh }) => match net {
            Some(net) => {
                let pull = crate::PullContext {
                    doc: ctx.doc.clone(),
                    blobs: ctx.blobs.clone(),
                    author_id: ctx.author_id,
                    sia: net.sia.clone(),
                    app_key: ctx.app_key,
                    asks: ctx.asks.clone(),
                    readers: net.readers.clone(),
                };
                crate::read_channel(&pull, &channel_id, fresh, now)
                    .await
                    .map(serde_json::Value::String)
                    .map_err(|e| match e {
                        crate::ChannelReadError::NotLoaded => not_loaded(),
                        crate::ChannelReadError::NotFound => ApiError::new(
                            ErrorKind::NotFound,
                            format!("{channel_id} is not a channel this identity owns or reads"),
                        ),
                        crate::ChannelReadError::Failed(why) => {
                            ApiError::new(ErrorKind::Failed, why)
                        }
                    })
            }
            None => Err(no_sia()),
        },
        Ok(Read::Slabs) => match net {
            Some(net) => {
                crate::slabs::labelled(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key, &net.sia)
                    .await
                    .map_err(|e| ApiError::new(ErrorKind::Failed, e))
                    .and_then(|objects| {
                        serde_json::to_value(objects)
                            .map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))
                    })
            }
            None => Err(no_sia()),
        },
        Ok(Read::Person { did, view }) => match net {
            Some(net) => {
                let discover = net.discover(ctx);
                let me = crate::own_did(&ctx.app_key);
                let visit = if view {
                    crate::visit_person(&discover, &me, &did, now).await
                } else {
                    crate::look_up_person(&discover, &me, &did, now).await
                };
                serde_json::to_value(visit)
                    .map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))
            }
            None => Err(no_sia()),
        },
        Ok(Read::ChannelByKey {
            channel_key,
            author,
            view,
        }) => match (net, pin_crypto::channel_key_from_base64(&channel_key)) {
            (_, None) => Err(ApiError::new(
                ErrorKind::Invalid,
                "channelKey is not a channel key",
            )),
            (None, Some(_)) => Err(no_sia()),
            (Some(net), Some(key)) => {
                let discover = net.discover(ctx);
                let me = crate::own_did(&ctx.app_key);
                let visit = if view {
                    crate::visit_channel(&discover, &me, &key, &author, now).await
                } else {
                    crate::read_channel_now(&discover, &me, &key, &author, now).await
                };
                serde_json::to_value(visit)
                    .map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))
            }
        },
    };
    answer(None, outcome)
}

fn no_sia() -> ApiError {
    ApiError::new(ErrorKind::Failed, "no Sia session here")
}

/// The collections a read depends on, so a client can read again when one changes.
pub fn read_collections(read: &Read) -> Vec<&'static str> {
    match read {
        Read::Settings => {
            let mut c = pin_derive::SETTINGS_COLLECTIONS.to_vec();
            c.push(pin_derive::RESTORED_COLLECTION);
            c
        }
        Read::Pending => vec![pin_derive::PENDING_COLLECTION],
        Read::Moderation => crate::moderation::COLLECTIONS.to_vec(),
        Read::Roster { .. } => vec![pin_derive::MEMBERS_COLLECTION],
        Read::Memberships => vec![pin_derive::MEMBERSHIP_COLLECTION],
        Read::MyRequest { .. } => vec![
            pin_derive::JOIN_REQUEST_COLLECTION,
            pin_derive::JOIN_DENIED_COLLECTION,
        ],
        Read::Requests => {
            let mut c = REQUESTS_COLLECTIONS.to_vec();
            c.extend(pin_derive::SETTINGS_COLLECTIONS);
            c
        }
        Read::Pins => vec![pin_derive::PINNED_COLLECTION],
        // Nothing in the doc: the account is Sia's.
        Read::Account | Read::Slabs => vec![],
        // Held in memory; the mark is what moves in the doc when core is back.
        Read::Restore => vec![pin_derive::RESTORED_COLLECTION],
        // What it answers from: an owned channel's record, and the pull loop's cache.
        Read::Channel { .. } => vec![
            crate::own_manifest::OWN_MANIFEST_COLLECTION,
            crate::SUB_COLLECTION,
        ],
        // Asked for, never followed: a visit writes what it read, so re-reading on its own
        // writes would read again forever.
        Read::Person { .. } | Read::ChannelByKey { .. } => vec![],
    }
}

/// The `restore` read: what the running restore reports for this identity's doc.
fn restore_view(ctx: &GestureContext) -> Result<serde_json::Value, ApiError> {
    serde_json::to_value(crate::restore::status(&ctx.author_id).view())
        .map_err(|e| ApiError::new(ErrorKind::Failed, e.to_string()))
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
        let call: Call = serde_json::from_str(r#"{"id":"c1","command":{"verb":"mark-restored"}}"#)
            .expect("parse");
        assert_eq!(call.command, Command::MarkRestored {});
        assert!(
            serde_json::from_str::<Call>(r#"{"id":"c1","command":{"verb":"no-such"}}"#).is_err()
        );
        assert!(
            serde_json::from_str::<Call>(
                r#"{"id":"c1","command":{"verb":"mark-restored","at":"x"}}"#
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

        let done = json(&call(&c, r#"{"id":"c1","command":{"verb":"mark-restored"}}"#, NOW).await);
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

        let bad = json(&call(&c, r#"{"id":"c9","command":{"verb":"no-such"}}"#, NOW).await);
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
    async fn a_reset_without_a_sia_session_fails_before_the_restore_and_writes_nothing() {
        // Not gated on the restore: an account whose snapshot will not read is reset from
        // the screen that says so, before anything was restored.
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let answer = json(
            &call(
                &ctx(&me),
                r#"{"id":"r1","command":{"verb":"reset-account"}}"#,
                NOW,
            )
            .await,
        );
        assert_eq!(answer["id"], "r1");
        assert_eq!(answer["error"]["kind"], "failed");
        assert_eq!(answer["error"]["message"], "no Sia session here");
    }

    #[tokio::test]
    async fn the_account_is_read_from_sia_and_from_nothing_in_the_doc() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let answer = json(&read(&ctx(&me), r#"{"read":"account"}"#).await);
        assert_eq!(answer["error"]["message"], "no Sia session here");
        assert!(read_collections(&Read::Account).is_empty());
    }

    #[tokio::test]
    async fn a_plan_over_handed_records_writes_what_the_curator_writes() {
        // The fake's route and the Curator's must be one rule: the record the doc ends up
        // holding is the record the plan says to write.
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let request = r#"{"id":"c1","command":{"verb":"mark-restored"}}"#;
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

        let planned = json(&plan_over(
            &me.app_key,
            request,
            Vec::new(),
            false,
            Local::default(),
            NOW,
        ));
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

    /// A restored identity, its context, and a way to send it commands and read it back.
    struct Session {
        _world: std::sync::Arc<World>,
        me: Identity,
        ctx: GestureContext,
    }

    impl Session {
        async fn new() -> Self {
            let world = World::new();
            let me = Identity::new(&world, 1).await;
            let ctx = ctx(&me);
            let s = Session {
                _world: world,
                me,
                ctx,
            };
            assert!(s.send(r#"{"verb":"mark-restored"}"#).await["ok"].is_null());
            s
        }

        async fn send(&self, command: &str) -> serde_json::Value {
            self.send_at(command, NOW).await
        }

        async fn send_at(&self, command: &str, now: &str) -> serde_json::Value {
            json(
                &call(
                    &self.ctx,
                    &format!(r#"{{"id":"t","command":{command}}}"#),
                    now,
                )
                .await,
            )
        }

        async fn settings(&self) -> serde_json::Value {
            json(&read(&self.ctx, r#"{"read":"settings"}"#).await)["ok"].clone()
        }

        /// Make the channel under this key one of this identity's own, as a create does once
        /// its manifest is committed.
        async fn record_own(&self, key: &str, name: &str, visibility: &str) -> String {
            let k = pin_crypto::channel_key_from_base64(key).unwrap();
            let (channel_id, writes) =
                own_channel_writes(&self.me.app_key, &k, name, visibility, true, NOW).unwrap();
            for write in writes {
                let Write::Put {
                    collection,
                    rkey,
                    value,
                } = write
                else {
                    panic!("only puts");
                };
                crate::write_record(
                    &self.me.doc,
                    self.me.author_id,
                    &collection,
                    &rkey,
                    value.into_bytes(),
                )
                .await
                .unwrap();
            }
            channel_id
        }

        /// The content hash a record is held under, to tell a rewrite from no write.
        async fn held(&self, collection: &str, rkey: &str) -> Option<String> {
            crate::record_content_hash(&self.me.doc, self.me.author_id, collection, rkey).await
        }
    }

    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    const KEY2: &str = "ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8=";
    const LATER: &str = "2026-11-18T00:00:00.000Z";

    fn channel_of(key: &str) -> String {
        pin_crypto::channel_id(&pin_crypto::channel_key_from_base64(key).unwrap())
    }

    /// The like held on a post of `channel`, as the doc holds it.
    async fn held_like(
        s: &Session,
        target: &crate::gesture::Endorsed,
    ) -> Option<serde_json::Value> {
        crate::read_record(
            &s.me.doc,
            &s.me.blobs,
            s.me.author_id,
            pin_derive::ENDORSE_COLLECTION,
            &crate::gesture::endorse_rkey(pin_engagement::KIND_LIKE, target),
        )
        .await
        .unwrap()
        .map(|raw| serde_json::from_slice(&raw).unwrap())
    }

    fn post_of(channel: &str) -> crate::gesture::Endorsed {
        crate::gesture::Endorsed::Post {
            channel_id: channel.into(),
            published_at: NOW.into(),
            attachment: None,
        }
    }

    #[tokio::test]
    async fn a_like_is_signed_with_its_public_channels_author_and_asks_the_loops() {
        let s = Session::new().await;
        let channel = s.record_own(KEY, "Mine", "public").await;
        s.ctx.asks.taken();

        let answer = s
            .send(&format!(
                r#"{{"verb":"like","on":{{"channelID":"{channel}","publishedAt":"{NOW}"}},"version":"v1"}}"#
            ))
            .await;
        assert_eq!(answer["ok"], true, "{answer}");
        let (identity, deliver, engagement) = s.ctx.asks.taken();
        assert!(identity && deliver && engagement);

        let held = held_like(&s, &post_of(&channel)).await.expect("written");
        let record: pin_engagement::Endorsement = serde_json::from_value(held).unwrap();
        record.verify().expect("signed by this identity");
        assert_eq!(record.kind, "like");
        assert_eq!(record.version, "v1");
        assert_eq!(
            record
                .reference
                .expect("a public post names its author")
                .did_dht,
            crate::own_did(&s.me.app_key),
        );
    }

    #[tokio::test]
    async fn a_like_saying_what_is_held_writes_nothing_and_a_new_version_keeps_its_moment() {
        let s = Session::new().await;
        let channel = s.record_own(KEY, "Mine", "public").await;
        let like = |version: &str| {
            format!(
                r#"{{"verb":"like","on":{{"channelID":"{channel}","publishedAt":"{NOW}"}},"version":"{version}"}}"#
            )
        };
        s.send(&like("v1")).await;
        let rkey = crate::gesture::endorse_rkey(pin_engagement::KIND_LIKE, &post_of(&channel));
        let first = s.held(pin_derive::ENDORSE_COLLECTION, &rkey).await;

        let again = s.send_at(&like("v1"), LATER).await;
        assert_eq!(again["ok"], false);
        assert_eq!(s.held(pin_derive::ENDORSE_COLLECTION, &rkey).await, first);

        assert_eq!(s.send_at(&like("v2"), LATER).await["ok"], true);
        let held = held_like(&s, &post_of(&channel)).await.unwrap();
        assert_eq!(held["version"], "v2");
        assert_eq!(
            held["createdAt"], NOW,
            "a rewrite keeps when it was first made"
        );
    }

    #[tokio::test]
    async fn a_like_names_no_author_on_a_secret_post_or_a_comment() {
        let s = Session::new().await;
        let channel = s.record_own(KEY, "Mine", "secret").await;
        s.send(&format!(
            r#"{{"verb":"like","on":{{"channelID":"{channel}","publishedAt":"{NOW}"}},"version":"v1"}}"#
        ))
        .await;
        let secret = held_like(&s, &post_of(&channel)).await.unwrap();
        assert!(secret.get("ref").is_none(), "{secret}");

        let public = s.record_own(KEY2, "Open", "public").await;
        let answer = s
            .send(&format!(
                r#"{{"verb":"like","on":{{"channelID":"{public}","publishedAt":"{NOW}","comment":{{"actor":"did:dht:dave","createdAt":"{NOW}"}}}},"version":"sig"}}"#
            ))
            .await;
        assert_eq!(answer["ok"], true, "{answer}");
        let comment = held_like(
            &s,
            &crate::gesture::Endorsed::Comment {
                actor: "did:dht:dave".into(),
                created_at: NOW.into(),
            },
        )
        .await
        .unwrap();
        assert!(comment.get("ref").is_none(), "{comment}");
    }

    #[tokio::test]
    async fn an_unlike_deletes_the_like_and_asks_the_loops() {
        let s = Session::new().await;
        let channel = s.record_own(KEY, "Mine", "public").await;
        let on = format!(r#"{{"channelID":"{channel}","publishedAt":"{NOW}"}}"#);
        s.send(&format!(r#"{{"verb":"like","on":{on},"version":"v1"}}"#))
            .await;
        s.ctx.asks.taken();

        let answer = s.send(&format!(r#"{{"verb":"unlike","on":{on}}}"#)).await;
        assert!(answer["ok"].is_null() && answer.get("error").is_none());
        assert!(held_like(&s, &post_of(&channel)).await.is_none());
        let (identity, deliver, engagement) = s.ctx.asks.taken();
        assert!(identity && deliver && engagement);
    }

    const DAVE: &str = "did:dht:davedavedavedavedavedavedavedavedavedavedavedave";

    #[tokio::test]
    async fn mutes_reach_their_lists_keep_their_moment_and_read_back_by_either_route() {
        let s = Session::new().await;
        let channel = channel_of(KEY);
        assert!(s
            .send(&format!(r#"{{"verb":"mute-person","did":"{DAVE}"}}"#))
            .await["error"]
            .is_null());
        assert!(s
            .send(&format!(
                r#"{{"verb":"mute-channel","channelID":"{channel}"}}"#
            ))
            .await["error"]
            .is_null());
        let first = s.held(pin_derive::MUTE_PERSON_COLLECTION, DAVE).await;
        s.send_at(
            &format!(r#"{{"verb":"mute-person","did":"{DAVE}"}}"#),
            LATER,
        )
        .await;
        assert_eq!(
            s.held(pin_derive::MUTE_PERSON_COLLECTION, DAVE).await,
            first,
            "muting again keeps when it was first made"
        );

        let held = json(&read(&s.ctx, r#"{"read":"moderation"}"#).await);
        assert_eq!(held["ok"]["mutedPeople"], serde_json::json!([DAVE]));
        assert_eq!(held["ok"]["mutedChannels"], serde_json::json!([channel]));

        // The same answer over the records handed in, as the integration tier reads it.
        let mut entries = Vec::new();
        for collection in crate::moderation::COLLECTIONS {
            for rkey in crate::list_rkeys(&s.me.doc, s.me.author_id, collection)
                .await
                .unwrap()
            {
                let value =
                    crate::read_record(&s.me.doc, &s.me.blobs, s.me.author_id, collection, &rkey)
                        .await
                        .unwrap()
                        .unwrap();
                entries.push(crate::settings::Entry {
                    collection: collection.into(),
                    rkey,
                    value: String::from_utf8(value).unwrap(),
                });
            }
        }
        let over = json(&read_over(
            &s.me.app_key,
            r#"{"read":"moderation"}"#,
            entries,
            true,
        ));
        assert_eq!(over["ok"], held["ok"]);

        s.send(&format!(r#"{{"verb":"unmute-person","did":"{DAVE}"}}"#))
            .await;
        s.send(&format!(
            r#"{{"verb":"unmute-channel","channelID":"{channel}"}}"#
        ))
        .await;
        let after = json(&read(&s.ctx, r#"{"read":"moderation"}"#).await);
        assert_eq!(after["ok"]["mutedPeople"], serde_json::json!([]));
        assert_eq!(after["ok"]["mutedChannels"], serde_json::json!([]));
        assert_eq!(
            read_collections(&Read::Moderation),
            crate::moderation::COLLECTIONS.to_vec()
        );
    }

    #[tokio::test]
    async fn a_mute_of_something_that_is_not_an_id_is_refused() {
        let s = Session::new().await;
        for command in [
            r#"{"verb":"mute-person","did":"dave"}"#,
            r#"{"verb":"mute-person","did":"did:dht:a/b"}"#,
            r#"{"verb":"mute-channel","channelID":"a:b"}"#,
            r#"{"verb":"unmute-channel","channelID":""}"#,
        ] {
            assert_eq!(
                s.send(command).await["error"]["kind"],
                "invalid",
                "{command}"
            );
        }
    }

    /// Hold a directory for `did` as the crawl would, publishing `enc` (or no key).
    async fn hold_directory(s: &Session, did: &str, enc: Option<&str>) {
        let record = match enc {
            Some(enc) => serde_json::json!({ "encKey": enc }),
            None => serde_json::json!({}),
        };
        crate::write_record(
            &s.me.doc,
            s.me.author_id,
            pin_derive::DIRECTORY_COLLECTION,
            did,
            serde_json::to_vec(&record).unwrap(),
        )
        .await
        .unwrap();
    }

    fn enc_key_of(seed: u8) -> String {
        pin_crypto::b64_encode(&pin_crypto::enc_public(&[seed; 32]))
    }

    async fn read_json(s: &Session, request: &str) -> serde_json::Value {
        json(&read(&s.ctx, request).await)
    }

    #[tokio::test]
    async fn an_invite_seats_somebody_by_the_key_their_directory_publishes_and_a_removal_takes_them_out(
    ) {
        let s = Session::new().await;
        let channel = s.record_own(KEY, "Ours", "private").await;
        hold_directory(&s, DAVE, Some(&enc_key_of(7))).await;
        s.ctx.asks.taken();

        let seat = s
            .send(&format!(
                r#"{{"verb":"invite","channelID":"{channel}","did":"{DAVE}"}}"#
            ))
            .await;
        assert_eq!(seat["ok"]["did"], DAVE, "{seat}");
        assert_eq!(seat["ok"]["encKey"], enc_key_of(7));
        let (identity, deliver, _) = s.ctx.asks.taken();
        assert!(
            identity && deliver,
            "the invitation is delivered and published"
        );

        // Inviting again answers the seating they have.
        let again = s
            .send(&format!(
                r#"{{"verb":"invite","channelID":"{channel}","did":"{DAVE}"}}"#
            ))
            .await;
        assert_eq!(again["ok"]["id"], seat["ok"]["id"]);
        // A seating in another of this identity's channels is not this one's.
        let other = s.record_own(KEY2, "Other", "secret").await;
        s.send(&format!(
            r#"{{"verb":"invite","channelID":"{other}","did":"{DAVE}"}}"#
        ))
        .await;

        let roster = read_json(
            &s,
            &format!(r#"{{"read":"roster","channelID":"{channel}"}}"#),
        )
        .await;
        assert_eq!(roster["ok"].as_array().unwrap().len(), 1);
        assert_eq!(roster["ok"][0]["did"], DAVE);
        assert!(roster["ok"][0].get("removedAt").is_none());

        let removed = s
            .send(&format!(
                r#"{{"verb":"remove-member","channelID":"{channel}","did":"{DAVE}"}}"#
            ))
            .await;
        assert_eq!(removed["ok"], 1, "{removed}");
        let roster = read_json(
            &s,
            &format!(r#"{{"read":"roster","channelID":"{channel}"}}"#),
        )
        .await;
        assert!(roster["ok"][0]["removedAt"].is_string(), "{roster}");
        assert_eq!(
            read_collections(&Read::Roster {
                channel_id: channel.clone()
            }),
            vec![pin_derive::MEMBERS_COLLECTION]
        );
    }

    #[tokio::test]
    async fn an_invite_is_refused_without_a_key_on_a_public_channel_or_a_channel_not_owned() {
        let s = Session::new().await;
        let private = s.record_own(KEY, "Ours", "private").await;
        let public = s.record_own(KEY2, "Open", "public").await;
        let invite = |channel: &str| {
            format!(r#"{{"verb":"invite","channelID":"{channel}","did":"{DAVE}"}}"#)
        };

        let unknown = s.send(&invite(&private)).await;
        assert_eq!(unknown["error"]["kind"], "not-found", "{unknown}");
        assert!(unknown["error"]["message"]
            .as_str()
            .unwrap()
            .contains("no encryption key"));
        hold_directory(&s, DAVE, None).await;
        let keyless = s.send(&invite(&private)).await;
        assert_eq!(keyless["error"]["kind"], "not-found");

        hold_directory(&s, DAVE, Some(&enc_key_of(7))).await;
        assert_eq!(s.send(&invite(&public)).await["error"]["kind"], "invalid");
        assert_eq!(
            s.send(&invite("notachannel0000")).await["error"]["kind"],
            "not-found"
        );
        let remove = s
            .send(&format!(
                r#"{{"verb":"remove-member","channelID":"{public}","did":"{DAVE}"}}"#
            ))
            .await;
        assert_eq!(remove["error"]["kind"], "invalid");
        // Nothing was seated by any of it.
        let roster = read_json(
            &s,
            &format!(r#"{{"read":"roster","channelID":"{private}"}}"#),
        )
        .await;
        assert_eq!(roster["ok"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn memberships_and_a_roster_read_back_by_either_route() {
        let s = Session::new().await;
        let channel = s.record_own(KEY, "Ours", "secret").await;
        hold_directory(&s, DAVE, Some(&enc_key_of(7))).await;
        s.send(&format!(
            r#"{{"verb":"invite","channelID":"{channel}","did":"{DAVE}"}}"#
        ))
        .await;
        let membership = crate::membership::Membership {
            channel_key: KEY2.into(),
            author: DAVE.into(),
            author_enc_key: enc_key_of(7),
            leaf: 3,
            seat_id: "seat".into(),
        };
        crate::write_record(
            &s.me.doc,
            s.me.author_id,
            pin_derive::MEMBERSHIP_COLLECTION,
            "theirchannel0001",
            serde_json::to_vec(&membership).unwrap(),
        )
        .await
        .unwrap();

        let memberships = read_json(&s, r#"{"read":"memberships"}"#).await;
        assert_eq!(
            memberships["ok"],
            serde_json::json!([{
                "channelID": "theirchannel0001",
                "membership": {
                    "channelKey": KEY2,
                    "author": DAVE,
                    "authorEncKey": enc_key_of(7),
                    "leaf": 3,
                    "seatId": "seat",
                },
            }])
        );
        let roster_request = format!(r#"{{"read":"roster","channelID":"{channel}"}}"#);
        let roster = read_json(&s, &roster_request).await;

        let mut entries = Vec::new();
        for collection in [
            pin_derive::MEMBERS_COLLECTION,
            pin_derive::MEMBERSHIP_COLLECTION,
        ] {
            entries.extend(held_records(&s.ctx, collection).await.unwrap());
        }
        for (request, answer) in [
            (r#"{"read":"memberships"}"#.to_string(), &memberships),
            (roster_request, &roster),
        ] {
            let over = json(&read_over(&s.me.app_key, &request, entries.clone(), true));
            assert_eq!(over["ok"], answer["ok"], "{request}");
        }
    }

    /// A request to read `channel_key`'s channel from the identity under `asker_key`, put in
    /// this identity's inbox as a knock leaves it.
    async fn knocked_request(
        s: &Session,
        channel_key: &str,
        asker_key: [u8; 32],
        at: &str,
    ) -> String {
        knocked(s, channel_key, asker_key, at, false).await
    }

    async fn knocked(
        s: &Session,
        channel_key: &str,
        asker_key: [u8; 32],
        at: &str,
        withdrawn: bool,
    ) -> String {
        let k = pin_crypto::channel_key_from_base64(channel_key).unwrap();
        let me = crate::own_did(&s.me.app_key);
        let request =
            pin_channel::request::sign_request(&asker_key, &k, &me, withdrawn, at).unwrap();
        crate::write_record(
            &s.me.doc,
            s.me.author_id,
            pin_derive::JOIN_INBOX_COLLECTION,
            &pin_derive::join_inbox_rkey(&request.channel_id, &request.actor),
            serde_json::to_vec(&request).unwrap(),
        )
        .await
        .unwrap();
        request.actor
    }

    #[tokio::test]
    async fn a_request_is_signed_with_a_held_key_read_back_and_withdrawn() {
        let s = Session::new().await;
        let channel = channel_of(KEY);
        let ask = |verb: &str| {
            format!(r#"{{"verb":"{verb}","channelID":"{channel}","author":"{DAVE}"}}"#)
        };
        let unheld = s.send(&ask("request-access")).await;
        assert_eq!(unheld["error"]["kind"], "not-found", "{unheld}");

        // Watched: the key comes from the watch.
        s.send(&format!(
            r#"{{"verb":"watch","channelKey":"{KEY}","author":"{DAVE}"}}"#
        ))
        .await;
        let asked = s.send(&ask("request-access")).await;
        assert_eq!(asked["ok"]["channelID"], channel, "{asked}");
        assert_eq!(asked["ok"]["author"], DAVE);
        assert!(asked["ok"].get("withdrawn").is_none());

        let mine = read_json(
            &s,
            &format!(r#"{{"read":"my-request","channelID":"{channel}"}}"#),
        )
        .await;
        assert_eq!(mine["ok"]["request"]["sig"], asked["ok"]["sig"]);
        assert_eq!(mine["ok"]["denied"], serde_json::Value::Null);

        let back = s.send_at(&ask("withdraw-request"), LATER).await;
        assert_eq!(back["ok"]["withdrawn"], true, "{back}");
        let mine = read_json(
            &s,
            &format!(r#"{{"read":"my-request","channelID":"{channel}"}}"#),
        )
        .await;
        assert_eq!(mine["ok"]["request"]["withdrawn"], true);
    }

    #[tokio::test]
    async fn requests_wait_until_answered_with_the_graph_first_and_ask_again_after_a_denial() {
        let s = Session::new().await;
        let channel = s.record_own(KEY, "Ours", "private").await;
        let stranger = knocked_request(&s, KEY, [2; 32], NOW).await;
        let friend = knocked_request(&s, KEY, [3; 32], LATER).await;
        // Asked and took it back: not waiting.
        knocked(&s, KEY, [4; 32], NOW, true).await;
        // Asked, and invited by hand while the request stood: a member, so not waiting.
        let seated = knocked_request(&s, KEY, [5; 32], NOW).await;
        hold_directory(&s, &seated, Some(&enc_key_of(5))).await;
        let invited = s
            .send(&format!(
                r#"{{"verb":"invite","channelID":"{channel}","did":"{seated}"}}"#
            ))
            .await;
        assert!(invited.get("error").is_none(), "{invited}");
        s.send(&format!(r#"{{"verb":"follow-person","did":"{friend}"}}"#))
            .await;

        let waiting = |v: &serde_json::Value| -> Vec<String> {
            v["ok"][&channel]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["actor"].as_str().unwrap().to_string())
                .collect()
        };
        let requests = read_json(&s, r#"{"read":"requests"}"#).await;
        assert_eq!(
            waiting(&requests),
            vec![friend.clone(), stranger.clone()],
            "somebody followed first, though they asked later"
        );

        let approved = s
            .send(&format!(
                r#"{{"verb":"approve-request","channelID":"{channel}","did":"{friend}"}}"#
            ))
            .await;
        assert_eq!(approved["ok"]["did"], friend, "{approved}");
        let denied = s
            .send(&format!(
                r#"{{"verb":"deny-request","channelID":"{channel}","did":"{stranger}"}}"#
            ))
            .await;
        assert!(denied.get("error").is_none(), "{denied}");
        assert!(waiting(&read_json(&s, r#"{"read":"requests"}"#).await).is_empty());

        // Asking again after a denial is a new question.
        knocked_request(&s, KEY, [2; 32], "2026-11-19T00:00:00.000Z").await;
        let again = read_json(&s, r#"{"read":"requests"}"#).await;
        assert_eq!(waiting(&again), vec![stranger.clone()]);

        // The same answer over the records handed in.
        let mut entries = Vec::new();
        for collection in REQUESTS_COLLECTIONS
            .into_iter()
            .chain(pin_derive::SETTINGS_COLLECTIONS)
        {
            entries.extend(held_records(&s.ctx, collection).await.unwrap());
        }
        let over = json(&read_over(
            &s.me.app_key,
            r#"{"read":"requests"}"#,
            entries,
            true,
        ));
        assert_eq!(over["ok"], again["ok"]);
    }

    #[tokio::test]
    async fn a_settings_command_is_refused_until_the_doc_is_restored() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let c = ctx(&me);
        let answer = json(
            &call(
                &c,
                r#"{"id":"t","command":{"verb":"follow-person","did":"did:dht:x"}}"#,
                NOW,
            )
            .await,
        );
        assert_eq!(answer["error"]["kind"], "not-loaded");
        assert_eq!(
            crate::list_rkeys(&me.doc, me.author_id, pin_derive::FOLLOW_PERSON_COLLECTION)
                .await
                .unwrap(),
            Vec::<String>::new(),
            "nothing written over settings not yet put back"
        );
    }

    #[tokio::test]
    async fn a_watch_is_made_once_by_its_key_and_asks_the_pull_loop() {
        let s = Session::new().await;
        let _ = s.ctx.asks.taken();
        let _ = s.ctx.asks.climb_taken();
        let ch = channel_of(KEY);

        let answer = s
            .send(&format!(
                r#"{{"verb":"watch","author":"did:dht:a","channelKey":"{KEY}"}}"#
            ))
            .await;
        assert_eq!(answer["ok"]["channelID"], ch.as_str());
        assert!(s.ctx.asks.climb_taken(), "the pull loop reads it now");
        let watches = &s.settings().await["watches"];
        assert_eq!(watches[0]["channelID"], ch.as_str());
        assert_eq!(watches[0]["author"], "did:dht:a");
        assert_eq!(watches[0]["at"], NOW);

        // A resend is the same act: nothing written, the first moment kept.
        let before = s.held(pin_derive::WATCH_COLLECTION, &ch).await;
        let again = s
            .send_at(
                &format!(r#"{{"verb":"watch","author":"did:dht:a","channelKey":"{KEY}"}}"#),
                LATER,
            )
            .await;
        assert_eq!(again["ok"]["channelID"], ch.as_str());
        assert_eq!(s.held(pin_derive::WATCH_COLLECTION, &ch).await, before);
        assert!(!s.ctx.asks.climb_taken(), "nothing changed, nothing asked");

        let bad = s
            .send(r#"{"verb":"watch","author":"did:dht:a","channelKey":"nope"}"#)
            .await;
        assert_eq!(bad["error"]["kind"], "invalid");
    }

    #[tokio::test]
    async fn unfollowing_a_channel_leaves_a_watch_of_it_standing() {
        let s = Session::new().await;
        let ch = channel_of(KEY);
        s.send(&format!(
            r#"{{"verb":"watch","author":"did:dht:a","channelKey":"{KEY}"}}"#
        ))
        .await;
        s.send(&format!(
            r#"{{"verb":"follow-channel","author":"did:dht:a","channelID":"{ch}"}}"#
        ))
        .await;
        let both = s.settings().await;
        assert_eq!(both["followedChannels"][0]["channelID"], ch.as_str());
        assert_eq!(both["followedChannels"][0]["author"], "did:dht:a");

        let _ = s.ctx.asks.taken();
        s.send(&format!(
            r#"{{"verb":"unfollow-channel","channelID":"{ch}"}}"#
        ))
        .await;
        let after = s.settings().await;
        assert_eq!(after["followedChannels"], serde_json::json!([]));
        assert_eq!(
            after["watches"][0]["channelID"],
            ch.as_str(),
            "the watch stands"
        );
        let (directory, _, _) = s.ctx.asks.taken();
        assert!(directory, "the directory no longer names the follow");

        // And the other way about.
        s.send(&format!(
            r#"{{"verb":"follow-channel","author":"did:dht:a","channelID":"{ch}"}}"#
        ))
        .await;
        s.send(&format!(r#"{{"verb":"unwatch","channelID":"{ch}"}}"#))
            .await;
        let last = s.settings().await;
        assert_eq!(last["watches"], serde_json::json!([]));
        assert_eq!(last["followedChannels"][0]["channelID"], ch.as_str());
    }

    #[tokio::test]
    async fn following_a_person_asks_the_directory_and_says_so_once() {
        let s = Session::new().await;
        let _ = s.ctx.asks.taken();
        s.send(r#"{"verb":"follow-person","did":"did:dht:p"}"#)
            .await;
        assert_eq!(s.settings().await["followedPeople"][0]["did"], "did:dht:p");
        let (directory, _, engage) = s.ctx.asks.taken();
        assert!(directory && engage);

        let before = s
            .held(pin_derive::FOLLOW_PERSON_COLLECTION, "did:dht:p")
            .await;
        s.send_at(r#"{"verb":"follow-person","did":"did:dht:p"}"#, LATER)
            .await;
        assert_eq!(
            s.held(pin_derive::FOLLOW_PERSON_COLLECTION, "did:dht:p")
                .await,
            before
        );

        s.send(r#"{"verb":"unfollow-person","did":"did:dht:p"}"#)
            .await;
        assert_eq!(s.settings().await["followedPeople"], serde_json::json!([]));
        // Unfollowing somebody not followed is nothing to do, and not an error.
        assert!(s
            .send(r#"{"verb":"unfollow-person","did":"did:dht:p"}"#)
            .await["ok"]
            .is_null());
    }

    #[tokio::test]
    async fn a_profile_edit_keeps_what_it_leaves_out_and_clears_what_it_empties() {
        let s = Session::new().await;
        s.send(r#"{"verb":"edit-profile","username":" @john w ","displayName":"John","bio":"hi"}"#)
            .await;
        let p = &s.settings().await["profile"];
        assert_eq!(p["username"], "johnw", "normalized by the server");
        assert_eq!(p["displayName"], "John");
        assert_eq!(p["updatedAt"], NOW);

        s.send_at(r#"{"verb":"edit-profile","bio":""}"#, LATER)
            .await;
        let p = &s.settings().await["profile"];
        assert_eq!(p["username"], "johnw");
        assert_eq!(p["displayName"], "John");
        assert!(p.get("bio").is_none(), "emptied, so cleared");
        assert_eq!(p["updatedAt"], LATER);

        // The same text again moves nothing, not even the stamp.
        s.send_at(
            r#"{"verb":"edit-profile","displayName":"John"}"#,
            "2026-12-01T00:00:00.000Z",
        )
        .await;
        assert_eq!(s.settings().await["profile"]["updatedAt"], LATER);
    }

    #[tokio::test]
    async fn theme_and_dismissals_write_once() {
        let s = Session::new().await;
        s.send(r#"{"verb":"set-theme","theme":"corners"}"#).await;
        assert_eq!(s.settings().await["preferences"]["theme"], "corners");
        let before = s
            .held(pin_derive::PREFERENCES_COLLECTION, pin_derive::SELF_RKEY)
            .await;
        s.send(r#"{"verb":"set-theme","theme":"corners"}"#).await;
        assert_eq!(
            s.held(pin_derive::PREFERENCES_COLLECTION, pin_derive::SELF_RKEY)
                .await,
            before
        );

        s.send(r#"{"verb":"dismiss-invitation","channelID":"cccccccccccccccc","seatID":"seat-1"}"#)
            .await;
        let before = s
            .held(
                pin_derive::DISMISSED_INVITATION_COLLECTION,
                "cccccccccccccccc",
            )
            .await;
        s.send_at(
            r#"{"verb":"dismiss-invitation","channelID":"cccccccccccccccc","seatID":"seat-1"}"#,
            LATER,
        )
        .await;
        assert_eq!(
            s.held(
                pin_derive::DISMISSED_INVITATION_COLLECTION,
                "cccccccccccccccc"
            )
            .await,
            before
        );
        assert_eq!(
            s.settings().await["dismissedInvitations"],
            serde_json::json!([{"channelID": "cccccccccccccccc", "seatID": "seat-1", "at": NOW}])
        );

        // Removed and invited back is a new seating: dismissing it replaces the record.
        s.send_at(
            r#"{"verb":"dismiss-invitation","channelID":"cccccccccccccccc","seatID":"seat-2"}"#,
            LATER,
        )
        .await;
        assert_eq!(
            s.settings().await["dismissedInvitations"],
            serde_json::json!([{"channelID": "cccccccccccccccc", "seatID": "seat-2", "at": LATER}])
        );
    }

    #[tokio::test]
    async fn show_on_profile_changes_only_a_channel_this_identity_owns() {
        let s = Session::new().await;
        let refused = s
            .send(r#"{"verb":"set-show-on-profile","channelID":"oooooooooooooooo","on":false}"#)
            .await;
        assert_eq!(refused["error"]["kind"], "not-found");

        let own = crate::settings::OwnChannelRecord {
            channel_key: KEY.into(),
            name: "Mine".into(),
            created_at: NOW.into(),
            visibility: "public".into(),
            show_on_profile: true,
        };
        let Write::Put { value, .. } = put_sealed(
            &s.me.app_key,
            pin_derive::OWN_CHANNEL_COLLECTION,
            "oooooooooooooooo",
            &own,
        )
        .unwrap() else {
            unreachable!()
        };
        crate::write_record(
            &s.me.doc,
            s.me.author_id,
            pin_derive::OWN_CHANNEL_COLLECTION,
            "oooooooooooooooo",
            value.into_bytes(),
        )
        .await
        .unwrap();

        s.send(r#"{"verb":"set-show-on-profile","channelID":"oooooooooooooooo","on":false}"#)
            .await;
        let c = &s.settings().await["ownChannels"][0];
        assert_eq!(c["showOnProfile"], false);
        assert_eq!(c["name"], "Mine", "the rest of the record kept");
    }

    #[tokio::test]
    async fn a_recorded_own_channel_is_owned_watched_and_followed_and_forgotten_whole() {
        let s = Session::new().await;
        let ch = channel_of(KEY);
        let me = crate::own_did(&s.me.app_key);
        assert_eq!(s.record_own(KEY, "Mine", "public").await, ch);
        let got = s.settings().await;
        assert_eq!(got["ownChannels"][0]["name"], "Mine");
        assert_eq!(got["ownChannels"][0]["createdAt"], NOW);
        assert_eq!(got["watches"][0]["author"], me.as_str());
        assert_eq!(got["followedChannels"][0]["author"], me.as_str());

        // Deleting takes all three at once; the rest is the pending loop's.
        let deleting = s
            .send(&format!(
                r#"{{"verb":"delete-channel","channelID":"{ch}"}}"#
            ))
            .await;
        assert_eq!(deleting["ok"], serde_json::Value::Null, "{deleting}");
        let gone = s.settings().await;
        assert_eq!(gone["ownChannels"], serde_json::json!([]));
        assert_eq!(gone["watches"], serde_json::json!([]));
        assert_eq!(gone["followedChannels"], serde_json::json!([]));
        let pending = crate::pending::list_pending(&s.ctx.doc, &s.ctx.blobs, s.ctx.author_id)
            .await
            .unwrap();
        let crate::pending::Work::DeleteChannel {
            channel_id,
            channel_key,
            removed,
        } = &pending[0].1.work
        else {
            panic!("a delete-channel record");
        };
        assert_eq!(channel_id, &ch);
        assert!(!channel_key.contains(KEY), "sealed, never the key itself");
        assert_eq!(removed, &None);
        let read = json(&read(&s.ctx, r#"{"read":"pending"}"#).await);
        assert!(read["ok"][0].get("channelKey").is_none(), "{read}");
        assert_eq!(read["ok"][0]["verb"], "delete-channel");

        let again = s
            .send(&format!(
                r#"{{"verb":"delete-channel","channelID":"{ch}"}}"#
            ))
            .await;
        assert_eq!(again["error"]["kind"], "not-found");
        let cancel = s.send(r#"{"verb":"cancel","commandID":"t"}"#).await;
        assert_eq!(cancel["error"]["kind"], "invalid");
    }

    #[tokio::test]
    async fn a_secret_own_channel_is_not_followed() {
        // A follow names a channel through the directory, which never lists a secret one.
        let s = Session::new().await;
        s.record_own(KEY, "Hidden", "secret").await;
        let got = s.settings().await;
        assert_eq!(got["ownChannels"].as_array().unwrap().len(), 1);
        assert_eq!(got["watches"].as_array().unwrap().len(), 1);
        assert_eq!(got["followedChannels"], serde_json::json!([]));

        let k = pin_crypto::channel_key_from_base64(KEY).unwrap();
        let bad = own_channel_writes(&s.me.app_key, &k, "x", "open", true, NOW).unwrap_err();
        assert_eq!(bad.kind, ErrorKind::Invalid);
    }

    #[tokio::test]
    async fn a_plan_over_handed_records_agrees_with_the_curator() {
        // The fake's route: the records the Curator holds, handed over, planned the same.
        let s = Session::new().await;
        s.send(r#"{"verb":"follow-person","did":"did:dht:p"}"#)
            .await;
        let held = crate::settings::Entry {
            collection: pin_derive::FOLLOW_PERSON_COLLECTION.into(),
            rkey: "did:dht:p".into(),
            value: String::from_utf8(
                crate::read_record(
                    &s.me.doc,
                    &s.me.blobs,
                    s.me.author_id,
                    pin_derive::FOLLOW_PERSON_COLLECTION,
                    "did:dht:p",
                )
                .await
                .unwrap()
                .unwrap(),
            )
            .unwrap(),
        };
        let again = r#"{"id":"t","command":{"verb":"follow-person","did":"did:dht:p"}}"#;
        let planned = json(&plan_over(
            &s.me.app_key,
            again,
            vec![held.clone()],
            true,
            Local::default(),
            LATER,
        ));
        assert_eq!(planned["writes"], serde_json::json!([]), "already followed");

        let other = r#"{"id":"t","command":{"verb":"follow-person","did":"did:dht:q"}}"#;
        let planned = json(&plan_over(
            &s.me.app_key,
            other,
            vec![held],
            true,
            Local::default(),
            LATER,
        ));
        assert_eq!(
            planned["writes"][0]["collection"],
            pin_derive::FOLLOW_PERSON_COLLECTION
        );
        assert_eq!(planned["writes"][0]["rkey"], "did:dht:q");
        let opened: crate::settings::AtRecord = serde_json::from_slice(
            &pin_crypto::decrypt(
                &pin_derive::settings_key(&s.me.app_key),
                planned["writes"][0]["value"].as_str().unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(opened.at, LATER);
    }

    #[test]
    fn a_settings_read_depends_on_every_settings_collection_and_the_marker() {
        let got = read_collections(&Read::Settings);
        for c in pin_derive::SETTINGS_COLLECTIONS {
            assert!(got.contains(&c), "{c}");
        }
        assert!(got.contains(&pin_derive::RESTORED_COLLECTION));
    }

    fn their_post() -> crate::pins::PinTarget {
        crate::pins::PinTarget {
            channel_id: "theirchannel0001".into(),
            published_at: "2026-11-01T00:00:00.000Z".into(),
            comment: None,
            file: None,
        }
    }

    fn pending_of(work: crate::pending::Work) -> crate::pending::Pending {
        crate::pending::Pending {
            work,
            at: NOW.into(),
            last_error: None,
            cancelled: false,
        }
    }

    #[test]
    fn an_unpin_cancels_the_pins_of_the_same_thing_still_pending() {
        let pin = |target| {
            pending_of(crate::pending::Work::Pin {
                target,
                pinned_at: NOW.into(),
                pin: None,
                removed: None,
            })
        };
        let mut other = their_post();
        other.published_at = "2026-11-02T00:00:00.000Z".into();
        let pending = vec![
            ("same".to_string(), pin(their_post())),
            ("other".to_string(), pin(other)),
        ];
        let command = Command::Unpin {
            target: their_post(),
        };
        let local = Local {
            superseded: superseded(&command, &pending),
            ..Local::default()
        };
        assert_eq!(local.superseded, ["same"]);
        let planned = plan(&[1u8; 32], "u1", &command, None, &local, NOW).unwrap();
        assert_eq!(
            planned.writes[0],
            Write::Cancel {
                collection: pin_derive::PENDING_COLLECTION.into(),
                rkey: pin_derive::pending_rkey("same"),
            }
        );
        assert!(matches!(
            &planned.writes[1],
            Write::Create { rkey, .. } if rkey == &pin_derive::pending_rkey("u1")
        ));
        assert_eq!(planned.writes.len(), 2);
    }

    #[test]
    fn a_pin_is_accepted_and_refused_for_the_library() {
        let pin = Command::Pin {
            target: their_post(),
        };
        let planned = plan(&[1u8; 32], "p1", &pin, None, &Local::default(), NOW).unwrap();
        assert_eq!(planned.asks, [Ask::Pending]);
        let library = Command::Pin {
            target: crate::pins::PinTarget {
                channel_id: crate::pins::LIBRARY_CHANNEL_ID.into(),
                ..their_post()
            },
        };
        let refused = plan(&[1u8; 32], "p2", &library, None, &Local::default(), NOW).unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Invalid);
    }

    #[test]
    fn an_unpin_cannot_be_cancelled_and_a_pin_can() {
        let cancel = Command::Cancel {
            command_id: "x".into(),
        };
        let unpin = Local {
            pending: Some(pending_of(crate::pending::Work::Unpin {
                target: their_post(),
                removed: None,
            })),
            ..Local::default()
        };
        assert_eq!(
            plan(&[1u8; 32], "c1", &cancel, None, &unpin, NOW)
                .unwrap_err()
                .kind,
            ErrorKind::Invalid
        );
        let pin = Local {
            pending: Some(pending_of(crate::pending::Work::Pin {
                target: their_post(),
                pinned_at: NOW.into(),
                pin: None,
                removed: None,
            })),
            ..Local::default()
        };
        assert!(matches!(
            plan(&[1u8; 32], "c2", &cancel, None, &pin, NOW)
                .unwrap()
                .writes[..],
            [Write::Cancel { .. }]
        ));
    }

    #[tokio::test]
    async fn a_pin_held_reads_back_with_its_target_by_either_route() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let c = ctx(&me);
        let item = serde_json::json!({
            "id": "obj1",
            "itemURL": "sia://obj1",
            "type": "file",
            "title": "notes",
            "publishedAt": "2026-11-01T00:00:00.000Z",
            "mimeType": "text/plain",
            "byteSize": 5,
        });
        let pin: crate::pins::PinnedRecord = serde_json::from_value(serde_json::json!({
            "item": item,
            "channel": {
                "authorHandle": "",
                "channelID": crate::pins::LIBRARY_CHANNEL_ID,
                "name": crate::pins::LIBRARY_CHANNEL_NAME,
            },
            "objectID": "obj1",
            "pinnedAt": NOW,
        }))
        .unwrap();
        crate::pins::write_pin(&me.doc, me.author_id, &me.app_key, &pin)
            .await
            .unwrap();

        let pins = json(&read(&c, r#"{"read":"pins"}"#).await);
        let pin = &pins["ok"][0];
        assert_eq!(pin["objectID"], "obj1");
        assert_eq!(pin["channel"]["channelID"], crate::pins::LIBRARY_CHANNEL_ID);
        assert_eq!(pin["pinnedAt"], NOW);
        assert_eq!(
            pin["target"],
            serde_json::json!({
                "channelID": crate::pins::LIBRARY_CHANNEL_ID,
                "publishedAt": "2026-11-01T00:00:00.000Z",
            })
        );

        // The fake's route reads the same records the same way.
        let held = crate::list_rkeys(&me.doc, me.author_id, pin_derive::PINNED_COLLECTION)
            .await
            .unwrap();
        let mut entries = Vec::new();
        for rkey in held {
            let raw = crate::read_record(
                &me.doc,
                &me.blobs,
                me.author_id,
                pin_derive::PINNED_COLLECTION,
                &rkey,
            )
            .await
            .unwrap()
            .unwrap();
            entries.push(crate::settings::Entry {
                collection: pin_derive::PINNED_COLLECTION.into(),
                rkey,
                value: String::from_utf8(raw).unwrap(),
            });
        }
        let over = json(&read_over(&me.app_key, r#"{"read":"pins"}"#, entries, true));
        assert_eq!(over["ok"], pins["ok"]);
        assert_eq!(
            read_collections(&Read::Pins),
            [pin_derive::PINNED_COLLECTION]
        );
    }
}
