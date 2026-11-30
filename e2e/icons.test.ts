// File-tree icons: none by default; Ctrl+K switches to symbols or emoji.
import { test, expect, afterEach } from 'bun:test'
import { makeRepo, launch, makeXdg, waitFor, treeRow, STARTUP, STEP, type App, type Repo, type Xdg } from './helpers'

let app: App | null = null
let repo: Repo | null = null
let xdg: Xdg | null = null
afterEach(() => {
  app?.close()
  repo?.cleanup()
  xdg?.cleanup()
  app = repo = xdg = null
})

function iconRepo(): Repo {
  const files: Record<string, string> = {}
  for (const f of ['src/main.rs', 'src/app_test.go', 'web/index.html', 'logo.png', 'Dockerfile', 'Cargo.toml', 'Cargo.lock', '.gitignore', 'README.md', 'main.go', 'notes.xyz', 'NOTES'])
    files[f] = 'x\n'
  return makeRepo({ head: files, modify: { 'src/main.rs': 'y\n' } })
}

test('no icons by default', async () => {
  repo = iconRepo()
  app = await launch(repo)
  const s = await app.s.waitForText('1/1 changed', { timeout: STARTUP })
  expect(treeRow(s, 'src/')).toMatch(/▾ src\//)
  expect(treeRow(s, 'main.rs')).toMatch(/│ {3}main\.rs/)
  expect(treeRow(s, ' main.go')).toMatch(/^ {3}main\.go/)
})

test('symbols: folders open/closed, file types, unknown files', async () => {
  repo = iconRepo()
  xdg = makeXdg()
  xdg.writeConfig('icon_theme = "symbols"\n')
  app = await launch(repo, { xdg })
  let s = await app.s.waitForText('1/1 changed', { timeout: STARTUP })
  expect(treeRow(s, 'src/')).toMatch(/▾ □ src\//)
  expect(treeRow(s, 'web/')).toMatch(/▸ ■ web\//)
  const expected: Record<string, string> = {
    'main.rs': '◆', 'main.go': '◆', 'app_test.go': '✓', 'logo.png': '◩', Dockerfile: '≋', 'Cargo.toml': '⚙',
    'Cargo.lock': '◌', '.gitignore': '±', 'README.md': '≡', 'notes.xyz': '◇', NOTES: '◇',
  }
  for (const [name, icon] of Object.entries(expected)) expect(treeRow(s, ` ${name}`)).toContain(`${icon} ${name}`)
  // Rust is orange, Go cyan
  expect(await app.s.text({ only: { foreground: '#dea584' } })).toContain('◆')
  expect(await app.s.text({ only: { foreground: '#00add8' } })).toContain('◆')
  await app.s.click(/▸ ■ web\//)
  s = await waitFor(app.s, (t) => /▾ □ web\//.test(treeRow(t, 'web/')))
  expect(treeRow(s, 'index.html')).toContain('‹ index.html')
})

test('ctrl+k previews symbols and emoji live; esc reverts; the pick is remembered', async () => {
  repo = iconRepo()
  xdg = makeXdg()
  app = await launch(repo, { xdg })
  await app.s.waitForText('1/1 changed', { timeout: STARTUP })
  await app.s.press(['ctrl', 'k'])
  let s = await app.s.waitForText('File icons', { timeout: STEP })
  for (const n of ['None', 'Symbols', 'Emoji']) expect(s).toContain(n)
  await app.s.press('down') // Symbols
  await waitFor(app.s, (t) => treeRow(t, 'main.rs').includes('◆ main.rs'))
  await app.s.press('down') // Emoji
  s = await waitFor(app.s, (t) => treeRow(t, 'main.rs').includes('🦀 main.rs'))
  expect(treeRow(s, ' main.go')).toContain('🐹 main.go')
  expect(treeRow(s, 'src/')).toContain('📂 src/')
  expect(treeRow(s, 'web/')).toContain('📁 web/')
  expect(treeRow(s, 'notes.xyz')).toContain('📄 notes.xyz')
  // Esc goes back to no icons
  await app.s.press('esc')
  await waitFor(app.s, (t) => /│ {3}main\.rs/.test(treeRow(t, 'main.rs')))
  // pick emoji for real; it survives a restart
  await app.s.press(['ctrl', 'k'])
  await app.s.waitForText('File icons', { timeout: STEP })
  await app.s.press('down')
  await app.s.press('down')
  await app.s.press('enter')
  await app.s.waitForText('icons: Emoji', { timeout: STEP })
  await app.s.press('q')
  await app.s.waitForExit(STEP)
  app.close()
  app = await launch(repo, { xdg })
  s = await app.s.waitForText('1/1 changed', { timeout: STARTUP })
  expect(treeRow(s, 'main.rs')).toContain('🦀 main.rs')
})
