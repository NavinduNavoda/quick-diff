// Milestone 6: completion (with the fake server).
import { describe, test, expect, afterEach } from 'bun:test'
import { makeRepo, launch, screen, waitFor, fakeLspXdg, longFile, RAW, STARTUP, STEP, type App, type Repo, type Xdg } from './helpers'

let app: App | null = null
let repo: Repo | null = null
let xdg: Xdg | null = null
afterEach(() => {
  app?.close()
  repo?.cleanup()
  xdg?.cleanup()
  app = repo = xdg = null
})

async function startMain(): Promise<App> {
  repo = makeRepo()
  xdg = fakeLspXdg()
  app = await launch(repo, { lsp: true, xdg })
  await app.s.waitForText('1/7 changed', { timeout: STARTUP })
  for (const k of ['tab', 'e', 'down', 'down', 'end', 'enter'] as const) await app.s.press(k)
  await app.s.waitForText('Ln 4, Col 1', { timeout: STEP })
  return app
}

const rowOf = (t: string, re: RegExp) => t.split('\n').findIndex((l) => re.test(l))

describe('m6 completion', () => {
  test('typing fmt. opens the popup with Println first and its detail', async () => {
    const a = await startMain()
    await a.s.type('fmt.')
    const s = await a.s.waitForText('Println', { timeout: 5000 })
    const lines = s.split('\n')
    const first = rowOf(s, /ƒ\s+Println/)
    expect(first).toBeGreaterThan(0)
    expect(lines[first]).toContain('func(a ...any)')
    expect(lines[first + 1]).toMatch(/ƒ\s+Printf/)
    expect(s).toMatch(/ƒ\s+Sprintf/)
    expect(s).toMatch(/ƒ\s+Errorf/)
    // the popup is below the cursor line
    expect(first).toBeGreaterThan(rowOf(s, /\+ fmt\.$/))
    // only the selected row shows its detail
    expect(lines[first + 1]).not.toContain('func(')
  })

  test('down selects Printf and enter inserts Printf() with the cursor inside', async () => {
    const a = await startMain()
    await a.s.type('fmt.')
    await a.s.waitForText('Println', { timeout: 5000 })
    await a.s.press('down')
    await waitFor(a.s, (t) => t.split('\n').some((l) => /ƒ\s+Printf\s+func\(format/.test(l)))
    await a.s.press('enter')
    await a.s.waitForText('fmt.Printf()', { timeout: STEP })
    expect(await screen(a.s)).not.toMatch(/ƒ\s+Println/)
    await a.s.type('"x"')
    await a.s.waitForText('fmt.Printf("x")', { timeout: STEP })
  })

  test('typing filters, and esc closes', async () => {
    const a = await startMain()
    await a.s.type('fmt.')
    await a.s.waitForText('Println', { timeout: 5000 })
    await a.s.type('Sp')
    const s = await waitFor(a.s, (t) => !/ƒ\s+Println/.test(t) && /ƒ\s+Sprintf/.test(t))
    // matched characters are highlighted in accent
    const accent = await a.s.text({ only: { foreground: '#9184d9', bold: true } })
    expect(accent).toMatch(/Sp/)
    expect(s).not.toMatch(/ƒ\s+Errorf/)
    await a.s.press('esc')
    await waitFor(a.s, (t) => !/ƒ\s+Sprintf/.test(t))
    // still editing after closing the popup
    expect(await screen(a.s)).toMatch(/Ln 4, Col \d+/)
  })

  test('ctrl+space opens it manually', async () => {
    const a = await startMain()
    a.s.writeRaw(RAW.ctrlSpace)
    await a.s.waitForText('Println', { timeout: 5000 })
    await a.s.press('enter')
    await a.s.waitForText('+ Println()', { timeout: STEP })
  })

  test('the docs panel shows resolved documentation', async () => {
    const a = await startMain()
    await a.s.type('fmt.')
    await a.s.waitForText('Println formats using the default', { timeout: 5000 })
    expect(await screen(a.s)).toContain('fmt.Println("hi")')
  })

  test('no automatic popup inside strings or comments', async () => {
    const a = await startMain()
    await a.s.type('// fmt.')
    await a.s.waitForText('// fmt.', { timeout: STEP })
    const end = Date.now() + 700
    while (Date.now() < end) expect(await a.s.text({ timeout: 100 })).not.toMatch(/ƒ\s+Println/)
  })

  test('near the bottom of the screen the popup flips above the line', async () => {
    repo = makeRepo({ head: { 'long.go': longFile(false) }, modify: { 'long.go': longFile(true) } })
    xdg = fakeLspXdg()
    app = await launch(repo, { lsp: true, xdg })
    await app.s.waitForText('long.go  modified', { timeout: STARTUP })
    await app.s.press('tab')
    await app.s.press('e')
    await app.s.press('pagedown')
    await app.s.press('end')
    await app.s.type(' fmt.')
    const s = await app.s.waitForText('Println', { timeout: 5000 })
    // long files end each row with the scrollbar (│ or █)
    const cursorRow = rowOf(s, /fmt\.\s*[│█]?$/)
    const top = rowOf(s, /╭/)
    expect(cursorRow).toBeGreaterThan(30)
    expect(top).toBeLessThan(cursorRow)
    expect(rowOf(s, /ƒ\s+Println/)).toBeLessThan(cursorRow)
  })
})
