// Standing channels up and reading them back over the fake world, for tests.
//
// The app no longer does either: a channel is committed by the Curator's commands and read
// through its `channel` read. A test still needs a published channel to read, and a reader
// that goes to the locator rather than the Curator's cache, so these do what the Curator
// would, over the fake world.

import { channelKeyFromBase64 } from '../core/crypto'
import type { FetchChannel } from '../core/feed'
import { CHANNEL_MANIFEST_VERSION, type ChannelManifest } from '../core/types'
import { typedReadError } from '../lib/channelLocator'
import { fakeCommitOwnManifest, fakeResolveLocator } from './fakeModules'

/** Commit a channel's manifest as its author, as `pin_curator::commit_own_manifest` does:
 *  the object under K, its pointer, the publish state and the blob in the doc. */
export async function commitChannelManifest(
  appKeyHex: string,
  channelKeyB64: string,
  manifest: ChannelManifest,
): Promise<void> {
  await fakeCommitOwnManifest(
    appKeyHex,
    channelKeyFromBase64(channelKeyB64),
    JSON.stringify(manifest),
  )
}

/** Read a channel from its K and its author's did, refusing a manifest the author did not
 *  sign. Null when nothing is published at its locator. */
export async function resolveChannelViaLocator(
  channelKeyB64: string,
  author: string,
): Promise<ChannelManifest | null> {
  let resolved: Awaited<ReturnType<typeof fakeResolveLocator>>
  try {
    resolved = await fakeResolveLocator(
      channelKeyFromBase64(channelKeyB64),
      author,
    )
  } catch (e) {
    throw await typedReadError(e)
  }
  if (!resolved) return null
  const manifest = JSON.parse(resolved.manifestJson)
  if (manifest?.version !== CHANNEL_MANIFEST_VERSION)
    throw new Error(
      `Unsupported channel manifest version (got ${manifest?.version})`,
    )
  return manifest as ChannelManifest
}

/** A feed reader that reads every channel from its locator. */
export function makeLocatorReader(): FetchChannel {
  return async (author, channelID, channelKey) => {
    const manifest = await resolveChannelViaLocator(channelKey, author)
    if (!manifest)
      throw new Error(`Channel ${channelID} not resolvable (no locator)`)
    return manifest
  }
}
