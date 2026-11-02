import { useEffect, useState } from 'react'
import { connectSiaClient } from '../../lib/connectSiaClient'
import {
  generateRecoveryPhrase,
  phraseMatchesExistingAccount,
  registerSiaAccount,
  siaAccountIsReturning,
  validateRecoveryPhrase,
} from '../../lib/siaAuth'
import { useAuthStore } from '../../stores/auth'
import { CopyButton } from '../ui/CopyButton'

// After approval. A Sia account that already has a Pin account is a returning user, so
// the screen opens on the phrase field — and registering a phrase that is NOT that
// account's makes a new, empty identity without complaint, so it is checked first and
// only goes ahead when the person says so.
export function RecoveryScreen() {
  const { setClient, setStoredKeyHex, setError } = useAuthStore()
  const [mode, setMode] = useState<'choose' | 'generate' | 'import'>('choose')
  const [phrase, setPhrase] = useState('')
  const [generatedPhrase, setGeneratedPhrase] = useState('')
  const [loading, setLoading] = useState(false)
  const [phraseError, setPhraseError] = useState<string | null>(null)
  // Whether this Sia account already has a Pin account. `null` until asked, or when
  // asking failed — then `handleRegister` asks again rather than assuming either.
  const [returning, setReturning] = useState<boolean | null>(null)
  // The phrase on screen is not the existing account's, and nobody has said to go on.
  const [mismatch, setMismatch] = useState(false)

  useEffect(() => {
    let cancelled = false
    siaAccountIsReturning()
      .then((r) => {
        if (cancelled) return
        setReturning(r)
        if (r) setMode((m) => (m === 'choose' ? 'import' : m))
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [])

  async function handleGenerate() {
    const mnemonic = await generateRecoveryPhrase()
    setGeneratedPhrase(mnemonic)
    setPhrase(mnemonic)
    setMismatch(false)
    setMode('generate')
  }

  function handleValidatePhrase(value: string) {
    setPhrase(value)
    setPhraseError(null)
    setMismatch(false)
    const trimmed = value.trim()
    if (!trimmed) return
    validateRecoveryPhrase(trimmed).catch(() => {
      // Only complain if this is still the phrase on screen — validation is async
      // now, so a slower keystroke's result must not overwrite a newer one.
      setPhrase((current) => {
        if (current.trim() === trimmed) {
          setPhraseError("That doesn't look like a valid recovery phrase.")
        }
        return current
      })
    })
  }

  async function handleRegister(createAnyway = false) {
    const mnemonic = phrase.trim()
    try {
      await validateRecoveryPhrase(mnemonic)
    } catch {
      setPhraseError("That doesn't look like a valid recovery phrase.")
      return
    }

    setLoading(true)
    try {
      if (!createAnyway) {
        // A check that could not run says nothing about the phrase, so it stops here
        // rather than registering what might be a second identity.
        let isReturning: boolean
        let matches: boolean
        try {
          isReturning = returning ?? (await siaAccountIsReturning())
          setReturning(isReturning)
          matches = isReturning
            ? await phraseMatchesExistingAccount(mnemonic)
            : true
        } catch {
          setPhraseError(
            "Couldn't check this phrase against your Sia account. Try again.",
          )
          return
        }
        if (!matches) {
          setMismatch(true)
          return
        }
      }

      const appKeyHex = await registerSiaAccount(mnemonic)
      setStoredKeyHex(appKeyHex)
      // Generate = a brand-new account (nothing to recover); import = restoring an
      // existing one (recover settings from the DHT locator). Set BEFORE setClient
      // (which transitions to connected + runs the settings load) so the load knows
      // whether to attempt recovery.
      const { indexerURL } = useAuthStore.getState()
      setClient(await connectSiaClient(appKeyHex, indexerURL))
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Registration failed')
    } finally {
      setLoading(false)
    }
  }

  if (mode === 'choose') {
    return (
      <div className="space-y-6">
        <div className="text-center space-y-2">
          <h1 className="text-2xl font-semibold text-neutral-900 tracking-tight">
            Your custody key
          </h1>
          <p className="text-neutral-600 text-sm leading-relaxed">
            A 12-word phrase that controls your Pin account. Anyone with it can
            read and publish your channels — keep it private.
          </p>
          {returning && (
            <p className="text-neutral-900 text-sm leading-relaxed">
              This Sia account already has a Pin account.
            </p>
          )}
        </div>

        <div className="space-y-2">
          <button
            type="button"
            onClick={handleGenerate}
            className="w-full py-3 bg-green-600 hover:bg-green-700 text-white font-medium rounded-lg transition-colors"
          >
            Create a new account
          </button>
          <button
            type="button"
            onClick={() => setMode('import')}
            className="w-full py-3 bg-neutral-100 hover:bg-neutral-200 text-neutral-900 font-medium rounded-lg transition-colors"
          >
            I have a recovery phrase
          </button>
        </div>
      </div>
    )
  }

  return (
    <div className="space-y-5">
      <div className="text-center space-y-2">
        <h1 className="text-2xl font-semibold text-neutral-900 tracking-tight">
          {mode === 'generate' ? 'Save these 12 words' : 'Welcome back'}
        </h1>
        <p className="text-neutral-600 text-sm leading-relaxed">
          {mode === 'generate'
            ? "Write them down somewhere safe. They're the only way back into your account if you lose this browser."
            : returning
              ? 'This Sia account already has a Pin account. Enter its 12-word recovery phrase.'
              : 'Enter your 12-word recovery phrase to restore your account.'}
        </p>
      </div>

      {mode === 'generate' ? (
        <div className="space-y-2">
          <div className="grid grid-cols-3 gap-2 p-4 bg-white rounded-lg border border-neutral-300">
            {generatedPhrase.split(' ').map((word, i) => (
              <div
                key={`${word}-${i}`}
                className="text-center py-2 bg-neutral-100 rounded text-sm"
              >
                <span className="text-neutral-400 mr-1">{i + 1}.</span>
                <span className="text-neutral-900">{word}</span>
              </div>
            ))}
          </div>
          <div className="flex justify-end">
            <CopyButton
              value={generatedPhrase}
              label="Recovery phrase copied"
            />
          </div>
        </div>
      ) : (
        <div className="space-y-2">
          <textarea
            value={phrase}
            onChange={(e) => handleValidatePhrase(e.target.value)}
            placeholder="word word word word word word word word word word word word"
            rows={3}
            className="w-full px-4 py-3 bg-white border border-neutral-300 rounded-lg text-neutral-900 placeholder-neutral-400 focus:outline-none focus:border-green-600"
          />
          {phraseError && <p className="text-red-600 text-sm">{phraseError}</p>}
        </div>
      )}

      {mismatch ? (
        <div className="space-y-3">
          <p className="text-sm text-red-700 leading-relaxed">
            {mode === 'generate'
              ? 'This Sia account already has a Pin account, and these words are not its recovery phrase.'
              : "This isn't the recovery phrase for the Pin account already on this Sia account."}{' '}
            Continuing creates a new, separate identity with nothing in it.
          </p>
          <button
            type="button"
            onClick={() => handleRegister(true)}
            disabled={loading}
            className="w-full py-3 text-sm font-medium text-white bg-red-600 hover:bg-red-700 disabled:opacity-60 rounded-lg transition-colors"
          >
            {loading ? 'Setting up…' : 'Create a new identity anyway'}
          </button>
          <button
            type="button"
            onClick={() => {
              setMismatch(false)
              setMode('import')
              setPhrase('')
              setGeneratedPhrase('')
            }}
            className="w-full py-2 text-neutral-500 hover:text-neutral-900 text-sm transition-colors"
          >
            Use a different phrase
          </button>
        </div>
      ) : (
        <div className="space-y-2">
          <button
            type="button"
            onClick={() => handleRegister()}
            disabled={loading || !phrase.trim()}
            className="w-full py-3 bg-green-600 hover:bg-green-700 disabled:bg-neutral-200 disabled:text-neutral-400 text-white font-medium rounded-lg transition-colors"
          >
            {loading
              ? 'Setting up…'
              : mode === 'generate'
                ? "I've saved it — continue"
                : 'Restore my account'}
          </button>
          <button
            type="button"
            onClick={() => {
              setMode('choose')
              setPhrase('')
              setGeneratedPhrase('')
              setPhraseError(null)
              setMismatch(false)
            }}
            className="w-full py-2 text-neutral-500 hover:text-neutral-900 text-sm transition-colors"
          >
            Back
          </button>
        </div>
      )}
    </div>
  )
}
