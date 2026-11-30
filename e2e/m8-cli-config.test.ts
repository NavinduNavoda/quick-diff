// Milestone 8: CLI flags, config overrides and the state file.
import { describe, test, expect, afterEach } from 'bun:test'
import { launchTerminal } from 'tuistory'
import { tmpdir } from 'node:os'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { makeRepo, launch, screen, waitFor, makeXdg, treeRow, expectStays, BIN, STARTUP, STEP, type App, type Repo, type Xdg, cells } from './helpers'

let app: App | null = null
let repo: Repo | null = null
let xdg: Xdg | null = null
afterEach(() => {
  app?.close()
  repo?.cleanup()
  xdg?.cleanup()
  app = repo = xdg = null
})

async function run(args: string[]): Promise<{ out: string; code: number | undefined }> {
  const s = await launchTerminal({ command: BIN, args, cols: 100, rows: 30, cwd: tmpdir() })
  try {
    await s.waitForExit(STARTUP)
    return { out: s.readAll(), code: s.exitInfo?.exitCode }
  } finally {
    s.close()
  }
}

describe('m8 cli and config', () => {
  test('--split', async () => {
    repo = makeRepo()
    app = await launch(repo, { args: ['--split'] })
    await app.s.waitForText('split [s]', { timeout: STARTUP })
  })

  test('--hunks and --full', async () => {
    repo = makeRepo()
    app = await launch(repo, { args: ['--hunks'] })
    await app.s.waitForText('@@ -', { timeout: STARTUP })
    app.close()
    xdg = makeXdg()
    xdg.writeConfig('diff_context = "hunks"\n')
    app = await launch(repo, { args: ['--full'], xdg })
    const s = await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    expect(s).not.toContain('@@ -')
  })

  test('--changed', async () => {
    repo = makeRepo()
    app = await launch(repo, { args: ['--changed'] })
    const s = await app.s.waitForText('changed only [f]', { timeout: STARTUP })
    expect(s).not.toContain('README.md')
  })

  test('--no-watch', async () => {
    repo = makeRepo()
    app = await launch(repo, { args: ['--no-watch'] })
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    repo.write('README.md', 'changed\n')
    await expectStays(app.s, (t) => !/README\.md\s+M $/.test(treeRow(t, 'README.md')), 700)
  })

  test('[PATH]: a repo dir from elsewhere, or a file to preselect', async () => {
    repo = makeRepo()
    app = await launch(repo, { args: [repo.dir], cwd: tmpdir() })
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    app.close()
    app = await launch(repo, { args: [repo.path('internal/ui/model.go')], cwd: tmpdir() })
    await app.s.waitForText('7/7 changed', { timeout: STARTUP })
    expect(await screen(app.s)).toContain('internal/ui/model.go  modified')
    app.close()
    // a clean file is preselected too
    app = await launch(repo, { args: ['README.md'] })
    await app.s.waitForText('README.md  unchanged', { timeout: STARTUP })
  })

  test('config default_view = "split" takes effect', async () => {
    repo = makeRepo()
    xdg = makeXdg()
    xdg.writeConfig('default_view = "split"\n')
    app = await launch(repo, { xdg })
    await app.s.waitForText('split [s]', { timeout: STARTUP })
  })

  test('config overrides: theme, line numbers, guides, filter', async () => {
    repo = makeRepo()
    xdg = makeXdg()
    xdg.writeConfig('line_numbers = false\ntree_guides = false\ndefault_filter = "changed"\n[theme]\naccent = "#ff8800"\n')
    app = await launch(repo, { xdg })
    const s = await app.s.waitForText('changed only [f]', { timeout: STARTUP })
    expect(s).toContain('  ▾ quickdiff/')
    expect(s).not.toMatch(/^\s*\d+\s+\d+\s+package main/m)
    expect(await app.s.text({ only: { foreground: '#ff8800' } })).toContain('Files')
  })

  test('a broken config shows a toast and falls back to defaults', async () => {
    repo = makeRepo()
    xdg = makeXdg()
    xdg.writeConfig('default_view = 42\n')
    app = await launch(repo, { xdg })
    await app.s.waitForText('config error', { timeout: STARTUP })
    expect(await screen(app.s)).toContain('unified [s]')
  })

  test('the tree width persists across restarts', async () => {
    repo = makeRepo()
    xdg = makeXdg()
    app = await launch(repo, { xdg })
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    app.s.writeRaw('\x1b[<0;35;10M')
    app.s.writeRaw('\x1b[<32;45;10M')
    app.s.writeRaw('\x1b[<0;45;10m')
    await waitFor(app.s, (t) => t.split('\n').some((l) => cells(l)[44] === '┴'))
    await app.s.press('q')
    await app.s.waitForExit(STEP)
    app.close()
    app = await launch(repo, { xdg })
    const s = await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    expect(s.split('\n').some((l) => cells(l)[44] === '┴')).toBe(true)
  })

  test('the last view and filter persist', async () => {
    repo = makeRepo()
    xdg = makeXdg()
    app = await launch(repo, { xdg })
    await app.s.waitForText('1/7 changed', { timeout: STARTUP })
    await app.s.press('s')
    await app.s.press('f')
    await app.s.waitForText('changed only [f]', { timeout: STEP })
    await app.s.press('q')
    await app.s.waitForExit(STEP)
    app.close()
    app = await launch(repo, { xdg })
    const s = await app.s.waitForText('changed only [f]', { timeout: STARTUP })
    expect(s).toContain('split [s]')
  })

  test('--version, --help and usage errors', async () => {
    const v = await run(['--version'])
    // the version tracks Cargo.toml (release-please bumps it)
    const version = /^version = "([^"]+)"/m.exec(readFileSync(resolve(import.meta.dir, '../Cargo.toml'), 'utf8'))![1]
    expect(v.out).toContain(`qd ${version}`)
    expect(v.code).toBe(0)
    const h = await run(['--help'])
    expect(h.out).toContain('--no-lsp')
    expect(h.out).toContain('--log-level')
    expect(h.code).toBe(0)
    const bad = await run(['--definitely-not-a-flag'])
    expect(bad.code).toBe(1)
  })
})
