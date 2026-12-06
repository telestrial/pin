// The row a reader actually sees: what an item's counts are, and what liking it does.
//
// Driven through the real component rather than the hook, because the things worth
// locking are things a hook test can't see — that a like reaches the doc as a signed
// record the fold would count, that a count read from the cache is the one rendered
// beside the right gesture, and that zero shows nothing rather than a "0".

import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import {
  endorsement_verify,
  engagement_subject,
  tally_rkey,
} from '../../crates/pin-core/pkg/pin_core.js'
import { EngagementRow } from '../components/engagement/EngagementRow'
import type { ItemRef } from '../core/types'
import { endorsementRkey } from '../lib/engagement'
import { useAuthStore } from '../stores/auth'
import { usePendingStore } from '../stores/pending'
import { usePinStore } from '../stores/pin'
import { fakeDocStore as docStore } from './fakeModules'
import {
  createFakeApp,
  FAKE_APP_KEY_HEX,
  mountAs,
  resetAllStores,
  restoredAs,
} from './setupFakeApp'

const CHANNEL_ID = 'chan1'
const PUBLISHED_AT = '2026-08-13T12:00:00.000Z'

const ITEM = {
  id: 'obj1',
  itemURL: 'sia://fake/obj1#k=obj1',
  type: 'text',
  title: '',
  summary: 'a post',
  publishedAt: PUBLISHED_AT,
  mimeType: 'text/markdown',
  byteSize: 6,
  contentHash: 'bafkreibm6jg3ux5qumhcn2b3flc3tyu6dmlb4xa7u5bf44yegnrjhc4yeq',
} as ItemRef

const INPUT = {
  item: ITEM,
  channel: { authorHandle: '', channelID: CHANNEL_ID, name: 'A channel' },
  target: { channelID: CHANNEL_ID, publishedAt: ITEM.publishedAt },
}

/** This identity's own did:dht, which the fake harness doesn't derive. Production sets it
 *  from the AppKey a moment after connect, so a row normally knows its own DID; without it
 *  a published sample can't be read as naming us. */
const ME = 'did:dht:me'

/** Put counts in the cache the way the Curator's loops would. `samples` is the author's
 *  published sample of who is in each backing set — five actors at most in a real fold, and
 *  PER KIND, because a sample shared across gestures would make them interchangeable and
 *  hide a subtraction applied to the wrong one. */
function cacheCounts(
  kinds: Record<string, number>,
  samples: Record<string, string[]> = {},
  updatedAt = PUBLISHED_AT,
) {
  const subject = engagement_subject(CHANNEL_ID, PUBLISHED_AT, undefined)
  const aggregate = {
    kinds: Object.fromEntries(
      Object.entries(kinds).map(([kind, count]) => [
        kind,
        { count, setRoot: `root-${kind}`, sampleActors: samples[kind] ?? [] },
      ]),
    ),
    updatedAt,
  }
  docStore.set(
    `tally/${tally_rkey(CHANNEL_ID, subject)}`,
    new TextEncoder().encode(JSON.stringify(aggregate)),
  )
}

const likeRecords = () =>
  [...docStore.keys()].filter((k) => k.startsWith('endorse/like:'))

describe('integration: the engagement row', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
  })

  it('counts your own comment until the author has folded it', async () => {
    // Off the same tally the gestures come from — `kind` drives the fold — plus your own
    // comment, which you see at once as you see your own like: a fold stamped before your
    // record provably excludes it. Then the author folds it, and the published number
    // alone stands, so it is not counted twice.
    mountAs(
      createFakeApp().createAccount({
        did: 'did:plc:reader',
        handle: 'reader.test',
      }),
    )
    useAuthStore.setState({ myDidDht: ME })

    // Written as the Curator writes it (`comment_plan`, its own plan).
    const { comment_plan } = await import(
      '../../crates/pin-core/pkg/pin_core.js'
    )
    const { putRecord } = await import('../lib/docs')
    const plan = JSON.parse(
      comment_plan(
        FAKE_APP_KEY_HEX,
        JSON.stringify({
          item: { channelID: CHANNEL_ID, publishedAt: PUBLISHED_AT },
          reference: null,
          postAuthor: null,
          body: 'just said this',
          attachments: [],
          facets: [],
          sealChannel: null,
          minted: [],
        }),
        new Date().toISOString(),
      ),
    ) as { writes: { collection: string; rkey: string; value: string }[] }
    for (const w of plan.writes)
      await putRecord(w.collection, w.rkey, new TextEncoder().encode(w.value))
    cacheCounts({ like: 1, comment: 3 })

    render(<EngagementRow input={INPUT} />)

    await waitFor(() =>
      expect(screen.getByTitle('4 comments')).toBeInTheDocument(),
    )

    // The author's fold, stamped after the comment, now carries it.
    await act(async () => {
      cacheCounts({ like: 1, comment: 4 }, {}, new Date().toISOString())
      // Through the fake doc, so the row hears of it as it would of a fold landing.
      const rkey = tally_rkey(
        CHANNEL_ID,
        engagement_subject(CHANNEL_ID, PUBLISHED_AT, undefined),
      )
      const { fakeDocsModule } = await import('./fakeModules')
      await fakeDocsModule().putRecord(
        'tally',
        rkey,
        docStore.get(`tally/${rkey}`) as Uint8Array,
      )
    })
    await waitFor(() =>
      expect(screen.getByTitle('4 comments')).toBeInTheDocument(),
    )
    expect(screen.queryByTitle('5 comments')).toBeNull()
  })

  it('shows the counts its channel published, beside the gesture each belongs to', async () => {
    mountAs(
      createFakeApp().createAccount({
        did: 'did:plc:reader',
        handle: 'reader.test',
      }),
    )
    cacheCounts({ like: 4, pin: 2 })

    render(<EngagementRow input={INPUT} />)

    // Each count sits with its own gesture: a like count rendered against the pin would
    // be indistinguishable from a correct row at a glance, and wrong in the way that
    // matters most for a redundancy count.
    await waitFor(() => expect(screen.getByText('4')).toBeInTheDocument())
    const likeCount = screen.getByText('4')
    const pinCount = screen.getByText('2')
    expect(likeCount.nextElementSibling).toHaveAttribute(
      'title',
      expect.stringMatching(/like/i),
    )
    expect(pinCount.nextElementSibling).toHaveAttribute(
      'title',
      expect.stringMatching(/pin|retract/i),
    )
  })

  it('drops its own gesture off a count that still names it', async () => {
    // The gap this closes: taking back a gesture the author had already folded used to
    // leave their count one high on your own screen until they folded again.
    mountAs(
      createFakeApp().createAccount({
        did: 'did:plc:reader3',
        handle: 'reader3.test',
      }),
    )
    useAuthStore.setState({ myDidDht: ME })
    // Named in the like's sample and holding no record: the author counted us, and we
    // have since taken it back. Deliberately NOT named in the pin's — one subtraction due
    // and one not is what makes the two gestures distinguishable, so a subtraction applied
    // to the wrong one fails here instead of leaving a row that looks entirely plausible.
    cacheCounts({ like: 3, pin: 2 }, { like: [ME], pin: ['did:dht:someone'] })

    render(<EngagementRow input={INPUT} />)

    // Two 2s: the like count came down to meet the pin count, which is untouched.
    // `getByText` would throw on the pair, which is itself the shape being asserted.
    await waitFor(() => expect(screen.getAllByText('2')).toHaveLength(2))
    expect(screen.queryByText('3')).not.toBeInTheDocument()
    expect(screen.queryByText('1')).not.toBeInTheDocument()
  })

  it('leaves a count alone when the sample cannot say whether it counted us', async () => {
    mountAs(
      createFakeApp().createAccount({
        did: 'did:plc:reader4',
        handle: 'reader4.test',
      }),
    )
    useAuthStore.setState({ myDidDht: ME })
    // Above five endorsements we are not in the sample, so absence from it is evidence of
    // nothing. Showing one high is the safe direction; subtracting here would render a
    // count LOWER than the truth over somebody else's gesture.
    cacheCounts({ like: 3 }, { like: ['did:dht:someone'] })

    render(<EngagementRow input={INPUT} />)

    await waitFor(() => expect(screen.getByText('3')).toBeInTheDocument())
  })

  it('never renders a negative count from a tally that contradicts itself', async () => {
    // A count is another party's data. One naming us in its sample while claiming zero
    // cannot both be true, and the subtraction must not turn it into a "-1".
    mountAs(
      createFakeApp().createAccount({
        did: 'did:plc:reader5',
        handle: 'reader5.test',
      }),
    )
    useAuthStore.setState({ myDidDht: ME })
    cacheCounts({ like: 0 }, { like: [ME] })

    render(<EngagementRow input={INPUT} />)

    await waitFor(() =>
      expect(screen.getByTitle(/^Like$/i)).toBeInTheDocument(),
    )
    expect(screen.queryByText('-1')).not.toBeInTheDocument()
    expect(screen.queryByText('0')).not.toBeInTheDocument()
  })

  it('shows nothing at all where there is no count', async () => {
    mountAs(
      createFakeApp().createAccount({
        did: 'did:plc:reader2',
        handle: 'reader2.test',
      }),
    )
    render(<EngagementRow input={INPUT} />)

    // Absent and zero are the same thing to a reader, and absent is much the more
    // common: most items are unendorsed, and an item whose counts no pass has read yet
    // reads identically. A literal "0" beside every post would be noise on all of them.
    await waitFor(() =>
      expect(screen.getByTitle(/^Like$/i)).toBeInTheDocument(),
    )
    expect(screen.queryByText('0')).not.toBeInTheDocument()
  })

  it('records a like as a signed record the fold would count', async () => {
    const account = createFakeApp().createAccount({
      did: 'did:plc:liker',
      handle: 'liker.test',
    })
    mountAs(account)
    // A like is a command, and commands wait for the doc to be put back.
    await restoredAs(account)
    render(<EngagementRow input={INPUT} />)

    const heart = await screen.findByTitle(/^Like$/i)
    await userEvent.click(heart)

    await waitFor(() => expect(likeRecords()).toHaveLength(1))
    // Through the REAL verifier: a fake that accepted anything would let this pass
    // while every count in the network was forgeable.
    const record = new TextDecoder().decode(docStore.get(likeRecords()[0])!)
    expect(() => endorsement_verify(record)).not.toThrow()
    expect(JSON.parse(record).kind).toBe('like')
  })

  it('withdraws the record when the like is taken back', async () => {
    const account = createFakeApp().createAccount({
      did: 'did:plc:unliker',
      handle: 'unliker.test',
    })
    mountAs(account)
    // A like is a command, and commands wait for the doc to be put back.
    await restoredAs(account)
    render(<EngagementRow input={INPUT} />)

    const heart = await screen.findByTitle(/^Like$/i)
    await userEvent.click(heart)
    await waitFor(() => expect(likeRecords()).toHaveLength(1))

    // The record has to GO, not sit at zero: a leftover is an over-count nothing else
    // would ever correct, since a fold counts what it holds.
    await userEvent.click(await screen.findByTitle(/remove your like/i))
    await waitFor(() => expect(likeRecords()).toHaveLength(0))
  })

  // A pin's endorsement is written by the Curator's identity pass after the pin has landed
  // on Sia, so for that stretch no record says what was pressed. The press does: your own
  // acts show at once.
  it('counts a pin the moment it is pressed, before its record exists', async () => {
    mountAs(
      createFakeApp().createAccount({
        did: 'did:plc:reader',
        handle: 'reader.test',
      }),
    )
    useAuthStore.setState({ myDidDht: ME })
    cacheCounts({ pin: 2 })

    render(<EngagementRow input={INPUT} />)
    await waitFor(() => expect(screen.getByText('2')).toBeInTheDocument())

    const at = new Date().toISOString()
    act(() =>
      usePendingStore.getState().apply([
        {
          verb: 'pin',
          target: INPUT.target,
          pinnedAt: at,
          id: 'press-1',
          at,
        },
      ]),
    )
    await waitFor(() => expect(screen.getByText('3')).toBeInTheDocument())
  })

  it('drops a pin the moment it is let go, while its record is still held', async () => {
    mountAs(
      createFakeApp().createAccount({
        did: 'did:plc:reader',
        handle: 'reader.test',
      }),
    )
    useAuthStore.setState({ myDidDht: ME })
    // Held and counted: the record predates the fold, which counts 3 (its sample names
    // others, so only the press can say the fold included us).
    const made = '2026-08-13T13:00:00.000Z'
    docStore.set(
      `endorse/${await endorsementRkey('pin', INPUT.target)}`,
      new TextEncoder().encode(JSON.stringify({ createdAt: made })),
    )
    cacheCounts({ pin: 3 }, { pin: ['did:dht:a'] }, '2026-08-13T14:00:00.000Z')
    usePinStore.setState({
      pinned: [
        {
          item: ITEM,
          channel: INPUT.channel,
          objectID: 'obj1',
          attachmentObjectIDs: [],
          pinnedAt: made,
          target: INPUT.target,
        },
      ],
    })

    render(<EngagementRow input={INPUT} />)
    await waitFor(() => expect(screen.getByText('3')).toBeInTheDocument())

    const at = new Date().toISOString()
    act(() =>
      usePendingStore
        .getState()
        .apply([{ verb: 'unpin', target: INPUT.target, id: 'press-2', at }]),
    )
    await waitFor(() => expect(screen.getByText('2')).toBeInTheDocument())
  })

  it('reflects a like made on another device', async () => {
    const account = createFakeApp().createAccount({
      did: 'did:plc:synced',
      handle: 'synced.test',
    })
    mountAs(account)
    // A like is a command, and commands wait for the doc to be put back.
    await restoredAs(account)
    const { setLike } = await import('../lib/engagement')

    render(<EngagementRow input={INPUT} />)
    await screen.findByTitle(/^Like$/i)

    // What arriving over sync looks like from here: the record appears in the doc without
    // this tab having clicked anything, and the change feed is what tells the row.
    await setLike(
      FAKE_APP_KEY_HEX,
      {
        channelID: CHANNEL_ID,
        publishedAt: PUBLISHED_AT,
        contentHash: ITEM.contentHash,
      },
      true,
    )
    await waitFor(() =>
      expect(screen.getByTitle(/remove your like/i)).toBeInTheDocument(),
    )
  })
})
