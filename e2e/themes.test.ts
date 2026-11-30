// Ctrl+T: the color theme picker with live preview.
import { describe, test, expect, afterEach } from 'bun:test'
import { makeRepo, launch, makeXdg, waitFor, bottomBar, STARTUP, STEP, type App, type Repo, type Xdg } from './helpers'

let app: App | null = null
let repo: Repo | null = null
let xdg: Xdg | null = null
afterEach(() => {
  app?.close()
  repo?.cleanup()
  xdg?.cleanup()
  app = repo = xdg = null
})

const BG = { quickdiff: '#161826', oneDark: '#282c34', nightOwl: '#011627', githubDark: '#0d1117' }

/** Text drawn on a given background color. */
const onBg = (a: App, bg: string) => a.s.text({ only: { background: bg }, immediate: true })

describe('theme picker', () => {
  test('ctrl+t lists the themes; moving previews, enter keeps', async () => {
    repo = makeRepo()
    xdg = makeXdg()
    app = await launch(repo, { xdg })
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    expect(await onBg(app, BG.quickdiff)).toContain('Files')
    await app.s.press(['ctrl', 't'])
    const s = await app.s.waitForText('Color theme', { timeout: STEP })
    for (const n of ['Quick Diff', 'One Dark', 'Night Owl', 'GitHub Dark']) expect(s).toContain(n)
    await app.s.press('down')
    await waitFor(app.s, () => true)
    expect(await onBg(app, BG.oneDark)).toContain('Files')
    await app.s.press('down')
    await waitFor(app.s, () => true)
    expect(await onBg(app, BG.nightOwl)).toContain('Files')
    await app.s.press('enter')
    await app.s.waitForText('theme: Night Owl', { timeout: STEP })
    expect(await bottomBar(app.s)).toContain('theme: Night Owl')
    // remembered across restarts
    await app.s.press('q')
    await app.s.waitForExit(STEP)
    app.close()
    app = await launch(repo, { xdg })
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    expect(await onBg(app, BG.nightOwl)).toContain('Files')
  })

  test('esc reverts the preview', async () => {
    repo = makeRepo()
    app = await launch(repo)
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    await app.s.press(['ctrl', 't'])
    await app.s.waitForText('Color theme', { timeout: STEP })
    await app.s.press('up') // wraps to GitHub Dark
    await waitFor(app.s, () => true)
    expect(await onBg(app, BG.githubDark)).toContain('Files')
    await app.s.press('esc')
    await waitFor(app.s, (t) => !t.includes('Color theme'))
    expect(await onBg(app, BG.quickdiff)).toContain('Files')
  })

  test('color_theme in config.toml sets the default', async () => {
    repo = makeRepo()
    xdg = makeXdg()
    xdg.writeConfig('color_theme = "github-dark"\n')
    app = await launch(repo, { xdg })
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    expect(await onBg(app, BG.githubDark)).toContain('Files')
  })
})
