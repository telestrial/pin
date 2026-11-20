// Handing a picked file to a tab's Curator, in a real browser.
//
// The staging store's rules are tested in Rust against a directory on disk; what only a
// browser can show is the tab's half — the origin's private file system opening, passing
// its read-back check, and taking a file in pieces through the seam the app uses
// (`lib/api`'s `stage`). Credential-free: nothing here reaches the network.

import { expect, type Page, test } from '@playwright/test'

declare global {
  interface Window {
    __pinSync?: { stage: (bytes: number) => Promise<string> }
  }
}

async function harness(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => !!window.__pinSync, null, { timeout: 30_000 })
}

const stage = async (page: Page, bytes: number) =>
  JSON.parse(await page.evaluate((n) => window.__pinSync!.stage(n), bytes))

test('a file crosses in pieces into durable staging', async ({ page }) => {
  await harness(page)
  // Past two of `stage`'s pieces, ending part way into a third.
  const bytes = 2 * 4 * 1024 * 1024 + 12_345
  const first = await stage(page, bytes)
  expect(first.error).toBeUndefined()
  expect(first.ok).toMatchObject({ durable: true, size: bytes })
  expect(first.ok.stagedID).toMatch(/^[0-9a-f]{32}$/)

  // Each file its own staged file.
  const second = await stage(page, 10)
  expect(second.ok).toMatchObject({ durable: true, size: 10 })
  expect(second.ok.stagedID).not.toBe(first.ok.stagedID)
})

test('an empty file stages as empty', async ({ page }) => {
  await harness(page)
  expect((await stage(page, 0)).ok).toMatchObject({ durable: true, size: 0 })
})
