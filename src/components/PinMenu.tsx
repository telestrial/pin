import { useState } from 'react'
import {
  closeWindow,
  isFullscreen,
  minimizeWindow,
  quitApp,
  toggleFullscreen,
} from '../lib/desktop'
import { inTauri } from '../lib/openExternal'
import { PinIcon } from './pin/PinIcon'
import { Menu, MenuItem, MenuSeparator } from './ui/Menu'

// The navbar's right-slot pin. Forks by environment:
//  - Web: there's no OS window to control, so the pin is a direct soft-lock
//    (today's behavior).
//  - Desktop (Tauri, frameless window): the pin opens a window menu —
//    Minimize · Full screen · Lock · Close · Quit — since the native title bar
//    is gone.
//
// Lock is the existing SOFT lock (visual gate, session stays live, no
// credential). Close HIDES to the tray so the Curator keeps running with no
// surface open; Quit is the only item that ends the process.
export function PinMenu({ onLock }: { onLock: () => void }) {
  const desktop = inTauri()
  const [fs, setFs] = useState(false)

  const pinClasses =
    'text-green-700 opacity-50 hover:opacity-100 hover:text-green-600 transition-all duration-300 cursor-pointer'

  // Web: direct soft-lock, no menu.
  if (!desktop) {
    return (
      <button
        type="button"
        onClick={onLock}
        title="Lock"
        aria-label="Lock"
        className={`justify-self-end ${pinClasses}`}
      >
        <PinIcon state="pinned" />
      </button>
    )
  }

  // Desktop: window menu.
  return (
    <Menu
      className="relative justify-self-end"
      width="min-w-40"
      trigger={(props) => (
        <button
          type="button"
          {...props}
          onClick={(e) => {
            // The Full screen / Exit full screen label follows the window as the menu opens.
            if (!props['aria-expanded']) isFullscreen().then(setFs)
            props.onClick(e)
          }}
          title="Window"
          aria-label="Window menu"
          className={pinClasses}
        >
          <PinIcon state="pinned" />
        </button>
      )}
    >
      <MenuItem onSelect={() => void minimizeWindow()}>Minimize</MenuItem>
      <MenuItem onSelect={() => void toggleFullscreen()}>
        {fs ? 'Exit full screen' : 'Full screen'}
      </MenuItem>
      <MenuItem onSelect={onLock}>Lock</MenuItem>
      <MenuSeparator />
      {/* Close hides to the tray (not destructive, so not danger-red); Quit is the one
          that actually stops the Curator. */}
      <MenuItem onSelect={() => void closeWindow()}>Close</MenuItem>
      <MenuItem danger onSelect={() => void quitApp()}>
        Quit Pin
      </MenuItem>
    </Menu>
  )
}
