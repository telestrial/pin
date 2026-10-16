// What stands in for something by a person or channel this identity muted or blocked, or
// for a comment its host withheld from what it publishes.
//
// Says only that it is withheld, and why. A muted one can be shown from here; a blocked one
// cannot — `onShow` is not offered for it. `onOpen` leads somewhere past it, such as a
// comment's own page, where what was said back to it is still worth reading.

export function Withheld({
  verdict,
  onShow,
  onOpen,
  openLabel = 'Open',
}: {
  verdict: 'muted' | 'blocked' | 'withheld'
  onShow?: () => void
  onOpen?: () => void
  openLabel?: string
}) {
  return (
    <div className="flex items-center justify-between gap-3 rounded-md bg-neutral-100 px-3 py-2 text-sm text-neutral-500">
      <span>
        {verdict === 'blocked'
          ? 'From someone you blocked'
          : verdict === 'withheld'
            ? 'Comment withheld'
            : 'From someone you muted'}
      </span>
      <span className="flex gap-3">
        {verdict === 'muted' && onShow && (
          <button
            type="button"
            onClick={onShow}
            className="text-neutral-700 hover:underline cursor-pointer"
          >
            Show
          </button>
        )}
        {onOpen && (
          <button
            type="button"
            onClick={onOpen}
            className="text-neutral-700 hover:underline cursor-pointer"
          >
            {openLabel}
          </button>
        )}
      </span>
    </div>
  )
}
