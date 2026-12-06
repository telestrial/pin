// The sync harness's valve (`harness_settle_restore_without_sia`) marks the doc restore
// finished without reading a snapshot, which releases the loops the restore holds back —
// the gate that keeps a fresh tab from publishing an empty identity over the real one. It
// ships in the wasm pkg (a second, feature-gated build would cost ~80 s on every Rust
// change), so what keeps the app from calling it is this: the only caller anywhere is the
// sync harness, inside the block of `src/main.tsx` that dev builds and the desktop shell
// alone run.

import ts from 'typescript'
import { describe, expect, it } from 'vitest'

const VALVE = 'harness_settle_restore_without_sia'
const GATE = 'import.meta.env.DEV || inTauri()'

// Every TypeScript file we write, as text: the app, the browser tiers and the scripts.
// Read through Vite so this needs no Node types in the app's tsconfig.
const SOURCES: Record<string, string> = import.meta.glob(
  ['./**/*.{ts,tsx}', '../e2e/**/*.ts', '../scripts/**/*.{ts,js,mjs}'],
  { query: '?raw', import: 'default', eager: true },
)

describe('the sync harness’s restore valve', () => {
  it('is called from main.tsx alone', () => {
    const callers = Object.entries(SOURCES)
      .filter(([, text]) => text.includes(VALVE))
      .map(([path]) => path)
      .filter((path) => path !== './harnessValve.test.ts')
    expect(callers).toEqual(['./main.tsx'])
  })

  it('is called only inside main.tsx’s dev-gated block', () => {
    const text = SOURCES['./main.tsx']
    const file = ts.createSourceFile('main.tsx', text, ts.ScriptTarget.Latest)
    const gated: [number, number][] = []
    const visit = (node: ts.Node) => {
      if (ts.isIfStatement(node) && node.expression.getText(file) === GATE) {
        gated.push([node.thenStatement.pos, node.thenStatement.end])
      }
      ts.forEachChild(node, visit)
    }
    visit(file)
    expect(gated.length).toBeGreaterThan(0)

    const uses = [...text.matchAll(new RegExp(VALVE, 'g'))].map((m) => m.index)
    expect(uses.length).toBeGreaterThan(0)
    for (const at of uses) {
      expect(gated.some(([from, to]) => at > from && at < to)).toBe(true)
    }
  })
})
