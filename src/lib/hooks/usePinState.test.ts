import { describe, expect, it } from 'vitest'
import type { ItemRef } from '../../core/types'
import type { PinInput } from '../../stores/pin'
import type { HeldPin, PendingCommand, PinTarget } from '../api'
import { computePinState } from './usePinState'

const PUBLISHED_AT = '2026-05-15T10:00:00.000Z'
const CHANNEL = 'abc123channelid0'
const OTHER_CHANNEL = 'def456channelid0'

function makeItem(overrides: Partial<ItemRef> = {}): ItemRef {
  return {
    id: 'item-current',
    itemURL: 'https://sia.test/current',
    type: 'text',
    title: '',
    summary: 'current body',
    publishedAt: PUBLISHED_AT,
    mimeType: 'text/markdown',
    byteSize: 64,
    contentHash: 'cid-current',
    ...overrides,
  }
}

function target(channelID = CHANNEL, publishedAt = PUBLISHED_AT): PinTarget {
  return { channelID, publishedAt }
}

function input(item = makeItem(), t = target()): PinInput {
  return {
    item,
    channel: { authorHandle: 'alice.test', channelID: t.channelID, name: 'A' },
    target: t,
  }
}

function makePin(overrides: Partial<HeldPin> = {}): HeldPin {
  const item = makeItem({ id: 'item-pinned', contentHash: 'cid-pinned' })
  return {
    item,
    channel: {
      authorHandle: 'alice.test',
      channelID: CHANNEL,
      name: 'Alice',
    },
    objectID: 'obj-pinned',
    attachmentObjectIDs: [],
    pinnedAt: '2026-05-15T11:00:00.000Z',
    target: target(),
    ...overrides,
  }
}

function press(
  verb: 'pin' | 'unpin',
  at: string,
  t = target(),
): PendingCommand {
  return verb === 'pin'
    ? { verb, target: t, pinnedAt: at, id: `${verb}-${at}`, at }
    : { verb, target: t, id: `${verb}-${at}`, at }
}

describe('computePinState', () => {
  it("returns 'pinned' for an item in a channel you own (no drift on your own posts)", () => {
    const state = computePinState(input(), [{ channelID: CHANNEL }], [], [])
    expect(state).toBe('pinned')
  })

  it("returns 'pinnable' when the item is not pinned by the reader", () => {
    expect(computePinState(input(), [], [], [])).toBe('pinnable')
  })

  it("returns 'pinned' when the pin's contentHash matches the current item", () => {
    const pin = makePin({ item: makeItem({ contentHash: 'cid-same' }) })
    expect(
      computePinState(
        input(makeItem({ contentHash: 'cid-same' })),
        [],
        [pin],
        [],
      ),
    ).toBe('pinned')
  })

  it("returns 'edited' when the pin's contentHash differs from the current item", () => {
    const pin = makePin({ item: makeItem({ contentHash: 'cid-old' }) })
    expect(
      computePinState(
        input(makeItem({ contentHash: 'cid-new' })),
        [],
        [pin],
        [],
      ),
    ).toBe('edited')
  })

  it("matches a pin by its target — a different publishedAt is 'pinnable'", () => {
    const pin = makePin({
      target: target(CHANNEL, '2026-05-15T09:00:00.000Z'),
    })
    expect(computePinState(input(), [], [pin], [])).toBe('pinnable')
  })

  it('a pin on a different channel does not match (same publishedAt, different channelID)', () => {
    const pin = makePin({ target: target(OTHER_CHANNEL) })
    expect(computePinState(input(), [], [pin], [])).toBe('pinnable')
  })

  it("a pin without contentHash falls through to 'pinned' (can't detect drift)", () => {
    const pin = makePin({ item: makeItem({ contentHash: undefined }) })
    expect(computePinState(input(), [], [pin], [])).toBe('pinned')
  })

  it("an item without contentHash falls through to 'pinned' (can't detect drift)", () => {
    expect(
      computePinState(
        input(makeItem({ contentHash: undefined })),
        [],
        [makePin()],
        [],
      ),
    ).toBe('pinned')
  })

  it('ownership shortcut wins over a pin record with drift on the same channel', () => {
    const pin = makePin({ item: makeItem({ contentHash: 'cid-old' }) })
    expect(
      computePinState(
        input(makeItem({ contentHash: 'cid-new' })),
        [{ channelID: CHANNEL }],
        [pin],
        [],
      ),
    ).toBe('pinned')
  })

  it('a pin pending reads as kept and current, ahead of the record', () => {
    expect(
      computePinState(input(), [], [], [press('pin', '2026-05-15T12:00:00Z')]),
    ).toBe('pinned')
    const drifted = makePin({ item: makeItem({ contentHash: 'cid-old' }) })
    expect(
      computePinState(
        input(),
        [],
        [drifted],
        [press('pin', '2026-05-15T12:00:00Z')],
      ),
    ).toBe('pinned')
  })

  it('an unpin pending reads as let go, ahead of the record going', () => {
    expect(
      computePinState(
        input(),
        [],
        [makePin()],
        [press('unpin', '2026-05-15T12:00:00Z')],
      ),
    ).toBe('pinnable')
  })

  it('the latest press of a target is the one it shows', () => {
    const presses = [
      press('unpin', '2026-05-15T12:00:01Z'),
      press('pin', '2026-05-15T12:00:00Z'),
    ]
    expect(computePinState(input(), [], [], presses)).toBe('pinnable')
  })

  it("a press of the post's whole channel counts, the later press winning", () => {
    const channelPress = (
      verb: 'pin-channel' | 'unpin-channel',
      at: string,
    ): PendingCommand => ({ verb, channelID: CHANNEL, id: verb, at })
    expect(
      computePinState(
        input(),
        [],
        [],
        [channelPress('pin-channel', '2026-05-15T12:00:00Z')],
      ),
    ).toBe('pinned')
    expect(
      computePinState(
        input(),
        [],
        [makePin({ item: makeItem() })],
        [channelPress('unpin-channel', '2026-05-15T12:00:00Z')],
      ),
    ).toBe('pinnable')
    expect(
      computePinState(
        input(),
        [],
        [],
        [
          channelPress('unpin-channel', '2026-05-15T12:00:00Z'),
          press('pin', '2026-05-15T12:00:01Z'),
        ],
      ),
    ).toBe('pinned')
    // A file of the post is kept on its own: the channel's press is not about it.
    const file = target()
    file.file = 'bafkfile'
    expect(
      computePinState(
        input(makeItem(), file),
        [],
        [],
        [channelPress('pin-channel', '2026-05-15T12:00:00Z')],
      ),
    ).toBe('pinnable')
  })

  it('a press of another target changes nothing here', () => {
    expect(
      computePinState(
        input(),
        [],
        [makePin({ item: makeItem() })],
        [press('unpin', '2026-05-15T12:00:00Z', target(OTHER_CHANNEL))],
      ),
    ).toBe('pinned')
  })
})
