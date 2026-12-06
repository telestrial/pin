// Opening a link to a post or a comment: the channel is read as a page landing on it reads
// it (the Curator's visit, stood in for here — its rules are pinned in Rust), and what the
// link names is found in it. A comment is found by its own address in any of the channel's
// conversations, so a reply needs nothing more than a top-level comment does. What is not
// there lands on the nearest page that is, and says so.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)
const visits = vi.hoisted(() => ({
  answer: null as unknown,
  asked: [] as { channelKey: string; author: string }[],
}))
vi.mock('../lib/visit', async (orig) => ({
  ...(await orig<typeof import('../lib/visit')>()),
  visitChannel: async (channelKey: string, author: string) => {
    visits.asked.push({ channelKey, author })
    return visits.answer
  },
}))

import { Home, type View } from '../components/Home'
import type { PostPlace } from '../core/channels'
import type { ChannelManifest, ItemRef } from '../core/types'
import { useToastStore } from '../stores/toast'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const AUTHOR = 'did:dht:author'
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
const CHANNEL = 'channel000000001'
const POSTED = '2026-12-01T10:00:00.000Z'
const DAVE = 'did:dht:dave'

const post = {
  type: 'text',
  title: '',
  summary: 'the post',
  itemURL: 'sia://fake/objects/aa/shared',
  mimeType: 'text/plain',
  byteSize: 8,
  publishedAt: POSTED,
} as ItemRef

function comment(createdAt: string, body: string) {
  return {
    kind: 'comment',
    actor: DAVE,
    subject: 's',
    version: 'v',
    createdAt,
    sig: `sig-${createdAt}`,
    body,
  }
}

const TOP = comment('2026-12-02T00:00:00.000Z', 'on the post')
const REPLY = comment('2026-12-03T00:00:00.000Z', 'a reply')

function readVisit() {
  return {
    kind: 'read',
    manifest: {
      version: 1,
      name: 'A channel',
      description: '',
      authorPubkey: 'ed25519:aa',
      authorDidDht: AUTHOR,
      publishedAt: POSTED,
      visibility: 'public',
      items: [post],
    } as ChannelManifest,
    tallies: {},
    // The post's thread and a reply thread, under two subjects.
    conversations: {
      postSubject: { comments: [TOP], updatedAt: POSTED, withheld: [] },
      topSubject: { comments: [REPLY], updatedAt: POSTED, withheld: [] },
    },
    freshness: 'fresh',
  }
}

function opening(place: PostPlace) {
  let current: View = {
    kind: 'opening-link',
    link: { didDht: AUTHOR, channelID: CHANNEL, channelKey: KEY, place },
  }
  function Page() {
    const [view, setView] = useState<View>(current)
    current = view
    return <Home view={view} setView={setView} />
  }
  render(<Page />)
  return () => current
}

const toasts = () => useToastStore.getState().toasts.map((t) => t.message)
const channelPage = {
  kind: 'viewing-channel',
  channelID: CHANNEL,
  channelKey: KEY,
  authorDid: AUTHOR,
}

describe('integration: opening a link to a post or comment', () => {
  beforeEach(() => {
    resetAllStores()
    visits.asked.length = 0
    visits.answer = readVisit()
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
  })
  afterEach(cleanup)

  it('reads the channel by its key and opens the post', async () => {
    const current = opening({ publishedAt: POSTED })
    await waitFor(() =>
      expect(current()).toMatchObject({
        kind: 'reading',
        entry: {
          item: { publishedAt: POSTED },
          channel: { name: 'A channel' },
        },
        returnTo: channelPage,
      }),
    )
    expect(visits.asked).toEqual([{ channelKey: KEY, author: AUTHOR }])
  })

  it('opens a reply as readily as a comment on the post', async () => {
    const current = opening({
      publishedAt: POSTED,
      comment: { actor: DAVE, createdAt: REPLY.createdAt },
    })
    await waitFor(() =>
      expect(current()).toMatchObject({
        kind: 'reading-comment',
        comment: { body: 'a reply' },
        post: { channelID: CHANNEL, publishedAt: POSTED },
        // Back from the comment goes to its post.
        returnTo: { kind: 'reading' },
      }),
    )
  })

  it('opens the post, and says so, when the comment is gone', async () => {
    const current = opening({
      publishedAt: POSTED,
      comment: { actor: DAVE, createdAt: '2026-12-09T00:00:00.000Z' },
    })
    await waitFor(() => expect(current().kind).toBe('reading'))
    expect(toasts()).toContain('That comment isn’t here anymore')
  })

  it('opens the channel, and says so, when the post is gone', async () => {
    const current = opening({ publishedAt: '2026-11-01T00:00:00.000Z' })
    await waitFor(() => expect(current()).toMatchObject(channelPage))
    expect(toasts()).toContain('That post isn’t here anymore')
  })

  it('opens the channel’s page when the channel cannot be read, which says why', async () => {
    visits.answer = { kind: 'unreachable', reason: 'nobody answered' }
    const current = opening({ publishedAt: POSTED })
    await waitFor(() => expect(current()).toMatchObject(channelPage))
    expect(toasts()).toEqual([])
  })

  it('says what went wrong when the read itself fails', async () => {
    visits.answer = Promise.reject(new Error('Curator is not running'))
    opening({ publishedAt: POSTED })
    expect(
      await screen.findByText(
        /Couldn’t open that link: Curator is not running/,
      ),
    ).toBeInTheDocument()
  })
})
