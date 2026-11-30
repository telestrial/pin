export type AccountSnapshot = {
  pinnedData: number
  pinnedSize: number
  // Actual content bytes across every pinned object in this AppKey's scope —
  // post bodies, attachments, channel covers, profile assets, the settings
  // record, all of it. Summed from slab lengths by the walk in crates/pin-sia,
  // so it accounts for everything Sia holds without any byteSize-from-manifest
  // guesswork.
  rawContentBytes: number
  maxPinnedData: number
  remainingStorage: number
  fetchedAt: string
}
