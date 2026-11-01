// Empty both e2e accounts before the run.
//
// The specs clean up what they create, which covers nothing they did not create — and
// an account left alone across a format change holds data the current code refuses to
// read, which reads as a test failure that has nothing to do with the test. Starting
// every run from an empty account means each spec reads only what this code wrote.
//
// The wipe is native (`pin-sia`'s `wipe_account` example), since the e2e tier serves a
// production build with every console hook gated out. A failed wipe stops the run.
// `E2E_SKIP_WIPE=1` skips it.

import { spawnSync } from 'node:child_process'

const ACCOUNTS = ['alice', 'bob'] as const

export default function globalSetup(): void {
  if (process.env.E2E_SKIP_WIPE) {
    console.log('e2e: E2E_SKIP_WIPE set, accounts not wiped')
    return
  }
  for (const name of ACCOUNTS) {
    const prefix = name.toUpperCase()
    const key = process.env[`${prefix}_SIA_KEY_HEX`]
    if (!key) throw new Error(`Missing ${prefix}_SIA_KEY_HEX in e2e/.env.test`)
    const indexer =
      process.env[`${prefix}_SIA_INDEXER_URL`] ?? 'https://sia.storage'
    console.log(`e2e: wiping ${name}`)
    const run = spawnSync(
      'cargo',
      ['run', '-q', '-p', 'pin-sia', '--example', 'wipe_account', '--', key, indexer],
      { stdio: 'inherit' },
    )
    if (run.status !== 0) {
      throw new Error(`e2e: wiping ${name} failed (exit ${run.status})`)
    }
  }
}
