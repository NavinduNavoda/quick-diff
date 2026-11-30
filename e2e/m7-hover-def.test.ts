// Milestone 7: hover and go to definition (with the fake server).
import { describe, test, expect, afterEach } from 'bun:test'
import { makeRepo, launch, screen, waitFor, treeRow, fakeLspXdg, STARTUP, STEP, type App, type Repo, type Xdg, cells } from './helpers'

let app: App | null = null
let repo: Repo | null = null
let xdg: Xdg | null = null
afterEach(() => {
  app?.close()
  repo?.cleanup()
  xdg?.cleanup()
  app = repo = xdg = null
})

async function start(args: string[] = []): Promise<App> {
  repo = makeRepo()
  xdg = fakeLspXdg()
  app = await launch(repo, { lsp: true, xdg, args })
  await app.s.waitForText(/1\/7 changed/, { timeout: STARTUP })
  return app
}

/** Click `func main` and wait for edit mode + the server to have the file. */
async function onMain(a: App) {
  await a.s.click('func main')
  await a.s.waitForText('Ln 10, Col 1', { timeout: STEP })
  await a.s.press('right')
}

describe('m7 hover and definition', () => {
  test('ctrl+k shows the hover text', async () => {
    const a = await start()
    await onMain(a)
    await a.s.press(['ctrl', 'k'])
    const s = await a.s.waitForText('main is the entry point of the program.', { timeout: 5000 })
    // fenced code is shown as code, without the fences
    expect(s).toContain('func main()')
    expect(s).not.toContain('```')
    await a.s.press('esc')
    await waitFor(a.s, (t) => !t.includes('entry point'))
    // still editing
    expect(await screen(a.s)).toMatch(/Ln 10, Col 2/)
  })

  test('resting the mouse on code shows hover', async () => {
    const a = await start()
    const s = await screen(a.s)
    const y = s.split('\n').findIndex((l) => l.includes('func main'))
    const row = s.split('\n')[y]
    const x = cells(row.slice(0, row.indexOf('main()'))).length
    // SGR mouse motion (1-based coordinates); +1 for the trimmed leading newline row
    a.s.writeRaw(`\x1b[<35;${x + 2};${y + 1}M`)
    await a.s.waitForText('main is the entry point of the program.', { timeout: 5000 })
  })

  test('F12 opens the definition, selects it in the tree; ctrl+o goes back', async () => {
    const a = await start()
    await onMain(a)
    await a.s.press('f12')
    const s = await a.s.waitForText('internal/tree/node.go  unchanged', { timeout: 5000 })
    expect(s).toMatch(/Ln 11, Col 6/)
    // the tree selection moved to node.go (sel_dim: the diff has focus)
    const sel = await a.s.text({ only: { background: '#292b31' } })
    expect(treeRow(sel, 'node.go')).toContain('node.go')
    // the target line is in view
    expect(s).toContain('func splitPath(p string) []string {')
    await a.s.press(['ctrl', 'o'])
    const back = await a.s.waitForText('cmd/quickdiff/main.go  modified', { timeout: STEP })
    expect(back).toMatch(/Ln 10, Col 2/)
  })

  test('the definition is revealed even with the changed-only filter', async () => {
    const a = await start(['--changed'])
    await onMain(a)
    await a.s.press('f12')
    const s = await a.s.waitForText('internal/tree/node.go  unchanged', { timeout: 5000 })
    expect(s).toContain('changed only [f]')
    expect(treeRow(s, 'node.go')).toContain('node.go')
  })
})
