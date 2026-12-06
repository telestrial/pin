import { MoreHorizontal } from 'lucide-react'
import {
  createContext,
  type ReactNode,
  useContext,
  useEffect,
  useRef,
  useState,
} from 'react'

// A dropdown: a trigger, and a list that opens beside it. One implementation for every
// menu in the app — a person's ⋯, the window pin, the repost picker, the composer's voice
// — so how a menu opens, closes and sits over what is behind it is decided once.
//
// It closes on a click outside, on Escape, and when an item is chosen (a checkbox item
// stays open, since picking several is what it is for). Clicks on the trigger and inside
// the list stop there, because menus sit in rows that open a page when clicked.
//
// From the keyboard it is the WAI-ARIA menu button: opening focuses the first item (↑ on
// the trigger, the last), ↑ ↓ move between items and wrap, Home and End go to the ends,
// Tab closes it, and Escape or choosing an item puts focus back on the trigger.

type Props = {
  /** Renders the trigger. Spread `props` onto the button that opens the menu; anything
   *  else returned (a count beside it) sits in the same place. */
  trigger: (props: TriggerProps) => ReactNode
  /** The list's accessible name, when the trigger's own label does not say it. */
  label?: string
  /** Which edge of the trigger the list lines up with. */
  align?: 'start' | 'end'
  /** Which way the list opens. */
  side?: 'below' | 'above'
  /** The list's minimum width, as a Tailwind class. */
  width?: string
  /** Classes for the wrapper, which is what the list is positioned against. */
  className?: string
  children: ReactNode
}

export type TriggerProps = {
  onClick: (e: React.MouseEvent) => void
  onKeyDown: (e: React.KeyboardEvent) => void
  'aria-haspopup': 'menu'
  'aria-expanded': boolean
}

/** Closes the menu. `refocus` puts focus back on the trigger, for a close the keyboard
 *  could have made; a click elsewhere leaves focus where the click put it. */
const CloseContext = createContext<(refocus?: boolean) => void>(() => {})

/** The items a key can land on, in order. */
function itemsIn(list: HTMLElement | null): HTMLElement[] {
  return list
    ? [
        // One selector covering both roles (menuitem, menuitemcheckbox): a list of two
        // comes back grouped by selector in jsdom rather than in document order.
        ...list.querySelectorAll<HTMLElement>(
          '[role^="menuitem"]:not(:disabled)',
        ),
      ]
    : []
}

export function Menu({
  trigger,
  label,
  align = 'end',
  side = 'below',
  width = 'min-w-44',
  className = 'relative',
  children,
}: Props) {
  const [open, setOpen] = useState(false)
  // Which item takes focus as the list opens.
  const [focusTo, setFocusTo] = useState<'first' | 'last'>('first')
  const wrapRef = useRef<HTMLDivElement>(null)
  const listRef = useRef<HTMLDivElement>(null)
  // The element that opened it, to give focus back to.
  const triggerRef = useRef<HTMLElement | null>(null)

  function close(refocus = false) {
    setOpen(false)
    if (refocus) triggerRef.current?.focus()
  }

  useEffect(() => {
    if (!open) return
    const items = itemsIn(listRef.current)
    ;(focusTo === 'last' ? items[items.length - 1] : items[0])?.focus()
  }, [open, focusTo])

  useEffect(() => {
    if (!open) return
    const onDown = (e: MouseEvent) => {
      if (!wrapRef.current?.contains(e.target as Node)) setOpen(false)
    }
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setOpen(false)
        triggerRef.current?.focus()
      }
    }
    document.addEventListener('mousedown', onDown)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('mousedown', onDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [open])

  const place = [
    align === 'end' ? 'right-0' : 'left-0',
    side === 'below' ? 'top-full mt-1' : 'bottom-full mb-1',
  ].join(' ')

  return (
    <div ref={wrapRef} className={className}>
      {trigger({
        onClick: (e) => {
          e.stopPropagation()
          triggerRef.current = e.currentTarget as HTMLElement
          setFocusTo('first')
          setOpen((v) => !v)
        },
        onKeyDown: (e) => {
          if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return
          e.preventDefault()
          e.stopPropagation()
          triggerRef.current = e.currentTarget as HTMLElement
          setFocusTo(e.key === 'ArrowUp' ? 'last' : 'first')
          setOpen(true)
        },
        'aria-haspopup': 'menu',
        'aria-expanded': open,
      })}
      {open && (
        <div
          ref={listRef}
          role="menu"
          aria-label={label}
          // Keeps its own clicks off the row behind it; every item inside is a button.
          onClick={(e) => e.stopPropagation()}
          onKeyDown={(e) => {
            e.stopPropagation()
            if (e.key === 'Tab') {
              close()
              return
            }
            const items = itemsIn(listRef.current)
            if (items.length === 0) return
            const at = items.indexOf(document.activeElement as HTMLElement)
            const next =
              e.key === 'ArrowDown'
                ? items[(at + 1) % items.length]
                : e.key === 'ArrowUp'
                  ? items[(at - 1 + items.length) % items.length]
                  : e.key === 'Home'
                    ? items[0]
                    : e.key === 'End'
                      ? items[items.length - 1]
                      : null
            if (!next) return
            e.preventDefault()
            next.focus()
          }}
          className={`absolute ${place} ${width} z-30 bg-white border border-neutral-200 rounded-lg shadow-lg py-1`}
        >
          <CloseContext.Provider value={close}>
            {children}
          </CloseContext.Provider>
        </div>
      )}
    </div>
  )
}

const ITEM =
  'w-full flex items-center gap-2 text-left px-3 py-1.5 cursor-pointer outline-none disabled:cursor-default disabled:opacity-60'

/** The text of a plain action ("Mute @alice") against a row carrying a picture and a name
 *  (a channel in a picker). */
function itemText(size: 'action' | 'row', danger: boolean): string {
  // Focus looks like hover, so the item a key landed on is the one that shows.
  if (danger)
    return 'text-xs font-medium text-red-700 hover:bg-red-50 focus-visible:bg-red-50'
  return size === 'action'
    ? 'text-xs font-medium text-neutral-700 hover:bg-neutral-50 focus-visible:bg-neutral-50'
    : 'text-sm hover:bg-neutral-50 focus-visible:bg-neutral-50'
}

/** An item that does something and closes the menu. */
export function MenuItem({
  onSelect,
  danger = false,
  size = 'action',
  disabled,
  children,
}: {
  onSelect: () => void
  /** Takes something away (block, quit). */
  danger?: boolean
  size?: 'action' | 'row'
  disabled?: boolean
  children: ReactNode
}) {
  const close = useContext(CloseContext)
  return (
    <button
      type="button"
      role="menuitem"
      disabled={disabled}
      onClick={() => {
        close(true)
        onSelect()
      }}
      className={`${ITEM} ${itemText(size, danger)}`}
    >
      {children}
    </button>
  )
}

/** An item that turns something on or off and leaves the menu open, for picking several. */
export function MenuCheckItem({
  checked,
  onToggle,
  size = 'row',
  disabled,
  children,
}: {
  checked: boolean
  onToggle: () => void
  size?: 'action' | 'row'
  disabled?: boolean
  children: ReactNode
}) {
  return (
    <button
      type="button"
      role="menuitemcheckbox"
      aria-checked={checked}
      disabled={disabled}
      onClick={onToggle}
      className={`${ITEM} ${itemText(size, false)}`}
    >
      {children}
    </button>
  )
}

/** A heading over the items. */
export function MenuLabel({ children }: { children: ReactNode }) {
  return (
    <p className="px-3 py-1 text-xs uppercase tracking-wide text-neutral-500">
      {children}
    </p>
  )
}

/** A line of text in place of items, when there is nothing to pick. */
export function MenuNote({ children }: { children: ReactNode }) {
  return <p className="px-3 py-1.5 text-sm text-neutral-500">{children}</p>
}

export function MenuSeparator() {
  return <div className="my-1 border-t border-neutral-100" />
}

/** The ⋯ that opens a menu of things to do with what it sits beside. */
export function MoreButton(props: TriggerProps) {
  return (
    <button
      type="button"
      {...props}
      aria-label="More"
      className="p-1.5 text-neutral-500 hover:text-neutral-900 hover:bg-neutral-100 rounded-md transition-colors cursor-pointer"
    >
      <MoreHorizontal className="size-4" />
    </button>
  )
}
