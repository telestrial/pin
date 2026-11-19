// What the sidebar's list is, now that following and watching are one relation.
//
// A follow and a watch are separate settings entries, and the list holds both, so it is
// what reaches you at either visibility. That makes it the superset, and the profile's
// Following section the public subset of it: two surfaces, one relation, different
// audiences. A row's name is the channel's own, from the manifest the feed holds.
//
// So the list is titled for the superset and the private entries are marked, which is the
// direction that stays true as the set grows: public is what the heading says, so the
// exception is the thing worth showing.

import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)

import { Sidebar } from '../components/Sidebar'
import type {
  ChannelManifest,
  FollowEdge,
  SubscriptionRef,
} from '../core/types'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const THEM = 'did:dht:them'

function manifest(
  name: string,
  visibility: 'public' | 'private' | 'secret' = 'public',
): ChannelManifest {
  return {
    version: 1,
    name,
    description: '',
    authorPubkey: 'ed25519:aa',
    authorDidDht: THEM,
    publishedAt: '2026-10-07T00:00:00.000Z',
    visibility,
    items: [],
  } as ChannelManifest
}

// Watched, with its manifest held as the feed holds one for anything read.
function sub(channelID: string, name: string): SubscriptionRef {
  useFeedStore.setState((s) => ({
    manifests: { ...s.manifests, [channelID]: manifest(name) },
  }))
  return {
    authorHandle: '',
    authorDID: '',
    didDht: THEM,
    channelID,
    channelKey: 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=',
    addedAt: '2026-09-01T00:00:00.000Z',
  }
}

function sidebar() {
  return render(
    <Sidebar
      onHome={() => {}}
      onCurate={() => {}}
      onSettings={() => {}}
      onCreate={() => {}}
      onOpenLink={() => {}}
      onSeeAll={() => {}}
      onChannelClick={() => {}}
    />,
  )
}

describe('integration: the sidebar lists what reaches you', () => {
  beforeEach(() => {
    resetAllStores()
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
  })
  afterEach(cleanup)

  function signedInWith(
    subscriptions: SubscriptionRef[],
    follows: FollowEdge[] = [],
  ) {
    useAuthStore.setState({ subscriptions, follows, myChannels: [] })
  }

  it('marks a channel the Curator judged gone, and why', () => {
    signedInWith([sub('c-deleted', 'Deleted one'), sub('c-gone', 'Gone one')])
    useFeedStore.setState({
      gone: { 'c-deleted': 'deleted', 'c-gone': 'unpublished' },
    })
    sidebar()
    const row = (name: string) =>
      screen.getByText(name).closest('button') as HTMLElement
    expect(row('Deleted one').textContent).toContain('Deleted')
    expect(row('Gone one').textContent).toContain('Unavailable')
    expect(row('Gone one').textContent).not.toContain('Watching')
  })

  it('lists a followed channel and a watched one together', async () => {
    // One list, because they are one relation at two visibilities. Splitting them would
    // ask a reader to hold a distinction that does not change what reaches them.
    signedInWith(
      [sub('c-followed', 'Followed'), sub('c-watched', 'Watched')],
      [{ didDht: THEM, channelID: 'c-followed' }],
    )

    sidebar()

    expect(screen.getByText('Followed')).toBeInTheDocument()
    expect(screen.getByText('Watched')).toBeInTheDocument()
  })

  it('marks only the private one', async () => {
    // The mark is on WATCHING rather than on following: the heading already says
    // following, so what is worth showing on a row is the entry that says nothing in
    // public. Reversing it would tag most of the list to say what the heading said.
    signedInWith(
      [sub('c-followed', 'Followed'), sub('c-watched', 'Watched')],
      [{ didDht: THEM, channelID: 'c-followed' }],
    )

    sidebar()

    const marks = screen.getAllByText('Watching')
    expect(marks).toHaveLength(1)
    // On the watched row, not the followed one.
    expect(marks[0].closest('li')).toHaveTextContent('Watched')
  })

  it('marks a members-only channel this identity reads as followed, not watched', async () => {
    // Reading a private or secret channel means being let in, and a member who watches it
    // is its follower — a follow that is never an edge in the directory, because that
    // would publish who belongs to it. So no edge, and still no Watching mark.
    signedInWith([
      sub('c-private', 'Back room'),
      sub('c-secret', 'Cellar'),
      sub('c-watched', 'Watched'),
    ])
    useFeedStore.setState((s) => ({
      manifests: {
        ...s.manifests,
        'c-private': manifest('Back room', 'private'),
        'c-secret': manifest('Cellar', 'secret'),
      },
    }))

    sidebar()

    const marks = screen.getAllByText('Watching')
    expect(marks).toHaveLength(1)
    expect(marks[0].closest('li')).toHaveTextContent('Watched')
  })

  it('marks nothing when every entry is public', async () => {
    signedInWith(
      [sub('c-followed', 'Followed')],
      [{ didDht: THEM, channelID: 'c-followed' }],
    )

    sidebar()

    expect(screen.queryByText('Watching')).toBeNull()
  })
})
