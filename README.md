# Pin

Decentralized personal feeds. Channels you own, subscriptions you pick, no platform between author and reader.

## What it does

A **channel** is a publishing handle — a person, a persona, a topic, a project. You own as many as you want, each **Public**, **Private** (listed, members read) or **Secret** (unlisted, invite-only). The thing you publish is a **post** — short plaintext (281 characters), optionally with attachments (images, audio, video, files, or HTML apps that run sandboxed inline) shown beneath the body. You **follow** a person or one of their channels, or **watch** one privately from a link someone sent you, and your home is a chronological mix of all of it. Posts take **likes**, **reposts**, **comments** and replies, and mentions; what happens to you and your things lands in **Activity**. When something's worth keeping, **pin it** — pinning mirrors the bytes into your own Sia storage so your copy survives even if the original publisher unpins. It's the verb the app is named after.

## Why it's cool

There is no Pin server, no Pin database, no company between authors and readers. Item bytes live on Sia, encrypted with per-object keys. A channel's current state is an encrypted manifest — also a Sia object — found through a signed pointer published to a public DHT (Mainline, via pkarr) under a key derived from the channel's secret `K`. `K` never leaves the URL fragment of the subscribe link: holding it lets you *find* the channel (derive the pointer) and *read* it (decrypt the manifest). Your identity is a `did:dht` derived from your Sia recovery phrase — self-sovereign, no account rented from anyone. A reader who pins becomes a host of those bytes — Sia gets stronger for that channel as more readers commit. An author can retract from their own storage, but a subscriber's pinned copy persists. Twitter delete is unilateral; Pin retract is custody being released.

Everything below goes deeper: the Sia SDK calls Pin uses and where, the architecture, engagement and comments, the sandboxed App host API, editing and drift, mentions, the testing pyramid, the roadmap, and [how to run it locally](#run-it-locally). The hackathon entry Pin started as is [archived at the bottom](#the-hackathon-entry).

## Sia SDK usage

Pin uses the Sia Storage SDK **at its native source**: the Rust [`sia_storage`](https://github.com/SiaFoundation/sia-sdk-rs) crate, wrapped in [`crates/pin-sia`](crates/pin-sia/src/lib.rs) and compiled two ways — to WebAssembly for the browser, and linked natively into the desktop shell. The npm `@siafoundation/sia-storage` package is itself built from that same crate, so this is the same SDK taken one layer down. Every call below has **one implementation** serving both targets.

| SDK call | Where it's used |
| --- | --- |
| `Sdk` instance per user | Every authenticated session. The `Builder` typestate also *is* onboarding — `request_connection` → `wait_for_approval` → `register` are the Connect / Approve / Recovery-phrase screens, and `connected(app_key)` is the restore path on every later boot |
| `sdk.upload(Object::default(), stream)` | Post body bytes, every attachment file on a post, channel cover art, profile avatar / cover image bytes. The composer never blocks on upload — bytes get pushed to Sia by the background runner after Publish, then the manifest is written with the resolved URLs. |
| `sdk.pin_object(obj)` | Durability for items you publish (body + each attachment); mirroring a friend's whole post (body + every attachment) into your storage when you pin it; mirroring just **one attachment file** into your Library on its own (the post vs the file are separate custody relationships — *a post is something you authored, a file is bytes that exist*); and **channel-level pin** — a snapshot that fans the same mirror out over every item in a channel, with per-item progress shown in the right sidebar and the header pin filling as it goes. Re-pinning a channel catches up newly-published items |
| `sdk.share_object(obj, valid_until)` | Per-item distribution URL with the per-object encryption key in the URL fragment; year-9999 expiries verified safe |
| `sdk.shared_object(url)` | Resolves a shared URL into an object handle. Used before downloading (subscriber reads) and before mirroring (pinning a friend's item — `shared_object` then `pin_object` adds the bytes to your indexer scope) |
| `sdk.download(obj)` (read as a stream) | Subscriber reads (cached in IndexedDB after first fetch — see Architecture) |
| `sdk.delete_object(id)` | Retraction at three granularities: a single **attachment** (drop one file from your post), a whole **item** (typed-`DELETE` on your own post), and a whole **channel** (**Delete this channel** walks every item, deletes the manifest objects, and points the channel's DHT record at a signed *deleted* marker, so readers learn it is gone rather than guessing from silence). Retraction is **eager and reference-safe** — a decision you made frees the bytes immediately, but skips any object still referenced by another of your posts or a pin (content-addressing means the same file can be shared). A subscriber's unpin is reference-aware the same way (a file held by both a whole-post pin and a standalone file pin survives until the last holder lets go). Subscribers who mirrored items keep their independent copies |
| `sdk.upload_packed()` + `packed.add(stream)` + `packed.finalize()` | Bin-packed multi-object uploads. Composer tasks (post body + attachments) and drag-drop intake into My Storage share a single ~40 MiB slab rather than one slab per object. Same call powers the background repack runner that consolidates sub-full slabs after the fact |
| `obj.slabs()` | Per-object slab inventory (`encryptionKey`, `offset`, `length`, `sectors`). The repack runner reads this to compute fill levels and pick consolidation batches; the SlabInspector debug view uses it for the per-slab object listing |
| `sdk.object_events(cursor, limit)` | Paginated walk of every pinned object in scope. Used to total raw content bytes for the storage meter, by the repack runner to inventory slabs, and by full-reset to enumerate every object to delete |
| `sdk.prune_slabs()` | Releases unused slab capacity after `delete_object`. The indexer doesn't auto-drop empty slabs, so without this `pinnedData` stays inflated even after deletes succeed. Called at the end of every repack batch — load-bearing for the bar to actually fall |
| Object metadata | Tags the encrypted doc snapshot (`pin.snapshot.v1`) so a fresh device can find this identity's newest snapshot by listing its own objects, even if the DHT pointer to it has lapsed. Metadata is per-account and does not cross a share |
| `list_pinned_objects` | The one positive check a restore makes before trusting "nothing to restore": a share URL's path is the object id, so whether the snapshot is still held is a match, never a guess from absence |
| `reconnecting()` / `matches_existing_app_key()` | Onboarding knows a returning account: the recovery screen says Welcome back, and warns before a phrase that would mint a new, separate identity |
| `sdk.account()` | The storage card at the top of the right sidebar — `pinnedData / maxPinnedData`, refreshed on every pin / unpin / retract / repack |
| `AppKey::public_key()` | Recorded inside the encrypted channel manifest as the technical author identity |
| `AppKey` export bytes → HKDF | The one root secret. The Sia AppKey (recovered from the recovery phrase) is the seed for everything else: the channel-manifest encryption, the settings-snapshot key, and — via domain-separated HKDF — the identity's `did:dht` keypair. One phrase reconstructs the whole self-sovereign identity. |

The naming + mutability layer — the half Sia doesn't aim to solve on its own — is handled with **no company in the path**. Each identity is a `did:dht` (an ed25519 key derived from the Sia recovery phrase). Its **identity document** (profile, advertised channels, follow edges) and each **channel's locator** (a pointer to the current manifest object) are published as signed records to the **public Mainline DHT** via [pkarr](https://github.com/pubky/pkarr) — resolved from the browser through a pkarr relay (by default one you run yourself — `bun run dev` starts both relays Pin needs, and the public set is an explicit choice on the welcome screen), verified by signature, no PDS and no OAuth. Mutable state that used to live on ATProto now lives as these signed DHT pointers into content on Sia.

## Architecture

```
Item bytes (per item)          Channel state (per channel)
        │                               │
   Sia object              pkarr record on Mainline DHT
   (encrypted via          (signed pointer, key derived from K)
    per-object URL                      │
    fragment key)                       ▼
        │               Sia object = ChannelManifest{name, description, items[]}
        │                       (AES-GCM-256 ciphertext under K)
        └────────── itemURL ──────────► (item URLs live inside the manifest)

   channelID = base32(sha256(K)).slice(0,16)
   K lives only in the subscribe URL fragment — it both locates
   (derives the DHT pointer) and decrypts (the manifest)
```

- **Channel manifest** is a Sia object, AES-GCM-256 ciphertext under `K`. Its *location* (the current object's share URL) is published as a signed [pkarr](https://github.com/pubky/pkarr) record on the public Mainline DHT, under a key derived from `K` (HKDF `pin:channel-locator:v1`). Publishing a new post writes a new manifest object and re-points the DHT record; readers re-resolve on refresh. Because the pointer is content the author signs and the DHT is eventually-consistent, a just-published change appears within seconds.
- **Channel ID** is derived from `K` (`base32(sha256(K))[:16]`), not stored separately. Since the locator key is *also* derived from `K`, only a holder of `K` can even find the channel on the DHT — a Secret channel is structurally unlistable.
- **Subscribe URL** is `pin://<did:dht>#k=<base64-K>`: the author's self-sovereign identity plus the channel secret. Sharing it grants both find (derive the locator) and read (decrypt the manifest).
- **Channel visibility** is one of three tiers. **Public** channels are advertised in the author's identity document (name + `K`), so anyone who resolves the author can find and read them. **Private** channels are advertised too, and their page (profile, follower count) is readable with `K` — but posts are sealed under a separate content key `C` that only members hold: pressing Follow is a request, and the author's approval seats you. **Secret** channels are absent from the identity doc and invite-only; a forwarded link without a seat shows "You're not invited" and nothing else. Every channel object is `head under K | body under C`, signed by the author's `did:dht`, so a `K`-holder can locate a channel but never forge what it says.
- **Membership** is a single-writer key tree (logical key hierarchy): members are leaves, the root is `C`, and removing someone re-keys one path in O(log N) and publishes a new epoch behind its own `K`-derived pointer. A member refuses a tree older than the newest key they hold. An invitation carries the current key, so a new member reads at once.
- **Item URLs** (which themselves contain Sia's per-object encryption keys in their fragments) are stored *inside* the encrypted manifest, so reading items requires `K`.

**Identity layer.** A person's identity is a **`did:dht`** — an ed25519 key derived from their Sia recovery phrase (HKDF), the same key whether they're on the web app or the desktop shell. No account, no company, no atproto handle in the path. Everything below hangs off it:

- **Identity document** — a Sia blob (profile + advertised channels, each with its `K` + `name` + channelID, + follow edges, + this identity's signed engagement records and an encryption key for sealing to it) pointed at by a signed pkarr record under the `did:dht` key. Public by capability: resolving someone's `did:dht` returns their directory. Replaces the atproto profile + follow records with one signed DHT-pointed document.
- **Self-chosen handle.** The profile's `username` is the name a person picks for themselves — shown as `@name` across feeds, channel headers, and the directory. It's deliberately **non-unique and mutable**: identity is the `did:dht`, so the handle carries no structural weight — channel IDs, subscribe URLs, and follow edges all key on the DID or `K`, never the handle string. Two people can hold the same `@name`; you tell them apart by context. Where a person hasn't set one, a short form of their `did:dht` stands in.
- **Follow edges** live in the identity document as `{ didDht, channelID }` (channel-follow, no `K` — a public discovery pointer). To resolve one, you fetch the target author's identity doc and look the channelID up in their advertised channels (where public channels carry `K`). Same stand-off idea as Bluesky's follows — each edge is the follower's own signed record — but published in the one signed doc, no central index.
- **Handle directory.** Clicking any identity anywhere opens its directory: resolve the `did:dht` → its identity doc → a profile header (avatar + cover + displayName + bio, plus Followers and Following), the channels it advertises rendered as cover-forward hero cards, and a **Following** section from its follow edges. On your own directory a Create-a-channel affordance sits above the cards. Reached via in-app navigation; the directory is *how Pin renders any identity a user encounters in-app*.
- **Follow vs Watch.** Following is public and gets you the content: it adds a signed follow record to *your* identity document, which is what follower counts are built from. Watching is private: it comes from a link someone sent you, is held in your encrypted settings, and is the only way into a channel that isn't listed.
- **Follow the channel vs follow the person.** A channel-follow takes one voice. A person-follow reads every channel that person shows on their profile, now and later — the author decides what their followers receive. Nothing is copied into your watches: what you read is derived each time from your watches plus your followed people's profiles, so unfollowing someone never takes away a channel you chose on its own.

**Performance layers — none of these are Sia, all of them shape how it feels.**

- **Local IndexedDB cache** (`lib/itemCache.ts`) — every item byte fetch goes through a cache keyed on the item's plaintext **CIDv1 content hash** (`pin_crypto::content_hash`, stamped by `pin-sia` during upload where the plaintext already is), with `itemURL` as the fallback for legacy items written before the hash field existed. The hash is stable across repack URL swaps and across encryption regimes (today's K-encrypted manifests, future public manifests, future per-recipient envelopes — all share the same plaintext-derived identity), so a Sia URL rewrite is a no-op for the cache. The same `Uint8Array` reference flows through `useItemBlobURL` to the rendered media element and there's no flash on re-render. Soft cap is `min(500 MB, 25 % of navigator.storage.estimate().quota)`, LRU eviction. First fetch hits Sia hosts; reload-and-rerender is sub-millisecond.
- **Action journal** (`stores/actionQueue.ts` + `lib/actionQueuePersist.ts` + `lib/actions/*` handlers + `useActionRunner`) — every state-changing mutation is a durable Action with one lifecycle: pending → running → success, or → failed (retryable), or user-dismissed. `Compose*` enqueues a `publish` action and resets the form; the runner serializes actions, dispatches each to its per-kind handler, surfaces shard-upload progress in the right sidebar. The UI never blocks. The journal is **persisted to IndexedDB and resumes across reload** — an action interrupted mid-flight (tab close, crash) picks back up on next load. For a publish: flaky-leg-first (upload bytes → **checkpoint** the resolved refs → commit the manifest + publish the DHT pointer), so a manifest never points at bytes that didn't land and a Sia outage fails fast before anything commits; the resume reads the checkpoint and skips straight to the manifest write instead of re-uploading, and per-channel progress is recorded so a multi-channel post that crashed mid-fan-out finishes only the channels it hadn't reached. Checkpointed-but-unpublished bytes are protected from the repack runner (it won't move them) until the action — or a later retry — finishes referencing them. `publish` is the first kind; deletes / retracts / edits join the journal as further kinds.
- **Resolution ladder + stale-while-revalidate** (`crates/pin-curator/src/ladder.rs`, `peer.rs`, `gone.rs`) — every read of a channel's pointer takes one route and one rule. It asks the author's own running instances first (a `get` over iroh, which hands back the signed pointer and the object together), races that against the DHT, and — when the pointer names nothing because the author has been offline past the DHT's ~2-hour memory — falls back to a URL this device read earlier, labelled as possibly behind. Whether a channel is *gone* is one rule too: the author's deleted marker, a directory read now that no longer lists it, or a pointer or object missing at two reads far enough apart; gone is dormant, never deleted, and a later read that opens the channel clears it. The feed paints from what's cached and fills in when a re-read finds the content moved, so no Refresh is needed.
- **Pointers kept alive by readers** (`crates/pin-curator/src/held.rs`) — a pointer lives on the DHT only while its author re-signs it. Anyone who has read it holds the author's signed packet, which needs no key to publish and keeps the author's own timestamp, so when a reader finds the key absent it puts that packet back unchanged. A stale copy can only fill a gap, never bury a newer pointer, and a channel judged gone is never put back — so a first-time reader with only a link can still open a channel whose author has been away for days.
- **Live-sync from the author** (`crates/pin-curator/src/channeldoc.rs`, `channelsync.rs`) — the ladder's top rung, and the only one that doesn't wait for a poll. An author also serves each channel as its own [iroh-docs](https://www.iroh.computer) replica — the same manifest ciphertext, held in a doc — and publishes a read capability for it to the DHT under a second `K`-derived key. A subscriber holding `K` derives that key, resolves the capability, imports the replica, and from then on the author's writes are **pushed** to them, landing on the same fill-in path the background pass uses. Two properties make it safe to lean on: the capability is **read-only**, because the doc's namespace secret (which *is* the write capability in iroh-docs) is derived from the author's own key and never shared — so a subscriber can read the channel but can never write to it; and the whole rung is **additive**, so a channel whose author has never run an instance, or is simply offline, keeps resolving through the rungs below with nothing to configure. One replica per channel rather than one per identity, for the same reason each channel gets its own key: a read capability covers a whole namespace, so sharing one identity-wide doc would expose every *other* channel's existence to anyone you let read one of them.
- **Storage hygiene runners** (`useUploadRunner` eager-pack path, `core/repack.ts` + `useRepackRunner`) — two runners keep `pinnedData` honest. **Eager packing** at upload time bin-packs every byte source for a task (body + attachments, or all dropped files in a single intake) into one shared slab via `uploadPacked` — a post + 3 attachments costs 1 slab, not 4. **The repack runner** triggers on every pin event (upload-queue success, pinStore growth), walks scope (own-channel items + their attachments + cover art + library + external pins, deduped by Sia object ID), picks a greedy bin-packed batch of sub-full slabs (≥3 candidates, <80% full each, newest-object age ≥2 min), re-uploads packed, swaps URLs in affected channel manifests (item `publishedAt` preserved — repack is housekeeping, not republish), deletes old objects, calls `pruneSlabs`. Loops until clean. Reclamation is **positive-identification only** — every object Pin deletes is one it explicitly retracted or repacked; there is no scan-and-delete-the-unrecognized pass (that shape is a deny-by-absence GC whose failure mode is mass deletion, so it's deliberately absent). The `Box` icon next to "My Storage" lights up while either runner is working.
- **Settings durability** (`crates/pin-curator/src/settings.rs`, `snapshot.rs`) — your channel list, watches, profile and follows (and the channel keys inside them), plus identity-wide preferences, live in the Curator's doc, and the whole doc is mirrored to an **encrypted snapshot on Sia** whose key is derived from the AppKey (HKDF, never shared) — so it survives a wiped browser and recovers from the recovery phrase alone. The snapshot is chunked: this identity's own state rides in the first object, which a restore waits on; what the crawl has learned about other people follows in chunks, and a save uploads only the chunks that moved. A fresh device finds it through a signed DHT pointer, or — if that has lapsed — by listing its own objects for the snapshot's metadata tag. Nothing is published as "everything I hold" until the restore has answered, so a fresh tab can never mirror its emptiness over the real copy.

**One data layer, in Rust, compiled twice.** Everything that requires the user's keys to do — storing bytes, sealing manifests, signing DHT records, resolving a channel, keeping subscriptions current — lives in a set of Rust crates compiled both to WebAssembly (the browser) and natively (the desktop shell). Not two implementations behind one interface: one implementation, two targets. What differs between them is only what is *physically* different — a browser can't send UDP, so it reaches the DHT through a relay while the desktop talks to Mainline directly; a browser tab can't stay awake, so the desktop's copy of the same loop simply runs longer. Nothing is a lesser tier.

```
crates/
  pin-sia       # the Sia SDK: upload, pin, share, download, delete, prune, the account walk
  pin-crypto    # content hashing (CIDv1), the AES-GCM envelope, channel-ID derivation
  pin-derive    # every secret the one root AppKey implies (HKDF, domain-separated)
  pin-pkarr     # signed DHT records — relays on wasm, Mainline natively
  pin-manifest  # the channel manifest type and its transforms (publish, edit, retract)
  pin-channel   # a channel's round trip: seal → store → publish pointer, and back
  pin-curator   # the Curator: reading, crawling, folding engagement, keeping pointers alive
  pin-engagement # signed engagement records and their Merkle-committed tallies
  pin-core      # the iroh-docs replica + the wasm bindings the browser calls
  pin-rpc       # the /hey inbox protocol, shared by both engines

src/
  core/        # types, feed collation, pin, profile — plus thin bindings onto the crates
  components/  # web UI (React)
  stores/      # Zustand — auth, feed, pin, action queue, compose (armed-link state), toast
  lib/         # item cache, markdown, hooks, and the per-platform transports
src-tauri/     # the desktop shell + the always-on Curator
```

The UI's job is attention — rendering, navigation, the half-typed draft. The Curator's job is agency: it holds the credentials, so it *is* the user acting. A future native client is therefore a UI layer over the same crates, not a port of the data layer.

## Engagement and comments

There is no server to count anything, so every count is something you can check.

- **Likes, pins, reposts and follows are signed records in the engager's own custody**, published in their identity document. The author's Curator folds the ones it holds into a tally per post, with a Merkle root over the signed records, and publishes it twice: into the channel's live doc (fast, for live readers) and onto Sia behind a `K`-derived pointer (for anyone holding `K`). A count is never a running total — it is re-derived from the set, so an unlike is simply a record that is no longer there.
- **Records arrive two ways.** The Curator crawls the people in your graph and reads their records; anyone outside it **knocks** your inbox (`/hey` over iroh) with the signed record in hand. A knock is a hint, never a delta — the record is re-checked, so duplicates and lost deliveries correct themselves.
- **Counts are graph-scoped and auditable, not global.** There is no AppView, so two viewers can see different numbers. What you get instead is a number backed by records anyone can verify. Your own gestures move the count on your screen at once; everyone else sees the settled state.
- **A repost is a portal, not a copy**: a reference into your own channel. Edits and retractions show through, and un-advertising a channel takes every repost of it dark.
- **Comments are posts.** A comment is a signed record in the commenter's custody, its words are their own Sia object (they're pin #1 on it), and its files stay theirs. The post's author folds the comments they hold into a conversation published with the channel, so readers fetch one object, not one per commenter. Replies go one level at a time; a reply notifies the comment's author. Each channel has a comments switch. On a Private or Secret channel, comments are sealed so only its members can read them.
- **Activity** lists what is addressed to you or on something you wrote — mentions, replies, follows, and engagement on your posts and comments — with unread marks kept per device and merged across your devices.
- **Mute and block** act where you have authority: what you see, and what your own channels publish. A blocked person's comments and gestures are left out of your tallies and conversations for everyone, and their knocks cost you no work.

**Discovery.** Your Curator records every identity it reads — profile, channels, follows — into a local index, and a resolution queue keeps reading outward from what each read names, asking people's own instances first and the DHT second. Search runs over that index. It is private to you: attention is never published, counted or turned into an edge.

## App host API

A program-as-attachment — `text/html` bytes carried as an attachment on a post — is one of the more interesting consequences of the architecture. The program is content-addressed, encrypted, and distributed by exactly the same machinery as a JPEG: it travels like media. Pong and Snake, both included as bundled examples ([`examples/pong/`](examples/pong/), [`examples/snake/`](examples/snake/)), ship in a channel as small HTML files attached to posts, that you can subscribe to, fetch, and run inline. Where it gets interesting is what an app should and shouldn't be able to *do* — that surface is barely sketched today.

Apps run inside an iframe with `sandbox="allow-scripts allow-modals allow-pointer-lock"`. The sandbox blocks network, popups, top-navigation, forms, and same-origin access — an app can compute, render, and accept input, but can't reach our DOM, our keys, the user's other tabs, or any external service. Anything an app needs from the outside has to come through a `postMessage` channel the host explicitly proxies. **That's the permission boundary**: the host decides which capabilities it exposes as RPCs, and apps are free to use only those.

### Today's shape

One RPC pair: per-app local state. Null-origin iframes don't get their own `localStorage`, so the host exposes get/set so apps can persist things like high scores, save games, or preferences. State is scoped by `appID` (the attachment's Sia object ID, falling back to its content hash, falling back to its share URL — same identity the pin-and-repack machinery uses), so the same bytes share state across whichever posts attach them. Storage is local to the device; not synced across devices (yet). The protocol's `dispatch:` message-type prefix predates the app's rename and is preserved so that already-published apps continue to work.

#### Read a stored value

```js
const requestID = crypto.randomUUID()
window.parent.postMessage(
  { type: 'dispatch:state.get', requestID, key: 'hiscore' },
  '*',
)
window.addEventListener('message', (e) => {
  if (
    e.data?.type === 'dispatch:state.get.result' &&
    e.data.requestID === requestID
  ) {
    console.log(e.data.value) // null if unset, otherwise the stored value
  }
})
```

#### Write a value

```js
window.parent.postMessage(
  {
    type: 'dispatch:state.set',
    requestID: crypto.randomUUID(),
    key: 'hiscore',
    value: 42,
  },
  '*',
)
```

Values are JSON-serialized; anything `JSON.stringify` accepts works. The host replies with `{ type: 'dispatch:state.set.result', requestID, ok: true }`, or `{ ok: false, error }` on failure (quota exceeded, serialization failed).

### How could an app actually use Sia?

The sandbox blocks network and same-origin access, so an app can't call Sia hosts itself. There are roughly three shapes for letting an app *use* the SDK without giving it free rein, each with a different place where permission lives:

1. **Host-as-proxy (the current shape).** The host has the SDK; the app makes typed `postMessage` requests; the host executes and returns the result. Permission lives at the RPC boundary — we approve or deny each call individually. Simple to reason about. The API the app sees isn't shaped like the SDK; it's shaped like whatever message types we choose to expose.

2. **SDK-as-contract.** The app imports a shim that *looks* like the SDK (`await sdk.upload(...)`), and the shim marshals each call over `postMessage`. The host implements the SDK on the app's behalf. App code reads like ordinary SDK usage; permission still lives at the host boundary, but the contract is the SDK itself. This is the cleanest shape if we ever want apps to be portable to other host environments — a desktop runtime, a different web client, a CLI — without rewriting them.

3. **AppKey-per-app.** Sia's existing `AppKey` *is* the permission primitive — every authenticated session is scoped to one, and the indexer already enforces per-AppKey storage caps (`maxPinnedData`, `remainingStorage`). We could derive a sub-AppKey deterministically from `(user-AppKey, appID)`, let the app run a real SDK instance against that sub-key, and have the user approve a storage cap at install time. The sandbox still blocks raw network, but the host could expose just enough of a network shim for the app's SDK to reach the indexer — gated by the sub-AppKey's authorization. The most federated shape: each app becomes a first-class Sia identity, with its own quota and an isolated pinned set, separate from the host user's.

The third shape is architecturally interesting because **Sia already has the permission primitive — we don't need to invent one**. Storage cap, isolated pinned set, all derivable from a root identity. We'd be making the AppKey hierarchy one level deeper, and the existing indexer enforcement comes along for free. Pin currently runs shape #1 because it was the smallest thing that worked for pong's hi-score; future thinking probably starts at #3.

### What's open

Pong is one example; the broader question — what *should* an app be able to do — is barely explored. Every capability beyond pure compute is a host-side permission decision, and none of them are settled. A non-exhaustive list of open questions, in roughly increasing order of risk:

- **Read other items in the same channel.** Useful (an app could render its own playlist over audio items in the channel), low risk.
- **Read the manifest's metadata** (channel name, description, item refs). Same shape — useful for context-aware apps.
- **Upload a new item to its own channel.** Only meaningful if the running user owns the channel; needs an explicit "this app wants to publish on your behalf" prompt to avoid vandalism.
- **See the user's pinned set.** Privacy concern; probably no by default.
- **Sign with the user's `AppKey`.** Identity proxy — powerful and dangerous; needs explicit per-call consent UI.
- **Pin a URL the app constructs.** Storage-cost vector against the user's Sia allowance; needs consent and probably a size cap.

The framing that makes this tractable: apps can't reach Sia directly. Anything they do goes through host RPCs. So designing the App Host API is the same exercise as designing a permission surface over the Sia SDK — *which calls are safe to proxy, under what consent model, at what scope*. Today's answer: compute and your own state, nothing else. Growing that surface is the open question.

## Editing and drift

Authors edit their own posts via the **Edit** button on a post they own. The composer reopens with the post's body and attachments pre-loaded; **Save** runs the same upload-then-swap-manifest path as publish, preserving `publishedAt` so the edit stays in its original chronological position. The feed row and Read page show an inline `· edited` timestamp next to publish time when an edit has landed.

Pinned copies on subscribers' devices are **snapshots** — frozen at the moment of pinning. An author's edit changes the manifest's pointer to new Sia bytes; the subscriber's pinned bytes don't move. That's the architectural promise of "K is custody, not authorship": reader pins are fixed-in-time stewardship. The pin icon makes drift legible — a small green dot at the top-right of a pinned post indicates that your snapshot differs from the channel's current version. On the Read page, a **View yours** toggle swaps the rendered body and attachments between the channel's current and your pinned snapshot. Re-clicking pin on a drifted post updates your snapshot to the current version — single custody snapshot, swapped to the new bytes.

If an author retracts a post, subscribers' pinned copies persist. The Read page for a retracted item surfaces an inline notice and renders the pinned snapshot — the channel has no current version to show. The retract intent is honored in the feed (the post disappears when the feed re-resolves the channel); the custody story is told at the moment the subscriber engages with their copy.

Identity, deliberately: a post is matched to its prior version by the preserved `publishedAt` on the same channel, not via a separate persistent identifier. No `logicalID` primitive — that would let share URLs silently follow author edits, shifting power against the "what you share is what you share" trust contract. Records, not logical posts.

## Mentions

Typing `@` in the composer opens a picker of everyone your Curator's index holds, ranked: people in the conversation you're writing in first, then people you follow, then people they follow, then everyone else. On a Private or Secret channel it offers only that channel's audience. Pick someone and it splices `@name` into the body and records a **facet**: a byte range on the `ItemRef` annotated with `{ $type: 'pin.mention', did }`. Because Pin handles are non-unique, a name alone can't identify a person — so the `did:dht` travels with the mention. The picker disambiguates candidates by name and stores the key.

The body stays clean plaintext (`@name`); the facet is parallel side-data. At render, each facet's range becomes a tappable green `@name` link over the markdown — the visible text is a snapshot of what the author picked (it isn't re-resolved, so it can't break when someone renames), and clicking navigates by handle to that person's directory. Navigation everywhere keys on the DID/handle, never the non-unique display name.

The mentioned person is told. A mention in a post on a channel they already read is found in the manifest they hold; from anywhere else, their inbox is knocked with a pointer to the post, and their Curator fetches it and checks that it really names them before anything reaches their Activity. A mention in a comment is delivered with the comment.

## Testing

Three-tier pyramid, plus a sync tier that needs no credentials. `bun run test` runs the three; each tier also has its own command.

| Tier | Command | Speed | Backed by |
|---|---|---|---|
| Unit | `bun run test:unit` | ~3s | No SDK at all. Pure-logic tests for `core/*` and `lib/*`: crypto (incl. the HKDF key derivations), content-hash, feed collation, pin-state transitions, network-reach walks, word-boundary + mention facets. Vitest + jsdom. |
| Integration | `bun run test:int` | ~20s | In-memory fakes — `FakeSiaClient` plus a fake channel-locator layer on the shared `FakeWorld`, so a channel's publish/resolve round trip runs without the network (and seals with the *real* crypto, so a cached blob is one the app can actually open). Drives the real React components ([HomeFeed](src/components/HomeFeed.tsx), [PinButton](src/components/pin/PinButton.tsx), etc.) through the upload / pin / drift / retract flows. Two simulated accounts in one Node process; cross-account custody is testable in milliseconds. |
| E2E | `bun run test:e2e` | minutes | Real Sia hosts and the real Mainline DHT, driven by Playwright Chrome against a production build, on one worker since the specs share test accounts — which are wiped before every run, so each run starts empty. Covers onboarding, channel creation, publish and retract, cross-account custody, pinning one file out of somebody else's post, and an upload resumed from its checkpoint across a reload. Every page's console, network and WebTransport sessions are logged per test. |
| Sync | `bun run test:sync` | ~1m | Real iroh relays and the real DHT, **no credentials** — so it runs anywhere. Drives the app's own sync verbs in a real browser: two tabs of one identity converging bidirectionally from a single ticket import, the `#synctest` panel end to end, rendezvous auto-discovery (publish a ticket to a signed DHT record, resolve it from another instance, sync with no manual copy), and the two channel-doc specs — one at the seam (a browser-minted read capability imported by another browser instance, and the read replica refusing a write **as app code sees it**), one end to end (an author publishes, and a second instance finds the channel **from its key alone** and has the manifest pushed into its feed). Its own Playwright config on a dedicated port, so it never touches a running dev server. |
| Rust | `cargo test --workspace` | ~1–2m | The crates on their own, natively. `pin-curator` runs the shipped loops over real iroh-docs replicas and a fake network that can answer published, absent, unreachable or stale, so a whole pass — crawl, fold, delivery, membership, visits — runs end to end without Sia. |

The shape is **fake-vs-real by layer**, not by test. Unit has no SDK; integration runs against fakes for speed and determinism; e2e runs against the real network in a tiny tier. The e2e tier's job is to be **the reconciliation point for the fake contract** — if the fakes drift from real Sia behavior, that test fails and we fix the fakes. The integration tier can grow into the hundreds confidently; the e2e tier stays small.

E2E auth is real, with credentials in a gitignored `e2e/.env.test` — the Sia side uses a one-time-captured AppKey hex. Per-account setup is documented in [e2e/README.md](e2e/README.md).

## Roadmap

- **Trust.** Identities are free to mint, so anything a stranger can make your Curator do — knock, mention, comment — is currently bounded only by mute and block. The direction is a first-person *vouch*: a ring of people you trust and the people they trust, used to order whose knocks get your effort and what a Curator-formed feed draws from, exposed as a lens rather than imposed as a verdict.
- **An `audit` verb.** Every count already carries a Merkle root over signed records; serving the backing set on request, with inclusion proofs, is what lets anybody check a number rather than trust it.
- **Native mobile.** The data layer is Rust and already compiles for two targets, so a phone is a third one rather than a port — the path is the same Tauri shell that runs on desktop, which targets iOS and Android too. This also routes around a real limit: every iOS browser is WebKit underneath, and WebKit currently ships neither WebTransport nor readable byte streams, so mobile *web* can't reach Sia hosts at all today. Native isn't a nicety there, it's the only door — and it needs no second implementation to open.
- **Manifest pagination and drafts.** A manifest carries every post its channel has published, so a reader downloads all of it; paging lets a recent window cost a recent window.
- **First-class uploads surface.** The upload queue is now durable user-facing state — persisted, resumable, with per-task checkpoint and per-channel publish status — but the only display is the right sidebar's In-flight strip. A dedicated Uploads view is the natural next slice: a boot-time "resuming where you left off" signal, a standing retry tray for failed uploads (which can honestly promise *"won't re-upload"* because the bytes are already on Sia), and richer per-task status ("publishing to 2 of 3 channels").
- **Channel export / import (manifest portability).** A small JSON file containing `{ channelKey, channelID, manifest }` is the entire backup image of a channel. The plan: **Download manifest** + **Import manifest** affordances. Import walks every item URL and re-pins the bytes into the importer's indexer scope (mandatory because each AppKey is a distinct pinned-objects scope), then republishes the manifest under the importer's DID. Same-user import = clean migration (AppKey rotation, cross-device portability). Different-user import = fork, surfaced as an explicit verb with a `forkedFrom` provenance field. The framing: **`K` is custody capability, not authorship credential.**
- **Parallel attachment uploads.** The runner currently uploads attachments sequentially (one shard stream at a time, in source order). Parallel would be faster for multi-file posts but adds bookkeeping (per-source progress, error aggregation). Earns its keep when a real "this felt slow" moment shows up.
- **Feed lenses.** Home stays the one feed, and an algorithm is a lens you apply to it by name — "Following only", or a discovery lens that widens the feed through people you trust, each item saying why it is there. Never an opaque ranker.
- **Experience types.** The substrate is uniform; what sits on it can differ — the microblog shape that ships today, a threaded forum, long-form columns, audio stations. A channel would declare its type and clients render per type.

## Run it locally

If you'd rather clone than click. Requires [Bun](https://bun.sh) and Chrome.

```sh
bun install
bun run dev
```

`bun run dev` also starts the two relays Pin uses by default — a pkarr relay (how a browser reaches the DHT) and an iroh relay — on this machine, and stops them when it exits. Open `http://127.0.0.1:5173` in Chrome (the app also serves on `127.0.0.1` and redirects you there). The first-time flow is a single path: approve at sia.storage (Connect → Approve → save your Recovery phrase → connected), then **pick a name for yourself**. That's the whole of it — your `did:dht` identity is derived from the recovery phrase, so there's no account to create and nothing to sign into. Keep the phrase safe: it's the one root secret that reconstructs your identity, your channel keys, and your settings.

There's also a desktop shell in the repo (`src-tauri/`) — the same React app in a native window, with the Curator running behind it as a real always-on process rather than a tab. `bun run dev:desktop` builds and launches it. It isn't packaged or distributed yet; the web app is the thing to look at.

A note on browser support: we built against Chrome throughout the original 3-day window and never widened. Chrome was the target, it was green from day one, and we kept iterating. Reaching Sia hosts needs WebTransport, which rules out Safari and every iOS browser (all WebKit underneath) — see the mobile roadmap entry. The app may run in other Chromium browsers, but Chrome is the only environment we exercised.

## Credits

Pin sits on infrastructure built by other people:

- **My colleagues at the [Sia Foundation](https://sia.tech)** maintain [the libraries](https://github.com/SiaFoundation) advancing the broader [Sia network](https://sia.tech): [Luke Champine](https://github.com/lukechampine), [Nate](https://github.com/n8mgr), [Christopher Schinnerl](https://github.com/ChrisSchinnerl), [Peter-Jan Brone](https://github.com/peterjan), [Christopher Tarry](https://github.com/chris124567), [Alrighttt](https://github.com/Alrighttt), and [Alex Freska](https://github.com/alexfreska).
- **[pkarr](https://github.com/pubky/pkarr) and the [Mainline DHT](https://en.wikipedia.org/wiki/Mainline_DHT)** for the public, company-free naming layer — signed records that let a `did:dht` identity and a channel's location be published and resolved by anyone, no server in between. `did:dht` follows the [DID method](https://did.dht.dev/) built on the same substrate.

Scaffolded from [SiaFoundation/create-sia-app](https://github.com/SiaFoundation/create-sia-app) by [Alex Freska](https://github.com/alexfreska).

---

## The hackathon entry

> Pin was built for the Sia Foundation's internal hackathon (April 29 – May 1, 2026), and it won. What follows is this README's above-the-fold section exactly as it stood at the deadline.

https://github.com/user-attachments/assets/cba3bc35-934c-4e58-a372-1358824e49f2

### What it does

A **channel** is a publishing handle — a person, a persona, a topic, a project. You own as many as you want and subscribe to others' by pasting a URL. Items inside a channel are typed: text (notes inline, posts click-through), image, audio, video, file, or app (a self-contained HTML widget that runs in a sandboxed iframe). Your home is a chronological mix from every channel you've subscribed to. When something's worth keeping, **pin it** — pinning mirrors the bytes into your own Sia storage so your copy survives even if the original publisher unpins. It's the verb the app is named after.

### Why it's cool

There is no Pin server, no Pin database, no platform between authors and readers. Item bytes live on Sia, encrypted with per-object keys. The mutable channel record lives on ATProto as a publicly-readable record whose body is ciphertext encrypted under a per-channel key `K` that never leaves the URL fragment of the subscribe link. Anyone can fetch a record; only people you sent the URL to can decrypt it. A reader who pins becomes a host of those bytes — Sia gets stronger for that channel as more readers commit. An author can retract from their own storage, but a subscriber's pinned copy persists. Twitter delete is unilateral; Pin retract is custody being released.

### Demo flow

#### ▶ [pin-liard.vercel.app](https://pin-liard.vercel.app/)

Best in Chrome. Best with a friend — pair up, each open the URL on your own machine, walk through it together. One of you plays the author, the other the subscriber. (Solo? Two browser windows on one machine, Incognito for the second so the Sia accounts stay distinct.)

1. **Both of you**: finish Sia onboarding. Then click **+ Subscribe** and paste this — it's the build journal I kept while making Pin:

   ```
   pin://johnwilliams.codes#k=zDaitAkRQnSa2X3YsNXlLEomoIStjfGyxSlbIL0/7bs=
   ```

   Your feed populates immediately with the day-by-day record of building this app. That's what subscribing to a real channel feels like.

2. **Author** (one of you): also finish Bluesky onboarding. Click **+ Create a channel**, give it a name and (optionally) a cover image. Copy the subscribe URL and send it to the subscriber.
3. **Subscriber** (the other): in **+ Subscribe**, paste the author's URL.
4. **Author**: publish a few items from the inline composer at the top of the feed. **Drag a file directly onto the composer card** to auto-route to the right tab (image / audio / video / file / app, by MIME) and pre-fill it. The Note tab has a 281-character limit (one more than Twitter, intentional). Click Publish — the form resets immediately and the **upload queue** in the right sidebar takes over, ticking through shard-upload progress and finally going green when the manifest commits. The UI never blocks.
5. **Subscriber**: items appear LIVE as the author publishes — no refresh needed. Pin subscribes to ATProto's JetStream firehose, filtered to the channels you follow, so publishes propagate within ~1 second. The green pulsing **Live** indicator on the toolbar shows the WS connection. Manual Refresh stays as a backstop.
6. **Pin moment.** **Subscriber**: hover an item and click the pin icon. The item is now mirrored into your Sia storage; the right sidebar's bar ticks up and the item appears in **Pinned**. Then the **author**: click the (filled, owned-author-green) pin icon on the same item and type `DELETE` to retract. The item disappears from the author's feed and storage — but the subscriber's pinned copy persists, with a working share URL. That's custody at work.
