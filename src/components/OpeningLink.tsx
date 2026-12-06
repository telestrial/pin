import { useEffect, useState } from 'react'
import type { PostPlace } from '../core/channels'
import { type LinkTarget, resolvePostLink } from '../lib/postLinks'
import { FormCard } from './ui/FormCard'

/** A pasted link to a post or a comment, on its way there: the channel is read as a page
 *  landing on it reads it, and what the link names is found in it. */
export function OpeningLink({
  link,
  onOpen,
  onBack,
  sidebar,
  rightSidebar,
}: {
  link: {
    didDht: string
    channelID: string
    channelKey: string
    place: PostPlace
  }
  onOpen: (target: LinkTarget) => void
  onBack: () => void
  sidebar?: React.ReactNode
  rightSidebar?: React.ReactNode
}) {
  const [error, setError] = useState<string | null>(null)

  // biome-ignore lint/correctness/useExhaustiveDependencies: one read per link opened
  useEffect(() => {
    let cancelled = false
    resolvePostLink(link).then(
      (target) => {
        if (!cancelled) onOpen(target)
      },
      (e) => {
        if (!cancelled) setError(e instanceof Error ? e.message : String(e))
      },
    )
    return () => {
      cancelled = true
    }
  }, [link])

  return (
    <FormCard sidebar={sidebar} rightSidebar={rightSidebar} onBack={onBack}>
      {error ? (
        <p className="text-red-600 text-sm wrap-break-word">
          Couldn’t open that link: {error}
        </p>
      ) : (
        <p className="text-neutral-500 text-sm">Opening…</p>
      )}
    </FormCard>
  )
}
