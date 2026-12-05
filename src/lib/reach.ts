import type { DirectoryDoc } from '../core/identityDoc'
import type { ReachFetcher } from '../core/network'
import { readDirectory } from './directories'
import { lookUpPerson } from './visit'

// The two fields a reach walk reads out of somebody's directory: who they point at.
type ReachView = {
  follows: { didDht: string }[]
  handleFollows: string[]
}

// The production reach edges, memoized per build so each person is looked up at most once.
//
// What the Curator's crawl already holds is read from the doc; anyone it has not reached
// the Curator reads now and records (`lookUpPerson`), so the walk pays the lookup once and
// every later walk is a doc read.
export function makeReach(appKeyHex: string): {
  fetch: ReachFetcher
} {
  const memo = new Map<string, Promise<ReachView | null>>()

  const fromDoc = (
    d: Pick<DirectoryDoc, 'follows' | 'handleFollows'>,
  ): ReachView => ({
    follows: d.follows,
    handleFollows: d.handleFollows,
  })

  const view = (didDht: string) => {
    let p = memo.get(didDht)
    if (!p) {
      p = (async () => {
        const held = await readDirectory(appKeyHex, didDht)
        if (held) return fromDoc(held)
        const visit = await lookUpPerson(didDht).catch(() => null)
        return visit?.kind === 'read' ? fromDoc(visit.record) : null
      })()
      memo.set(didDht, p)
    }
    return p
  }

  return {
    // A person's public connections: channel-follow authors + handle-follows.
    fetch: async (didDht) => {
      const d = await view(didDht)
      if (!d) return []
      const ids = new Set<string>()
      for (const f of d.follows) ids.add(f.didDht)
      for (const h of d.handleFollows) ids.add(h)
      return [...ids]
    },
  }
}
