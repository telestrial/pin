// What this identity knows of a channel it may not read.
//
// A channel it reads has its manifest in the feed store, kept current by the pull loop. One
// it only looked at has a SIGHTING instead — what the Curator recorded when a page landed on
// it (`pin_curator::sightings`). Every per-post rule that needs to know about a post's
// channel (does it take comments, whose is it, is it public) asks here, so commenting on a
// post from a channel you do not read works the same way as on one you do.
//
// The manifest wins where both exist: it is kept current, where a sighting is as old as the
// last visit. A manifest on screen counts too — a channel or profile page showing a channel it
// does not read holds the manifest it just read (`manifestsOnScreen`), which is fresher than
// the sighting that same read wrote.

import { useEffect, useState } from 'react'
import {
  sighting_channel_rkey,
  sighting_collection,
} from '../../crates/pin-core/pkg/pin_core.js'
import type { ChannelVisibility } from '../core/types'
import { ensureWasm } from '../core/wasm'
import { useAuthStore } from '../stores/auth'
import { manifestsOnScreen, useFeedStore } from '../stores/feed'
import { getRecord, openDocs, subscribeDocChanges } from './docs'
import type { GoneWhy } from './visit'

/** A channel this identity looked at, as the Curator recorded it. Mirrors Rust's
 *  `ChannelSighting`. */
export type ChannelSighting = {
  channelKey: string
  name: string
  author: string
  visibility?: ChannelVisibility
  /** Absent when only its profile could be read, which reads as off. */
  comments?: boolean
  people: {
    did: string
    how: ('author' | 'reposted' | 'mentioned' | 'commented')[]
  }[]
  /** The day a screen last opened it; absent when only the queue has read it. */
  lookedOn?: string
  /** On how many days a screen has opened it; absent when none. */
  daysVisited?: number
  /** The manifest object it was read from. */
  manifestURL?: string
  /** The conversations object its commenters were read from. */
  conversationsURL?: string
  /** The tallies object its counts were last read from. */
  talliesURL?: string
  /** What earlier visits saw while a read was in question (Rust's `gone::Watch`). */
  watch?: { absentSince?: number; missingSince?: number }
  /** Set once a visit judged it gone. */
  gone?: { why: GoneWhy; since: number }
}

/** The three things a post's rules ask of its channel. */
export type KnownChannel = {
  visibility?: ChannelVisibility
  author?: string
  comments?: boolean
}

/** The sighting held for a channel, or null when it was never looked at — or when the doc
 *  will not answer, which a caller treats the same: as knowing nothing. */
export async function readChannelSighting(
  appKeyHex: string,
  channelID: string,
): Promise<ChannelSighting | null> {
  try {
    await openDocs(appKeyHex)
    await ensureWasm()
    const stored = await getRecord(
      sighting_collection(),
      sighting_channel_rkey(channelID),
    )
    return stored
      ? (JSON.parse(new TextDecoder().decode(stored)) as ChannelSighting)
      : null
  } catch {
    return null
  }
}

function fromSighting(sighting: ChannelSighting): KnownChannel {
  return {
    visibility: sighting.visibility,
    author: sighting.author || undefined,
    comments: sighting.comments,
  }
}

/** What this identity knows of a channel right now: its manifest when it reads it or has it
 *  on screen, else its sighting, else nothing. */
export async function knownChannel(
  channelID: string,
): Promise<KnownChannel | undefined> {
  const manifest = manifestsOnScreen(useFeedStore.getState())[channelID]
  if (manifest) {
    return {
      visibility: manifest.visibility,
      author: manifest.authorDidDht || undefined,
      comments: manifest.comments,
    }
  }
  const appKeyHex = useAuthStore.getState().storedKeyHex
  if (!appKeyHex) return undefined
  const sighting = await readChannelSighting(appKeyHex, channelID)
  return sighting ? fromSighting(sighting) : undefined
}

/** `knownChannel`, kept current: the manifest as the feed store changes, and the sighting
 *  read again when the Curator records one — which is what lets a page landing on a channel
 *  open its comments once the visit lands. */
export function useKnownChannel(
  channelID: string | undefined,
): KnownChannel | undefined {
  const manifest = useFeedStore((s) =>
    channelID ? manifestsOnScreen(s)[channelID] : undefined,
  )
  const appKeyHex = useAuthStore((s) => s.storedKeyHex)
  const [sighting, setSighting] = useState<ChannelSighting | null>(null)

  useEffect(() => {
    setSighting(null)
    if (manifest || !channelID || !appKeyHex) return
    let cancelled = false
    const read = () =>
      void readChannelSighting(appKeyHex, channelID).then((s) => {
        if (!cancelled) setSighting(s)
      })
    read()
    const rkey = sighting_channel_rkey(channelID)
    const collection = sighting_collection()
    const stop = subscribeDocChanges((change) => {
      if (change.collection === collection && change.rkey === rkey) read()
    })
    return () => {
      cancelled = true
      stop()
    }
  }, [manifest, channelID, appKeyHex])

  if (manifest) {
    return {
      visibility: manifest.visibility,
      author: manifest.authorDidDht || undefined,
      comments: manifest.comments,
    }
  }
  return sighting ? fromSighting(sighting) : undefined
}
