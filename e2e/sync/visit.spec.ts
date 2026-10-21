// A profile visit and a channel visit, in a real browser.
//
// The read is worked out in Rust and reached in a tab through a wasm export over the tab's
// own engine. Compiling for wasm is not evidence of running there, so this visits somebody
// nobody published and expects an answer rather than a throw: absent when the relay asked
// and found nothing, unreachable when nobody answered. Either is a finished read.
//
// Credential-free like the rest of this tier: nothing here reaches Sia, since a visit that
// finds no directory never downloads one.

import { expect, type Page, test } from '@playwright/test'

type SyncHarness = {
  open: (hex: string) => Promise<string>
  visit: (hex: string, did: string) => Promise<string>
  visitChannel: (hex: string, channelKey: string, author: string) => Promise<string>
  freshDid: () => Promise<string>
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

test('visiting somebody who published nothing answers with no directory', async ({
  page,
}) => {
  const hex = Array.from(crypto.getRandomValues(new Uint8Array(32)))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('')
  await harness(page)
  await page.evaluate((h) => window.__pinSync!.open(h), hex)

  // A fresh random key, so nobody can have published under it.
  const did = await page.evaluate(() => window.__pinSync!.freshDid())

  const visit = JSON.parse(
    await page.evaluate(({ h, d }) => window.__pinSync!.visit(h, d), {
      h: hex,
      d: did,
    }),
  ) as { kind: string }
  expect(['absent', 'unreachable']).toContain(visit.kind)
})

test('visiting a channel nobody published answers with nothing there', async ({
  page,
}) => {
  const hex = Array.from(crypto.getRandomValues(new Uint8Array(32)))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('')
  await harness(page)
  await page.evaluate((h) => window.__pinSync!.open(h), hex)

  // A fresh random K, so nothing can be published at its locator.
  const channelKey = Buffer.from(crypto.getRandomValues(new Uint8Array(32))).toString(
    'base64',
  )
  const author = await page.evaluate(() => window.__pinSync!.freshDid())

  const visit = JSON.parse(
    await page.evaluate(
      ({ h, k, a }) => window.__pinSync!.visitChannel(h, k, a),
      { h: hex, k: channelKey, a: author },
    ),
  ) as { kind: string }
  expect(['absent', 'unreachable']).toContain(visit.kind)
})
