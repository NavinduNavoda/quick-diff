// The integrated terminal: Ctrl+J opens a shell panel at the bottom.
import { describe, test, expect, afterEach } from 'bun:test'
import { makeRepo, launch, screen, bottomBar, waitFor, STARTUP, STEP, type App, type Repo } from './helpers'

let app: App | null = null
let repo: Repo | null = null
afterEach(() => {
  app?.close()
  repo?.cleanup()
  app = repo = null
})

async function start(opts = {}): Promise<App> {
  repo = makeRepo()
  app = await launch(repo, { env: { SHELL: '/bin/sh', PS1: '$ ' }, ...opts })
  await app.s.waitForText(/1\/7 changed/, { timeout: STARTUP })
  return app
}

const panelRow = (t: string) => t.split('\n').findIndex((l) => l.startsWith('─ Terminal'))

describe('integrated terminal', () => {
  test('ctrl+j opens a shell in the repo root at the bottom', async () => {
    const a = await start()
    await a.s.press(['ctrl', 'j'])
    let s = await a.s.waitForText('─ Terminal ─', { timeout: STEP })
    expect(panelRow(s)).toBeGreaterThan(15)
    // the focused panel title is in accent
    expect(await a.s.text({ only: { foreground: '#9184d9' } })).toContain('Terminal')
    await a.s.type('echo hello-$((6*7)); pwd')
    await a.s.press('enter')
    s = await a.s.waitForText('hello-42', { timeout: STEP })
    expect(s).toContain(repo!.dir)
    // the output is below the panel header
    const out = s.split('\n').findIndex((l) => l.startsWith('hello-42'))
    expect(out).toBeGreaterThan(panelRow(s))
    // the bottom bar is still there
    expect(await bottomBar(a.s)).toContain('1/7 changed')
  })

  test('single-letter keys go to the shell, not to quickdiff', async () => {
    const a = await start()
    await a.s.press(['ctrl', 'j'])
    await a.s.waitForText('─ Terminal ─', { timeout: STEP })
    await a.s.type('echo qfst')
    await a.s.press('enter')
    const s = await a.s.waitForText(/^qfst$/m, { timeout: STEP })
    expect(s).toContain('Files  all [f]') // f didn't toggle the filter
    expect(s).toContain('unified [s]') // s didn't switch views
    expect(a.s.isDead).toBe(false) // q didn't quit
  })

  test('ctrl+j hides it again and the shell keeps running', async () => {
    const a = await start()
    await a.s.press(['ctrl', 'j'])
    await a.s.waitForText('─ Terminal ─', { timeout: STEP })
    await a.s.type('export QD_MARK=still-here')
    await a.s.press('enter')
    await a.s.press(['ctrl', 'j'])
    await waitFor(a.s, (t) => !t.includes('─ Terminal ─'))
    // back in the app: s switches views
    await a.s.press('s')
    await a.s.waitForText('split [s]', { timeout: STEP })
    await a.s.press(['ctrl', 'j'])
    await a.s.waitForText('─ Terminal ─', { timeout: STEP })
    await a.s.type('echo $QD_MARK')
    await a.s.press('enter')
    await a.s.waitForText(/^still-here$/m, { timeout: STEP })
  })

  test('exit closes the panel; ctrl+j starts a new shell', async () => {
    const a = await start()
    await a.s.press(['ctrl', 'j'])
    await a.s.waitForText('─ Terminal ─', { timeout: STEP })
    await a.s.type('exit')
    await a.s.press('enter')
    await a.s.waitForText('terminal exited', { timeout: STEP })
    expect(await screen(a.s)).not.toContain('─ Terminal ─')
    await a.s.press(['ctrl', 'j'])
    await a.s.waitForText('─ Terminal ─', { timeout: STEP })
  })

  test('works from edit mode and in narrow layouts', async () => {
    const a = await start({ cols: 70, rows: 30 })
    await a.s.press('e')
    await a.s.waitForText(/Ln 1, Col 1/, { timeout: STEP })
    await a.s.press(['ctrl', 'j'])
    await a.s.waitForText('─ Terminal ─', { timeout: STEP })
    await waitFor(a.s, (t) => !/Ln \d+, Col/.test(t))
    await a.s.type('echo narrow-ok')
    await a.s.press('enter')
    await a.s.waitForText(/^narrow-ok$/m, { timeout: STEP })
  })

  test('changes made in the terminal show up in the tree', async () => {
    const a = await start()
    await a.s.press(['ctrl', 'j'])
    await a.s.waitForText('─ Terminal ─', { timeout: STEP })
    await a.s.type('echo hi > notes.txt')
    await a.s.press('enter')
    await waitFor(a.s, (t) => /notes\.txt\s+A /.test(t))
    expect(await bottomBar(a.s)).toContain('8 changed')
  })
})
