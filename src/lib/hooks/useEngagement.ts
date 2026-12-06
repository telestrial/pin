// One item's engagement, as a row needs it: what everyone did, and what this identity did.
//
// Both come out of the doc, and both move without this tab doing anything — the Curator's
// loops fold and cache counts, and another of your instances may like something while
// you're looking at it. So this reads on mount and again whenever the doc says a record it
// cares about moved, which is the change feed's whole purpose.
//
// The two are also combined here rather than shown side by side. A count is the AUTHOR's,
// folded over what had reached them, so a gesture you just made isn't in it and won't be
// until they fold again — which on your own screen reads as a click that changed nothing.
// A record stamped after their fold is one that fold demonstrably didn't see, so it can be
// added without ever double-counting. See `showsUncounted`.
//
// Two local reads per row rather than one pass over the feed. A row is the granularity a
// count is asked at, and `Aggregate` is shaped for exactly that — every kind for one
// subject, so rendering a row is one read rather than a scan.

import { useCallback, useEffect, useRef, useState } from 'react'
import { useAuthStore } from '../../stores/auth'
import { usePendingStore } from '../../stores/pending'
import { usePinStore } from '../../stores/pin'
import { watchVisited } from '../../stores/visited'
import type { PinTarget } from '../api'
import { type Aggregate, readTally, tallySubject } from '../channelTallies'
import { ownCommentsOn } from '../comments'
import { openDocs, subscribeDocChanges } from '../docs'
import { type EndorsedItem, heldEndorsedAt, setLike } from '../engagement'
import { pinPresses, pressOf, targetKey } from '../pins'

/** The collections a row's counts and gestures live in. Named here only to filter the
 *  change feed; the addresses themselves come from Rust. */
const TALLY = 'tally'
const ENDORSE = 'endorse'
const COMMENT = 'comment'

/** What a row shows, and what it can do. */
export type Engagement = {
  /** Counts by gesture: what the author published, plus this identity's own gesture when
   *  their fold provably predates it (see {@link showsUncounted}), less one it can be
   *  shown to still include after we took it back (see {@link showsWithdrawn}). Zero
   *  covers both "nobody has" and "no pass has read them yet" — a row shows the same
   *  thing for each, which is nothing.
   *
   *  The two adjustments are mutually exclusive by construction: one needs a record held,
   *  the other needs none. Neither ever overstates the count. */
  likes: number
  pins: number
  /** How many identities circulate it, which is not the same as how many channels do:
   *  an endorsement is per actor, so reposting one post into three of your own channels
   *  is one reposter. */
  reposts: number
  /** How many comments the author PUBLISHES on it.
   *
   *  Folded from the same records the conversation is, by the same pass — so the number
   *  and the thread beneath it are one set seen two ways, and a count claiming more than
   *  the conversation shows would be a set its holder had partly chosen not to produce.
   *
   *  Plus each of your own comments the author's fold predates, as a gesture is — your
   *  own acts show at once. One per comment rather than one at most, since you can leave
   *  three; the thread below shows the same comments from your own records. A comment you
   *  take back before the author folds it is not subtracted. */
  comments: number
  /** Whether THIS identity has liked it: the heart's fill. */
  liked: boolean
  toggleLike: () => void
  /** A like is in flight. The pin has its own button and its own busy state. */
  busy: boolean
}

function countOf(tally: Aggregate | null, kind: string): number {
  return tally?.kinds?.[kind]?.count ?? 0
}

/** Whether this identity's own endorsement is one the published count cannot include.
 *
 *  The count a row shows is the author's, folded over what had reached them when they
 *  folded it. So your own gesture doesn't move it until they fold again, and on your own
 *  screen that reads as a click that did nothing.
 *
 *  A fold stamped at T can only contain records written before T, so a record stamped
 *  after it is one that fold provably didn't see. Adding it is correct by construction
 *  rather than optimistic: it cannot double-count, it stops counting itself the moment a
 *  fold that includes it arrives, and the +1 is backed by a record you hold and could be
 *  asked to produce.
 *
 *  No tally at all means nothing has counted it, so a record you hold is uncounted.
 *
 *  This compares your clock against the author's, which is the one soft spot — a skew
 *  either way is worth a +1 shown or withheld for the length of it, on your own screen,
 *  for a gesture you just made. */
export function showsUncounted(
  heldAt: string | null,
  talliedAt: string | undefined,
): boolean {
  if (heldAt === null) return false
  if (!talliedAt) return true
  return heldAt > talliedAt
}

/** A gesture of this identity's that was held and is no longer: when it was made, and when
 *  this device saw it gone. */
export type Withdrawal = { heldAt: string; at: string }

/** What one gesture's record was last seen as, kept across a row's re-reads so a
 *  withdrawal can be told from a gesture never made. */
export type Tracked = { lastHeld: string | null; gone: Withdrawal | null }

/** Fold the latest reading of a gesture's record into what is tracked about it, answering
 *  the withdrawal standing, if any. A record held clears it; a record that was held and is
 *  now gone is a withdrawal seen at `now`. */
export function track(
  tracked: Tracked,
  heldAt: string | null,
  now: string,
): Withdrawal | null {
  if (heldAt !== null) {
    tracked.lastHeld = heldAt
    tracked.gone = null
  } else if (tracked.lastHeld !== null) {
    tracked.gone = { heldAt: tracked.lastHeld, at: now }
    tracked.lastHeld = null
  }
  return tracked.gone
}

/** Whether the published count still includes a gesture this identity has taken back.
 *
 *  ALWAYS INSTANT FOR YOU (John, 2026-10-18): your own withdrawal shows the moment you make
 *  it, even while the author's fold settles. Two pieces of evidence that the count counted
 *  you, either enough:
 *
 *  - your DID in `sampleActors`, which is drawn from the same fold as the count — proof;
 *  - the withdrawal this device saw (`gone`): a gesture made before the fold was stamped and
 *    taken back after it. Not proof — the author may never have received it — so in that
 *    rare case the row reads one low until the next fold arrives, which is the price of
 *    instant and corrects itself. A fold stamped after the withdrawal is one that has
 *    already let the gesture go, so nothing is subtracted from it.
 *
 *  `gone` lives for the session; after a reload only the sample remains, and by then the
 *  author's next fold has normally arrived. */
export function showsWithdrawn(
  myDid: string | null,
  heldAt: string | null,
  sampleActors: string[] | undefined,
  gone?: Withdrawal | null,
  talliedAt?: string,
): boolean {
  if (heldAt !== null) return false
  if (myDid && (sampleActors ?? []).includes(myDid)) return true
  if (!gone || !talliedAt) return false
  return gone.heldAt <= talliedAt && talliedAt < gone.at
}

/** What a row shows: the author's count, adjusted by the two things we can prove about it.
 *
 *  Floored because the count is another party's data — one naming us in its sample while
 *  claiming zero must not render as -1. */
function shown(base: number, added: boolean, removed: boolean): number {
  return Math.max(0, base + (added ? 1 : 0) - (removed ? 1 : 0))
}

function sampleOf(tally: Aggregate | null, kind: string): string[] | undefined {
  return tally?.kinds?.[kind]?.sampleActors
}

/** An item as a pin target, or undefined for one that cannot be pinned on its own (a
 *  comment its host withheld, known only by address). */
function pinTargetOf(item: EndorsedItem): PinTarget | undefined {
  if (item.withheld) return undefined
  return {
    channelID: item.channelID,
    publishedAt: item.publishedAt,
    comment: item.comment,
    file: item.attachment,
  }
}

/** Whether this identity keeps `target`, as a screen shows it: the latest pending press,
 *  else the pins held. */
export function keeps(
  pinned: readonly { target: PinTarget }[],
  pending: Parameters<typeof pinPresses>[0],
  target: PinTarget,
): boolean {
  const pressed = pressOf(pinPresses(pending), target)
  if (pressed !== undefined) return pressed
  const key = targetKey(target)
  return pinned.some((p) => targetKey(p.target) === key)
}

export function useEngagement(item: EndorsedItem): Engagement {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  // Read rather than derived: whether a published count counts us is a question about our
  // own DID, and the sample answers it by naming actors.
  const myDid = useAuthStore((s) => s.myDidDht)
  const [tally, setTally] = useState<Aggregate | null>(null)
  const [liked, setLiked] = useState(false)
  const [busy, setBusy] = useState(false)
  // Gestures this identity has made that the published count can't have seen yet, so a
  // row can show its own contribution while the author's fold catches up.
  const [mine, setMine] = useState({ like: false, pin: false, repost: false })
  // This identity's own comments the published count was folded before: shown at once.
  const [ownComments, setOwnComments] = useState(0)
  // Gestures taken back that the published count can be shown to still include, so a row
  // can drop its own contribution while the author's fold catches up.
  const [withdrawn, setWithdrawn] = useState({
    like: false,
    pin: false,
    repost: false,
  })
  // What each gesture's record was last seen as, so taking one back can be told from never
  // having made it.
  const tracked = useRef<Record<'like' | 'pin' | 'repost', Tracked>>({
    like: { lastHeld: null, gone: null },
    pin: { lastHeld: null, gone: null },
    repost: { lastHeld: null, gone: null },
  })

  // Destructured so the effect depends on the item's identity rather than on the object,
  // which callers rebuild every render.
  //
  // A COMMENT'S PAIR IS PART OF THAT IDENTITY and was missing here, which silently made
  // every comment read its POST's counts: the target rebuilt below dropped the field, so
  // `tallySubject` never saw a comment to derive a subject from and fell through to the
  // post's. It has to be spread as primitives, because the deps array compares by
  // reference and a caller rebuilds the object each render.

  const { channelID, publishedAt, contentHash, attachment } = item
  const commentActor = item.comment?.actor
  const commentCreatedAt = item.comment?.createdAt

  // The pin's press, ahead of the record that follows it. A pin's endorsement is written
  // by the Curator's identity pass once the pin has landed on Sia, so for that stretch the
  // record cannot say what was pressed — the press can, as a follow's does for a follow.
  // `true` kept, `false` let go since this row saw it kept, `undefined` nothing to add:
  // an item never kept here says nothing, since the author's own pin on their own post is a
  // record with no pin behind it.
  const pinned = usePinStore((s) => s.pinned)
  const pending = usePendingStore((s) => s.commands)
  const pinTarget = pinTargetOf(item)
  const keptNow = pinTarget ? keeps(pinned, pending, pinTarget) : false
  const wasKept = useRef(false)
  if (keptNow) wasKept.current = true
  const pinIntent: boolean | undefined = keptNow
    ? true
    : wasKept.current
      ? false
      : undefined

  useEffect(() => {
    if (!storedKeyHex) return
    let cancelled = false
    const target: EndorsedItem = {
      channelID,
      publishedAt,
      contentHash,
      attachment,
      comment:
        commentActor && commentCreatedAt
          ? { actor: commentActor, createdAt: commentCreatedAt }
          : undefined,
    }

    const refresh = async () => {
      try {
        const [counts, likedAt, pinnedAt, repostedAt, own] = await Promise.all([
          readTally(storedKeyHex, target),
          heldEndorsedAt('like', target),
          heldEndorsedAt('pin', target),
          heldEndorsedAt('repost', target),
          tallySubject(target).then(ownCommentsOn),
        ])
        if (cancelled) return
        setTally(counts)
        setOwnComments(
          own.filter((c) => showsUncounted(c.createdAt, counts?.updatedAt))
            .length,
        )
        setLiked(likedAt !== null)
        const now = new Date().toISOString()
        // Kept with no record yet is a pin made now; let go with one still held is a pin
        // taken back now.
        let pinHeld = pinnedAt
        if (pinIntent === true && pinHeld === null) pinHeld = now
        if (pinIntent === false && pinHeld !== null) {
          track(tracked.current.pin, pinHeld, now)
          pinHeld = null
        }
        setMine({
          like: showsUncounted(likedAt, counts?.updatedAt),
          pin: showsUncounted(pinHeld, counts?.updatedAt),
          repost: showsUncounted(repostedAt, counts?.updatedAt),
        })
        const withdrawnOf = (
          kind: 'like' | 'pin' | 'repost',
          heldAt: string | null,
        ) =>
          showsWithdrawn(
            myDid,
            heldAt,
            sampleOf(counts, kind),
            track(tracked.current[kind], heldAt, now),
            counts?.updatedAt,
          )
        setWithdrawn({
          like: withdrawnOf('like', likedAt),
          pin: withdrawnOf('pin', pinHeld),
          repost: withdrawnOf('repost', repostedAt),
        })
      } catch (e) {
        // The engine may not be open yet, or a record not downloaded. The next change
        // announces itself and this runs again; until then a row shows no counts, which
        // is what it shows for none.
        console.warn('could not read engagement for a row:', e)
      }
    }

    // Attached only once the doc is open, and BEFORE the first read.
    //
    // Both halves of that order are load-bearing. Subscribing to an engine that isn't up
    // yet fails — on desktop the doc belongs to the Curator, which the app waits for —
    // and the failure is silent, so the row would keep whatever it read on mount for the
    // life of the session. Reading before subscribing would drop a change that landed in
    // between, which for a count folded by a background loop is most of them.
    let unsub = () => {}
    // And what a visit read, for a channel only looked at.
    const unwatch = watchVisited(channelID, () => void refresh())
    void (async () => {
      try {
        await openDocs(storedKeyHex)
      } catch (e) {
        // Nothing to watch and nothing to read; the next mount tries again.
        console.warn('could not open the doc for a row:', e)
        return
      }
      if (cancelled) return
      // A stream-level event names no collection — iroh-blobs reports content arriving
      // without saying which key it belongs to — so an unnamed one has to count as
      // "re-read" rather than be filtered away.
      unsub = subscribeDocChanges(({ collection }) => {
        if (
          collection &&
          collection !== TALLY &&
          collection !== ENDORSE &&
          collection !== COMMENT
        )
          return
        void refresh()
      })
      void refresh()
    })()

    return () => {
      cancelled = true
      unsub()
      unwatch()
    }
  }, [
    storedKeyHex,
    myDid,
    channelID,
    publishedAt,
    contentHash,
    attachment,
    commentActor,
    commentCreatedAt,
    pinIntent,
  ])

  const toggleLike = useCallback(() => {
    if (!storedKeyHex || busy) return
    const target: EndorsedItem = {
      comment:
        commentActor && commentCreatedAt
          ? { actor: commentActor, createdAt: commentCreatedAt }
          : undefined,
      channelID,
      publishedAt,
      contentHash,
      attachment,
    }
    // Optimistic. The count this feeds is folded by a loop rather than by the click, so
    // waiting on anything before the heart moves would make the gesture read as failed.
    const next = !liked
    setLiked(next)
    // A record written now is stamped now, so it is certainly newer than any tally that
    // exists — and having withdrawn one, there is nothing of ours left to add.
    setMine((m) => ({ ...m, like: next }))
    // The subtraction follows the record rather than the click: deleting it is a local doc
    // write, so the change feed announces it and `refresh` re-reads within a tick and sees
    // the withdrawal — see `showsWithdrawn`.
    setBusy(true)
    void (async () => {
      try {
        await setLike(storedKeyHex, target, next)
      } catch {
        // Put the heart back: the record didn't land, so no count will follow it.
        setLiked(!next)
        setMine((m) => ({ ...m, like: !next }))
      } finally {
        setBusy(false)
      }
    })()
  }, [
    storedKeyHex,
    busy,
    liked,
    channelID,
    publishedAt,
    contentHash,
    attachment,
    commentActor,
    commentCreatedAt,
  ])

  return {
    likes: shown(countOf(tally, 'like'), mine.like, withdrawn.like),
    pins: shown(countOf(tally, 'pin'), mine.pin, withdrawn.pin),
    reposts: shown(countOf(tally, 'repost'), mine.repost, withdrawn.repost),
    comments: countOf(tally, 'comment') + ownComments,
    liked,
    toggleLike,
    busy,
  }
}
