// File operations from the tree: right-click menu, F2, Ctrl+N, Ctrl+Shift+N.
import { describe, test, expect, afterEach } from 'bun:test'
import { existsSync, statSync } from 'node:fs'
import { makeRepo, launch, screen, waitFor, treeRow, treePane, STARTUP, STEP, type App, type Repo, cells } from './helpers'

let app: App | null = null
let repo: Repo | null = null
afterEach(() => {
  app?.close()
  repo?.cleanup()
  app = repo = null
})

async function start(): Promise<App> {
  repo = makeRepo()
  app = await launch(repo)
  await app.s.waitForText('1/7 changed', { timeout: STARTUP })
  return app
}

/** Right-click the tree row containing `name` (SGR mouse, 1-based). */
async function rightClick(a: App, name: string) {
  const lines = (await a.s.text()).split('\n')
  const y = lines.findIndex((l) => cells(l).slice(0, 34).join('').includes(name))
  // screen column of the name (emoji icons are two columns wide)
  const x = cells(lines[y].slice(0, lines[y].indexOf(name))).length
  a.s.writeRaw(`\x1b[<2;${x + 1};${y}M`)
  a.s.writeRaw(`\x1b[<2;${x + 1};${y}m`)
}

describe('tree file operations', () => {
  test('right-click a folder → New file, type a name, Enter', async () => {
    const a = await start()
    await rightClick(a, 'tree/')
    const s = await a.s.waitForText('New folder', { timeout: STEP })
    expect(s).toContain('New file')
    expect(s).toContain('Rename')
    expect(s).toContain('Delete')
    await a.s.press('enter') // first item: New file
    await a.s.waitForText('New file in internal/tree/', { timeout: STEP })
    await a.s.type('cache.go')
    await a.s.press('enter')
    await a.s.waitForText('internal/tree/cache.go  added', { timeout: STEP })
    expect(existsSync(repo!.path('internal/tree/cache.go'))).toBe(true)
    // the new file is open for editing
    expect(await screen(a.s)).toMatch(/Ln 1, Col 1/)
  })

  test('right-click a file offers only Rename and Delete', async () => {
    const a = await start()
    await rightClick(a, 'README.md')
    const s = await a.s.waitForText('Rename', { timeout: STEP })
    expect(s).toContain('Delete')
    expect(s).not.toContain('New file')
    await a.s.press('esc')
    await waitFor(a.s, (t) => !t.includes('Rename'))
  })

  test('F2 renames the selected file', async () => {
    const a = await start()
    await a.s.click('parser.go')
    await a.s.waitForText('internal/diff/parser.go  unchanged', { timeout: STEP })
    await a.s.press('f2')
    await a.s.waitForText('Rename internal/diff/parser.go', { timeout: STEP })
    for (let i = 0; i < 'parser.go'.length; i++) await a.s.press('backspace')
    await a.s.type('reader.go')
    await a.s.press('enter')
    await a.s.waitForText('internal/diff/reader.go  added', { timeout: STEP })
    expect(existsSync(repo!.path('internal/diff/reader.go'))).toBe(true)
    expect(existsSync(repo!.path('internal/diff/parser.go'))).toBe(false)
    // no rename detection: the old name shows as deleted
    expect(treeRow(await screen(a.s), 'parser.go')).toMatch(/parser\.go\s+D $/)
  })

  test('Ctrl+N creates a file next to the selected one', async () => {
    const a = await start()
    await a.s.press(['ctrl', 'n'])
    await a.s.waitForText('New file in cmd/quickdiff/', { timeout: STEP })
    await a.s.type('flags.go')
    await a.s.press('enter')
    await a.s.waitForText('cmd/quickdiff/flags.go  added', { timeout: STEP })
    await a.s.type('package main')
    await a.s.press(['ctrl', 's'])
    await waitFor(a.s, (t) => !t.includes('added ●'))
    expect(repo!.read('cmd/quickdiff/flags.go')).toBe('package main')
  })

  test('Ctrl+Shift+N creates a folder', async () => {
    const a = await start()
    await a.s.click('README.md') // a root file → new folder at the root
    a.s.writeRaw('\x1b[110;6u') // Ctrl+Shift+N (kitty keyboard protocol)
    await a.s.waitForText('New folder in the repo root', { timeout: STEP })
    await a.s.type('assets')
    await a.s.press('enter')
    const s = await waitFor(a.s, (t) => treePane(t).some((l) => l.includes('assets/')))
    expect(statSync(repo!.path('assets')).isDirectory()).toBe(true)
    expect(s).toContain('assets/')
  })

  test('Delete from the menu asks first', async () => {
    const a = await start()
    await rightClick(a, 'keys.go')
    await a.s.waitForText('Rename', { timeout: STEP })
    await a.s.press('down')
    await a.s.press('enter')
    await a.s.waitForText('Delete internal/ui/keys.go?', { timeout: STEP })
    expect(await screen(a.s)).toContain('[y]es  [n]o')
    await a.s.press('y')
    await waitFor(a.s, (t) => /keys\.go\s+D $/.test(treeRow(t, 'keys.go')))
    expect(existsSync(repo!.path('internal/ui/keys.go'))).toBe(false)
  })

  test('a name that already exists is refused', async () => {
    const a = await start()
    await a.s.press(['ctrl', 'n'])
    await a.s.waitForText('New file in cmd/quickdiff/', { timeout: STEP })
    await a.s.type('main.go')
    await a.s.press('enter')
    await a.s.waitForText('cmd/quickdiff/main.go already exists', { timeout: STEP })
    // the prompt stays open to fix the name
    expect(await screen(a.s)).toContain('New file in cmd/quickdiff/')
  })
})
