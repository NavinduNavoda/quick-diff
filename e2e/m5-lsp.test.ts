// Milestone 5: LSP core (with the fake server).
import { describe, test, expect, afterEach } from 'bun:test'
import { makeRepo, launch, screen, bottomBar, waitFor, treeRow, makeXdg, fakeLspXdg, expectStays, STARTUP, STEP, type App, type Repo, type Xdg, cells } from './helpers'

let app: App | null = null
let repo: Repo | null = null
let xdg: Xdg | null = null
afterEach(() => {
  app?.close()
  repo?.cleanup()
  xdg?.cleanup()
  app = repo = xdg = null
})

async function start(x: Xdg, env: Record<string, string> = {}): Promise<App> {
  repo = makeRepo()
  xdg = x
  app = await launch(repo, { lsp: true, xdg: x, env })
  await app.s.waitForText('1/7 changed', { timeout: STARTUP })
  return app
}

async function newLine(a: App, text: string) {
  await a.s.press('tab')
  await a.s.press('e')
  await a.s.waitForText('Ln 1, Col 1', { timeout: STEP })
  await a.s.press('down')
  await a.s.press('down')
  await a.s.press('end')
  await a.s.press('enter')
  await a.s.type(text)
}

describe('m5 lsp', () => {
  test('typing BROKEN gives ✖ 1 and the ● marker; removing it clears both', async () => {
    const a = await start(fakeLspXdg())
    await newLine(a, 'BROKEN')
    await waitFor(a.s, (t) => (t.trimEnd().split('\n').pop() ?? '').includes('✖ 1'), 5000)
    const s = await screen(a.s)
    expect(s).toMatch(/●\s*4\s+\+ BROKEN/)
    // the message shows under the line while the cursor is on it
    expect(s).toContain('BROKEN is not allowed here')
    // the tree's status letter turns red for files with errors
    const row = s.split('\n').findIndex((l) => /main\.go\s+M/.test(cells(l).slice(0, 34).join('')))
    const red = (await a.s.text({ only: { foreground: '#ed8b8b' } })).trim().split('\n')
    const full = (await a.s.text()).trim().split('\n')
    const redRow = red[full.findIndex((l) => /main\.go\s+M/.test(cells(l).slice(0, 34).join('')))] ?? ''
    expect(row).toBeGreaterThan(0)
    expect([...redRow].slice(0, 34).join('')).toMatch(/M/)
    for (let i = 0; i < 6; i++) await a.s.press('backspace')
    await waitFor(a.s, (t) => !(t.trimEnd().split('\n').pop() ?? '').includes('✖'), 5000)
    expect(await screen(a.s)).not.toMatch(/●\s*4\s+\+/)
  })

  test('ctrl+k shows the full diagnostic message', async () => {
    const a = await start(fakeLspXdg())
    await newLine(a, 'x BROKEN')
    await a.s.waitForText('BROKEN is not allowed here', { timeout: 5000 })
    await a.s.press(['ctrl', 'k'])
    await a.s.waitForText('✖ BROKEN is not allowed here', { timeout: STEP })
  })

  test('a missing server shows the not-found toast once', async () => {
    const x = makeXdg()
    x.writeConfig('[lsp.go]\ncommand = "qd-no-such-server"\n')
    const a = await start(x)
    await a.s.waitForText('qd-no-such-server not found — LSP off for go', { timeout: STEP })
    await waitFor(a.s, (t) => !t.includes('not found'), 4000)
    await a.s.press('n') // another .go file
    await a.s.waitForText('internal/diff/hunk.go', { timeout: STEP })
    await expectStays(a.s, (t) => !t.includes('not found'), 800)
  })

  test('a server that keeps crashing is given up on with a toast', async () => {
    const a = await start(fakeLspXdg(), { FAKE_LSP_CRASH_ON_OPEN: '1' })
    await a.s.waitForText('bun stopped — LSP off for go', { timeout: 8000 })
  })

  test('--no-lsp starts no server', async () => {
    repo = makeRepo()
    xdg = makeXdg()
    xdg.writeConfig('[lsp.go]\ncommand = "qd-no-such-server"\n')
    app = await launch(repo, { xdg }) // launch adds --no-lsp by default
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    await expectStays(app.s, (t) => !t.includes('not found'), 800)
  })
})
