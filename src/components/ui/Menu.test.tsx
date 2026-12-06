// The rules every menu shares: how it opens, what closes it, and that its clicks stay
// out of the row it sits in.

import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { Menu, MenuCheckItem, MenuItem } from './Menu'

afterEach(cleanup)

function renderMenu(opts: { onSelect?: () => void; onRow?: () => void } = {}) {
  const onSelect = opts.onSelect ?? (() => {})
  const onToggle = vi.fn()
  render(
    // biome-ignore lint/a11y/useKeyWithClickEvents: a test row standing in for a feed row
    // biome-ignore lint/a11y/noStaticElementInteractions: as above
    <div onClick={opts.onRow}>
      <p>outside</p>
      <Menu
        trigger={(props) => (
          <button type="button" {...props}>
            More
          </button>
        )}
      >
        <MenuItem onSelect={onSelect}>Do it</MenuItem>
        <MenuCheckItem checked={false} onToggle={onToggle}>
          Pick
        </MenuCheckItem>
      </Menu>
    </div>,
  )
  return { onToggle }
}

const trigger = () => screen.getByRole('button', { name: 'More' })
const menu = () => screen.queryByRole('menu')

describe('Menu', () => {
  it('opens and closes from its trigger', () => {
    renderMenu()
    expect(menu()).toBeNull()
    fireEvent.click(trigger())
    expect(menu()).not.toBeNull()
    expect(trigger()).toHaveAttribute('aria-expanded', 'true')
    fireEvent.click(trigger())
    expect(menu()).toBeNull()
  })

  it('closes on a click outside it', () => {
    renderMenu()
    fireEvent.click(trigger())
    fireEvent.mouseDown(screen.getByText('outside'))
    expect(menu()).toBeNull()
  })

  it('closes on Escape', () => {
    renderMenu()
    fireEvent.click(trigger())
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(menu()).toBeNull()
  })

  it('closes when an item is chosen, and runs it', () => {
    const onSelect = vi.fn()
    renderMenu({ onSelect })
    fireEvent.click(trigger())
    fireEvent.click(screen.getByRole('menuitem', { name: 'Do it' }))
    expect(onSelect).toHaveBeenCalledOnce()
    expect(menu()).toBeNull()
  })

  it('stays open when a checkbox item is toggled', () => {
    const { onToggle } = renderMenu()
    fireEvent.click(trigger())
    fireEvent.click(screen.getByRole('menuitemcheckbox', { name: 'Pick' }))
    expect(onToggle).toHaveBeenCalledOnce()
    expect(menu()).not.toBeNull()
  })

  it('keeps its clicks off the row behind it', () => {
    const onRow = vi.fn()
    renderMenu({ onRow })
    fireEvent.click(trigger())
    fireEvent.click(screen.getByRole('menuitemcheckbox', { name: 'Pick' }))
    fireEvent.click(screen.getByRole('menuitem', { name: 'Do it' }))
    expect(onRow).not.toHaveBeenCalled()
  })
})
