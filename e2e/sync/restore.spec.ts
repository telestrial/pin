// The doc restore, in a real browser.
//
// The restore is the Curator's (`pin_curator::restore`), reached in a tab through a wasm
// export over the tab's own engine, and it holds the loops that publish current state until
// the doc is put back. Compiling for wasm is not evidence of running there, so this starts
// it and watches it answer — and watches a held loop stay held, then run.
//
// Credential-free like the rest of this tier: with no Sia account no snapshot can be read,
// so the restore can only report that it has not read one and keep trying.

import { expect, type Page, test } from '@playwright/test'

type SyncHarness = {
  startRestore: (hex: string) => Promise<void>
  restoreStatus: () => Promise<string>
  settleRestore: (hex: string) => Promise<void>
  startIdentity: (hex: string) => Promise<string>
  identityPasses: () => string[]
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

test('the restore runs in a tab and holds the identity loop until the doc is back', async ({
  page,
}) => {
  const hex = Array.from(crypto.getRandomValues(new Uint8Array(32)))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('')
  await harness(page)
  await page.evaluate((h) => window.__pinSync!.startRestore(h), hex)

  // No snapshot can be read here, so it answers that it has not, with why — never ready.
  await expect
    .poll(
      async () =>
        JSON.parse(await page.evaluate(() => window.__pinSync!.restoreStatus()))
          .ok?.core,
      { timeout: 60_000, intervals: [250] },
    )
    .toBe('unknown')
  const status = JSON.parse(
    await page.evaluate(() => window.__pinSync!.restoreStatus()),
  ).ok
  expect(status.index).not.toBe('ready')
  expect(status.lastError).toBeTruthy()

  // Held: started, and no pass while the doc is not back.
  await page.evaluate((h) => window.__pinSync!.startIdentity(h), hex)
  await page.waitForTimeout(3_000)
  expect(await page.evaluate(() => window.__pinSync!.identityPasses())).toEqual(
    [],
  )

  // And released: once the restore settles, the same loop runs.
  await page.evaluate((h) => window.__pinSync!.settleRestore(h), hex)
  await expect
    .poll(() => page.evaluate(() => window.__pinSync!.identityPasses()), {
      timeout: 60_000,
      intervals: [250],
    })
    .not.toHaveLength(0)
})
