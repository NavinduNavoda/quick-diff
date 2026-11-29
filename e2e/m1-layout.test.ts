// Milestone 1: skeleton and read-only diff.
import { describe, test, expect, afterEach } from 'bun:test'
import { launchTerminal } from 'tuistory'
import { mkdtempSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { makeRepo, launch, screen, bottomBar, waitFor, treeRow, diffPane, BIN, STARTUP, STEP, type App, type Repo } from './helpers'

let app: App | null = null
let repo: Repo | null = null
afterEach(() => {
  app?.close()
  repo?.cleanup()
  app = null
  repo = null
})


describe('m1 layout', () => {
  test('startup shows tree, statuses and bottom bar', async () => {
    repo = makeRepo()
    app = await launch(repo)
    const s = await app.s.waitForText('Files  all [f]', { timeout: STARTUP })
    await app.s.waitForText(/\d+\/7 changed/, { timeout: STARTUP })
    const text = await screen(app.s)
    expect(treeRow(text, 'main.go')).toMatch(/main\.go\s+M $/)
    expect(treeRow(text, 'tree_test.go')).toMatch(/tree_test\.go\s+A $/)
    expect(treeRow(text, 'help.go')).toMatch(/help\.go\s+D $/)
    const bar = await bottomBar(app.s)
    expect(bar).toContain('⎇ main')
    expect(bar).toMatch(/\d+\/7 changed\s+\+\d+ −\d+/)
    expect(bar).toContain('◧')
    expect(s.length).toBeGreaterThan(0)
  })

  test('directories with changes are expanded, guides and counts shown', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText(/7 changed/, { timeout: STARTUP })
    const text = await screen(app.s)
    expect(treeRow(text, 'internal/')).toMatch(/▾ internal\/\s+•6/)
    expect(treeRow(text, 'quickdiff/')).toMatch(/│ ▾ quickdiff\/\s+•1/)
    expect(text).toContain('│ │   tree.go')
    // a separator joins the divider with ┴
    expect(text).toMatch(/─+┴─+/)
  })

  test('selecting tree.go shows its diff with counts and line numbers', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    // main.go is selected; tree.go is 10 rows below it
    for (let i = 0; i < 10; i++) await app.s.press('j')
    const s = await app.s.waitForText('internal/tree/tree.go  modified', { timeout: STEP })
    const title = s.split('\n').find((l) => l.includes('internal/tree/tree.go')) ?? ''
    expect(title).toMatch(/\+\d+ −\d+\s+unified \[s\]/)
    const diff = diffPane(s).join('\n')
    expect(diff).toMatch(/^\s+5\s+5\s+root\s+\*Node/m)
    expect(diff).toMatch(/^\s+6\s+\+\s+cache \[\]\*Node/m)
    expect(await bottomBar(app.s)).toContain('4/7 changed')
  })

  test('colors: focused title in accent, signs in add/del', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    const accent = await app.s.text({ only: { foreground: '#9184d9' } })
    expect(accent).toContain('Files')
    const green = await app.s.text({ only: { foreground: '#82cb9b' } })
    expect(green).toContain('+')
    const red = await app.s.text({ only: { foreground: '#ed8b8b' } })
    expect(red).toContain('−')
    // syntax colors: keywords accent_400, strings str, line numbers lineno
    const kw = await app.s.text({ only: { foreground: '#b5abfc' } })
    expect(kw).toContain('package')
    expect(kw).toContain('func')
    const str = await app.s.text({ only: { foreground: '#a6d0b3' } })
    expect(str).toContain('"fmt"')
    const lineno = await app.s.text({ only: { foreground: '#75798c' } })
    expect(lineno).toMatch(/\s1\s+1\s/)
    // added rows use add_bg across the full row, number columns included
    const addBg = await app.s.text({ only: { background: '#182c1f' } })
    expect(addBg).toMatch(/11\s+\+\s+args := os\.Args/)
    // Tab moves focus: the diff title takes the accent
    await app.s.press('tab')
    await waitFor(app.s, (t) => t.length > 0)
    const accent2 = await app.s.text({ only: { foreground: '#9184d9' } })
    expect(accent2).toContain('cmd/quickdiff/main.go')
    expect(accent2).not.toContain('Files')
  })

  test('not a repo prints an error and exits with 1', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'qd-norepo-'))
    const s = await launchTerminal({ command: BIN, args: [dir], cols: 100, rows: 10, cwd: dir })
    try {
      await s.waitForExit(STARTUP)
      expect(s.readAll()).toContain(`quickdiff: not a git repository: ${dir}`)
      expect(s.exitInfo?.exitCode).toBe(1)
    } finally {
      s.close()
    }
  })

  test('removed items stay removed from the bottom bar', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    for (const k of ['tab', 'j', 'j'] as const) await app.s.press(k)
    const bar = await bottomBar(app.s)
    for (const banned of ['FILES', 'DIFF', 'EDIT', 'watching', 'main.go', 'cmd/quickdiff']) {
      expect(bar).not.toContain(banned)
    }
  })

  test('q quits cleanly', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    await app.s.press('q')
    expect(await app.s.waitForExit(STEP)).toBe(true)
    expect(app.s.exitInfo?.exitCode).toBe(0)
  })
})
