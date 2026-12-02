// Mutes and blocks, written and read in a real browser.
//
// The lists are Curator records reached in a tab through wasm exports over the tab's own
// doc, and a block is a command the tab's own pending loop finishes. Compiling for wasm is
// not evidence of running there, so this blocks and mutes in a fresh identity's doc through
// the same seams the app uses, reads them back, and lifts them.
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
  apiCall: (commandJson: string) => Promise<string>
  startPending: (hex: string) => Promise<void>
  settleRestore: (hex: string) => Promise<void>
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
  const command = async (c: unknown) =>
    JSON.parse(
      await page.evaluate(
        (json) => window.__pinSync!.apiCall(json),
        JSON.stringify(c),
      ),
    ) as { ok?: unknown; error?: { message: string } }

  expect(await read()).toEqual({
    blocked: {},
    mutedPeople: [],
    mutedChannels: [],
  })
  expect((await command({ verb: 'mark-restored' })).error).toBeUndefined()
  // No Sia account here, so no snapshot to restore; the pending loop waits on the restore.
  await page.evaluate((h) => window.__pinSync!.settleRestore(h), hex)
  await page.evaluate((h) => window.__pinSync!.startPending(h), hex)

  expect((await command({ verb: 'block', did: alice })).error).toBeUndefined()
  expect(
    await set('block', alice, true).catch(() => 'refused'),
    'a block is made by the command, never through the list',
  ).toBe('refused')
  expect(await set('mute-person', bob, true)).toBe(true)
  expect(await set('mute-channel', channel, true)).toBe(true)

  await expect
    .poll(async () => Object.keys((await read()).blocked), { timeout: 30_000 })
    .toEqual([alice])
  const held = await read()
  expect(held.blocked[alice]?.at).toMatch(/^\d{4}-\d\d-\d\dT/)
  expect(held.blocked[alice]?.undo, 'nothing to take from a stranger').toEqual(
    {
      person: false,
      follows: [],
      likes: [],
      reposts: [],
      members: [],
      left: [],
    },
  )
  expect(held.mutedPeople).toEqual([bob])
  expect(held.mutedChannels).toEqual([channel])

  expect((await command({ verb: 'unblock', did: alice })).error).toBeUndefined()
  await set('mute-person', bob, false)
  await set('mute-channel', channel, false)
  await expect
    .poll(async () => await read(), { timeout: 30_000 })
    .toEqual({
      blocked: {},
      mutedPeople: [],
      mutedChannels: [],
    })
})
