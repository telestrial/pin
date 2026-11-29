// A new channel's manifest, for a test that needs a channel to exist. Creating one is the
// Curator's (`create-channel`, `pin_curator::pending`); this builds the same first manifest
// through the same Rust rule (`pin_manifest::create_channel`), with no Sia, so a test can
// commit it where it wants it.

import { manifest_create_channel } from '../../crates/pin-core/pkg/pin_core.js'
import {
  channelKeyFromBase64,
  channelKeyToBase64,
  deriveChannelID,
  generateChannelKey,
} from '../core/crypto'
import type { SiaClient } from '../core/siaClient'
import type {
  ChannelImage,
  ChannelManifest,
  ChannelVisibility,
} from '../core/types'
import { ensureWasm } from '../core/wasm'

export type CreatedChannel = {
  channelID: string
  channelKey: string // base64
  manifest: ChannelManifest
}

/** A fresh channel key, base64. */
export async function newChannelKey(): Promise<string> {
  return channelKeyToBase64(await generateChannelKey())
}

export async function createChannel(
  client: SiaClient,
  args: {
    name: string
    description: string
    visibility?: ChannelVisibility
    comments?: boolean
    avatar?: ChannelImage
    cover?: ChannelImage
    channelKey: string
    authorDidDht?: string
  },
): Promise<CreatedChannel> {
  const channelKey = args.channelKey
  const channelID = await deriveChannelID(channelKeyFromBase64(channelKey))
  await ensureWasm()
  const manifest: ChannelManifest = JSON.parse(
    manifest_create_channel(
      JSON.stringify({
        name: args.name,
        description: args.description,
        visibility: args.visibility,
        comments: args.comments,
        authorPubkey: client.appKeyPublicKey(),
        authorDidDht: args.authorDidDht,
        avatar: args.avatar,
        cover: args.cover,
      }),
      new Date().toISOString(),
    ),
  )
  return { channelID, channelKey, manifest }
}
