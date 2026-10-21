import type { DirectoryDoc } from '../core/identityDoc'
import type { ReachFetcher } from '../core/network'
import type { SiaClient } from '../core/siaClient'
import { readDirectory } from './directories'
import { resolveIdentityDoc } from './identityDoc'
import { visitPerson } from './visit'

// The two fields a reach walk reads out of somebody's directory: who they point at. Narrow
// on purpose, because it is the shape BOTH backings have to produce — a record the crawl holds and a document resolved over the
// network are different types carrying the same answers, and the walk should not know
// which one it got.
type ReachView = {
  follows: { didDht: string }[]
  handleFollows: string[]
}

// The production reach edges, memoized per build so each person is looked up at most once.
//
// Two backings, preference-ordered — the content-resolution ladder applied to people.
// What the Curator's crawl already holds is read from the doc; anyone it has not reached
// is resolved over the network (pkarr → Sia) exactly as before. Passing no `appKeyHex`
// skips the first rung entirely, which is what the socialGraph harness does.
//
// The rungs are ordered this way rather than the other because the crawl's records are
// both cheaper AND no staler: it writes what it read from the same two sources this
// fallback reads, so preferring the network would spend a DHT lookup and a download to
// learn what is already held.
export function makeReach(
  client: SiaClient,
  appKeyHex?: string,
): {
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
        if (appKeyHex) {
          const held = await readDirectory(appKeyHex, didDht)
          // A minimal record kept only the way back to them — the crawl dropped the edges
          // to make room — so reading it as an answer says this person follows nobody,
          // and a walk would stop at them rather than through them. A reduced record still
          // carries its edges, which is what that tier is FOR.
          if (held && held.tier !== 'minimal') {
            return {
              follows: held.follows,
              handleFollows: held.handleFollows,
            }
          }
          if (!held) {
            // Never read, so the Curator reads them and records what it read: the walk
            // pays the lookup once, and every later walk is a doc read.
            const visit = await visitPerson(appKeyHex, didDht).catch(() => null)
            return visit?.kind === 'read' ? fromDoc(visit.record) : null
          }
          // A faded one is read without being recorded. A record fades because the crawl
          // decided this person is past the horizon, and a transitive hop in a walk is not
          // somebody looking at them — recording them in full would only fade them again,
          // for every walk, forever. A screen that actually renders them records them.
        }
        // Read over the network directly, recording nothing: a faded hop, or anyone at
        // all without an AppKey — there is no Curator to read with then, which is the
        // socialGraph harness.
        const resolved = await resolveIdentityDoc(client, didDht).catch(
          () => null,
        )
        return resolved ? fromDoc(resolved) : null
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
