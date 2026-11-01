import { useState } from 'react'
import { confirmFullReset } from '../lib/fullReset'
import { useAuthStore } from '../stores/auth'

// In place of the restore screen when this account's snapshot is in a format this
// version does not read (`docRestore === 'outdated'`). No retry will read it and the
// publishing loops stay held, so a reset is the only way forward — and without this the
// restore screen holds the user away from Settings, where the reset lives.
export function OutdatedAccount() {
  const [resetting, setResetting] = useState(false)

  const reset = async () => {
    setResetting(true)
    // A confirmed reset reloads the page — nothing after it runs.
    if (!(await confirmFullReset(useAuthStore.getState().client)))
      setResetting(false)
  }

  return (
    <div className="flex-1 flex items-center justify-center p-6">
      <div className="max-w-md w-full text-center space-y-3">
        <p className="text-neutral-900 text-sm font-medium">
          This account's data is from an older version of Pin
        </p>
        <p className="text-neutral-500 text-xs">
          It was saved in a format this version no longer reads. Resetting
          deletes it from Sia and starts the account fresh.
        </p>
        <button
          type="button"
          onClick={reset}
          disabled={resetting}
          className="px-3 py-2 text-sm font-medium text-white bg-red-600 hover:bg-red-700 disabled:opacity-60 rounded-md transition-colors cursor-pointer"
        >
          {resetting ? 'Resetting…' : 'Reset this account'}
        </button>
      </div>
    </div>
  )
}
