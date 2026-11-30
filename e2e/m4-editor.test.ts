// Milestone 4: the editor.
import { describe, test, expect, afterEach } from 'bun:test'
import { statSync, chmodSync } from 'node:fs'
import { makeRepo, launch, screen, bottomBar, waitFor, treeRow, diffPane, STARTUP, STEP, type App, type Repo } from './helpers'

let app: App | null = null
let repo: Repo | null = null
afterEach(() => {
  app?.close()
  repo?.cleanup()
  app = null
  repo = null
})

async function start(opts = {}): Promise<App> {
  repo = makeRepo()
  app = await launch(repo, opts)
  await app.s.waitForText('1/7 changed', { timeout: STARTUP })
  return app
}

/** In main.go: open a new line after `import (` and type `text`. */
async function addLineAfterImport(a: App, text: string) {
  await a.s.press('tab')
  await a.s.press('e')
  await a.s.waitForText('Ln 1, Col 1', { timeout: STEP })
  await a.s.press('down')
  await a.s.press('down')
  await a.s.press('end')
  await a.s.press('enter')
  await a.s.type(text)
}

describe('m4 editor', () => {
  test('typing shows the new line with + and marks the buffer dirty', async () => {
    const a = await start()
    await addLineAfterImport(a, '// hello')
    const s = await a.s.waitForText(/4\s+\+ \/\/ hello/, { timeout: STEP })
    expect(s).toContain('cmd/quickdiff/main.go  modified ●')
    expect(s).toMatch(/Ln 4, Col 9/)
    expect(treeRow(s, 'main.go')).toMatch(/main\.go\s+M● $/)
    // the cursor is shown as a bar in edit mode (tuistory marks it with █)
    expect(await a.s.text({ showCursor: true })).toContain('// hello█')
    // counts updated live
    expect(s).toMatch(/\+4 −2/)
  })

  test('global letter keys type text in edit mode', async () => {
    const a = await start()
    await addLineAfterImport(a, 'tfswnq')
    const s = await a.s.waitForText('tfswnq', { timeout: STEP })
    expect(s).toContain('Files  all [f]') // f didn't toggle the filter
    expect(s).toContain('unified [s]') // s didn't switch views
  })

  test('ctrl+s saves with the original line endings', async () => {
    repo = makeRepo({
      head: { 'win.txt': 'alpha\r\nbeta\r\n' },
      modify: { 'win.txt': 'alpha\r\nbeta\r\ngamma\r\n' },
    })
    app = await launch(repo)
    await app.s.waitForText('win.txt  modified', { timeout: STARTUP })
    await app.s.press('tab')
    await app.s.press('e')
    await app.s.press('end')
    await app.s.type(' one')
    await app.s.waitForText('win.txt  modified ●', { timeout: STEP })
    await app.s.press(['ctrl', 's'])
    await waitFor(app.s, (t) => t.includes('win.txt  modified') && !t.includes('modified ●'))
    expect(repo.read('win.txt')).toBe('alpha one\r\nbeta\r\ngamma\r\n')
  })

  test('saving keeps permissions and a missing trailing newline', async () => {
    repo = makeRepo({ head: { 'run.sh': '#!/bin/sh\necho hi' }, modify: { 'run.sh': '#!/bin/sh\necho hi there' } })
    chmodSync(repo.path('run.sh'), 0o755)
    app = await launch(repo)
    await app.s.waitForText('run.sh  modified', { timeout: STARTUP })
    await app.s.press('tab')
    await app.s.press('e')
    await app.s.press('end')
    await app.s.type('!')
    await app.s.press(['ctrl', 's'])
    await waitFor(app.s, (t) => !t.includes('modified ●') && t.includes('run.sh'))
    expect(repo.read('run.sh')).toBe('#!/bin/sh!\necho hi there')
    expect(statSync(repo.path('run.sh')).mode & 0o777).toBe(0o755)
  })

  test('ctrl+z undoes the typing run, ctrl+y redoes it', async () => {
    const a = await start()
    await addLineAfterImport(a, '// hello')
    await a.s.waitForText('// hello', { timeout: STEP })
    await a.s.press(['ctrl', 'z'])
    // the typing run goes first, then the newline
    await waitFor(a.s, (t) => !t.includes('// hello'))
    await a.s.press(['ctrl', 'z'])
    await waitFor(a.s, (t) => !t.includes('modified ●'))
    await a.s.press(['ctrl', 'y'])
    await a.s.press(['ctrl', 'y'])
    await a.s.waitForText('// hello', { timeout: STEP })
    expect(await screen(a.s)).toContain('modified ●')
  })

  test('quitting with unsaved changes asks first; c cancels, d discards', async () => {
    const a = await start()
    await addLineAfterImport(a, 'x')
    await a.s.press('esc')
    await a.s.press('q')
    await a.s.waitForText('Unsaved changes in 1 file.', { timeout: STEP })
    expect(await screen(a.s)).toContain('[s]ave all  [d]iscard  [c]ancel')
    await a.s.press('c')
    await waitFor(a.s, (t) => !t.includes('Unsaved changes'))
    await a.s.press('q')
    await a.s.waitForText('Unsaved changes in 1 file.', { timeout: STEP })
    await a.s.press('d')
    expect(await a.s.waitForExit(STEP)).toBe(true)
    expect(repo!.read('cmd/quickdiff/main.go')).not.toContain('\nx\n')
  })

  test('the quit dialog can save all', async () => {
    const a = await start()
    await addLineAfterImport(a, '// saved on quit')
    await a.s.press('esc')
    await a.s.press('q')
    await a.s.waitForText('Unsaved changes', { timeout: STEP })
    await a.s.press('s')
    expect(await a.s.waitForExit(STEP)).toBe(true)
    expect(repo!.read('cmd/quickdiff/main.go')).toContain('import (\n// saved on quit\n')
  })

  test('an external write to a dirty file shows the banner; k keeps my edits', async () => {
    const a = await start()
    await addLineAfterImport(a, '// mine')
    await a.s.waitForText('modified ●', { timeout: STEP })
    repo!.write('cmd/quickdiff/main.go', repo!.read('cmd/quickdiff/main.go') + '// theirs\n')
    await a.s.waitForText('File changed on disk — [r]eload  [k]eep mine', { timeout: STEP })
    await a.s.press('esc')
    await a.s.press('k')
    await waitFor(a.s, (t) => !t.includes('File changed on disk'))
    const s = await screen(a.s)
    expect(s).toContain('// mine')
    expect(s).toContain('modified ●')
    expect(s).not.toContain('// theirs')
  })

  test('r reloads the disk version', async () => {
    const a = await start()
    await addLineAfterImport(a, '// mine')
    await a.s.waitForText('modified ●', { timeout: STEP })
    repo!.write('cmd/quickdiff/main.go', repo!.read('cmd/quickdiff/main.go') + '// theirs\n')
    await a.s.waitForText('File changed on disk', { timeout: STEP })
    await a.s.press('esc')
    await a.s.press('r')
    await a.s.waitForText('// theirs', { timeout: STEP })
    const s = await screen(a.s)
    expect(s).not.toContain('// mine')
    expect(s).not.toContain('modified ●')
  })

  test('a clean open file reloads silently', async () => {
    const a = await start()
    repo!.write('cmd/quickdiff/main.go', repo!.read('cmd/quickdiff/main.go') + '// appended\n')
    await a.s.waitForText('// appended', { timeout: STEP })
    expect(await screen(a.s)).not.toContain('File changed on disk')
  })

  test('a deleted file refuses editing with a toast', async () => {
    const a = await start()
    await a.s.click('help.go')
    await a.s.waitForText('internal/ui/help.go  deleted', { timeout: STEP })
    await a.s.press('tab')
    await a.s.press('e')
    await a.s.waitForText("deleted file — can't edit", { timeout: STEP })
    expect(await bottomBar(a.s)).toContain("deleted file — can't edit")
    expect(await screen(a.s)).not.toMatch(/Ln \d+, Col \d+/)
  })

  test('an unchanged image shows a message instead of garbage', async () => {
    repo = makeRepo({ head: { 'logo.png': '\x89PNG\r\n\x1a\n\u0000\u0000IHDR', 'a.txt': 'a\n' }, modify: { 'a.txt': 'b\n' } })
    app = await launch(repo)
    await app.s.waitForText('1/1 changed', { timeout: STARTUP })
    await app.s.click('logo.png')
    const s = await app.s.waitForText("binary file (1 KB) — can't show as text", { timeout: STEP })
    expect(s).toContain('logo.png  unchanged')
    expect(s).not.toContain('IHDR')
    await app.s.press('tab')
    await app.s.press('e')
    await app.s.waitForText("binary file — can't edit", { timeout: STEP })
  })

  test('a binary file refuses editing', async () => {
    repo = makeRepo({ head: { 'img.bin': 'a\u0000b' }, modify: { 'img.bin': 'a\u0000bc' } })
    app = await launch(repo)
    await app.s.waitForText('binary file changed', { timeout: STARTUP })
    await app.s.press('tab')
    await app.s.press('e')
    await app.s.waitForText("binary file — can't edit", { timeout: STEP })
  })

  test('Enter keeps the indentation', async () => {
    const a = await start()
    await a.s.click('tree.go')
    await a.s.waitForText('internal/tree/tree.go  modified', { timeout: STEP })
    await a.s.press('tab')
    await a.s.press('e')
    for (let i = 0; i < 4; i++) await a.s.press('down') // line 5: "\troot  *Node"
    await a.s.press('end')
    await a.s.press('enter')
    await a.s.type('extra int')
    await a.s.waitForText('Ln 6, Col 14', { timeout: STEP })
    await a.s.press(['ctrl', 's'])
    await waitFor(a.s, (t) => !t.includes('modified ●'))
    expect(repo!.read('internal/tree/tree.go')).toContain('\troot  *Node\n\textra int\n')
  })

  test('clicking a code cell enters edit mode at that spot', async () => {
    const a = await start()
    await a.s.click('func main')
    const s = await a.s.waitForText(/Ln 10, Col \d+/, { timeout: STEP })
    expect(s).toMatch(/Ln 10, Col 1\b/)
    await a.s.type('X')
    await a.s.waitForText('Xfunc main', { timeout: STEP })
    // clicking in the tree leaves edit mode
    await a.s.click('README.md')
    await waitFor(a.s, (t) => !/Ln \d+, Col/.test(t))
  })

  test('cursor movement skips − rows', async () => {
    const a = await start()
    await a.s.click('func main')
    await a.s.waitForText('Ln 10, Col 1', { timeout: STEP })
    await a.s.press('down')
    // line 11 (new) is "args := …"; the two − rows in between are skipped
    await a.s.waitForText('Ln 11, Col 1', { timeout: STEP })
    await a.s.type('Y')
    // the goal column is 0, so Y lands before the tab (shown as 4 spaces)
    const s = await a.s.waitForText(/\+ Y {4}args := os\.Args/, { timeout: STEP })
    expect(diffPane(s).join('\n')).toMatch(/11\s+\+ Y {4}args/)
  })

  test('bracketed paste inserts text in edit mode', async () => {
    const a = await start()
    await addLineAfterImport(a, '')
    a.s.writeRaw('\x1b[200~pasted one\npasted two\x1b[201~')
    await a.s.waitForText('pasted two', { timeout: STEP })
    expect(await screen(a.s)).toMatch(/5\s+\+ pasted two/)
  })

  test('Esc leaves edit mode and single keys work again', async () => {
    const a = await start()
    await addLineAfterImport(a, 'z')
    await a.s.press('esc')
    await waitFor(a.s, (t) => !/Ln \d+, Col/.test(t))
    await a.s.press('s')
    await a.s.waitForText('split [s]', { timeout: STEP })
  })
})
