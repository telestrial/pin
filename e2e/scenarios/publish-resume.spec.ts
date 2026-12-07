// E2E: a publish interrupted by closing the tab is finished by the next session, against
// real Sia and the real Mainline DHT, driven through the real UI in Chrome.
//
// A publish is a Curator command: accepted into a `pending/` record in the doc, then
// uploaded and committed by the pending loop (`pin_curator::pending`). In a tab the doc
// lives in memory and comes back each session from the Sia snapshot, so what carries an
// unfinished publish across a reload is the snapshot holding its pending record — and
// what finishes it is the new session's pending loop reading that record after the
// restore.
//
// The interruption is a HANG on every pkarr PUT to the relay. The post's words upload to
// Sia (WebTransport, which the route cannot touch) and the pending record says so; the
// commit then uploads the manifest and hangs publishing its locator, so the post never
// lands. Meanwhile the snapshot loop uploads snapshots, and after each upload writes its
// pointer into this tab's staging note (`restore::cache_pointer`, a file in the origin's
// private file system) before hanging on publishing the settings locator. The next
// session restores from that note, with no DHT read.
//
// Reloading before a snapshot holding the pending record has landed loses the publish —
// and, worse for the spec, the next session then mirrors that older doc over the newer
// snapshot. So the spec waits on the note: one snapshot runs at a time, so once the note
// has been written after the upload was recorded and has then stayed unchanged for
// longer than a snapshot takes, the last one written began after the record was there. A
// snapshot from before the upload was recorded would be enough too (the resumed publish
// uploads again, and the post still lands once).

import { expect, type Page } from '@playwright/test'
import {
  createChannelButton,
  drainE2EChannels,
  leftSidebar,
  loadAccount,
  signInAccount,
  waitForChannelPublished,
} from '../authHelper'
import { test } from '../diagnostics'

// The pkarr relays the browser publishes through. Both presets are matched because a
// pattern that misses the relay in force does not fail the route — the publish simply
// succeeds and the interruption never happens.
const PKARR_RELAY = /pkarr\.pubky\.(app|org)|127\.0\.0\.1:6881/

// Longer than a snapshot upload takes, so a quiet note means no snapshot is in flight.
const SNAPSHOT_QUIET_MS = 45_000

function inFlight(page: Page) {
  return page.getByRole('list', { name: 'Upload queue' })
}

/** When this tab last wrote its snapshot pointer note, or 0 when it has none. */
async function pointerWrittenAt(page: Page): Promise<number> {
  return page.evaluate(async () => {
    try {
      const root = await navigator.storage.getDirectory()
      const dir = await root.getDirectoryHandle('pin-staging')
      let newest = 0
      // biome-ignore lint/suspicious/noExplicitAny: FileSystemDirectoryHandle.values() is missing from the DOM lib
      for await (const handle of (dir as any).values()) {
        if (handle.kind !== 'file') continue
        if (!handle.name.startsWith('snapshot-pointer-')) continue
        const file = await handle.getFile()
        newest = Math.max(newest, file.lastModified)
      }
      return newest
    } catch {
      return 0
    }
  })
}

/** Wait until a snapshot written after `since` is the last one: the note has moved past
 *  `since` and then stayed put for `SNAPSHOT_QUIET_MS`. */
async function waitForSnapshotAfter(page: Page, since: number): Promise<void> {
  let last = 0
  let quietSince = Date.now()
  const deadline = Date.now() + 300_000
  while (Date.now() < deadline) {
    const at = await pointerWrittenAt(page)
    if (at !== last) {
      last = at
      quietSince = Date.now()
    }
    if (last > since && Date.now() - quietSince >= SNAPSHOT_QUIET_MS) return
    await page.waitForTimeout(2_000)
  }
  throw new Error(
    `no snapshot written after the upload settled (note last written ${last ? new Date(last).toISOString() : 'never'})`,
  )
}

test('a publish cut off by closing the tab is finished by the next session', async ({
  browser,
}) => {
  // Two waits for a snapshot to land and two restores, on top of the usual uploads: past
  // the suite's 10 minutes on a slow Sia day, with the cleanup still to run.
  test.setTimeout(20 * 60 * 1000)
  const context = await browser.newContext()
  let alice: Page | undefined
  try {
    alice = await signInAccount(context, loadAccount('alice'))

    await createChannelButton(alice).click()
    const channelName = `e2e test ${Date.now()}`
    await alice.getByPlaceholder(/e\.g\. John Williams/i).fill(channelName)
    await alice.getByRole('button', { name: /Create channel/i }).click()
    // Load-bearing beyond the usual race: every pkarr PUT hangs from here on, and the
    // create's own commit is one.
    await waitForChannelPublished(alice, channelName)

    const postBody = `Resume me — ${Date.now()}`
    await alice.getByPlaceholder(/What are you thinking about/i).fill(postBody)
    const voicePicker = alice.getByRole('button', { name: /^Voice:/ })
    const hasPicker = await voicePicker
      .waitFor({ state: 'visible', timeout: 8_000 })
      .then(() => true)
      .catch(() => false)
    if (hasPicker) {
      await voicePicker.click()
      await alice
        .getByRole('menuitem', { name: channelName })
        .click({ timeout: 10_000 })
    }

    // -- Hang every publish, then publish --
    await alice.route(PKARR_RELAY, (route) => {
      if (route.request().method() !== 'PUT') return route.continue()
      // No answer: the request stays open until the page goes away.
    })
    await alice.getByRole('button', { name: /^Publish$/ }).click()

    // The upload is recorded: the row has moved past uploading to the commit.
    await expect(
      inFlight(alice).getByText('Adding it to its channel…'),
    ).toBeVisible({ timeout: 180_000 })
    // The page clock and the file's timestamp are the same machine's.
    await waitForSnapshotAfter(alice, await alice.evaluate(() => Date.now()))
    // Still unfinished: the commit is hung.
    await expect(inFlight(alice).getByText('Publishing a post')).toBeVisible()

    // -- Reopen the tab --
    await alice.unroute(PKARR_RELAY)
    await alice.reload()

    // The next session restores the pending record and finishes it. Seen back first, so a
    // session that restored without it cannot pass for one that finished it.
    await expect(inFlight(alice).getByText('Publishing a post')).toBeVisible({
      timeout: 180_000,
    })
    await expect(inFlight(alice).getByText('Publishing a post')).toHaveCount(0, {
      timeout: 180_000,
    })

    // -- Reopen once more, with nothing in flight --
    // So the post shows from what was committed rather than from a pending row. The
    // commit is in this session's doc only until a snapshot carries it, so wait for one
    // as before the first reload.
    await waitForSnapshotAfter(alice, await alice.evaluate(() => Date.now()))
    await alice.reload()
    await leftSidebar(alice)
      .getByRole('list', { name: 'Your channels' })
      .getByRole('button', { name: channelName, exact: true })
      .click({ timeout: 150_000 })
    await expect(alice.getByText(postBody).first()).toBeVisible({
      timeout: 90_000,
    })
    // Once: a resumed publish that committed twice would show two.
    expect(await alice.getByText(postBody).count()).toBe(1)
    await expect(inFlight(alice).getByText('Publishing a post')).toHaveCount(0)
  } finally {
    if (alice) {
      try {
        await drainE2EChannels(alice)
      } catch (e) {
        console.warn('[alice channel cleanup] failed:', e)
      }
    }
    await context.close()
  }
})
