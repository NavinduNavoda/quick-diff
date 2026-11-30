// Smoke test against a real gopls; skipped when gopls isn't installed.
import { test, expect, afterEach } from 'bun:test'
import { makeRepo, launch, makeXdg, waitFor, STARTUP, type App, type Repo } from './helpers'

const gopls = Bun.which('gopls')
let app: App | null = null
let repo: Repo | null = null
afterEach(() => {
  app?.close()
  repo?.cleanup()
})

test.skipIf(!gopls)('gopls reports a type error', async () => {
  repo = makeRepo()
  const xdg = makeXdg()
  app = await launch(repo, { lsp: true, xdg })
  await app.s.waitForText('1/7 changed', { timeout: STARTUP })
  await app.s.press('tab')
  await app.s.press('e')
  await app.s.press('down')
  await app.s.press('down')
  await app.s.press('end')
  await app.s.press('enter')
  await app.s.type('var _ int = "x"')
  await waitFor(app.s, (t) => t.includes('✖'), 30000)
  expect(true).toBe(true)
})
