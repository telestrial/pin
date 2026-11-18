// The Curator's API, called in a real browser.
//
// A tab's Curator is the wasm engine, reached through the same seam the app uses
// (`lib/api`). Compiling for wasm is not evidence of running there, so this opens a fresh
// identity's doc and walks the envelope: a read before the doc holds this identity's state
// answers not-loaded, a command marks it restored, and the same read then answers.
//
// Credential-free like the rest of this tier: the doc is pure HKDF plus an iroh bind.

import { expect, type Page, test } from '@playwright/test'

type SyncHarness = {
  open: (hex: string) => Promise<string>
  apiCall: (commandJson: string) => Promise<string>
  apiRead: (requestJson: string) => Promise<string>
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

test('settings read not loaded until a command marks the doc restored', async ({
  page,
}) => {
  const hex = Array.from(crypto.getRandomValues(new Uint8Array(32)))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('')
  await harness(page)
  await page.evaluate((h) => window.__pinSync!.open(h), hex)

  const read = async () =>
    JSON.parse(
      await page.evaluate(
        (r) => window.__pinSync!.apiRead(r),
        JSON.stringify({ read: 'settings' }),
      ),
    )
  const call = async (command: unknown) =>
    JSON.parse(
      await page.evaluate(
        (c) => window.__pinSync!.apiCall(c),
        JSON.stringify(command),
      ),
    )

  expect((await read()).error.kind).toBe('not-loaded')
  expect(await call({ verb: 'mark-restored' })).toEqual({ ok: null })
  expect((await read()).ok).toEqual({
    ownChannels: [],
    watches: [],
    followedChannels: [],
    followedPeople: [],
    profile: null,
    preferences: {},
    dismissedInvitations: [],
  })
  expect((await call({ verb: 'no-such' })).error.kind).toBe('invalid')
})
