// Mutes and blocks, written and read in a real browser.
//
// The lists are Curator records reached in a tab through wasm exports over the tab's own
// doc. Compiling for wasm is not evidence of running there, so this blocks and mutes in a
// fresh identity's doc through the same seam the app uses, reads them back, and lifts them.
//
// Credential-free like the rest of this tier: the doc is pure HKDF plus an iroh bind.

import { expect, type Page, test } from '@playwright/test'

type Moderation = {
  blocked: Record<string, { at: string; undo: Record<string, unknown> } | null>
  mutedPeople: string[]
  mutedChannels: string[]
}

type SyncHarness = {
  open: (hex: string) => Promise<string>
  moderation: (hex: string) => Promise<string>
  moderate: (
    hex: string,
    list: string,
    id: string,
    on: boolean,
  ) => Promise<boolean>
  block: (hex: string, did: string, undoJson: string) => Promise<boolean>
}
declare global {
  interface Window {
    __pinSync?: SyncHarness
  }
}

async function harness(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => !!window.__pinSync, null, { timeout: 30_000 })
}

test('a block and two mutes are written, read back, and lifted', async ({
  page,
}) => {
  const hex = Array.from(crypto.getRandomValues(new Uint8Array(32)))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('')
  await harness(page)
  await page.evaluate((h) => window.__pinSync!.open(h), hex)

  const alice = `did:dht:${'a'.repeat(52)}`
  const bob = `did:dht:${'b'.repeat(52)}`
  const channel = 'chanchanchanchan'
  const set = (list: string, id: string, on: boolean) =>
    page.evaluate(
      ({ h, list, id, on }) => window.__pinSync!.moderate(h, list, id, on),
      { h: hex, list, id, on },
    )
  const read = async (): Promise<Moderation> =>
    JSON.parse(
      await page.evaluate((h) => window.__pinSync!.moderation(h), hex),
    )

  expect(await read()).toEqual({
    blocked: {},
    mutedPeople: [],
    mutedChannels: [],
  })
  const undo = {
    person: true,
    follows: [],
    likes: [],
    reposts: [],
    members: [],
    left: [],
  }
  const block = () =>
    page.evaluate(
      ({ h, did, undo }) => window.__pinSync!.block(h, did, undo),
      { h: hex, did: alice, undo: JSON.stringify(undo) },
    )
  expect(await block()).toBe(true)
  expect(
    await set('block', alice, true).catch(() => 'refused'),
    'a block is never made without what it took away',
  ).toBe('refused')
  expect(await set('mute-person', bob, true)).toBe(true)
  expect(await set('mute-channel', channel, true)).toBe(true)
  // Blocking again writes nothing.
  expect(await block()).toBe(false)

  const held = await read()
  expect(Object.keys(held.blocked)).toEqual([alice])
  expect(held.blocked[alice]?.at).toMatch(/^\d{4}-\d\d-\d\dT/)
  expect(
    held.blocked[alice]?.undo,
    'what it took away comes back intact',
  ).toEqual(undo)
  expect(held.mutedPeople).toEqual([bob])
  expect(held.mutedChannels).toEqual([channel])

  await set('block', alice, false)
  await set('mute-person', bob, false)
  await set('mute-channel', channel, false)
  expect(await read()).toEqual({
    blocked: {},
    mutedPeople: [],
    mutedChannels: [],
  })
})
