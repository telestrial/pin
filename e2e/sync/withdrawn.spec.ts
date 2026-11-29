// A deletion remembered by a tab's Curator, in a real browser.
//
// A tab's doc is put back from the Sia snapshot each session, so the Curator remembers
// every record it deletes, beside its staged files, until a snapshot without it is
// durable — or a reload would bring the record back (`pin_curator::withdrawn`). The ledger
// is installed when the tab's engine opens, which only a browser runs.
//
// Credential-free like the rest of this tier: the doc is pure HKDF plus an iroh bind.

import { expect, type Page, test } from '@playwright/test'

type SyncHarness = {
  open: (hex: string) => Promise<string>
  apiCall: (commandJson: string) => Promise<string>
  withdrawn: () => Promise<string[]>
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

test('a record the tab deletes is remembered', async ({ page }) => {
  const hex = Array.from(crypto.getRandomValues(new Uint8Array(32)))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('')
  await harness(page)
  await page.evaluate((h) => window.__pinSync!.open(h), hex)
  const command = async (c: unknown) =>
    JSON.parse(
      await page.evaluate(
        (json) => window.__pinSync!.apiCall(json),
        JSON.stringify(c),
      ),
    ) as { error?: { message: string } }

  const someone = `did:dht:${'c'.repeat(52)}`
  expect((await command({ verb: 'mark-restored' })).error).toBeUndefined()
  expect(
    (await command({ verb: 'follow-person', did: someone })).error,
  ).toBeUndefined()
  expect(await page.evaluate(() => window.__pinSync!.withdrawn())).toEqual([])

  expect(
    (await command({ verb: 'unfollow-person', did: someone })).error,
  ).toBeUndefined()
  expect(await page.evaluate(() => window.__pinSync!.withdrawn())).toEqual([
    `follow-person/${someone}`,
  ])
})
