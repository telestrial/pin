// Activity, read and marked in a real browser.
//
// The list is worked out in Rust and reached in a tab through a wasm export over the tab's
// own doc. Compiling for wasm is not evidence of running there, so this puts one held like
// and its receipt into a fresh identity's doc, reads it as unread through the same seam the
// page uses, marks what was shown, and reads it back as seen.
//
// Credential-free like the rest of this tier: the doc is pure HKDF plus an iroh bind.

import { expect, type Page, test } from '@playwright/test'

type Page_ = {
  items: Array<{
    kind: string
    actor: string
    unread: boolean
    record?: { createdAt: string }
  }>
  total: number
  unread: number
}

type SyncHarness = {
  open: (hex: string) => Promise<string>
  put: (c: string, k: string, v: string) => Promise<void>
  activity: (hex: string, offset: number, limit: number) => Promise<string>
  markShown: (hex: string, itemsJson: string) => Promise<number>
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

test('a held like reads as unread, and marking what was shown reads it', async ({
  page,
}) => {
  const hex = Array.from(crypto.getRandomValues(new Uint8Array(32)))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('')
  await harness(page)
  await page.evaluate((h) => window.__pinSync!.open(h), hex)

  const alice = 'did:dht:alice'
  const held = `subjectabc:like:${alice}`
  await page.evaluate(
    ({ held, alice }) =>
      window.__pinSync!.put(
        'engagement-log',
        held,
        JSON.stringify({
          kind: 'like',
          actor: alice,
          subject: 'subjectabc',
          version: 'v1',
          createdAt: '2026-10-09T00:00:00.000Z',
          sig: 'sig',
        }),
      ),
    { held, alice },
  )
  await page.evaluate(
    (held) =>
      window.__pinSync!.put(
        'receipt',
        `engagement-log:${held}`,
        JSON.stringify({ instance: 'this-tab', at: '2026-10-09T00:00:01.000Z' }),
      ),
    held,
  )

  const read = async (limit: number): Promise<Page_> =>
    JSON.parse(
      await page.evaluate(
        ({ h, limit }) => window.__pinSync!.activity(h, 0, limit),
        { h: hex, limit },
      ),
    )

  const first = await read(10)
  expect([first.total, first.unread]).toEqual([1, 1])
  expect(first.items[0]).toMatchObject({
    kind: 'like',
    actor: alice,
    unread: true,
    record: { createdAt: '2026-10-09T00:00:00.000Z' },
  })

  const moved = await page.evaluate(
    ({ h, items }) => window.__pinSync!.markShown(h, items),
    { h: hex, items: JSON.stringify(first.items) },
  )
  expect(moved).toBe(1)
  expect((await read(0)).unread).toBe(0)

  // Opening it again with nothing new moves nothing, so writes nothing.
  const again = await page.evaluate(
    ({ h, items }) => window.__pinSync!.markShown(h, items),
    { h: hex, items: JSON.stringify((await read(10)).items) },
  )
  expect(again).toBe(0)
})
